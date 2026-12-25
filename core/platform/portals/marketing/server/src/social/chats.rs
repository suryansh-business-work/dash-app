//! Direct messages as conversations: one per person and account. Integrations brings every message once, ours too
//! (also what somebody wrote in the network's own app); a conversation is worked out from its messages.

use super::accounts::{self, Account};
use super::automation;
use super::people::{self, Judgement};
use super::queue::{self, Action};
use super::replies::{fill, picture_problem};
use super::{DAY, SYSTEM, at, cut, rules, tracked, web};
use crate::ai_studio::ask_as;
use crate::common::{Viewer, conflict, fields, opt, refuse, s};
use crate::store::{self, Kept, Row, key};
use crate::util::{median, now_ms};
use mongodb::bson::{Document, doc};
use portal_engine::ai::PromptDef;
use portal_engine::error::ApiResult;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const CHATS: &str = "_social_chats";
pub const MESSAGES: &str = "_social_messages";
pub const PAGE: i64 = 25;
const THREAD: i64 = 50;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Chat {
    pub connection: String,
    pub network: String,
    pub person: String,
    pub name: String,
    pub handle: String,
    pub picture: String,
    /// The newest message, and when the newest of each side came.
    pub last_text: String,
    pub last_at: i64,
    pub last_in: i64,
    pub last_out: i64,
    pub unread: i64,
    /// Since when the person waits for an answer.
    pub waiting: Option<i64>,
    /// Up to where somebody read it here.
    pub seen: i64,
    /// open or done.
    pub status: String,
    /// When it was closed; a newer message opens it again.
    pub closed: i64,
    pub assignee: Option<String>,
    /// hot, warm or cold, with what AI or a person says about it.
    pub lead: Option<String>,
    pub lead_reason: String,
    /// The person wants no automatic messages.
    pub stopped: bool,
    /// Why AI does not answer here; empty: it may.
    pub paused: String,
    /// What AI made of the chat, and when.
    pub judged: Option<Judgement>,
    pub judged_at: i64,
    /// The verdicts before and now, oldest first.
    pub moods: Vec<Mood>,
    /// The contact this person is, and when they were passed on to the CRM.
    pub contact: Option<String>,
    pub passed_on: i64,
    /// The message of ours that got a follow-up, or was looked at for one (its moment).
    pub followed: i64,
}

/// One of AI's verdicts, to see where a chat is going.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mood {
    pub at: i64,
    pub mood: String,
    pub score: i64,
}

impl Kept for Chat {
    const COLL: &'static str = CHATS;
    const GONE: &'static str = "This chat is not here any more.";
}

impl Chat {
    /// What placeholders are filled from.
    pub fn who(&self) -> [(&'static str, &str); 2] {
        [("name", &self.name), ("handle", &self.handle)]
    }

    pub fn title(&self) -> String {
        let names = [&self.name, &self.handle];
        let name = names.into_iter().find(|n| !n.is_empty());
        name.map_or_else(|| "Somebody".into(), Clone::clone)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct File {
    pub kind: String,
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Message {
    pub connection: String,
    pub message: String,
    /// The chat's id.
    pub chat: String,
    pub text: String,
    pub files: Vec<File>,
    /// Ours.
    pub out: bool,
    pub at: i64,
    /// The first message of this person.
    pub first: bool,
    /// For ours: how long the person had waited, and who sent it from here.
    pub wait: Option<i64>,
    pub sender: String,
    /// ai or rule when it went out by itself.
    pub auto: String,
    pub decided: Option<String>,
}

impl Kept for Message {
    const COLL: &'static str = MESSAGES;
    const GONE: &'static str = "This message is not here any more.";
}

// ---- What comes in ----

pub async fn on_message(records: &Records, org: &str, v: &Value) -> ApiResult<()> {
    let (connection, person) = (s(&v["connection"]), s(&v["person"]));
    let message = s(&v["message"]);
    if connection.is_empty() || person.is_empty() || message.is_empty() {
        return Ok(());
    }
    let about = format!("{connection}:{person}");
    let id = key(org, &about);
    let fresh = Chat {
        connection: connection.clone(),
        network: s(&v["network"]),
        person,
        status: "open".into(),
        ..Chat::default()
    };
    store::once(records, org, &about, fresh, SYSTEM).await?;
    let files = v["files"].as_array().into_iter().flatten();
    let files = files.filter_map(|f| {
        let kind = s(&f["kind"]);
        web(&f["url"]).map(|url| File { kind, url })
    });
    let m = Message {
        message: message.clone(),
        chat: id.clone(),
        text: cut(&s(&v["text"]), 5000),
        files: files.take(10).collect(),
        out: v["out"] == true,
        at: at(&v["at"]),
        connection,
        ..Message::default()
    };
    let wrote = (!m.out).then_some(m.at);
    let words = (!m.out).then(|| m.text.clone());
    keep_message(records, org, m).await?;
    let names = ["name", "handle", "picture"].map(|k| opt(&v[k]).map(|x| cut(&x, 2000)));
    let stop = automation::load(records, org).await?.stop;
    let stops = words.is_some_and(|w| rules::only(&stop, &w));
    let with = |c: &mut Chat| {
        for (to, from) in [&mut c.name, &mut c.handle, &mut c.picture]
            .into_iter()
            .zip(&names)
        {
            if let Some(x) = from {
                to.clone_from(x);
            }
        }
        c.stopped |= stops;
    };
    let chat = store::change::<Chat>(records, org, &id, with).await?.data;
    if let Some(at) = wrote {
        crate::replies::direct(records, org, chat.contact, &chat.handle, at).await?;
    }
    work_out(records, org, &id).await
}

async fn keep_message(records: &Records, org: &str, mut m: Message) -> ApiResult<()> {
    let newest = |filter: Document| {
        store::some::<Message>(records, org, filter, doc! { "data.at": -1 }, 0, 1)
    };
    let before =
        |out: bool| doc! { "data.chat": &m.chat, "data.out": out, "data.at": { "$lt": m.at } };
    if m.out {
        // The first message since our last one is the one that waited.
        let ours = newest(before(true)).await?.first().map_or(0, |r| r.data.at);
        let theirs = doc! { "data.chat": &m.chat, "data.out": false, "data.at": { "$gt": ours, "$lt": m.at } };
        let first = store::some::<Message>(records, org, theirs, doc! { "data.at": 1 }, 0, 1);
        m.wait = first.await?.first().map(|r| m.at - r.data.at);
    } else {
        m.first = newest(doc! { "data.chat": &m.chat }).await?.is_empty();
    }
    let about = format!("{}:{}", m.connection, m.message);
    store::once(records, org, &about, m, SYSTEM).await?;
    Ok(())
}

/// Brings a chat in line with its messages, in whatever order they came.
async fn work_out(records: &Records, org: &str, id: &str) -> ApiResult<()> {
    let first = |filter: Document, order: i32| async move {
        let mut f = filter;
        f.insert("data.chat", id);
        let rows = store::some::<Message>(records, org, f, doc! { "data.at": order }, 0, 1).await?;
        Ok::<_, portal_engine::error::ApiError>(rows.into_iter().next().map(|r| r.data))
    };
    let chat = store::get::<Chat>(records, org, id).await?.data;
    let last = first(doc! {}, -1).await?.unwrap_or_default();
    let last_in = first(doc! { "data.out": false }, -1)
        .await?
        .map_or(0, |m| m.at);
    let last_out = first(doc! { "data.out": true }, -1)
        .await?
        .map_or(0, |m| m.at);
    let waits = doc! { "data.out": false, "data.at": { "$gt": last_out.max(chat.closed) } };
    let waiting = first(waits, 1).await?.map(|m| m.at);
    let new = doc! { "data.chat": id, "data.out": false, "data.at": { "$gt": chat.seen } };
    let unread = store::count::<Message>(records, org, new).await?;
    let text = if last.text.is_empty() && !last.files.is_empty() {
        "(a file)".into()
    } else {
        cut(&last.text, 200)
    };
    let with = |c: &mut Chat| {
        c.last_text.clone_from(&text);
        c.last_at = last.at;
        c.last_in = last_in;
        c.last_out = last_out;
        c.waiting = waiting;
        c.unread = unread;
        if last_in > c.closed {
            c.status = "open".into();
        }
    };
    store::change::<Chat>(records, org, id, with).await?;
    Ok(())
}

/// A message of ours went out: it stands in the chat before the network brings it back, once.
pub async fn wrote(records: &Records, row: &Row<Action>, ids: &[String]) -> ApiResult<()> {
    let (org, a) = (row.org.as_str(), &row.data);
    let auto = if a.source == "person" {
        ""
    } else {
        a.source.as_str()
    };
    let sender = match (auto, a.decided_by.as_str()) {
        ("", _) => row.by.clone(),
        (_, who) => who.to_owned(),
    };
    for (n, id) in ids.iter().enumerate() {
        let last = n + 1 == ids.len();
        let picture = (!a.picture.is_empty()).then(|| File {
            kind: "image".into(),
            url: a.picture.clone(),
        });
        // Meta takes a picture and words as two messages, the picture first.
        let words = last && !a.text.is_empty();
        let m = Message {
            connection: a.connection.clone(),
            message: id.clone(),
            chat: a.chat.clone(),
            text: if words { a.text.clone() } else { String::new() },
            files: picture.filter(|_| n == 0).into_iter().collect(),
            out: true,
            at: a.sent.unwrap_or_else(now_ms) + i64::try_from(n).unwrap_or(0),
            ..Message::default()
        };
        keep_message(records, org, m).await?;
        let id = key(org, &format!("{}:{id}", a.connection));
        let with = |m: &mut Message| {
            m.sender.clone_from(&sender);
            auto.clone_into(&mut m.auto);
        };
        store::change::<Message>(records, org, &id, with).await?;
    }
    work_out(records, org, &a.chat).await
}

// ---- What people see ----

/// May somebody write now? "open" within 24 hours of the person's last message, "late" within seven days when the
/// organization allows it, else "closed".
pub fn window(last_in: i64, now: i64, late: bool) -> &'static str {
    match now - last_in {
        d if last_in > 0 && d < DAY => "open",
        d if last_in > 0 && late && d < 7 * DAY => "late",
        _ => "closed",
    }
}

/// The filter of one tab: unread, waiting, mine, hot, done or everything that is open.
fn view(which: &str, me: &str) -> Document {
    match which {
        "done" => doc! { "data.status": "done" },
        "unread" => doc! { "data.unread": { "$gt": 0 } },
        "waiting" => doc! { "data.status": "open", "data.waiting": { "$ne": null } },
        "hot" => doc! { "data.status": "open", "data.lead": "hot" },
        "mine" => doc! { "data.status": "open", "data.assignee": me },
        _ => doc! { "data.status": "open" },
    }
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Ask {
    /// open, unread, waiting, mine, hot or done.
    pub view: String,
    /// A connection, for one account only.
    pub account: String,
    /// Part of a name, handle or the last message.
    pub search: String,
    pub page: Option<i64>,
}

pub async fn list(records: &Records, org: &str, q: &Ask, me: &str) -> ApiResult<Value> {
    let mut filter = view(&q.view, me);
    if !q.account.is_empty() {
        filter.insert("data.connection", &q.account);
    }
    let search = q.search.trim();
    if !search.is_empty() {
        let safe: String = search
            .chars()
            .flat_map(|c| {
                if c.is_alphanumeric() {
                    vec![c]
                } else {
                    vec!['\\', c]
                }
            })
            .collect();
        let like = doc! { "$regex": safe, "$options": "i" };
        let any =
            ["name", "handle", "lastText"].map(|k| doc! { format!("data.{k}"): like.clone() });
        filter.insert("$or", any.to_vec());
    }
    let total = store::count::<Chat>(records, org, filter.clone()).await?;
    let skip = u64::try_from((q.page.unwrap_or(1).max(1) - 1) * PAGE).unwrap_or(0);
    let newest = doc! { "data.lastAt": -1 };
    let rows = store::some::<Chat>(records, org, filter, newest, skip, PAGE).await?;
    Ok(
        json!({ "chats": rows.iter().map(Row::json).collect::<Vec<_>>(), "total": total, "pageSize": PAGE }),
    )
}

/// Chats, unread, waiting and hot ones per account, how long people wait for an answer, and who waits longest.
pub async fn overview(records: &Records, org: &str, me: &str) -> ApiResult<Value> {
    let rows = store::find::<Chat>(records, org, doc! {}).await?;
    let count = |rows: &[&Row<Chat>]| {
        let open = || rows.iter().filter(|r| r.data.status == "open");
        json!({
            "open": open().count(), "unread": rows.iter().filter(|r| r.data.unread > 0).count(),
            "unreadMessages": rows.iter().map(|r| r.data.unread).sum::<i64>(),
            "waiting": open().filter(|r| r.data.waiting.is_some()).count(),
            "hot": open().filter(|r| r.data.lead.as_deref() == Some("hot")).count(),
            "mine": open().filter(|r| r.data.assignee.as_deref() == Some(me)).count(),
        })
    };
    let mut by: BTreeMap<&str, Vec<&Row<Chat>>> = BTreeMap::new();
    for r in &rows {
        by.entry(&r.data.connection).or_default().push(r);
    }
    let answered = doc! { "data.out": true, "data.wait": { "$ne": null }, "data.at": { "$gte": now_ms() - 30 * DAY } };
    let newest = doc! { "data.at": -1 };
    let answered = store::some::<Message>(records, org, answered, newest, 0, 5000).await?;
    #[allow(clippy::cast_precision_loss)]
    let waits: Vec<f64> = answered
        .iter()
        .filter_map(|m| m.data.wait)
        .map(|w| w as f64 / 60_000.0)
        .collect();
    let mut longest: Vec<&Row<Chat>> = rows
        .iter()
        .filter(|r| r.data.status == "open" && r.data.waiting.is_some())
        .collect();
    longest.sort_by_key(|r| r.data.waiting);
    let accounts: Vec<Value> = accounts::all(records, org)
        .await?
        .iter()
        .filter(|a| a.data.can.message || by.contains_key(a.data.connection.as_str()))
        .map(|a| {
            let mine = by.get(a.data.connection.as_str());
            let mut v = count(mine.map_or(&[], Vec::as_slice));
            v["connection"] = json!(a.data.connection);
            v["network"] = json!(a.data.network);
            v["name"] = json!(a.data.title());
            v["ready"] = json!(a.data.ready("message"));
            v
        })
        .collect();
    Ok(json!({
        "all": count(&rows.iter().collect::<Vec<_>>()), "accounts": accounts,
        "replyMinutes": (!waits.is_empty()).then(|| crate::util::round1(median(&waits))),
        "replies": waits.len(), "longest": longest.iter().take(5).map(|r| r.json()).collect::<Vec<_>>(),
    }))
}

/// One chat with its newest messages (or those before a moment), oldest first, and what is on its way.
pub async fn thread(
    records: &Records,
    org: &str,
    id: &str,
    before: Option<i64>,
) -> ApiResult<Value> {
    let chat = store::get::<Chat>(records, org, id).await?;
    let mut filter = doc! { "data.chat": id };
    if let Some(b) = before {
        filter.insert("data.at", doc! { "$lt": b });
    }
    let newest = doc! { "data.at": -1 };
    let mut rows =
        store::some::<Message>(records, org, filter, newest.clone(), 0, THREAD + 1).await?;
    let more = rows.len() > THREAD as usize;
    rows.truncate(THREAD as usize);
    rows.reverse();
    // A member's message an owner or admin said no to stays for a week, with the reason.
    let refused = doc! { "data.state": "rejected", "data.approval": { "$gt": "" }, "at": { "$gt": now_ms() - 7 * DAY } };
    let pending = doc! { "data.chat": id, "$or": [
        { "data.state": { "$in": ["asking", "sending", "failed", "waiting", "scheduled"] } }, refused,
    ] };
    let mut pending =
        store::some::<Action>(records, org, pending, doc! { "at": -1 }, 0, 10).await?;
    pending.reverse();
    let account = store::seek::<Account>(records, org, &key(org, &chat.data.connection)).await?;
    let late = automation::load(records, org).await?.late;
    let window = window(chat.data.last_in, now_ms(), late);
    Ok(json!({
        "chat": chat.json(), "messages": rows.iter().map(Row::json).collect::<Vec<_>>(), "more": more,
        "pending": pending.iter().map(Row::json).collect::<Vec<_>>(), "window": window,
        "account": account.as_ref().map(|a| a.data.title()),
        "ready": account.is_some_and(|a| a.data.ready("message")), "limit": limit(&chat.data.network),
    }))
}

/// The longest message a network takes.
pub fn limit(network: &str) -> usize {
    if network == "facebook" { 2000 } else { 1000 }
}

pub fn check_text(network: &str, text: &str, picture: &str) -> Result<(), String> {
    let max = limit(network);
    if text.trim().is_empty() && picture.is_empty() {
        return Err("Write the message first.".into());
    }
    if text.trim().chars().count() > max {
        return Err(format!("A message there is at most {max} characters."));
    }
    Ok(())
}

/// The chat when a person (or, with `auto`, only within the first day) may write into it now; and whether it is late.
pub async fn open(
    records: &Records,
    org: &str,
    id: &str,
    auto: bool,
) -> ApiResult<(Row<Chat>, bool)> {
    let chat = store::get::<Chat>(records, org, id).await?;
    let account = accounts::of(records, org, &chat.data.connection)
        .await?
        .data;
    if !account.ready("message") {
        return Err(refuse(format!(
            "{} cannot send direct messages at the moment: look at its connection in Integrations.",
            account.title()
        )));
    }
    let late = !auto && automation::load(records, org).await?.late;
    match window(chat.data.last_in, now_ms(), late) {
        "open" => Ok((chat, false)),
        "late" => Ok((chat, true)),
        _ => Err(conflict(
            "The network takes no message this long after the person's last one. They have to write first.",
        )),
    }
}

pub fn action(chat: &Row<Chat>, text: &str) -> Action {
    let c = &chat.data;
    Action {
        kind: "message".into(),
        connection: c.connection.clone(),
        network: c.network.clone(),
        chat: chat.id.clone(),
        person: c.person.clone(),
        to: c.title(),
        text: text.to_owned(),
        ..Action::default()
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Send {
    /// {name}, {first_name}, {handle} and {business} are filled in.
    pub text: String,
    /// The public https address of a picture.
    pub picture: String,
    /// Makes every address in the text a short link of this chat, which says when it was opened.
    pub track: bool,
}

pub async fn send(
    records: &Records,
    org: &str,
    origin: &str,
    id: &str,
    i: &Send,
    who: &Viewer,
) -> ApiResult<Value> {
    let (chat, late) = open(records, org, id, false).await?;
    let text = fill(records, org, &i.text, &chat.data.who()).await?;
    let text = text.map_err(|why| fields(&[("text", why)]))?;
    let picture = i.picture.trim();
    if let Some(why) = picture_problem(picture) {
        return Err(fields(&[("picture", why)]));
    }
    check_text(&chat.data.network, &text, picture).map_err(|why| fields(&[("text", why)]))?;
    let text = if i.track {
        let to = (id, chat.data.title());
        let to = (to.0, to.1.as_str(), chat.data.network.as_str());
        let text = tracked::shorten(records, org, origin, to, &text, &who.email).await?;
        check_text(&chat.data.network, &text, picture).map_err(|why| fields(&[("text", why)]))?;
        text
    } else {
        text
    };
    let same = doc! { "data.state": "sending", "data.text": &text, "data.picture": picture };
    let waits = doc! { "data.state": "asking" };
    let busy = doc! { "data.chat": id, "$or": [same, waits] };
    if store::count::<Action>(records, org, busy).await? > 0 {
        return Err(conflict("This message is on its way already."));
    }
    let a = Action {
        picture: picture.to_owned(),
        late,
        about: super::cut(&chat.data.last_text, 500),
        ..action(&chat, &text)
    };
    let row = queue::send(records, org, a, who).await?;
    Ok(row.json())
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Change {
    /// Everything in it was read.
    pub read: bool,
    /// open or done.
    pub status: Option<String>,
    /// Who takes care of it; an empty text for nobody.
    pub assignee: Option<String>,
    /// hot, warm, cold, or an empty text for none.
    pub lead: Option<String>,
    /// No automatic messages to this person.
    pub stopped: Option<bool>,
    /// May AI answer here by itself? No pauses it, yes lets it go on.
    pub ai: Option<bool>,
}

pub async fn update(records: &Records, org: &str, id: &str, i: &Change) -> ApiResult<Value> {
    let bad = |v: &Option<String>, of: &[&str]| v.as_deref().is_some_and(|v| !of.contains(&v));
    if bad(&i.status, &["open", "done"]) {
        return Err(fields(&[("status", "Pick open or done")]));
    }
    if bad(&i.lead, &["", "hot", "warm", "cold"]) {
        return Err(fields(&[("lead", "Pick hot, warm or cold")]));
    }
    let email = i.assignee.as_deref().unwrap_or_default().trim();
    if !email.is_empty() && !portal_engine::values::is_email(email) {
        return Err(fields(&[("assignee", "Write an email address")]));
    }
    let now = now_ms();
    let with = |c: &mut Chat| {
        if i.read {
            c.seen = c.last_at.max(c.seen);
        }
        if let Some(status) = &i.status {
            c.status.clone_from(status);
            c.closed = if status == "done" { now } else { 0 };
        }
        if i.assignee.is_some() {
            c.assignee = Some(email.to_lowercase()).filter(|e| !e.is_empty());
        }
        if let Some(lead) = &i.lead {
            c.lead = Some(lead.clone()).filter(|l| !l.is_empty());
            c.lead_reason.clear();
        }
        c.stopped = i.stopped.unwrap_or(c.stopped);
        match i.ai {
            Some(true) => c.paused.clear(),
            Some(false) => "Switched off for this chat.".clone_into(&mut c.paused),
            None => {}
        }
    };
    store::change::<Chat>(records, org, id, with).await?;
    work_out(records, org, id).await?;
    Ok(store::get::<Chat>(records, org, id).await?.json())
}

pub async fn read_all(records: &Records, org: &str, connection: &str) -> ApiResult<Value> {
    let mut filter = view("unread", "");
    if !connection.is_empty() {
        filter.insert("data.connection", connection);
    }
    let rows = store::find::<Chat>(records, org, filter).await?;
    for r in &rows {
        let read = Change {
            read: true,
            ..Change::default()
        };
        update(records, org, &r.id, &read).await?;
    }
    Ok(json!({ "read": rows.len() }))
}

// ---- AI ----

pub fn prompts() -> Vec<PromptDef> {
    vec![
        PromptDef::user(
            "chat-replies",
            "Replies in a chat",
            "Read this {{network}} chat between {{business}} and {{person}}, oldest message first:\n\n{{chat}}\n\nWhat \
             the team wants to say: {{hint}}\n\nGive two or three different messages {{business}} could send next, \
             each of at most {{longest}} characters, as one can send them: no placeholders. Then say how good a lead \
             this person is: hot (wants to buy or book now), warm (is interested) or cold, with one short reason from \
             the chat.",
        )
        .describe("Two or three answers to choose from in a direct message, and how good a lead it is.")
        .require(&["chat"]),
    ]
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
struct Drafts {
    replies: Vec<String>,
    lead: String,
    reason: String,
}

/// Two or three answers to choose from, and how good a lead the person is. Nothing is sent.
pub async fn draft(
    records: &Records,
    org: &str,
    id: &str,
    hint: &str,
    language: &str,
    by: &str,
) -> ApiResult<Value> {
    if !language.is_empty() && !automation::LANGUAGES.contains(&language) {
        return Err(fields(&[("language", "Pick a language of the list")]));
    }
    let chat = store::get::<Chat>(records, org, id).await?.data;
    let max = limit(&chat.network);
    let hint = cut(hint, 500);
    let s = automation::load(records, org).await?;
    let a = ask_as(records, org, "comment-rules", "chat-replies", by)
        .await?
        .var("guidelines", s.voice(language))
        .var("network", chat.network.clone())
        .var("person", chat.title())
        .var("chat", people::transcript(records, org, id, 12).await?)
        .var(
            "hint",
            if hint.is_empty() {
                "nothing special".into()
            } else {
                hint
            },
        )
        .var("longest", max.to_string());
    let got: Drafts = crate::spend::ask_json(records, org, "chat-replies", by, a).await?;
    let replies: Vec<String> = got
        .replies
        .iter()
        .map(|r| r.trim().to_owned())
        .filter(|r| check_text(&chat.network, r, "").is_ok())
        .take(3)
        .collect();
    if replies.is_empty() {
        return Err(refuse("The AI wrote nothing usable. Try again."));
    }
    let lead = got.lead.trim().to_lowercase();
    if ["hot", "warm", "cold"].contains(&lead.as_str()) {
        let with = |c: &mut Chat| {
            c.lead = Some(lead.clone());
            c.lead_reason = cut(&got.reason, 300);
        };
        store::change::<Chat>(records, org, id, with).await?;
    }
    Ok(json!({ "replies": replies, "lead": lead, "reason": cut(&got.reason, 300) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_when_one_may_write() {
        let now = 100 * DAY;
        assert_eq!(window(now - DAY / 2, now, false), "open");
        assert_eq!(window(now - 2 * DAY, now, false), "closed");
        assert_eq!(window(now - 2 * DAY, now, true), "late");
        assert_eq!(window(now - 8 * DAY, now, true), "closed");
        assert_eq!(window(0, now, true), "closed");
        assert!(check_text("instagram", &"a".repeat(1001), "").is_err());
        assert!(check_text("facebook", &"a".repeat(1001), "").is_ok());
        assert!(
            check_text("x", " ", "").is_err() && check_text("x", "", "https://a.test/b").is_ok()
        );
    }
}
