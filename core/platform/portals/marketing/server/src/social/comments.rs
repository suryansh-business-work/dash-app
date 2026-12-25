//! Comments under the organization's posts. Each becomes one record of the `inbox` module, where people work, and one
//! document here with what the network calls it.

use super::accounts::{self, Account, Post};
use super::queue::{self, Action};
use super::{SYSTEM, at, cut, keep, plain, web};
use crate::common::{Viewer, conflict, fields, live, opt, picked, refuse, s, save};
use crate::store::{self, Kept, Row, key};
use crate::util::{instant, now_ms, text};
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const COMMENTS: &str = "_social_comments";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Comment {
    pub connection: String,
    pub network: String,
    pub comment: String,
    pub post: String,
    pub author: String,
    /// The person's name where the network says it; else the author's handle.
    pub name: String,
    pub author_id: String,
    /// The whole text; the record keeps its beginning.
    pub text: String,
    pub at: i64,
    /// Its record of the `inbox` module.
    pub item: String,
    /// When AI read it, and how often that was tried.
    pub read: Option<i64>,
    pub tries: i64,
    /// What automation made of it: "answer", or why it left it to people.
    pub decided: Option<String>,
}

impl Kept for Comment {
    const COLL: &'static str = COMMENTS;
    const GONE: &'static str = "This comment did not come from a connected account.";
}

impl Comment {
    /// What placeholders are filled from; a name the network made up is none.
    pub fn who(&self) -> [(&'static str, &str); 2] {
        let name = if nameless(&self.name) { "" } else { &self.name };
        [("name", name), ("handle", &self.author)]
    }
}

/// LinkedIn does not say who wrote a comment: "A LinkedIn member", "A LinkedIn Page".
pub fn nameless(name: &str) -> bool {
    name.starts_with("A LinkedIn ")
}

pub async fn on_comment(records: &Records, org: &str, v: &Value) -> ApiResult<()> {
    let (connection, comment) = (s(&v["connection"]), s(&v["comment"]));
    if connection.is_empty() || comment.is_empty() {
        return Ok(());
    }
    let about = format!("{connection}:{comment}");
    if store::seek::<Comment>(records, org, &key(org, &about))
        .await?
        .is_some()
    {
        return Ok(());
    }
    let author = s(&v["author"]);
    let team = accounts::all(records, org).await?;
    let ours = |a: &Row<Account>| {
        a.data.network == s(&v["network"])
            && !a.data.handle.is_empty()
            && plain(&a.data.handle) == plain(&author)
    };
    // What one of the organization's own accounts wrote needs no answer, and must never get one.
    if team.iter().any(ours) {
        return Ok(());
    }
    let account = team.into_iter().find(|a| a.data.connection == connection);
    let mut c = Comment {
        network: s(&v["network"]),
        post: s(&v["post"]),
        name: opt(&v["name"]).unwrap_or_else(|| author.clone()),
        author: if nameless(&author) {
            String::new()
        } else {
            author
        },
        author_id: s(&v["authorId"]),
        text: cut(&s(&v["text"]), 10_000),
        at: at(&v["at"]),
        connection,
        comment,
        ..Comment::default()
    };
    let source = format!("integrations.social-comments:{about}");
    c.item = if let Some(r) = records.find_by_source(org, "inbox", &source).await? {
        r.id
    } else {
        let post = accounts::post(records, org, &c.connection, &c.post).await?;
        let channel = account.and_then(|a| a.data.channel);
        let values = item(&c, v, &post.unwrap_or_default(), channel);
        let by = Actor::person(SYSTEM);
        let made = records.create(org, "inbox", &values, Some(source), &by);
        made.await?.id
    };
    store::once(records, org, &about, c, SYSTEM).await?;
    Ok(())
}

fn item(c: &Comment, v: &Value, post: &Post, channel: Option<String>) -> Map<String, Value> {
    let say = |t: &str| Some(cut(t, 500)).filter(|t| !t.is_empty());
    let on = opt(&v["postText"]).unwrap_or_else(|| post.text.clone());
    let words = say(&c.text).unwrap_or_else(|| "(a comment without words)".into());
    let link = web(&v["postUrl"]).or_else(|| web(&json!(post.url)));
    let when = instant(c.at);
    let kind = if c.network == "threads" {
        "reply"
    } else {
        "comment"
    };
    let values = json!({
        "message": words, "kind": kind, "network": c.network, "account": channel, "author": say(&c.name),
        "authorHandle": say(&c.author), "postText": say(&on), "postUrl": link, "status": "open", "flagged": false,
        "receivedAt": when, "lastActivity": when,
    });
    values.as_object().cloned().unwrap_or_default()
}

pub async fn of_item(records: &Records, org: &str, item: &str) -> ApiResult<Option<Row<Comment>>> {
    let found = store::find::<Comment>(records, org, doc! { "data.item": item }).await?;
    Ok(found.into_iter().next())
}

/// What the page shows beside the record: the whole text, the post, what may be done and what was done.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    live(records, org, "inbox", id).await?;
    let Some(c) = of_item(records, org, id).await? else {
        return Ok(json!({ "connected": false, "actions": [] }));
    };
    let c = c.data;
    let account = store::seek::<Account>(records, org, &key(org, &c.connection)).await?;
    let post = accounts::post(records, org, &c.connection, &c.post).await?;
    let newest = doc! { "at": -1 };
    let done = store::some::<Action>(records, org, doc! { "data.item": id }, newest, 0, 20).await?;
    let fits = |k: &str| account.as_ref().is_some_and(|a| a.data.ready(k));
    Ok(json!({
        "connected": true, "text": c.text, "read": c.read, "decided": c.decided, "post": post,
        "account": account.as_ref().map(|a| a.data.title()),
        "can": { "reply": fits("reply"), "hide": fits("hide"), "remove": fits("delete"),
            "private": fits("private-reply") && c.at > now_ms() - 7 * super::DAY },
        "actions": done.iter().map(Row::json).collect::<Vec<_>>(),
    }))
}

/// Refuses what the account of a comment does not allow, with what to do about it.
async fn ready(records: &Records, org: &str, c: &Comment, kind: &str) -> ApiResult<()> {
    let a = accounts::of(records, org, &c.connection).await?.data;
    if a.ready(kind) {
        return Ok(());
    }
    if a.status != "connected" {
        return Err(conflict(format!(
            "{} does not work at the moment: look at its connection in Integrations.",
            a.title()
        )));
    }
    Err(refuse(match kind {
        "reply" => {
            "This account may not answer comments. Switch it on in its connection in Integrations."
        }
        "private-reply" => {
            "This account may not send direct messages. Switch them on in its connection in Integrations."
        }
        "delete" => {
            "Comments of this account cannot be deleted from here. Hide the comment instead."
        }
        _ => "Comments of this account cannot be hidden from here.",
    }))
}

/// What a person, AI or a rule wants done with a comment.
pub fn action(c: &Comment, kind: &str, text: &str) -> Action {
    Action {
        kind: kind.to_owned(),
        connection: c.connection.clone(),
        network: c.network.clone(),
        item: c.item.clone(),
        target: c.comment.clone(),
        post: c.post.clone(),
        person: c.author_id.clone(),
        to: c.name.clone(),
        about: cut(&c.text, 500),
        about_at: c.at,
        text: text.trim().to_owned(),
        ..Action::default()
    }
}

/// Is the comment still open, with nobody working on it?
pub async fn waits(records: &Records, org: &str, item: &str) -> ApiResult<bool> {
    let Ok(r) = live(records, org, "inbox", item).await else {
        return Ok(false);
    };
    Ok(text(&r.values, "status").as_deref() == Some("open")
        && text(&r.values, "assignee").is_none()
        && text(&r.values, "delivery").as_deref() != Some("asking"))
}

/// Nothing of it may be on its way: pressing twice answers once.
async fn idle(records: &Records, org: &str, item: &str) -> ApiResult<()> {
    for (state, why) in [
        (
            "sending",
            "Something is on its way for this comment. Wait a moment.",
        ),
        (
            "asking",
            "An answer to this comment waits for approval already.",
        ),
    ] {
        let filter = doc! { "data.item": item, "data.state": state };
        if store::count::<Action>(records, org, filter).await? > 0 {
            return Err(conflict(why));
        }
    }
    Ok(())
}

/// Answers a comment under the post, or its author in a direct message. A record somebody wrote by hand only notes
/// the answer.
pub async fn reply(
    records: &Records,
    org: &str,
    id: &str,
    words: &str,
    private: bool,
    who: &Viewer,
) -> ApiResult<RecordView> {
    let item = not_spam(records, org, id).await?;
    let account = text(&item.values, "account").unwrap_or_default();
    super::team::allow(records, org, &who.email, who.manager, &account).await?;
    let network = text(&item.values, "network").unwrap_or_default();
    if private {
        super::chats::check_text(&network, words, "").map_err(refuse)?;
    } else {
        crate::api_social::check_reply(&network, words).map_err(refuse)?;
    }
    let Some(c) = of_item(records, org, id).await? else {
        if private {
            return Err(refuse(Comment::GONE));
        }
        let set = replied(words, &who.email);
        return save(records, org, "inbox", &item, set, &who.email).await;
    };
    let kind = if private { "private-reply" } else { "reply" };
    takes(records, org, &c.data, kind).await?;
    idle(records, org, id).await?;
    queue::send(records, org, action(&c.data, kind, words), who).await?;
    live(records, org, "inbox", id).await
}

async fn not_spam(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    let item = live(records, org, "inbox", id).await?;
    if text(&item.values, "status").as_deref() == Some("spam") {
        return Err(conflict("This item is marked as spam."));
    }
    Ok(item)
}

/// Refuses an answer the account or the network does not take at this moment.
async fn takes(records: &Records, org: &str, c: &Comment, kind: &str) -> ApiResult<()> {
    ready(records, org, c, kind).await?;
    if kind == "private-reply" && c.at < now_ms() - 7 * super::DAY {
        return Err(refuse(
            "The network takes a private answer only within 7 days of the comment.",
        ));
    }
    Ok(())
}

/// The same once more when the answer waited for approval.
pub async fn still(records: &Records, org: &str, a: &Action) -> ApiResult<()> {
    not_spam(records, org, &a.item).await?;
    let c = of_item(records, org, &a.item).await?;
    let c = c.ok_or_else(|| refuse(Comment::GONE))?;
    takes(records, org, &c.data, &a.kind).await
}

fn replied(words: &str, by: &str) -> Map<String, Value> {
    let now = instant(now_ms());
    let set = json!({ "reply": words.trim(), "repliedBy": crate::common::address(by), "repliedAt": now,
        "lastActivity": now, "status": "replied" });
    set.as_object().cloned().unwrap_or_default()
}

/// Hides a comment at its network, shows it again or deletes it there. Only managers delete.
pub async fn moderate(
    records: &Records,
    org: &str,
    id: &str,
    what: &str,
    who: &Viewer,
) -> ApiResult<RecordView> {
    if !["hide", "unhide", "delete"].contains(&what) {
        return Err(refuse("Pick hide, unhide or delete."));
    }
    if what == "delete" && !who.manager {
        return Err(ApiError::forbidden(
            "Only an owner or admin of the organization deletes comments at the network.",
        ));
    }
    let item = live(records, org, "inbox", id).await?;
    let account = text(&item.values, "account").unwrap_or_default();
    super::team::allow(records, org, &who.email, who.manager, &account).await?;
    let c = of_item(records, org, id)
        .await?
        .ok_or_else(|| refuse(Comment::GONE))?;
    let seen = text(&item.values, "visibility").unwrap_or_else(|| "visible".into());
    let fits = match what {
        "hide" => seen == "visible",
        "unhide" => seen == "hidden",
        _ => seen != "deleted",
    };
    if !fits {
        return Err(conflict(format!(
            "This comment is {seen} at the network already."
        )));
    }
    ready(records, org, &c.data, what).await?;
    idle(records, org, id).await?;
    queue::go(records, org, action(&c.data, what, ""), &who.email).await?;
    live(records, org, "inbox", id).await
}

/// What changes on several messages of the inbox at once; what is left out stays.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Batch {
    /// Up to 100 `inbox` records.
    pub ids: Vec<String>,
    /// open, done or spam.
    pub status: Option<String>,
    /// Who takes care of them, by email; empty for nobody.
    pub assignee: Option<String>,
    pub flagged: Option<bool>,
}

/// Closes, opens, gives away or flags several messages. Nothing goes to a network.
pub async fn batch(records: &Records, org: &str, b: &Batch, by: &str) -> ApiResult<Value> {
    let mut set = Map::new();
    let mut problems = Vec::new();
    if let Some(s) = &b.status {
        if !["open", "done", "spam"].contains(&s.as_str()) {
            problems.push(("status", "Pick open, done or spam"));
        }
        set.insert("status".into(), json!(s));
    }
    if let Some(who) = &b.assignee {
        let who = who.trim().to_lowercase();
        if !who.is_empty() && !is_email(&who) {
            problems.push(("assignee", "Give an email address"));
        }
        set.insert("assignee".into(), json!(opt(&json!(who))));
    }
    if let Some(on) = b.flagged {
        set.insert("flagged".into(), json!(on));
        if !on {
            set.insert("flagReason".into(), Value::Null);
        }
    }
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    if set.is_empty() {
        return Err(refuse("Say what to change."));
    }
    let items = picked(records, org, "inbox", &b.ids, 100).await?;
    for i in &items {
        save(records, org, "inbox", i, set.clone(), by).await?;
    }
    Ok(json!({ "changed": items.len() }))
}

/// Writes on the record of a comment what became of an action.
pub async fn note(records: &Records, org: &str, a: &Action, by: &str) -> ApiResult<()> {
    let answer = matches!(a.kind.as_str(), "reply" | "private-reply");
    let error = Some(&a.error).filter(|e| !e.is_empty());
    let mut set = Map::new();
    let mut put = |k: &str, v: Value| set.insert(k.to_owned(), v);
    put("deliveryError", json!(error));
    match (a.state.as_str(), a.kind.as_str()) {
        ("asking", _) => {
            put("delivery", json!("asking"));
        }
        ("rejected", _) => {
            put("delivery", Value::Null);
        }
        ("sending", _) if answer => {
            put("delivery", json!("sending"));
            set.extend(replied(&a.text, by));
        }
        ("sent", "hide") => {
            put("visibility", json!("hidden"));
            put("status", json!("spam"));
        }
        ("sent", "delete") => {
            put("visibility", json!("deleted"));
            put("status", json!("spam"));
        }
        ("sent", "unhide") => {
            put("visibility", json!("visible"));
            put("status", json!("open"));
        }
        ("sent" | "failed", _) if answer => {
            put("delivery", json!(a.state));
            // Somebody has to look at it again.
            let status = if a.state == "sent" { "replied" } else { "open" };
            put("status", json!(status));
        }
        _ => {}
    }
    keep(records, org, "inbox", &a.item, &set, by).await
}
