//! Everything that goes to a network, one document each: who wanted it, what it says and what came of it. Integrations
//! does each once and answers; nothing is sent twice by itself, because a network that did not answer may have taken it.

use super::automation::{self, Automation, Verdict};
use super::{DAY, SYSTEM, chats, comments, mentions};
use crate::asks::{self, Ask};
use crate::common::{Viewer, conflict, refuse, s, tell};
use crate::store::{self, Kept, Row};
use crate::util::now_ms;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const ACTIONS: &str = "_social_actions";
pub const REQUEST: &str = "marketing.social-requests.created";
/// Integrations takes requests for ten minutes; after fifteen nobody answers any more.
const PATIENCE: i64 = 15 * 60_000;
const UNANSWERED: &str = "No answer came back. Look at the network before you send it again.";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Action {
    /// reply, private-reply, message, hide, unhide, delete, hashtag or sync.
    pub kind: String,
    /// asking (a member's answer waits for an owner or admin), waiting (for a person's yes), scheduled, sending, sent, failed, rejected or skipped.
    pub state: String,
    /// person, ai, rule or follow-up.
    pub source: String,
    /// The rule and what it was called.
    pub rule: String,
    pub rule_name: String,
    pub connection: String,
    pub network: String,
    /// The `inbox` record or the chat it is about.
    pub item: String,
    pub chat: String,
    /// What the network calls the comment, the post and the person.
    pub target: String,
    pub post: String,
    pub person: String,
    /// Who it goes to and what they wrote, for the list.
    pub to: String,
    pub about: String,
    pub about_at: i64,
    pub text: String,
    pub picture: String,
    pub tag: String,
    pub late: bool,
    /// Not before this moment.
    pub due: i64,
    pub sent: Option<i64>,
    pub done: Option<i64>,
    /// Why it failed, was skipped or waits for a person.
    pub error: String,
    /// Who said yes or no.
    pub decided_by: String,
    /// The `approvals` record of a member's answer that had to be asked for.
    pub approval: String,
    /// The person asked for it by commenting: no quiet hours, and one for each rule and post.
    pub asked: bool,
    /// The words under the post that follow a rule's direct message; they wait until that one is out.
    pub also: bool,
}

impl Kept for Action {
    const COLL: &'static str = ACTIONS;
    const GONE: &'static str = "That is not on the list any more.";
}

/// What a person wants goes out at once.
pub async fn go(records: &Records, org: &str, a: Action, by: &str) -> ApiResult<Row<Action>> {
    let now = now_ms();
    let a = Action {
        state: "sending".into(),
        source: "person".into(),
        due: now,
        sent: Some(now),
        ..a
    };
    let row = store::add(records, org, a, by).await?;
    request(records, &row, by).await?;
    Ok(row)
}

/// What a person wants sent: at once, or after an owner or admin approved it when the organization wants that.
pub async fn send(
    records: &Records,
    org: &str,
    mut a: Action,
    who: &Viewer,
) -> ApiResult<Row<Action>> {
    if who.manager || !asks::rules(records, org).await?.replies {
        return go(records, org, a, &who.email).await;
    }
    let what = if a.kind == "reply" {
        "Answer to"
    } else {
        "Message to"
    };
    let mut details = a.text.clone();
    if !a.picture.is_empty() {
        details = format!("{details}\n{}", a.picture);
    }
    if !a.about.is_empty() {
        details = format!("{details}\n\nThey wrote: {}", a.about);
    }
    let ask = Ask {
        kind: asks::REPLY,
        title: format!("{what} {} ({})", a.to, a.network),
        reviewer: "",
        details,
        about: vec![("inbox", a.item.clone()), ("work", a.chat.clone())],
    };
    a.approval = asks::open(records, org, ask, &who.email).await?.id;
    a.state = "asking".into();
    a.source = "person".into();
    a.due = now_ms();
    let row = store::add(records, org, a, &who.email).await?;
    follow(records, &row, &who.email, &[]).await?;
    Ok(row)
}

/// Sends an answer that was asked for, or tells who wrote it why not.
pub async fn decided(
    records: &Records,
    org: &str,
    approval: &str,
    decision: &str,
    note: &str,
    by: &str,
) -> ApiResult<Value> {
    let found = store::find::<Action>(records, org, doc! { "data.approval": approval }).await?;
    let yes = decision == "approved";
    let Some(mut row) = found.into_iter().next() else {
        return if yes {
            Err(asks::gone("This answer"))
        } else {
            Ok(Value::Null)
        };
    };
    if row.data.state != "asking" {
        return Ok(row.json());
    }
    by.clone_into(&mut row.data.decided_by);
    if yes {
        if row.data.chat.is_empty() {
            comments::still(records, org, &row.data).await?;
        } else {
            // A day may have passed since it was written.
            row.data.late = chats::open(records, org, &row.data.chat, false).await?.1;
        }
        let writer = row.by.clone();
        return Ok(start(records, row, &writer).await?.json());
    }
    let why = if decision == "rejected" {
        "Not approved"
    } else {
        "Changes wanted"
    };
    row.data.state = "rejected".into();
    row.data.error = super::cut(&format!("{why}: {}", note.trim()), 400);
    let row = store::put(records, &row).await?;
    follow(records, &row, by, &[]).await?;
    Ok(row.json())
}

async fn request(records: &Records, row: &Row<Action>, by: &str) -> ApiResult<()> {
    let a = &row.data;
    follow(records, row, by, &[]).await?;
    let values = json!({ "status": "queued", "kind": a.kind, "connection": a.connection, "target": a.target,
        "post": a.post, "person": a.person, "text": a.text, "picture": a.picture, "tag": a.tag, "late": a.late });
    let data =
        json!({ "id": row.id, "title": a.kind, "values": values, "changed": [], "source": null });
    tell(records, &row.org, REQUEST, by, data).await
}

/// Sends what waited, once: whoever else does the same at this moment finds it changed.
async fn start(records: &Records, mut row: Row<Action>, by: &str) -> ApiResult<Row<Action>> {
    row.data.state = "sending".into();
    row.data.sent = Some(now_ms());
    row.data.error.clear();
    let row = store::put(records, &row).await?;
    request(records, &row, by).await?;
    Ok(row)
}

/// Tells the comment or the chat what became of it.
async fn follow(records: &Records, row: &Row<Action>, by: &str, ids: &[String]) -> ApiResult<()> {
    let (org, a) = (row.org.as_str(), &row.data);
    if !a.item.is_empty() {
        comments::note(records, org, a, by).await?;
    }
    if !a.chat.is_empty() && a.state == "sent" {
        chats::wrote(records, row, ids).await?;
    }
    Ok(())
}

pub async fn on_answer(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let source = ev.data["source"].as_str().unwrap_or_default();
    let Some(id) = source.strip_prefix("marketing.social-requests:") else {
        return Ok(());
    };
    let Some(row) = store::seek::<Action>(records, &ev.org_id, id).await? else {
        return Ok(());
    };
    // An answer may come after we gave up on it; the same one twice changes nothing.
    let open = row.data.state == "sending" || row.data.error == UNANSWERED;
    let v = &ev.data["values"];
    if !open || s(&v["connection"]) != row.data.connection {
        return Ok(());
    }
    let good = v["status"] == "completed";
    let error = super::cut(&s(&v["error"]), 400);
    let now = now_ms();
    if row.data.kind == "hashtag" {
        mentions::found(records, &row, good, &error, &v["found"]).await?;
    }
    let ids = v["found"]["ids"].as_array().into_iter().flatten();
    let ids: Vec<String> = ids.map(s).filter(|i| !i.is_empty()).collect();
    let mut next = row;
    next.data.state = if good { "sent" } else { "failed" }.into();
    next.data.done = Some(now);
    next.data.error = error;
    follow(records, &next, SYSTEM, &ids).await?;
    store::change::<Action>(records, &ev.org_id, id, |a| a.clone_from(&next.data)).await?;
    Ok(())
}

/// Gives up on what nobody answered, and on what no person decided within a week.
pub async fn tidy(records: &Records, org: &str, now: i64) -> ApiResult<()> {
    let lost = doc! { "data.state": "sending", "data.sent": { "$lt": now - PATIENCE } };
    for mut row in store::find::<Action>(records, org, lost).await? {
        row.data.state = "failed".into();
        row.data.error = UNANSWERED.into();
        if row.data.kind == "hashtag" {
            mentions::found(records, &row, false, UNANSWERED, &Value::Null).await?;
        }
        let row = store::put(records, &row).await?;
        follow(records, &row, SYSTEM, &[]).await?;
    }
    let old = doc! { "data.state": "waiting", "data.due": { "$lt": now - 7 * DAY } };
    for mut row in store::find::<Action>(records, org, old).await? {
        row.data.state = "skipped".into();
        row.data.error = "Nobody decided within 7 days.".into();
        store::put(records, &row).await?;
    }
    Ok(())
}

pub async fn send_due(records: &Records, org: &str, s: &Automation, now: i64) -> ApiResult<()> {
    let due = doc! { "data.state": "scheduled", "data.due": { "$lte": now } };
    let mut rows = store::some::<Action>(records, org, due, doc! { "data.due": 1 }, 0, 100).await?;
    for row in &mut rows {
        match automation::check(records, org, s, &row.data, now).await? {
            Verdict::Wait => {}
            Verdict::Go => {
                start(records, row.clone(), SYSTEM).await?;
            }
            Verdict::Skip(why) => {
                row.data.state = "skipped".into();
                row.data.error = why.into();
                store::put(records, row).await?;
            }
        }
    }
    Ok(())
}

/// A person says yes (perhaps with other words) or no to an answer that waits.
pub async fn decide(
    records: &Records,
    org: &str,
    id: &str,
    yes: bool,
    words: Option<&str>,
    who: &Viewer,
) -> ApiResult<Value> {
    let mut row = store::get::<Action>(records, org, id).await?;
    if !["waiting", "scheduled"].contains(&row.data.state.as_str()) {
        return Err(conflict(format!("This is {} already.", row.data.state)));
    }
    row.data.decided_by.clone_from(&who.email);
    if !yes {
        row.data.state = "rejected".into();
        return Ok(store::put(records, &row).await?.json());
    }
    let a = &mut row.data;
    if let Some(w) = words.filter(|_| !a.text.is_empty()) {
        a.text = w.trim().to_owned();
    }
    match a.kind.as_str() {
        "reply" => crate::api_social::check_reply(&a.network, &a.text).map_err(refuse)?,
        "message" | "private-reply" => {
            chats::check_text(&a.network, &a.text, &a.picture).map_err(refuse)?;
        }
        _ => {}
    }
    if a.kind == "message" {
        chats::open(records, org, &a.chat, false).await?;
    } else if a.kind != "hide" && !a.also && !comments::waits(records, org, &a.item).await? {
        return Err(conflict("Somebody took care of this comment already."));
    }
    Ok(start(records, row, &who.email).await?.json())
}

/// What went out or waits, newest first, with how many there are of each state.
pub async fn list(records: &Records, org: &str, state: &str) -> ApiResult<Value> {
    let mine = doc! { "data.source": { "$ne": "person" } };
    let mut filter = mine.clone();
    match state {
        "" => {}
        "done" => {
            filter.insert("data.state", doc! { "$nin": ["waiting", "scheduled"] });
        }
        s => {
            filter.insert("data.state", s);
        }
    }
    let rows = store::some::<Action>(records, org, filter, doc! { "at": -1 }, 0, 100).await?;
    let week = now_ms() - 7 * DAY;
    let count = async |with: Document| {
        let mut f = mine.clone();
        f.extend(with);
        store::count::<Action>(records, org, f).await
    };
    let recent = |state: &str| doc! { "data.state": state, "at": { "$gte": week } };
    Ok(json!({
        "actions": rows.iter().map(Row::json).collect::<Vec<_>>(),
        "counts": {
            "waiting": count(doc! { "data.state": "waiting" }).await?,
            "scheduled": count(doc! { "data.state": "scheduled" }).await?,
            "sent": count(recent("sent")).await?, "failed": count(recent("failed")).await?,
            "skipped": count(recent("skipped")).await?, "rejected": count(recent("rejected")).await?,
        },
    }))
}

/// An automatic answer to one comment or message; there is never a second one for the same.
pub async fn plan(records: &Records, org: &str, a: Action) -> ApiResult<()> {
    let about = match (a.source.as_str(), a.item.as_str()) {
        ("follow-up", _) => format!("follow-up:{}:{}", a.chat, a.about_at),
        (_, "") => format!("auto:{}", a.target),
        (_, item) if a.also => format!("also:{item}"),
        (_, item) => format!("auto:{item}"),
    };
    store::once(records, org, &about, a, SYSTEM).await?;
    Ok(())
}
