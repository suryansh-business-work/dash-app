//! The do-not-contact list: addresses and phone numbers marketing never writes to, each with the reason, where it came
//! from and what happened to it. The team adds to it by hand; who unsubscribes or writes STOP, and an address whose
//! mail comes back for good or who reports an email as spam, goes on it by itself.
//!
//! An address stays on the list whether or not somebody is a contact, so making a contact again brings nobody back.

use crate::common::{fields, refuse, viewer};
use crate::store::{self, Kept, Row};
use crate::util::{email_key, instant, list, now_ms, text};
use crate::{api_preferences, replies};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

pub const LIST: &str = "_do_not_contact";
/// The most addresses added at once.
const MOST: usize = 5000;
const PAGE: usize = 25;
/// Changes kept of one entry.
const HISTORY: usize = 50;
/// The weightiest last: a person's own word is not replaced by a lesser reason.
const REASONS: [&str; 4] = ["do-not-contact", "bounced", "unsubscribed", "complaint"];

/// What happened to an entry, newest last.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Change {
    at: String,
    by: String,
    what: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Blocked {
    /// email or whatsapp.
    channel: String,
    /// An email address in small letters, or the last ten digits of a phone number.
    address: String,
    reason: String,
    /// team, import, link, reply, whatsapp or report.
    source: String,
    note: String,
    /// Taken off the list; the entry stays for its history.
    lifted: bool,
    history: Vec<Change>,
}

impl Kept for Blocked {
    const COLL: &'static str = LIST;
    const GONE: &'static str = "This address is not on the list any more.";
}

impl Blocked {
    fn note_down(&mut self, by: &str, what: &str) {
        self.history.push(Change {
            at: instant(now_ms()),
            by: by.to_owned(),
            what: what.to_owned(),
        });
        let extra = self.history.len().saturating_sub(HISTORY);
        self.history.drain(..extra);
    }

    /// The person said so, not the team.
    fn own_word(&self) -> bool {
        matches!(self.reason.as_str(), "unsubscribed" | "complaint")
    }
}

/// Why nobody writes to them, in words.
fn words(reason: &str) -> &'static str {
    match reason {
        "unsubscribed" => "Asked not to get marketing",
        "bounced" => "Emails to this address come back",
        "complaint" => "Reported an email as spam",
        _ => "On the do-not-contact list",
    }
}

/// What an address is known by on the list; none when it is no address.
fn place(channel: &str, address: &str) -> Option<String> {
    let key = if channel == "email" {
        Some(email_key(address)).filter(|e| portal_engine::values::is_email(e))
    } else {
        replies::phone_key(address)
    };
    key.map(|k| format!("{channel}:{k}"))
}

/// Everybody marketing must not write to, by [`place`], with the reason in words.
pub type Stops = HashMap<String, &'static str>;

pub async fn stops(records: &Records, org: &str) -> ApiResult<Stops> {
    let rows = store::find::<Blocked>(records, org, doc! { "data.lifted": false }).await?;
    let known = |r: Row<Blocked>| {
        let why = words(&r.data.reason);
        (format!("{}:{}", r.data.channel, r.data.address), why)
    };
    Ok(rows.into_iter().map(known).collect())
}

/// Why this contact gets nothing on this channel, as far as the list says.
pub fn held(stops: &Stops, values: &Map<String, Value>, channel: &str) -> Option<&'static str> {
    let address = text(values, if channel == "email" { "email" } else { "phone" })?;
    stops.get(&place(channel, &address)?).copied()
}

/// The same for one contact, right before a message leaves.
pub async fn holds(
    records: &Records,
    org: &str,
    values: &Map<String, Value>,
    channel: &str,
) -> ApiResult<Option<&'static str>> {
    let address = text(values, if channel == "email" { "email" } else { "phone" });
    let Some(place) = address.and_then(|a| place(channel, &a)) else {
        return Ok(None);
    };
    let row = store::seek::<Blocked>(records, org, &store::key(org, &place)).await?;
    Ok(row
        .filter(|r| !r.data.lifted)
        .map(|r| words(&r.data.reason)))
}

/// Puts one address on the list; false when it is no address or stands there with a reason at least as good.
pub async fn block(
    records: &Records,
    org: &str,
    channel: &str,
    address: &str,
    (reason, source, note): (&str, &str, &str),
    by: &str,
) -> ApiResult<bool> {
    let Some(about) = place(channel, address) else {
        return Ok(false);
    };
    let note: String = note.trim().chars().take(500).collect();
    let mut fresh = Blocked {
        channel: channel.to_owned(),
        address: about[channel.len() + 1..].to_owned(),
        reason: reason.to_owned(),
        source: source.to_owned(),
        note,
        ..Blocked::default()
    };
    fresh.note_down(by, words(reason));
    let added = store::once(records, org, &about, fresh.clone(), by).await?;
    if added.is_some() {
        return Ok(true);
    }
    let weight = |r: &str| REASONS.iter().position(|x| *x == r);
    let better = |b: &Blocked| b.lifted || weight(reason) > weight(&b.reason);
    let id = store::key(org, &about);
    if !better(&store::get::<Blocked>(records, org, &id).await?.data) {
        return Ok(false);
    }
    store::change::<Blocked>(records, org, &id, |b| {
        if better(b) {
            b.reason.clone_from(&fresh.reason);
            b.source.clone_from(&fresh.source);
            if !fresh.note.is_empty() {
                b.note.clone_from(&fresh.note);
            }
            b.lifted = false;
            b.note_down(by, words(reason));
        }
    })
    .await?;
    Ok(true)
}

/// The person came back by themselves, so their own no is over. What the team or a mail server said stays.
pub async fn came_back(
    records: &Records,
    org: &str,
    channel: &str,
    address: &str,
    by: &str,
) -> ApiResult<()> {
    let Some(about) = place(channel, address) else {
        return Ok(());
    };
    let id = store::key(org, &about);
    let there = store::seek::<Blocked>(records, org, &id).await?;
    if there.is_some_and(|r| !r.data.lifted && r.data.own_word()) {
        store::change::<Blocked>(records, org, &id, |b| {
            b.lifted = true;
            b.note_down(by, "Came back by themselves");
        })
        .await?;
    }
    Ok(())
}

// ---- What a failed email says ----

/// Is this failure the end for an address? "bounced" when the mailbox is not there, "complaint" when the person
/// reported us; nothing for a full mailbox, a busy server or anything about the sender.
pub fn verdict(error: &str) -> Option<&'static str> {
    let e = error.to_lowercase();
    let has = |all: &[&str]| all.iter().any(|w| e.contains(w));
    if has(&[
        "spam complaint",
        "spamcomplaint",
        "spam report",
        "feedback-type: abuse",
        "marked as spam by the recipient",
    ]) {
        return Some("complaint");
    }
    if has(&[
        "sender",
        "from address",
        "5.2.2",
        "mailbox full",
        "full mailbox",
        "quota",
    ]) {
        return None;
    }
    let gone = has(&[
        "hard bounce",
        "hardbounce",
        "hard_bounce",
        "bounced address",
        "no such user",
        "no such recipient",
        "no such mailbox",
        "no such address",
        "unknown user",
        "user unknown",
        "unknown recipient",
        "recipient unknown",
        "user does not exist",
        "account does not exist",
        "mailbox does not exist",
        "account that you tried to reach does not exist",
        "address does not exist",
        "recipient not found",
        "user not found",
        "mailbox not found",
        "address not found",
        "invalid mailbox",
        "5.1.1",
        "5.1.10",
    ]);
    gone.then_some("bounced")
}

/// A message of any portal that failed for good keeps marketing from trying the same address again.
pub async fn on_message(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let v = &ev.data["values"];
    let is = |k: &str, what: &str| v[k] == what;
    let error = v["error"].as_str().unwrap_or_default();
    if !is("status", "failed") {
        return Ok(());
    }
    let to = v["recipient"].as_str().unwrap_or_default();
    let by = "communications@events";
    let note: String = error.chars().take(300).collect();
    // Meta's word for somebody who pressed "Stop" on our marketing messages.
    if is("channel", "whatsapp") && error.contains("131050") {
        let why = ("unsubscribed", "report", note.as_str());
        block(records, &ev.org_id, "whatsapp", to, why, by).await?;
    }
    if is("channel", "email")
        && let Some(reason) = verdict(error)
    {
        let why = (reason, "report", note.as_str());
        block(records, &ev.org_id, "email", to, why, by).await?;
    }
    Ok(())
}

// ---- The list ----

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Ask {
    /// Part of an address. A whole address or phone number is also looked up: may marketing write to it?
    q: String,
    /// unsubscribed, bounced, complaint or do-not-contact; empty for every reason.
    why: String,
    /// The ones taken off the list instead.
    lifted: bool,
    /// The page, from 1.
    page: usize,
}

/// May marketing write to this address? Null when `q` is no whole address.
async fn look_up(records: &Records, org: &str, q: &str) -> ApiResult<Value> {
    let channel = if q.contains('@') { "email" } else { "whatsapp" };
    let Some(place) = place(channel, q) else {
        return Ok(Value::Null);
    };
    let row = store::seek::<Blocked>(records, org, &store::key(org, &place)).await?;
    let mut why = row
        .filter(|r| !r.data.lifted)
        .map(|r| words(&r.data.reason));
    for c in replies::contacts_of(records, org, channel, q).await? {
        let said = if channel == "email" {
            list(&c.values, "optedOut").iter().any(|x| x == "marketing")
        } else {
            c.values.get("whatsappOptedOut") == Some(&json!(true))
        };
        why = why.or(said.then_some(words("unsubscribed")));
    }
    Ok(json!({ "address": q, "channel": channel, "why": why }))
}

async fn page_of(records: &Records, org: &str, a: &Ask) -> ApiResult<Value> {
    let q = a.q.trim().to_lowercase();
    let mut counts = Map::new();
    for r in REASONS {
        let f = doc! { "data.lifted": false, "data.reason": r };
        let n = store::count::<Blocked>(records, org, f).await?;
        counts.insert(r.into(), json!(n));
    }
    let mut f = doc! { "data.lifted": a.lifted };
    if !a.why.is_empty() {
        f.insert("data.reason", &a.why);
    }
    if !q.is_empty() {
        // A number is kept by its last digits, however somebody writes it.
        let part = replies::phone_key(&q)
            .filter(|_| !q.contains('@'))
            .unwrap_or_else(|| q.clone());
        f.insert(
            "data.address",
            doc! { "$regex": crate::found::literal(&part) },
        );
    }
    let total = store::count::<Blocked>(records, org, f.clone()).await?;
    let page = a.page.max(1);
    let (skip, newest) = ((page - 1) * PAGE, doc! { "updated": -1, "_id": 1 });
    let (skip, limit) = (skip as u64, PAGE as i64);
    let rows = store::some::<Blocked>(records, org, f, newest, skip, limit).await?;
    Ok(json!({
        "items": rows.iter().map(Row::json).collect::<Vec<_>>(), "total": total, "page": page, "pageSize": PAGE,
        "counts": counts, "asked": look_up(records, org, a.q.trim()).await?,
    }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Add {
    /// Email addresses and phone numbers, on lines of their own or with commas between them; up to 5000. Other cells
    /// of a pasted table are passed over.
    addresses: String,
    /// do-not-contact, unsubscribed, bounced or complaint.
    why: String,
    /// Why, in up to 500 characters.
    note: String,
    /// The addresses come from a file.
    from_file: bool,
}

/// The addresses in a text, each once, and the parts that look like one and are none.
fn addresses(words: &str) -> (Vec<(&'static str, String)>, Vec<String>) {
    let (mut good, mut bad, mut seen) = (Vec::new(), Vec::new(), HashSet::new());
    for part in words.split(['\n', '\r', ',', ';', '\t']) {
        let part = part.trim().trim_matches('"').trim();
        let digits = part.chars().filter(char::is_ascii_digit).count();
        let number = part
            .chars()
            .all(|c| c.is_ascii_digit() || " +-().".contains(c));
        // "Asha <asha@x.com>" is asha@x.com.
        let mail = part
            .rsplit_once('<')
            .map_or(part, |(_, m)| m.trim_end_matches('>'));
        let found = if mail.contains('@') {
            place("email", mail).map(|p| ("email", p))
        } else if number && digits >= 7 {
            place("whatsapp", part).map(|p| ("whatsapp", p))
        } else {
            continue;
        };
        match found {
            Some((channel, p)) if seen.insert(p.clone()) => {
                good.push((channel, p[channel.len() + 1..].to_owned()));
            }
            Some(_) => {}
            None => bad.push(part.chars().take(100).collect()),
        }
    }
    (good, bad)
}

async fn add(records: &Records, org: &str, a: &Add, by: &str) -> ApiResult<Value> {
    if !REASONS.contains(&a.why.as_str()) {
        return Err(fields(&[("why", "Pick a reason")]));
    }
    if a.note.trim().chars().count() > 500 {
        return Err(fields(&[("note", "Keep the note under 500 characters")]));
    }
    let (good, bad) = addresses(&a.addresses);
    if good.is_empty() {
        let none = "There is no email address or phone number in this";
        return Err(fields(&[("addresses", none)]));
    }
    if good.len() > MOST {
        let many = format!("Add at most {MOST} at a time; these are {}", good.len());
        return Err(fields(&[("addresses", many)]));
    }
    let source = if a.from_file { "import" } else { "team" };
    // Who is on the list already is left alone; reading them at once keeps a long paste quick.
    let ids: Vec<String> = good
        .iter()
        .map(|(c, x)| store::key(org, &format!("{c}:{x}")))
        .collect();
    let there: HashSet<String> = records
        .db
        .collection::<mongodb::bson::Document>(LIST)
        .find(doc! { "orgId": org, "_id": { "$in": &ids } })
        .projection(doc! { "_id": 1 })
        .await?
        .try_collect::<Vec<_>>()
        .await?
        .iter()
        .filter_map(|d| d.get_str("_id").ok().map(str::to_owned))
        .collect();
    let now = now_ms();
    let note = a.note.trim();
    let mut fresh = Vec::new();
    let mut added = 0;
    for ((channel, address), id) in good.iter().zip(ids) {
        if there.contains(&id) {
            let why = (a.why.as_str(), source, note);
            added += usize::from(block(records, org, channel, address, why, by).await?);
            continue;
        }
        let mut b = Blocked {
            channel: (*channel).to_owned(),
            address: address.clone(),
            reason: a.why.clone(),
            source: source.to_owned(),
            note: note.to_owned(),
            ..Blocked::default()
        };
        b.note_down(by, words(&a.why));
        fresh.push(Row {
            id,
            org: org.to_owned(),
            rev: 1,
            by: by.to_owned(),
            at: now,
            updated: now,
            data: b,
        });
    }
    if !fresh.is_empty() {
        added += fresh.len();
        let coll = records.db.collection::<Row<Blocked>>(LIST);
        match coll.insert_many(fresh).ordered(false).await {
            // Somebody else added one of them at the same moment.
            Err(e) if e.to_string().contains("E11000") => {}
            done => {
                done?;
            }
        }
    }
    Ok(json!({
        "added": added, "already": good.len() - added, "bad": bad.len(),
        "badOnes": bad.into_iter().take(5).collect::<Vec<_>>(),
    }))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Edit {
    /// The new note.
    note: Option<String>,
    /// True takes the address off the list, false puts it back.
    lifted: Option<bool>,
}

async fn edit(
    records: &Records,
    org: &str,
    id: &str,
    e: &Edit,
    by: &str,
    manager: bool,
) -> ApiResult<Value> {
    let row = store::get::<Blocked>(records, org, id).await?;
    let lift = e.lifted == Some(true) && !row.data.lifted;
    if lift && row.data.own_word() && !manager {
        return Err(ApiError::forbidden(
            "This person asked for it. Only an owner or admin can take them off the list.",
        ));
    }
    if e.note.as_ref().is_some_and(|n| n.chars().count() > 500) {
        return Err(refuse("Keep the note under 500 characters."));
    }
    let row = store::change::<Blocked>(records, org, id, |b| {
        if let Some(n) = &e.note
            && n.trim() != b.note
        {
            n.trim().clone_into(&mut b.note);
            b.note_down(by, "Note changed");
        }
        if let Some(l) = e.lifted
            && l != b.lifted
        {
            b.lifted = l;
            b.note_down(by, if l { "Taken off the list" } else { "Put back" });
        }
    })
    .await?;
    if lift && row.data.own_word() {
        // The contact says the same as the list.
        api_preferences::agrees(records, org, &row.data.channel, &row.data.address, by).await?;
    }
    Ok(row.json())
}

// ---- Routes and tools ----

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/do-not-contact", get(list_route).post(add_route))
        .route("/o/{org}/do-not-contact/{id}", post(edit_route))
}

async fn list_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(a): Query<Ask>,
) -> Res {
    viewer(&st, &h, &org).await?;
    Ok(Json(page_of(&st.records, &org, &a).await?))
}

/// Keeping somebody from getting mail is safe, so every member may.
async fn add_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(a): Json<Add>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    Ok(Json(add(&st.records, &org, &a, &who.email).await?))
}

async fn edit_route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(e): Json<Edit>,
) -> Res {
    let who = viewer(&st, &h, &org).await?;
    let done = edit(&st.records, &org, &id, &e, &who.email, who.manager).await?;
    Ok(Json(done))
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct EditArgs {
    /// The entry's id, from `list_do_not_contact`.
    entry_id: String,
    #[serde(flatten)]
    change: Edit,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_do_not_contact",
            "Addresses marketing never writes to, with the reason, where each came from and its history. `asked` says whether marketing may write to the whole address in `q`.",
            |c: ToolCall, a: Ask| async move { page_of(&c.state.records, &c.org, &a).await },
        ),
        McpTool::write(
            "add_do_not_contact",
            "Puts up to 5000 email addresses and phone numbers on the do-not-contact list, with a reason.",
            |c: ToolCall, a: Add| async move {
                add(&c.state.records, &c.org, &a, &c.actor.email).await
            },
        ),
        McpTool::write(
            "change_do_not_contact",
            "Changes the note of an entry of the do-not-contact list, takes it off or puts it back. Somebody who unsubscribed or complained is only taken off in the portal, by an owner or admin.",
            |c: ToolCall, a: EditArgs| async move {
                let by = &c.actor.email;
                edit(&c.state.records, &c.org, &a.entry_id, &a.change, by, false).await
            },
        )
        .confirmed(),
    ]
}
