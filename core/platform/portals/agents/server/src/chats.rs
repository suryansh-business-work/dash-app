//! Chats as people see and steer them: what comes in from Integrations, the live chats, a person's answer, the quiet
//! time, starting a bot by hand, and the history (runs, the event log, the MCP tools' log).

use crate::bots;
use crate::engine::{self, OUTSIDE, Turn, admits, chat_id, chat_key, open_chat, post};
use crate::flow::{self, Out};
use crate::store::{self, Item, Line, Run, iso, now_ms, text, yes};
use crate::templates;
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

pub type Query = HashMap<String, String>;

fn refused(message: impl Into<String>) -> ApiError {
    ApiError::new(axum::http::StatusCode::UNPROCESSABLE_ENTITY, message)
}

// ---- What comes in ----

/// A message a person wrote. The same one told twice is dealt with once: its event has the same id.
pub async fn on_message(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let org = &ev.org_id;
    let connection = text(v, "connection").to_owned();
    let (Some(phone), Some(mut number)) = (flow::phone(text(v, "from"), false), bots::number_of(v))
    else {
        tracing::warn!(org, "a message without a sender or a number was dropped");
        return Ok(());
    };
    // A provider that does not tell the number: the one its connection was told with.
    if text(v, "number").is_empty()
        && let Some(n) = store::one_by(records, org, "numbers", "connection", &connection).await?
    {
        text(&n.values, "number").clone_into(&mut number);
    }
    if store::one_by(records, org, "numbers", "number", &number)
        .await?
        .is_none()
    {
        let values = json!({ "number": number, "connection": connection, "active": true });
        bots::add_number(records, org, &values).await?;
    }
    let chat = open_chat(records, org, &number, &phone).await?;
    let id = ev.data["id"].as_str().unwrap_or(&ev.id);
    let at =
        DateTime::parse_rfc3339_str(text(v, "at")).map_or(now_ms(), DateTime::timestamp_millis);
    post(
        records,
        Item {
            key: format!("{org}|{id}"),
            org_id: org.clone(),
            chat: chat.key,
            kind: "message".into(),
            text: flow::cut(text(v, "text"), flow::TEXT_MAX),
            reply_id: text(v, "replyId").into(),
            media_url: text(v, "mediaUrl").into(),
            media_type: text(v, "mediaType").into(),
            message_kind: text(v, "kind").into(),
            at,
            name: text(v, "name").into(),
            connection,
            ..Item::default()
        },
    )
    .await?;
    Ok(())
}

// ---- Lists ----

/// `?page=&pageSize=` of a list (pages from 1, 25 rows unless told).
fn paging(q: &Query) -> ApiResult<(u64, i64)> {
    let number = |key: &str, or: i64| match q.get(key).filter(|v| !v.is_empty()) {
        None => Ok(or),
        Some(v) => v
            .parse::<i64>()
            .map_err(|_| ApiError::bad_request(format!("{key} must be a number."))),
    };
    let size = number("pageSize", 25)?;
    if !(1..=100).contains(&size) {
        return Err(ApiError::bad_request("pageSize must be 1 to 100."));
    }
    #[allow(clippy::cast_sign_loss)]
    Ok((number("page", 1)?.clamp(1, 10_000) as u64, size))
}

async fn page<T: DeserializeOwned + Send + Sync + Unpin>(
    coll: Collection<T>,
    filter: Document,
    order: Document,
    (page, size): (u64, i64),
) -> ApiResult<(Vec<T>, u64)> {
    let total = coll.count_documents(filter.clone()).await?;
    #[allow(clippy::cast_sign_loss)]
    let skip = (page - 1) * size as u64;
    let rows = coll
        .find(filter)
        .sort(order)
        .skip(skip)
        .limit(size)
        .await?
        .try_collect()
        .await?;
    Ok((rows, total))
}

fn newest(field: &str) -> Document {
    doc! { field: -1, "_id": 1 }
}

/// The filter of a list: those of `keys` (parameter, field) that were given, and a search of plain text in `fields`.
fn filter(mut out: Document, q: &Query, keys: &[(&str, &str)], fields: &[&str]) -> Document {
    for (param, field) in keys {
        if let Some(v) = q.get(*param).filter(|v| !v.is_empty()) {
            out.insert(*field, v);
        }
    }
    let said: String = q
        .get("q")
        .map(|s| s.trim().chars().take(100).collect())
        .unwrap_or_default();
    if !said.is_empty() {
        let mut pattern = String::new();
        for c in said.chars() {
            if c.is_ascii_punctuation() {
                pattern.push('\\');
            }
            pattern.push(c);
        }
        let any: Vec<Document> = fields
            .iter()
            .map(|f| doc! { *f: { "$regex": &pattern, "$options": "i" } })
            .collect();
        out.insert("$or", any);
    }
    out
}

pub async fn list(records: &Records, org: &str, q: &Query) -> ApiResult<Value> {
    let now = now_ms();
    let base = filter(
        doc! { "orgId": org, "lastAt": { "$gt": 0 } },
        q,
        &[("number", "number")],
        &["name", "phone", "lastText"],
    );
    let view = |name: &str| {
        let mut f = base.clone();
        match name {
            "waiting" => f.insert("waiting", true),
            "quiet" => f.insert("quietUntil", doc! { "$gt": now }),
            "bot" => f.insert("quietUntil", doc! { "$lte": now }),
            _ => None,
        };
        f
    };
    let mut counts = Map::new();
    for name in ["all", "waiting", "quiet", "bot"] {
        let n = store::chats(records).count_documents(view(name)).await?;
        counts.insert(name.into(), json!(n));
    }
    let shown = q.get("view").map_or("", String::as_str);
    // Who waits is a queue: the one who waits longest is first.
    let order = if shown == "waiting" {
        doc! { "waitingSince": 1, "_id": 1 }
    } else {
        newest("lastAt")
    };
    let (rows, total) = page(store::chats(records), view(shown), order, paging(q)?).await?;
    let items: Vec<Value> = rows.iter().map(|c| c.json(now)).collect();
    Ok(json!({ "items": items, "total": total, "counts": counts }))
}

/// How many waiting chats the bell reads.
const RINGS: i64 = 30;

/// The chats that wait for a person, the newest first, with what the bot learned and what this person has not seen.
pub async fn waiting(records: &Records, org: &str, who: &str) -> ApiResult<Value> {
    let f = doc! { "orgId": org, "waiting": true };
    let seen = records.db.collection::<Document>(store::SEEN);
    let seen = seen
        .find_one(doc! { "_id": format!("{org}|{who}") })
        .await?;
    let seen = seen.and_then(|d| d.get_i64("at").ok()).unwrap_or(0);
    let chats = store::chats(records);
    let total = chats.count_documents(f.clone()).await?;
    let mut fresh = f.clone();
    fresh.insert("waitingSince", doc! { "$gt": seen });
    let unseen = chats.count_documents(fresh).await?;
    let rows: Vec<store::Chat> = chats
        .find(f)
        .sort(newest("waitingSince"))
        .limit(RINGS)
        .await?
        .try_collect()
        .await?;
    let mut items = Vec::new();
    for c in rows {
        let handover = if c.handover.is_empty() {
            None
        } else {
            records.get(org, "handovers", &c.handover).await?
        };
        let note = handover.map(|h| text(&h.values, "note").to_owned());
        let said = Some(&c.last_text).filter(|_| c.last_by == "contact");
        items.push(json!({
            "id": c.id, "name": c.name, "phone": c.phone, "why": c.waiting_why, "since": iso(c.waiting_since),
            "note": note.filter(|n| !n.is_empty()).or_else(|| said.cloned()).unwrap_or_default(), "new": c.waiting_since > seen,
        }));
    }
    Ok(json!({ "items": items, "total": total, "new": unseen }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeenInput {
    /// The `since` of the newest chat the person was shown.
    pub seen_at: String,
}

/// The person has seen the queue up to a moment.
pub async fn seen(records: &Records, org: &str, who: &str, input: &SeenInput) -> ApiResult<Value> {
    let at = DateTime::parse_rfc3339_str(&input.seen_at)
        .map_err(|_| ApiError::bad_request("seenAt must be a time."))?
        .timestamp_millis()
        .min(now_ms());
    records
        .db
        .collection::<Document>(store::SEEN)
        .update_one(
            doc! { "_id": format!("{org}|{who}") },
            doc! { "$set": { "orgId": org }, "$max": { "at": at } },
        )
        .upsert(true)
        .await?;
    waiting(records, org, who).await
}

/// Transcript lines as people see them, with what became of the sent ones.
async fn told(records: &Records, org: &str, lines: &[Line]) -> ApiResult<Vec<Value>> {
    let ids: Vec<&str> = lines
        .iter()
        .map(|l| l.message.as_str())
        .filter(|m| !m.is_empty())
        .collect();
    let rows: Vec<Document> = records
        .coll("messages")
        .find(doc! { "orgId": org, "_id": { "$in": ids } })
        .projection(doc! { "values.status": 1, "values.error": 1 })
        .await?
        .try_collect()
        .await?;
    let sent: HashMap<&str, &Document> = rows
        .iter()
        .filter_map(|d| Some((d.get_str("_id").ok()?, d.get_document("values").ok()?)))
        .collect();
    Ok(lines
        .iter()
        .map(|l| {
            let of = |k: &str| {
                sent.get(l.message.as_str())
                    .and_then(|v| v.get_str(k).ok())
                    .unwrap_or_default()
            };
            json!({
                "seq": l.seq, "at": iso(l.at), "by": l.by, "who": l.who, "kind": l.kind, "text": l.text,
                "choices": l.choices, "mediaUrl": l.media_url, "mediaType": l.media_type, "run": l.run,
                "status": of("status"), "error": of("error"),
            })
        })
        .collect())
}

/// How many transcript lines one read answers.
const LINES: usize = 100;

/// One chat: its state, the contact, the runs that go on and the newest lines (older ones with `before`).
pub async fn read(records: &Records, org: &str, id: &str, before: Option<i64>) -> ApiResult<Value> {
    let turn = turn(records, org, id).await?;
    let mut f = doc! { "chat": &turn.chat.key };
    if let Some(b) = before {
        f.insert("seq", doc! { "$lt": b });
    }
    let mut lines: Vec<Line> = store::lines(records)
        .find(f)
        .sort(doc! { "seq": -1 })
        .limit(LINES as i64)
        .await?
        .try_collect()
        .await?;
    let more = lines.len() == LINES;
    lines.reverse();
    let runs: Vec<Run> = store::runs(records)
        .find(doc! { "chat": &turn.chat.key, "status": { "$in": store::ACTIVE.to_vec() } })
        .sort(doc! { "startedAt": -1 })
        .await?
        .try_collect()
        .await?;
    let contact = turn.contact.as_ref().map(|c| {
        json!({
            "id": c.id, "name": text(&c.values, "name"), "tags": store::tags(&c.values, "tags").collect::<Vec<_>>(),
            "optedOut": yes(&c.values, "optedOut"), "notes": text(&c.values, "notes"),
        })
    });
    Ok(json!({
        "chat": turn.chat.json(turn.now), "contact": contact, "refused": may_write(&turn).err().unwrap_or_default(),
        "quietHours": turn.quiet_hours().await?, "runs": runs.iter().map(Run::json).collect::<Vec<_>>(),
        "lines": told(records, org, &lines).await?, "more": more,
    }))
}

// ---- What people do in a chat ----

async fn turn(records: &Records, org: &str, id: &str) -> ApiResult<Turn> {
    Turn::load(records, org, id)
        .await?
        .ok_or_else(|| ApiError::not_found("No such chat."))
}

/// A person may write to somebody who opted out only when they wrote again themselves.
fn may_write(turn: &Turn) -> Result<(), &'static str> {
    let Some(c) = turn.contact.as_ref().filter(|_| turn.opted_out()) else {
        return Ok(());
    };
    let since = DateTime::parse_rfc3339_str(text(&c.values, "optedOutAt"))
        .map_or(i64::MAX, DateTime::timestamp_millis);
    if turn.chat.last_in > since {
        Ok(())
    } else {
        Err("This person opted out of messages. You can answer when they write again.")
    }
}

const TRIES: usize = 10;

fn busy<T>() -> ApiResult<T> {
    Err(refused("The chat is busy. Try again."))
}

fn hours_ok(hours: Option<f64>) -> ApiResult<()> {
    if hours.is_none_or(|h| (0.0..=168.0).contains(&h)) {
        Ok(())
    } else {
        Err(ApiError::bad_request("hours must be 0 to 168."))
    }
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct SayInput {
    /// The message, or the text under a file. For a template: one line for each of its parameters.
    pub text: String,
    /// An approved template's name; needed when the person's last message is more than 24 hours old.
    pub template: String,
    /// The https address of a file to send, or of the file a template opens with.
    pub media_url: String,
    /// image, video, audio or document (with mediaUrl).
    pub media_type: String,
    /// Hours bots stay quiet in this chat from now (0: until it is given back). Left out: as the bot or the settings
    /// say.
    pub hours: Option<f64>,
}

impl SayInput {
    fn out(&self) -> ApiResult<Out> {
        let (body, template, url) = (
            self.text.trim(),
            self.template.trim(),
            self.media_url.trim(),
        );
        let long = |max: usize| body.chars().count() > max;
        let bad = |m: &str| Err(ApiError::bad_request(m));
        if !template.is_empty() {
            // Each line fills one parameter, so an empty one still needs something.
            let params: Vec<&str> = body
                .lines()
                .map(str::trim)
                .map(|l| if l.is_empty() { "-" } else { l })
                .collect();
            return Ok(Out {
                kind: "template",
                template: template.to_owned(),
                body: params.join("\n"),
                media_url: url.to_owned(),
                ..Out::default()
            });
        }
        if !url.is_empty() {
            if !flow::is_https(url) {
                return bad("Enter the file's https:// address.");
            }
            if !flow::MEDIA.contains(&self.media_type.as_str()) {
                return bad("mediaType must be image, video, audio or document.");
            }
            if long(flow::CAPTION_MAX) {
                return bad("The text under a file has at most 1024 characters.");
            }
            return Ok(Out {
                kind: "media",
                body: body.to_owned(),
                media_url: url.to_owned(),
                media_type: self.media_type.clone(),
                ..Out::default()
            });
        }
        if body.is_empty() {
            return bad("Write a message.");
        }
        if long(flow::TEXT_MAX) {
            return bad("A message has at most 4096 characters.");
        }
        Ok(Out::text(body))
    }
}

/// A person answers. Bots go quiet, what they were asking ends, and an open handover is theirs.
pub async fn say(
    records: &Records,
    org: &str,
    id: &str,
    input: &SayInput,
    by: &str,
) -> ApiResult<Value> {
    let out = input.out()?;
    hours_ok(input.hours)?;
    if out.kind == "template" {
        let known = templates::all(records, org).await?;
        let values = out.body.lines().count();
        if let Some(why) = templates::refusal(&known, &out.template, values, &out.media_url) {
            return Err(refused(format!("{why}.")));
        }
    }
    for _ in 0..TRIES {
        let mut t = turn(records, org, id).await?;
        may_write(&t).map_err(refused)?;
        t.send(&out, "person", by, None)?.map_err(refused)?;
        let before = t.chat.quiet_until;
        let hours = match input.hours {
            Some(h) => h,
            None => t.quiet_hours().await?,
        };
        t.hush(hours, "person", by, "").await?;
        if input.hours.is_none() {
            // A pause that lasts longer stays.
            t.chat.quiet_until = t.chat.quiet_until.max(before);
        }
        t.chat.served();
        t.close_handover("taken", by);
        t.log("person", &flow::describe(&out), None, by);
        if t.commit().await? {
            return read(records, org, id, None).await;
        }
    }
    busy()
}

/// Keeps bots quiet in a chat without writing.
pub async fn pause(
    records: &Records,
    org: &str,
    id: &str,
    hours: Option<f64>,
    by: &str,
) -> ApiResult<Value> {
    hours_ok(hours)?;
    for _ in 0..TRIES {
        let mut t = turn(records, org, id).await?;
        let hours = match hours {
            Some(h) => h,
            None => t.quiet_hours().await?,
        };
        t.hush(hours, "paused", by, "").await?;
        t.close_handover("taken", by);
        t.line("note", by, "note", "Took the chat from the bots.", "");
        t.log("paused", "", None, by);
        if t.commit().await? {
            return read(records, org, id, None).await;
        }
    }
    busy()
}

/// Gives a chat back to the bots: the next message is theirs, and delayed runs go on.
pub async fn release(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    for _ in 0..TRIES {
        let mut t = turn(records, org, id).await?;
        if !t.chat.quiet(t.now) && !t.chat.waiting && t.chat.handover.is_empty() {
            return read(records, org, id, None).await;
        }
        t.chat.quiet_until = 0;
        t.chat.served();
        t.unhold().await?;
        t.close_handover("done", by);
        t.line("note", by, "note", "Gave the chat back to the bots.", "");
        t.log("released", "", None, by);
        if t.commit().await? {
            engine::wake(records, &chat_key(org, id));
            return read(records, org, id, None).await;
        }
    }
    busy()
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct StartInput {
    /// The person's phone number with its country code.
    pub phone: String,
    /// The business number that writes to them, as the numbers list shows it.
    pub number: String,
    /// Their name, when they are new.
    pub name: String,
}

/// Starts a live bot for one person.
pub async fn start(
    records: &Records,
    org: &str,
    bot_id: &str,
    input: &StartInput,
    by: &str,
) -> ApiResult<Value> {
    let bot = bots::one(records, org, bot_id).await?;
    if text(&bot.values, "status") != "live" {
        return Err(refused("The bot is not live. Switch it on first."));
    }
    let phone = flow::phone(&input.phone, true).ok_or_else(|| {
        refused("Write the phone number with its country code, like +91 98765 43210.")
    })?;
    if !admits(&bot, &phone) {
        return Err(refused(
            "The bot is in test mode and this person is not a test contact.",
        ));
    }
    let number = store::one_by(records, org, "numbers", "number", &input.number)
        .await?
        .filter(|_| store::tags(&bot.values, "numbers").any(|n| n == input.number))
        .ok_or_else(|| refused("Choose one of the bot's numbers."))?;
    if !yes(&number.values, "active") {
        return Err(refused("This number is not connected any more."));
    }
    let chat = open_chat(records, org, &input.number, &phone).await?;
    let t = turn(records, org, &chat.id).await?;
    if t.opted_out() {
        return Err(refused("This person opted out of messages."));
    }
    if chat.quiet(t.now) {
        return Err(refused("A person has this chat. Give it back first."));
    }
    let graph = store::graph(records, org, bot_id).await?;
    if !t.window_open() && !graph.opens_with_template() {
        return Err(refused(format!(
            "{OUTSIDE} This bot does not start with one."
        )));
    }
    let item = Item {
        key: format!("{org}|start-{}", store::new_id()),
        org_id: org.to_owned(),
        chat: chat.key,
        kind: "start".into(),
        at: now_ms(),
        name: input.name.clone(),
        connection: text(&number.values, "connection").to_owned(),
        bot: bot.id,
        by: by.to_owned(),
        ..Item::default()
    };
    post(records, item).await?;
    Ok(json!({ "chat": chat_id(&input.number, &phone) }))
}

// ---- History ----

pub async fn runs(records: &Records, org: &str, q: &Query) -> ApiResult<Value> {
    let mut f = filter(
        doc! { "orgId": org },
        q,
        &[("bot", "bot")],
        &["name", "phone", "botName"],
    );
    let groups: Vec<Document> = store::runs(records)
        .aggregate([
            doc! { "$match": f.clone() },
            doc! { "$group": { "_id": "$status", "n": { "$sum": 1 } } },
        ])
        .await?
        .try_collect()
        .await?;
    let counts: Map<String, Value> = groups
        .iter()
        .filter_map(|d| {
            Some((
                d.get_str("_id").ok()?.to_owned(),
                json!(d.get_i32("n").ok()?),
            ))
        })
        .collect();
    match q.get("status").map_or("", String::as_str) {
        "" => None,
        "active" => f.insert("status", doc! { "$in": store::ACTIVE.to_vec() }),
        s => f.insert("status", s),
    };
    let (rows, total) = page(store::runs(records), f, newest("startedAt"), paging(q)?).await?;
    let items: Vec<Value> = rows.iter().map(Run::json).collect();
    Ok(json!({ "items": items, "total": total, "counts": counts }))
}

async fn run_of(records: &Records, org: &str, id: &str) -> ApiResult<Run> {
    store::runs(records)
        .find_one(doc! { "_id": id, "orgId": org })
        .await?
        .ok_or_else(|| ApiError::not_found("No such run."))
}

/// One run with its answers and its part of the transcript.
pub async fn run(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let run = run_of(records, org, id).await?;
    let lines: Vec<Line> = store::lines(records)
        .find(doc! { "run": id, "orgId": org })
        .sort(doc! { "seq": 1 })
        .limit(500)
        .await?
        .try_collect()
        .await?;
    let answers: Vec<Value> = run
        .answers()
        .into_iter()
        .map(|(name, value)| json!({ "name": name, "value": value }))
        .collect();
    Ok(json!({ "run": run.json(), "answers": answers, "lines": told(records, org, &lines).await? }))
}

pub async fn cancel(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    let found = run_of(records, org, id).await?;
    let chat = found.chat.split_once('|').map_or("", |(_, c)| c);
    for _ in 0..TRIES {
        let mut t = turn(records, org, chat).await?;
        if !t.cancel(id, by).await? {
            return Err(refused("This run is over already."));
        }
        if t.commit().await? {
            return run(records, org, id).await;
        }
    }
    busy()
}

pub async fn events(records: &Records, org: &str, q: &Query) -> ApiResult<Value> {
    let f = filter(
        doc! { "orgId": org },
        q,
        &[("type", "type"), ("bot", "bot"), ("chat", "chat")],
        &["name", "phone", "botName", "note"],
    );
    let (rows, total) = page(store::log(records), f, newest("at"), paging(q)?).await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({ "id": r.id, "at": iso(r.at), "type": r.kind, "note": r.note, "bot": r.bot, "botName": r.bot_name,
                "number": r.number, "phone": r.phone, "name": r.name, "chat": r.chat, "run": r.run, "by": r.by })
        })
        .collect();
    Ok(json!({ "items": items, "total": total }))
}

/// What AI assistants did in this organization through the portal's MCP tools.
pub async fn tool_log(records: &Records, org: &str, q: &Query) -> ApiResult<Value> {
    let mut f = filter(doc! { "args.org": org }, q, &[], &["tool", "args.reason"]);
    match q.get("outcome").map_or("", String::as_str) {
        "ok" => f.insert("outcome", doc! { "$not": { "$regex": "^failed" } }),
        "failed" => f.insert("outcome", doc! { "$regex": "^failed" }),
        _ => None,
    };
    let audit = records.db.collection::<Document>("_mcp_audit");
    let (rows, total) = page(audit, f, newest("at"), paging(q)?).await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|d| {
            let args = d.get_document("args").cloned().unwrap_or_default();
            let mut args = Bson::Document(args).into_relaxed_extjson();
            let reason = args["reason"].take();
            if let Some(a) = args.as_object_mut() {
                a.remove("org");
                a.remove("reason");
            }
            json!({
                "id": d.get("_id").map(ToString::to_string), "tool": d.get_str("tool").unwrap_or_default(),
                "reason": reason, "args": args, "outcome": d.get_str("outcome").unwrap_or_default(),
                "at": d.get_datetime("at").ok().and_then(|a| a.try_to_rfc3339_string().ok()),
            })
        })
        .collect();
    Ok(json!({ "items": items, "total": total }))
}
