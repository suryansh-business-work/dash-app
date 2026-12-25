//! Standing rules that send the notes of a meeting (records of `meeting-rules`, made by owners and admins): which
//! parts, by email, Slack or WhatsApp, to whom, when the notes are written or once a person reviewed them, and at
//! once, after some minutes or at a time of the day.
//!
//! A delivery is one rule and one address for one meeting, so writing the notes again sends nothing twice. Its row
//! holds no word of the meeting: the text is made from the notes when it goes out and is kept nowhere. Email and
//! WhatsApp go through Communications as a message with a hidden text, which it erases when it is sent; Slack is
//! posted by Integrations at once. What became of it is written on the row, and people read it on the meeting.

use super::calendar::LINE;
use super::notes::Notes;
use super::settings;
use super::store;
use super::{export, tell};
use crate::desk::{Desk, bad_field, clash, invalid, limit_settings, now_iso};
use crate::library::is_plain_member;
use crate::util::{day_of, flag, instant_ms, iso, list, midnight, now_ms, num, text, text_or};
use mongodb::IndexModel;
use mongodb::bson::{Bson, Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::calendar::add_days;
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::records::{RecordView, Records};
use serde_json::{Map, Value, json};

pub const MODULE: &str = "meeting-rules";
/// What Communications says about the messages it made of our deliveries.
pub const HEARD: [&str; 2] = [
    "communications.messages.created",
    "communications.messages.updated",
];
const ROWS: &str = "_notetaker_deliveries";
const SOURCE: &str = "ai.meeting-deliveries:";
const MAX_TO: usize = 50;
const PER_ROUND: usize = 20;
const WEEK_MIN: f64 = 7.0 * 24.0 * 60.0;
/// A delivery without news for this long is called failed; later news still counts.
const QUIET_MS: i64 = 3_600_000;
/// The longest text of a delivery.
const EMAIL_MAX: usize = 20_000;
const CHAT_MAX: usize = 3_500;
/// The longest value of a WhatsApp template.
const VALUE_MAX: usize = 900;

fn rows(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(ROWS)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let once = IndexOptions::builder().unique(true).build();
    let once = IndexModel::builder()
        .keys(doc! { "orgId": 1, "meeting": 1, "rule": 1, "to": 1 })
        .options(once)
        .build();
    let due = IndexModel::builder()
        .keys(doc! { "status": 1, "due": 1 })
        .build();
    rows(records).create_indexes([once, due]).await?;
    Ok(())
}

/* ---------------------------------- rules --------------------------------- */

/// "18:30" as minutes after midnight.
fn minutes(at: &str) -> Option<i64> {
    let (h, m) = at.trim().split_once(':')?;
    let two = |s: &str| (s.len() == 2).then(|| s.parse::<i64>().ok())?;
    let (h, m) = (two(h)?, two(m)?);
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

fn number_of(to: &str) -> String {
    to.chars().filter(char::is_ascii_digit).collect()
}

/// What is wrong with a rule, by field.
fn check(v: &Map<String, Value>) -> Map<String, Value> {
    let mut e = Map::new();
    let mut bad = |key: &str, why: String| {
        e.insert(key.into(), Value::String(why));
    };
    let (channel, to) = (text_or(v, "channel"), list(v, "recipients"));
    let wrong = to.iter().find(|t| match channel.as_str() {
        "whatsapp" => !(8..=15).contains(&number_of(t).len()),
        "slack" => t.contains(char::is_whitespace) || t.len() > 80,
        _ => !settings::is_email(t),
    });
    let people = channel == "email" && (flag(v, "toOwner", false) || flag(v, "toShared", false));
    if let Some(t) = wrong {
        let what = match channel.as_str() {
            "whatsapp" => "a phone number with its country code",
            "slack" => "a Slack channel, such as #sales",
            _ => "an email address",
        };
        bad("recipients", format!("\"{t}\" is not {what}."));
    } else if to.is_empty() && !people {
        bad("recipients", "Say who gets it.".into());
    } else if to.len() > MAX_TO {
        bad("recipients", format!("Name {MAX_TO} at most."));
    }
    if list(v, "parts").is_empty() {
        bad("parts", "Choose what is sent.".into());
    }
    match text_or(v, "timing").as_str() {
        "delay" if !num(v, "delayMinutes").is_some_and(|n| (1.0..=WEEK_MIN).contains(&n)) => {
            bad("delayMinutes", "Enter 1 to 10080 minutes.".into());
        }
        "at" if minutes(&text_or(v, "atTime")).is_none() => {
            bad("atTime", "Enter a time such as 18:30.".into());
        }
        _ => {}
    }
    e
}

/// Rules send what was said in meetings out of the portal: only owners and admins make them.
pub async fn before_write(records: &Records, draft: &Draft) -> ApiResult<()> {
    if draft.module != MODULE {
        return Ok(());
    }
    if matches!(draft.via, Via::Api | Via::Workflow)
        && is_plain_member(records, &draft.org, &draft.actor).await?
    {
        return Err(ApiError::forbidden(
            "Only an owner or admin decides where meeting notes are sent.",
        ));
    }
    if matches!(draft.kind, WriteKind::Create | WriteKind::Update) {
        let wrong = check(&draft.values);
        if !wrong.is_empty() {
            return Err(invalid(wrong));
        }
    }
    Ok(())
}

/// When a rule sends, for notes that are ready now.
fn due(v: &Map<String, Value>, now: i64, offset_min: i64) -> i64 {
    match text_or(v, "timing").as_str() {
        #[allow(clippy::cast_possible_truncation)]
        "delay" => now + num(v, "delayMinutes").unwrap_or(0.0) as i64 * 60_000,
        "at" => {
            let after = minutes(&text_or(v, "atTime")).unwrap_or(0) * 60_000;
            let today = day_of(now, offset_min);
            let at = midnight(&today, offset_min) + after;
            if at > now {
                at
            } else {
                midnight(&add_days(&today, 1), offset_min) + after
            }
        }
        _ => now,
    }
}

/// Everybody a rule sends the notes of this meeting to.
async fn addresses(
    records: &Records,
    org: &str,
    rule: &Map<String, Value>,
    m: &RecordView,
) -> ApiResult<Vec<String>> {
    let channel = text_or(rule, "channel");
    let mut all = list(rule, "recipients");
    if channel == "email" {
        if flag(rule, "toOwner", false) {
            all.extend(text(&m.values, "owner"));
        }
        if flag(rule, "toShared", false) && settings::load(records, org).await?.allow_sharing {
            all.extend(store::read_shares(records, org, &m.id).await?);
        }
        all.iter_mut().for_each(|t| *t = t.to_lowercase());
    }
    all.sort();
    all.dedup();
    Ok(all)
}

/// Plans the deliveries of a meeting whose notes are `ready` (just written) or `reviewed`.
pub async fn plan(records: &Records, org: &str, m: &RecordView, when: &str) -> ApiResult<()> {
    let mut offset = None;
    for rule in records.all(org, MODULE, &Map::new()).await? {
        let v = &rule.values;
        let kinds = list(v, "kinds");
        let wanted = kinds.is_empty() || kinds.contains(&text_or(&m.values, "use"));
        if !flag(v, "enabled", true) || text_or(v, "when") != when || !wanted {
            continue;
        }
        let offset = match offset {
            Some(o) => o,
            None => *offset.insert(limit_settings(records, org).await?.utc_offset_minutes),
        };
        let at = due(v, now_ms(), offset);
        for to in addresses(records, org, v, m).await? {
            let row = doc! {
                "_id": portal_engine::seal::token(12), "name": text_or(v, "name"), "channel": text_or(v, "channel"),
                "status": "waiting", "due": at, "attempt": 0_i64, "at": now_ms(),
            };
            let key = doc! { "orgId": org, "meeting": &m.id, "rule": &rule.id, "to": &to };
            rows(records)
                .update_one(key, doc! { "$setOnInsert": row })
                .upsert(true)
                .await?;
        }
    }
    Ok(())
}

/* --------------------------------- sending -------------------------------- */

/// Only the parts of the notes a rule sends.
fn chosen(notes: Notes, parts: &[String]) -> Notes {
    let has = |p: &str| parts.iter().any(|x| x == p);
    if has("all") {
        return notes;
    }
    let mut out = Notes::default();
    if has("summary") {
        out.summary = notes.summary;
    }
    if has("actions") {
        out.action_items = notes.action_items;
    }
    if has("decisions") {
        out.decisions = notes.decisions;
    }
    if has("follow-ups") {
        out.follow_ups = notes.follow_ups;
    }
    out
}

fn shorten(text: &str, max: usize, more: &str) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max).collect();
    format!("{}…{more}", kept.trim_end())
}

/// A text that is ready to go out.
struct Letter {
    title: String,
    text: String,
    link: String,
}

fn letter(
    channel: &str,
    template: bool,
    org: &str,
    m: &RecordView,
    notes: &Notes,
    offset: i64,
) -> Letter {
    let title = text_or(&m.values, "title");
    let link = format!("{}/o/{org}/notetaker?meeting={}", portal_url("ai"), m.id);
    let mut facts = Vec::new();
    if let Some(at) = text(&m.values, "scheduledAt").and_then(|t| instant_ms(&t)) {
        let local = iso(at + offset * 60_000);
        facts.push(("When".to_owned(), local[0..16].replace('T', " ")));
    }
    let more = format!("\n\nRead all of it: {link}");
    let text = if template {
        // One value per line: the name of the meeting, then the notes.
        let words = export::render("", &[], notes, &[], false);
        let lines: Vec<&str> = words
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        format!("{title}\n{}", shorten(&lines.join(" "), VALUE_MAX, ""))
    } else {
        let whole = export::render(&title, &facts, notes, &[], false);
        let max = if channel == "email" {
            EMAIL_MAX
        } else {
            CHAT_MAX
        };
        shorten(&whole, max, &more)
    };
    Letter { title, text, link }
}

/// Why a delivery ended without being sent.
enum End {
    /// Not a fault: there is nothing to send, or nobody wants it any more.
    Not(&'static str, String),
    Wait,
}

/// What a delivery sends now, or why it does not.
async fn prepare(
    records: &Records,
    org: &str,
    m: &RecordView,
    row: &Document,
) -> ApiResult<Result<(Map<String, Value>, Notes), End>> {
    let rule = records
        .get(org, MODULE, row.get_str("rule").unwrap_or_default())
        .await?
        .filter(|r| r.deleted_at.is_none() && flag(&r.values, "enabled", true));
    let Some(rule) = rule else {
        let why = "The rule was switched off or deleted.";
        return Ok(Err(End::Not("cancelled", why.into())));
    };
    // Notes that are being written, or were changed after somebody reviewed them, are not finished.
    let ready = text_or(&m.values, "notesStatus") == "ready";
    let checked = text(&m.values, "reviewedAt").is_some();
    if !ready || (text_or(&rule.values, "when") == "reviewed" && !checked) {
        return Ok(Err(End::Wait));
    }
    let notes = store::read_notes(records, org, &m.id)
        .await?
        .unwrap_or_default();
    let notes = chosen(notes, &list(&rule.values, "parts"));
    if notes.is_empty() {
        let why = "The notes have nothing of what this rule sends.";
        return Ok(Err(End::Not("skipped", why.into())));
    }
    Ok(Ok((rule.values, notes)))
}

async fn set(records: &Records, id: &str, set: Document) -> ApiResult<()> {
    rows(records)
        .update_one(doc! { "_id": id }, doc! { "$set": set })
        .await?;
    Ok(())
}

/// Posts to Slack and answers the link to the post. What was asked is wiped from the row it waited in.
async fn post(records: &Records, org: &str, to: &str, l: &Letter) -> Result<String, String> {
    let args = json!({ "channel": to, "title": l.title, "text": l.text, "link": l.link });
    let said = LINE
        .ask(records, org, "slack.post", "", args, store::ACTOR)
        .await;
    let wipe = doc! { "$unset": { "asked": "" } };
    let _ = records
        .db
        .collection::<Document>(LINE.table)
        .update_many(doc! { "orgId": org, "kind": "slack.post" }, wipe)
        .await;
    said.map(|v| v["link"].as_str().unwrap_or_default().to_owned())
        .map_err(|e| e.to_string())
}

/// Sends one delivery whose time has come. False when its notes are not finished yet: it waits on.
async fn send(records: &Records, row: &Document) -> ApiResult<bool> {
    let part = |k: &str| row.get_str(k).unwrap_or_default().to_owned();
    let (id, org, meeting, to) = (part("_id"), part("orgId"), part("meeting"), part("to"));
    let Ok(m) = store::meeting(records, &org, &meeting).await else {
        rows(records).delete_one(doc! { "_id": &id }).await?;
        return Ok(true);
    };
    let (rule, notes) = match prepare(records, &org, &m, row).await? {
        Ok(ready) => ready,
        Err(End::Wait) => return Ok(false),
        Err(End::Not(status, why)) => {
            set(records, &id, doc! { "status": status, "error": why }).await?;
            return Ok(true);
        }
    };
    let attempt = row.get_i64("attempt").unwrap_or(0) + 1;
    let mine = doc! { "_id": &id, "status": "waiting" };
    let sending =
        doc! { "status": "sending", "attempt": attempt, "at": now_ms(), "error": Bson::Null };
    let taken = rows(records)
        .update_one(mine, doc! { "$set": sending })
        .await?;
    // Somebody cancelled it a moment ago.
    if taken.modified_count == 0 {
        return Ok(true);
    }
    let offset = limit_settings(records, &org).await?.utc_offset_minutes;
    let (channel, template) = (text_or(&rule, "channel"), text(&rule, "template"));
    let template = template.filter(|_| channel == "whatsapp");
    let l = letter(&channel, template.is_some(), &org, &m, &notes, offset);
    let note = format!("{channel} to {to}");
    if channel == "slack" {
        let done = match post(records, &org, &to, &l).await {
            Ok(link) => doc! { "status": "sent", "sentAt": now_ms(), "link": link },
            Err(why) => doc! { "status": "failed", "error": why },
        };
        set(records, &id, done).await?;
    } else if records.events {
        let language = template
            .as_ref()
            .and_then(|_| text(&rule, "templateLanguage"));
        let values = json!({
            "recipient": to, "channel": channel, "subject": format!("Meeting notes: {}", l.title), "body": l.text,
            "template": template, "templateLanguage": language, "status": "queued",
        });
        let data = json!({ "id": format!("{id}-{attempt}"), "title": to, "values": values, "changed": [], "source": null });
        tell::send(records, tell::DELIVERY, &org, store::ACTOR, 0, data).await?;
    } else {
        let why = "Communications is not reachable here.";
        set(records, &id, doc! { "status": "failed", "error": why }).await?;
    }
    store::log(records, &org, &meeting, store::ACTOR, "notes-sent", &note).await;
    Ok(true)
}

/// Sends what is due, and gives up on what nobody answered about.
pub async fn sweep(records: Records) -> Result<(), String> {
    let quiet = doc! { "status": "sending", "at": { "$lt": now_ms() - QUIET_MS } };
    let why = "No answer came whether it was sent.";
    let fail = |e: mongodb::error::Error| e.to_string();
    rows(&records)
        .update_many(quiet, doc! { "$set": { "status": "failed", "error": why } })
        .await
        .map_err(fail)?;
    let waiting = doc! { "status": "waiting", "due": { "$lte": now_ms() } };
    let mut all = rows(&records)
        .find(waiting)
        .sort(doc! { "due": 1 })
        .await
        .map_err(fail)?;
    let mut first = None;
    let mut sent = 0;
    while sent < PER_ROUND && all.advance().await.map_err(fail)? {
        let row = all.deserialize_current().map_err(fail)?;
        match send(&records, &row).await {
            Ok(done) => sent += usize::from(done),
            Err(e) => {
                sent += 1;
                first.get_or_insert(e.message);
            }
        }
    }
    first.map_or(Ok(()), Err)
}

/// Is the event about a message that came from a delivery?
pub fn is_news(ev: &Envelope) -> bool {
    HEARD.contains(&ev.kind.as_str())
        && ev.data["source"]
            .as_str()
            .is_some_and(|s| s.starts_with(SOURCE))
}

/// Communications says how the message goes. News of an earlier try, and news that is behind what is known, change
/// nothing.
pub async fn on_news(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let source = ev.data["source"].as_str().unwrap_or_default();
    let of = source
        .strip_prefix(SOURCE)
        .and_then(|s| s.rsplit_once('-'))
        .and_then(|(id, n)| Some((id, n.parse::<i64>().ok()?)));
    let Some((id, attempt)) = of else {
        return Ok(());
    };
    let v = &ev.data["values"];
    let said = v["status"].as_str().unwrap_or_default();
    let before: &[&str] = match said {
        "sent" => &["sending", "failed"],
        "delivered" => &["sending", "failed", "sent"],
        "read" => &["sending", "failed", "sent", "delivered"],
        "failed" | "skipped" | "cancelled" => &["sending", "sent"],
        _ => return Ok(()),
    };
    let mut now = doc! { "status": said, "error": v["error"].as_str() };
    if let Some(at) = v["sentAt"].as_str().and_then(instant_ms) {
        now.insert("sentAt", at);
    }
    let which = doc! { "_id": id, "orgId": &ev.org_id, "attempt": attempt, "status": { "$in": before.to_vec() } };
    rows(records)
        .update_one(which, doc! { "$set": now })
        .await?;
    Ok(())
}

/// Forgets the deliveries of a meeting that is deleted.
pub async fn forget(records: &Records, org: &str, meeting: &str) -> ApiResult<()> {
    rows(records)
        .delete_many(doc! { "orgId": org, "meeting": meeting })
        .await?;
    Ok(())
}

/* --------------------------------- reading -------------------------------- */

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeInput {
    pub delivery: String,
    /// `retry` or `cancel`.
    pub action: String,
}

impl Desk {
    /// Where the notes of a meeting were sent or will be, for its owner and the managers.
    pub async fn read_deliveries(&self) -> ApiResult<Value> {
        let m = self.meeting_writable().await?;
        let mut all = rows(&self.records)
            .find(doc! { "orgId": &self.org, "meeting": &m.id })
            .sort(doc! { "due": 1, "name": 1, "to": 1 })
            .await?;
        let mut items = Vec::new();
        while all.advance().await? {
            let d: Document = all.deserialize_current()?;
            let part = |k: &str| d.get_str(k).ok().filter(|s| !s.is_empty());
            let at = |k: &str| d.get_i64(k).ok().map(iso);
            let status = part("status").unwrap_or_default();
            let again = ["failed", "skipped", "cancelled"].contains(&status);
            items.push(json!({
                "id": part("_id"), "rule": part("name"), "channel": part("channel"), "to": part("to"), "status": status,
                "due": at("due"), "sentAt": at("sentAt"), "attempts": d.get_i64("attempt").unwrap_or(0),
                "error": part("error"), "link": part("link"), "canCancel": status == "waiting",
                "canRetry": again,
            }));
        }
        Ok(json!({ "items": items, "readAt": now_iso() }))
    }

    /// Sends a delivery again that did not arrive, or stops one that still waits.
    pub async fn change_delivery(&self, input: &ChangeInput) -> ApiResult<Value> {
        let m = self.meeting_writable().await?;
        let (from, to, done): (&[&str], Document, &str) = match input.action.as_str() {
            "retry" => (
                &["failed", "skipped", "cancelled"],
                doc! { "status": "waiting", "due": now_ms(), "error": Bson::Null },
                "delivery-retried",
            ),
            "cancel" => (
                &["waiting"],
                doc! { "status": "cancelled", "error": format!("Cancelled by {}.", self.email) },
                "delivery-cancelled",
            ),
            _ => return Err(bad_field("action", "Use retry or cancel.")),
        };
        let which = doc! { "_id": &input.delivery, "orgId": &self.org, "meeting": &m.id };
        let Some(row) = rows(&self.records).find_one(which.clone()).await? else {
            return Err(ApiError::not_found("That delivery no longer exists."));
        };
        let mut mine = which;
        mine.insert("status", doc! { "$in": from.to_vec() });
        let changed = rows(&self.records)
            .update_one(mine, doc! { "$set": to })
            .await?;
        if changed.modified_count == 0 {
            return Err(clash(
                "This delivery has moved on. Reload the meeting and look again.",
            ));
        }
        let note = row.get_str("to").unwrap_or_default();
        store::log(&self.records, &self.org, &m.id, &self.email, done, note).await;
        self.read_deliveries().await
    }

    /// Plans what the rules send for this meeting; a rule that cannot be read never stops the notes themselves.
    pub async fn plan_deliveries(&self, m: &RecordView, when: &str) {
        if let Err(e) = plan(&self.records, &self.org, m, when).await {
            let why = "The rules that send the notes could not be read";
            tracing::error!(error = %e.message, why);
            store::log(
                &self.records,
                &self.org,
                &m.id,
                store::ACTOR,
                "notes-not-sent",
                why,
            )
            .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn says_what_is_wrong_with_a_rule() {
        let rule = |more: Value| {
            let mut v = map(
                json!({ "channel": "email", "recipients": ["a@x.com"], "parts": ["all"], "timing": "now" }),
            );
            v.extend(map(more));
            check(&v)
        };
        assert!(rule(json!({})).is_empty());
        assert!(rule(json!({ "recipients": [], "toOwner": true })).is_empty());
        for (more, key, why) in [
            (
                json!({ "recipients": [] }),
                "recipients",
                "Say who gets it.",
            ),
            (
                json!({ "recipients": ["nobody"] }),
                "recipients",
                "\"nobody\" is not an email address.",
            ),
            (
                json!({ "recipients": vec!["a@x.com"; 51] }),
                "recipients",
                "Name 50 at most.",
            ),
            (
                json!({ "channel": "whatsapp", "recipients": ["12"], "toOwner": true }),
                "recipients",
                "\"12\" is not a phone number with its country code.",
            ),
            (
                json!({ "channel": "slack", "recipients": ["my team"] }),
                "recipients",
                "\"my team\" is not a Slack channel, such as #sales.",
            ),
            (json!({ "parts": [] }), "parts", "Choose what is sent."),
            (
                json!({ "timing": "delay" }),
                "delayMinutes",
                "Enter 1 to 10080 minutes.",
            ),
            (
                json!({ "timing": "at", "atTime": "25:00" }),
                "atTime",
                "Enter a time such as 18:30.",
            ),
        ] {
            assert_eq!(rule(more)[key], why);
        }
    }

    #[test]
    fn a_rule_sends_at_its_time() {
        let now = instant_ms("2026-12-20T10:00:00Z").unwrap();
        let at = |v: Value| iso(due(&map(v), now, 330));
        assert_eq!(at(json!({ "timing": "now" })), "2026-12-20T10:00:00.000Z");
        assert_eq!(
            at(json!({ "timing": "delay", "delayMinutes": 90 })),
            "2026-12-20T11:30:00.000Z"
        );
        // 10:00 UTC is 15:30 in India: 18:00 is today, 09:00 is tomorrow.
        assert_eq!(
            at(json!({ "timing": "at", "atTime": "18:00" })),
            "2026-12-20T12:30:00.000Z"
        );
        assert_eq!(
            at(json!({ "timing": "at", "atTime": "09:00" })),
            "2026-12-21T03:30:00.000Z"
        );
    }

    #[test]
    fn sends_only_the_parts_that_were_chosen_and_cuts_a_long_text() {
        let notes = Notes {
            summary: "S".into(),
            decisions: vec!["D".into()],
            follow_ups: vec!["F".into()],
            blockers: vec!["B".into()],
            ..Notes::default()
        };
        let of = |p: &[&str]| {
            chosen(
                notes.clone(),
                &p.iter().map(|s| (*s).into()).collect::<Vec<_>>(),
            )
        };
        assert_eq!(of(&["all"]), notes);
        let some = of(&["decisions", "follow-ups"]);
        assert_eq!(
            (
                some.summary.as_str(),
                some.decisions.len(),
                some.follow_ups.len(),
                some.blockers.len()
            ),
            ("", 1, 1, 0)
        );
        assert!(of(&["actions"]).is_empty());
        assert_eq!(of(&["summary"]).summary, "S");
        assert_eq!(shorten("abc", 3, "!"), "abc");
        assert_eq!(shorten("ab cd", 3, "!"), "ab…!");
    }
}
