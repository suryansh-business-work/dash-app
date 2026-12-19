//! The internal help desk: a person asks IT, HR, payroll or facilities, and a conversation follows. The desk is the
//! organization's owners and admins; a ticket may be given to any colleague, who then handles it like they do. The
//! ticket and its files are a record (`tickets`), what was said is in `_ticket_messages`.

use crate::notices::{self, Notice};
use crate::rules::{Problems, blank, moment, same_email, text};
use crate::store::{self, Me, clash, refuse, status_is, view};
use crate::team;
use futures::TryStreamExt;
use mongodb::bson::{doc, oid::ObjectId};
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{RecordView, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const MODULE: &str = "tickets";
const THREAD: &str = "_ticket_messages";
const SUBJECT_MAX: usize = 200;
const TEXT_MAX: usize = 5000;

/// One entry of a conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    ticket: String,
    /// reply, note (for the desk only), escalation, status or handler.
    kind: String,
    by: String,
    name: String,
    /// What was said; the new status, or the new handler's name (empty for nobody).
    text: String,
    /// Ids of the ticket's files that came with it.
    files: Vec<String>,
    at: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TicketInput {
    pub subject: Option<String>,
    pub category: Option<String>,
    pub priority: Option<String>,
    pub description: Option<String>,
    /// Files uploaded before, as the upload answered them.
    pub files: Vec<Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReplyInput {
    pub text: Option<String>,
    pub files: Vec<Value>,
    /// Only the desk sees it.
    pub internal: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StatusInput {
    pub status: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AssignInput {
    /// A colleague's work email; empty gives it back to the desk.
    pub assignee: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EscalateInput {
    pub reason: Option<String>,
}

fn thread(records: &Records) -> Collection<Message> {
    records.db.collection(THREAD)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let index = IndexModel::builder()
        .keys(doc! { "orgId": 1, "ticket": 1, "at": 1 })
        .build();
    thread(records).create_index(index).await.map(|_| ())
}

async fn on_desk(me: &Me<'_>) -> ApiResult<bool> {
    let desk = notices::admins(me.records, me.org, "").await?;
    Ok(desk.iter().any(|a| same_email(a, me.email)))
}

fn is_of(r: &RecordView, field: &str, email: &str) -> bool {
    text(&r.values, field).is_some_and(|e| same_email(&e, email))
}

fn is_open(r: &RecordView) -> bool {
    status_is(r, "open") || status_is(r, "in-progress")
}

/// A ticket as the signed-in person may see it.
struct Seen {
    ticket: RecordView,
    /// They work on it: the desk, or whom it was given to.
    handles: bool,
    asks: bool,
}

async fn find(me: &Me<'_>, id: &str) -> ApiResult<Seen> {
    let gone = || ApiError::not_found("Ticket not found");
    let found = me.records.get(me.org, MODULE, id).await?;
    let ticket = found.filter(|r| r.deleted_at.is_none()).ok_or_else(gone)?;
    let asks = is_of(&ticket, "employee", me.email);
    let handles = is_of(&ticket, "assignee", me.email) || on_desk(me).await?;
    if !asks && !handles {
        return Err(gone());
    }
    Ok(Seen {
        ticket,
        handles,
        asks,
    })
}

async fn handled(me: &Me<'_>, id: &str) -> ApiResult<RecordView> {
    let seen = find(me, id).await?;
    if !seen.handles {
        return Err(ApiError::forbidden("Only the help desk does this"));
    }
    Ok(seen.ticket)
}

/// My tickets, and the ones I handle: everyone's for the desk, else those given to me.
pub async fn list(me: &Me<'_>) -> ApiResult<Value> {
    let desk = on_desk(me).await?;
    let mut all = store::every(me.records, me.org, MODULE).await?;
    all.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    let pick = |of: &dyn Fn(&RecordView) -> bool| -> Vec<Value> {
        all.iter().filter(|r| of(r)).map(view).collect()
    };
    Ok(json!({
        "mine": pick(&|r| is_of(r, "employee", me.email)),
        "handled": pick(&|r| desk || is_of(r, "assignee", me.email)),
        "desk": desk,
    }))
}

pub async fn page(me: &Me<'_>, id: &str) -> ApiResult<Value> {
    let seen = find(me, id).await?;
    let mut which = doc! { "orgId": me.org, "ticket": id };
    if !seen.handles {
        which.insert("kind", doc! { "$ne": "note" });
    }
    let said: Vec<Message> = thread(me.records)
        .find(which)
        .sort(doc! { "at": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?;
    let files = files_of(&seen.ticket);
    let of = |ids: &[String]| -> Vec<Value> {
        let here = |f: &&Value| ids.iter().any(|id| f["id"] == id.as_str());
        files.iter().filter(here).cloned().collect()
    };
    let row = |m: &Message| {
        json!({ "id": m.id, "kind": m.kind, "name": m.name, "text": m.text, "files": of(&m.files), "at": m.at,
            "mine": same_email(&m.by, me.email) })
    };
    let later: Vec<&String> = said.iter().flat_map(|m| &m.files).collect();
    let first = |f: &&Value| !later.iter().any(|id| f["id"] == id.as_str());
    Ok(json!({
        "ticket": view(&seen.ticket),
        "files": files.iter().filter(first).collect::<Vec<_>>(),
        "messages": said.iter().map(row).collect::<Vec<_>>(),
        "handles": seen.handles,
        "asks": seen.asks,
    }))
}

/// The file of a ticket, for whoever sees the ticket: its handler may be a member who does not own the record.
pub async fn file(me: &Me<'_>, id: &str, file: &str) -> ApiResult<axum::response::Response> {
    let missing = || ApiError::not_found("File not found");
    let seen = find(me, id).await?;
    if !files_of(&seen.ticket).iter().any(|f| f["id"] == file) {
        return Err(missing());
    }
    let found = portal_engine::files::bytes(&me.records.db, me.org, file).await?;
    let (meta, bytes) = found.ok_or_else(missing)?;
    Ok(portal_engine::files::made(&meta.name, &meta.mime, bytes))
}

fn files_of(r: &RecordView) -> Vec<Value> {
    let all = r.values.get("files").and_then(Value::as_array);
    all.cloned().unwrap_or_default()
}

async fn say(
    me: &Me<'_>,
    id: &str,
    kind: &str,
    text: &str,
    files: &[Value],
    name: &str,
) -> ApiResult<()> {
    let ids = files.iter().filter_map(|f| f["id"].as_str());
    let m = Message {
        id: ObjectId::new().to_hex(),
        org_id: me.org.into(),
        ticket: id.into(),
        kind: kind.into(),
        by: me.email.to_lowercase(),
        name: name.into(),
        text: text.into(),
        files: ids.map(str::to_owned).collect(),
        at: moment(),
    };
    thread(me.records).insert_one(&m).await?;
    Ok(())
}

/// Who works on the ticket: its handler, else the whole desk; without the signed-in person.
async fn handlers(me: &Me<'_>, r: &RecordView, all: bool) -> ApiResult<Vec<String>> {
    let one = text(&r.values, "assignee");
    let mut to = match (&one, all) {
        (Some(_), false) => Vec::new(),
        _ => notices::admins(me.records, me.org, "").await?,
    };
    to.extend(one);
    to.retain(|e| !same_email(e, me.email));
    Ok(to)
}

async fn tell(me: &Me<'_>, r: &RecordView, to: &[String], did: &str) {
    let name = text(&r.values, "subject").unwrap_or_default();
    let number = text(&r.values, "number").unwrap_or_default();
    let n = Notice {
        kind: "ticket",
        subject: format!("{did}: {name}"),
        text: format!("{did}: \"{name}\" ({number})."),
        link: format!(
            "{}?ticket={}",
            notices::link("employee", me.org, MODULE),
            r.id
        ),
    };
    let key = format!("ticket:{}:{}", r.id, r.version);
    notices::tell_after(me, &key, to, &n).await;
}

pub async fn ask(me: &Me<'_>, i: &TicketInput) -> ApiResult<RecordView> {
    let mut p = Problems::default();
    let subject = p.longest("subject", i.subject.as_ref(), SUBJECT_MAX);
    if subject.is_none() {
        p.fail("subject", "Say what it is about");
    }
    if blank(i.description.as_ref()).is_none() {
        p.fail("description", "Say what happened");
    }
    let priority = blank(i.priority.as_ref()).unwrap_or("medium".into());
    let category = blank(i.category.as_ref()).unwrap_or_default();
    for (key, given) in [("category", &category), ("priority", &priority)] {
        let offered = me.records.offered(me.org, MODULE, key);
        if !offered.iter().any(|(value, _)| value == given) {
            p.fail(key, "Choose one");
        }
    }
    p.longest("description", i.description.as_ref(), TEXT_MAX);
    p.done()?;
    let name = team::signature(me).await?;
    let mut values = store::set([
        ("subject", json!(subject)),
        ("category", json!(category)),
        ("priority", json!(priority)),
        ("status", json!("open")),
        ("description", json!(i.description)),
        ("files", json!(i.files)),
        ("employee", json!(me.email)),
        ("employeeName", json!(name)),
    ]);
    let number = store::next_number(me.records, me.org, MODULE, "TKT").await?;
    values.insert("number".into(), json!(number));
    let actor = me.actor();
    let made = me
        .records
        .create(me.org, MODULE, &values, None, &actor)
        .await?;
    let to = handlers(me, &made, false).await?;
    tell(me, &made, &to, &format!("{name} needs help")).await;
    Ok(made)
}

pub async fn reply(me: &Me<'_>, id: &str, i: &ReplyInput) -> ApiResult<RecordView> {
    let Seen {
        ticket,
        handles,
        asks,
    } = find(me, id).await?;
    let mut p = Problems::default();
    let said = p.longest("text", i.text.as_ref(), TEXT_MAX);
    if said.is_none() {
        p.fail("text", "Write something");
    }
    if i.internal && !handles {
        p.fail("internal", "Only the help desk writes notes");
    }
    if i.internal && !i.files.is_empty() {
        // The ticket's files are its owner's too.
        p.fail("files", "A note cannot have files");
    }
    p.done()?;
    if status_is(&ticket, "closed") {
        return Err(clash("This ticket is closed. Open it again first"));
    }
    let name = team::signature(me).await?;
    let mut set = store::set([("lastReplyAt", json!(moment()))]);
    if !i.files.is_empty() {
        let mut files = files_of(&ticket);
        files.extend(i.files.iter().cloned());
        set.insert("files".into(), json!(files));
    }
    let nobody = text(&ticket.values, "assignee").is_none();
    if i.internal {
        set.clear();
    } else if handles && !asks {
        set.insert("escalated".into(), json!(false));
        if status_is(&ticket, "open") {
            set.insert("status".into(), json!("in-progress"));
        }
        if nobody {
            set.insert("assignee".into(), json!(me.email));
            set.insert("assigneeName".into(), json!(name));
        }
    } else if status_is(&ticket, "resolved") {
        // It did not help after all.
        set.insert(
            "status".into(),
            json!(if nobody { "open" } else { "in-progress" }),
        );
        set.insert("resolvedAt".into(), Value::Null);
    }
    let saved = if set.is_empty() {
        ticket
    } else {
        me.save(MODULE, &ticket, set).await?
    };
    let kind = if i.internal { "note" } else { "reply" };
    say(me, id, kind, &said.unwrap_or_default(), &i.files, &name).await?;
    if i.internal {
        return Ok(saved);
    }
    let to = if asks {
        handlers(me, &saved, false).await?
    } else {
        text(&saved.values, "employee").into_iter().collect()
    };
    tell(me, &saved, &to, &format!("{name} answered")).await;
    Ok(saved)
}

/// The desk sets any status. Who asked may close their ticket, or open it again.
pub async fn set_status(me: &Me<'_>, id: &str, i: &StatusInput) -> ApiResult<RecordView> {
    let Seen {
        ticket,
        handles,
        asks,
    } = find(me, id).await?;
    let status = blank(i.status.as_ref()).unwrap_or_default();
    let known = me.records.choices(me.org, MODULE, "status");
    let label = known.iter().find(|(v, _)| *v == status).map(|(_, l)| l);
    let label = label.ok_or_else(|| refuse("Choose a status"))?;
    if !handles && !matches!(status.as_str(), "open" | "closed") {
        return Err(ApiError::forbidden(
            "You can close your ticket or open it again",
        ));
    }
    if status_is(&ticket, &status) || (!handles && status == "open" && is_open(&ticket)) {
        return Err(clash("The ticket has this status already"));
    }
    let done = matches!(status.as_str(), "resolved" | "closed");
    let mut set = store::set([
        ("status", json!(status)),
        ("resolvedAt", json!(done.then(moment))),
    ]);
    if done {
        set.insert("escalated".into(), json!(false));
    }
    let saved = me.save(MODULE, &ticket, set).await?;
    let name = team::signature(me).await?;
    say(me, id, "status", &status, &[], &name).await?;
    let to = if asks {
        handlers(me, &saved, false).await?
    } else {
        text(&saved.values, "employee").into_iter().collect()
    };
    tell(
        me,
        &saved,
        &to,
        &format!("Help ticket now {}", label.to_lowercase()),
    )
    .await;
    Ok(saved)
}

pub async fn assign(me: &Me<'_>, id: &str, i: &AssignInput) -> ApiResult<RecordView> {
    let ticket = handled(me, id).await?;
    if !is_open(&ticket) {
        return Err(clash("This ticket is done. Open it again first"));
    }
    let who = blank(i.assignee.as_ref()).map(|e| e.to_lowercase());
    let mut name = None;
    if let Some(email) = &who {
        let profile = store::profile_of(me.records, me.org, email).await?;
        let colleague = profile.filter(|p| !store::exited(p));
        let desk = notices::admins(me.records, me.org, "").await?;
        if colleague.is_none() && !desk.iter().any(|a| same_email(a, email)) {
            let mut p = Problems::default();
            p.fail("assignee", "Choose someone who works here");
            p.done()?;
        }
        let known = colleague.and_then(|p| text(&p.values, "name"));
        name = Some(known.unwrap_or_else(|| email.clone()));
    }
    let set = store::set([("assignee", json!(who)), ("assigneeName", json!(name))]);
    let saved = me.save(MODULE, &ticket, set).await?;
    let by = team::signature(me).await?;
    say(me, id, "handler", &name.unwrap_or_default(), &[], &by).await?;
    if let Some(email) = who.filter(|e| !same_email(e, me.email)) {
        tell(
            me,
            &saved,
            &[email],
            &format!("{by} gave you a help ticket"),
        )
        .await;
    }
    Ok(saved)
}

/// The answer takes too long: the whole desk hears of it, and the ticket is urgent until someone answers.
pub async fn escalate(me: &Me<'_>, id: &str, i: &EscalateInput) -> ApiResult<RecordView> {
    let ticket = find(me, id).await?.ticket;
    let mut p = Problems::default();
    let reason = p.longest("reason", i.reason.as_ref(), TEXT_MAX);
    if reason.is_none() {
        p.fail("reason", "Say why it cannot wait");
    }
    p.done()?;
    if !is_open(&ticket) {
        return Err(clash("This ticket is done. Open it again first"));
    }
    if ticket.values.get("escalated") == Some(&Value::Bool(true)) {
        return Err(clash("It is escalated already. The help desk was told"));
    }
    let level = ticket.values.get("escalationLevel");
    let level = level.and_then(Value::as_f64).unwrap_or(0.0) + 1.0;
    let set: Map<String, Value> = store::set([
        ("escalated", json!(true)),
        ("escalationLevel", json!(level)),
        ("escalatedAt", json!(moment())),
        ("priority", json!("high")),
    ]);
    let saved = me.save(MODULE, &ticket, set).await?;
    let name = team::signature(me).await?;
    say(
        me,
        id,
        "escalation",
        &reason.unwrap_or_default(),
        &[],
        &name,
    )
    .await?;
    let to = handlers(me, &saved, true).await?;
    tell(me, &saved, &to, &format!("{name} escalated a help ticket")).await;
    Ok(saved)
}
