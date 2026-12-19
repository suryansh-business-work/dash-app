//! Emails of the HR desk to one person: payslips, letters, sign-in help, codes and what HR writes itself. HR sends
//! nothing on its own: Communications does (`hr.mails.created`), by the organization's own mail settings, and says
//! how it went (`communications.messages.updated`). What was asked for and what became of it is kept here (`_mails`).
//!
//! An attached file is fetched by the mail service without a session, from an address with a long random key that
//! only this one mail has, and that stops working after a few days (`_mail_files`).

use crate::routes::desk_user;
use crate::routes::payroll::payslip_of;
use crate::rules::input::Check;
use crate::rules::now;
use crate::store::{self, b, opt, s};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::calendar::month_name;
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::mail::escape;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::seal::token;
use portal_engine::tenancy::org_name;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

const STORE: &str = "_mails";
const FILES: &str = "_mail_files";
/// What became of a message.
pub const MESSAGE_UPDATED: &str = "communications.messages.updated";
const FILE_DAYS: i64 = 7;
const SHOWN: i64 = 200;
const PEOPLE_MAX: usize = 200;
const GONE: &str = "This file is no longer here.";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Mail {
    #[serde(rename = "_id")]
    pub id: String,
    org_id: String,
    /// The employee record's id.
    pub employee: String,
    pub name: String,
    pub to: String,
    /// payslip, letter, message, access or code
    pub kind: String,
    pub subject: String,
    /// What HR wrote; for other kinds the text is not kept.
    pub text: String,
    /// What it is about: a salary line, a document.
    pub about: String,
    /// queued, sent or failed
    pub status: String,
    pub error: String,
    by: String,
    pub at: String,
    sent_at: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MailFile {
    #[serde(rename = "_id")]
    hash: String,
    org_id: String,
    /// payslip or document
    kind: String,
    record: String,
    until: DateTime,
}

fn mails(records: &Records) -> Collection<Mail> {
    records.db.collection(STORE)
}
fn mail_files(records: &Records) -> Collection<MailFile> {
    records.db.collection(FILES)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let by_day = IndexModel::builder()
        .keys(doc! { "orgId": 1, "at": -1 })
        .build();
    mails(records).create_index(by_day).await?;
    let ttl = IndexOptions::builder()
        .expire_after(std::time::Duration::ZERO)
        .build();
    let gone = IndexModel::builder()
        .keys(doc! { "until": 1 })
        .options(ttl)
        .build();
    mail_files(records).create_index(gone).await.map(|_| ())
}

/// One email, before it is handed over.
pub struct Draft<'a> {
    pub kind: &'a str,
    pub category: &'a str,
    pub subject: &'a str,
    /// HTML.
    pub body: String,
    /// Kept with the mail, so that HR sees what it wrote.
    pub keep: &'a str,
    pub about: &'a str,
    /// A payslip or a document to attach: its kind and record.
    pub file: Option<(&'a str, &'a str)>,
}

/// Where an email to someone goes: their work address, or the personal one when it is asked for or they have left.
pub fn address_of(emp: &RecordView, personal: bool) -> Option<&str> {
    let v = &emp.values;
    let own = opt(v, "personalEmail");
    if personal {
        return own;
    }
    let left = s(v, "status") == "exited";
    own.filter(|_| left).or_else(|| opt(v, "email"))
}

/// Text as paragraphs of an email.
pub fn paragraphs(text: &str) -> String {
    let all = text.split("\n\n").map(str::trim).filter(|p| !p.is_empty());
    all.map(|p| format!("<p>{}</p>", escape(p).replace('\n', "<br>")))
        .collect()
}

/// Asks Communications to send an email to `to`, and keeps it in the list.
pub async fn queue(
    records: &Records,
    org: &str,
    actor: &Actor,
    (emp, to): (&RecordView, &str),
    d: Draft<'_>,
) -> ApiResult<Mail> {
    let mail = Mail {
        id: token(12),
        org_id: org.to_owned(),
        employee: emp.id.clone(),
        name: s(&emp.values, "name").to_owned(),
        to: to.to_owned(),
        kind: d.kind.to_owned(),
        subject: d.subject.to_owned(),
        text: d.keep.to_owned(),
        about: d.about.to_owned(),
        status: "queued".into(),
        by: actor.email.clone(),
        at: now(),
        ..Mail::default()
    };
    let mut attachments = Value::Null;
    if let Some((kind, record)) = d.file {
        let key = token(32);
        let file = MailFile {
            hash: token_hash(&key),
            org_id: org.to_owned(),
            kind: kind.to_owned(),
            record: record.to_owned(),
            until: DateTime::from_millis(
                DateTime::now().timestamp_millis() + FILE_DAYS * 86_400_000,
            ),
        };
        mail_files(records).insert_one(file).await?;
        attachments = json!(format!("{}/api/mail-files/{key}", portal_url("hr")));
    }
    mails(records).insert_one(&mail).await?;
    let data = json!({
        "id": mail.id, "title": mail.subject, "source": null, "changed": [],
        // The text can hold a code, and the address of a file opens it: for the mail service alone.
        "values": { "status": "queued", "channel": "email", "kind": mail.kind, "category": d.category, "email": to,
            "subject": mail.subject, "body": d.body, "attachments": attachments, "secret": true },
    });
    store::tell(records, org, "hr.mails.created", data, actor).await?;
    Ok(mail)
}

/// Communications sent one of our emails, or could not.
pub async fn on_message(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let source = ev.data["source"].as_str().unwrap_or_default();
    let Some(id) = source.strip_prefix("hr.mails:") else {
        return Ok(());
    };
    let status = match ev.data["values"]["status"].as_str().unwrap_or_default() {
        "sent" | "delivered" | "read" => "sent",
        "failed" | "skipped" | "cancelled" => "failed",
        _ => return Ok(()),
    };
    let error = ev.data["values"]["error"].as_str().unwrap_or_default();
    let error = if status == "failed" { error } else { "" };
    let mut set = doc! { "status": status, "error": error };
    if status == "sent" {
        set.insert("sentAt", now());
    }
    let find = doc! { "_id": id, "orgId": &ev.org_id, "status": { "$ne": status } };
    mails(records)
        .update_one(find, doc! { "$set": set })
        .await?;
    Ok(())
}

fn view(m: &Mail) -> Value {
    let mut v = json!(m);
    if let Some(o) = v.as_object_mut() {
        o.remove("orgId");
        let id = o.remove("_id");
        o.insert("id".into(), json!(id));
    }
    v
}

/// The emails sent last, of everyone or of one person.
pub async fn sent(records: &Records, org: &str, employee: Option<&str>) -> ApiResult<Value> {
    let mut find = doc! { "orgId": org };
    if let Some(id) = employee {
        find.insert("employee", id);
    }
    let rows: Vec<Mail> = mails(records)
        .find(find)
        .sort(doc! { "at": -1, "_id": 1 })
        .limit(SHOWN)
        .await?
        .try_collect()
        .await?;
    Ok(json!({ "items": rows.iter().map(view).collect::<Vec<_>>() }))
}

/// What HR writes itself, to one person or several.
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct MessageInput {
    /// Employee record ids.
    pub employees: Vec<String>,
    pub subject: String,
    pub message: String,
    /// To the personal address instead of the work one.
    pub personal: bool,
}

/// How many emails were handed over, and who was left out with why.
#[derive(Debug, Default, Serialize)]
pub struct Sent {
    pub queued: usize,
    pub skipped: Vec<Left>,
    pub failed: Vec<Left>,
}

#[derive(Debug, Serialize)]
pub struct Left {
    pub name: String,
    pub why: String,
}

impl Sent {
    fn skip(&mut self, name: &str, why: &str) {
        self.skipped.push(Left {
            name: name.to_owned(),
            why: why.to_owned(),
        });
    }
    /// One email that cannot be handed over does not stop the others.
    fn count(&mut self, name: &str, done: ApiResult<Mail>) {
        match done {
            Ok(_) => self.queued += 1,
            Err(e) => self.failed.push(Left {
                name: name.to_owned(),
                why: e.message,
            }),
        }
    }
}

pub async fn write(
    records: &Records,
    org: &str,
    actor: &Actor,
    i: &MessageInput,
) -> ApiResult<Sent> {
    let mut c = Check::default();
    let (subject, message) = (i.subject.trim(), i.message.trim());
    c.required("subject", subject, "A subject", 150);
    c.required("message", message, "A message", 10_000);
    if i.employees.is_empty() {
        c.fail("employees", "Choose at least one person");
    } else if i.employees.len() > PEOPLE_MAX {
        c.fail("employees", "Choose at most 200 people");
    }
    let mut people = records.all(org, "employees", &Map::new()).await?;
    people.retain(|p| i.employees.contains(&p.id));
    if people.is_empty() {
        c.fail("employees", "Choose people from the list");
    }
    c.done()?;
    let organization = org_name(&records.db, org).await?;
    let mut out = Sent::default();
    for p in &people {
        let name = s(&p.values, "name");
        let Some(to) = address_of(p, i.personal) else {
            out.skip(name, "No personal email on record");
            continue;
        };
        let fill = |text: &str| {
            text.replace("{{name}}", name)
                .replace("{{organization}}", &organization)
        };
        let (subject, text) = (fill(subject), fill(message));
        let draft = Draft {
            kind: "message",
            category: "transactional",
            subject: &subject,
            body: paragraphs(&text),
            keep: &text,
            about: "",
            file: None,
        };
        out.count(name, queue(records, org, actor, (p, to), draft).await);
    }
    Ok(out)
}

/// Which payslips of a released run to email.
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct PayslipsInput {
    /// Only these salary lines (ids); every released one without it.
    pub lines: Option<Vec<String>>,
    /// Also to those who were sent theirs before.
    pub again: bool,
}

/// The last email about each record of `about`.
async fn last_about(
    records: &Records,
    org: &str,
    about: &[&str],
) -> ApiResult<HashMap<String, Mail>> {
    let find = doc! { "orgId": org, "kind": "payslip", "about": { "$in": about } };
    let rows: Vec<Mail> = mails(records)
        .find(find)
        .sort(doc! { "at": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(rows.into_iter().map(|m| (m.about.clone(), m)).collect())
}

async fn lines_of(
    records: &Records,
    org: &str,
    run: &str,
) -> ApiResult<(RecordView, Vec<RecordView>)> {
    let run = store::live(records, org, "payroll-runs", run, "No such payroll run.").await?;
    let find = crate::routes::payroll::by_run(&run.id);
    let mut lines = records.all(org, "payroll-lines", &find).await?;
    lines.sort_by_key(|l| s(&l.values, "employeeName").to_lowercase());
    Ok((run, lines))
}

/// Emails the payslips of a released run, each to its person, as a PDF.
pub async fn email_payslips(
    records: &Records,
    org: &str,
    actor: &Actor,
    run: &str,
    i: &PayslipsInput,
) -> ApiResult<Sent> {
    let (run, lines) = lines_of(records, org, run).await?;
    if s(&run.values, "status") != "released" {
        return Err(store::conflict("Payslips go out after the run is released"));
    }
    let organization = org_name(&records.db, org).await?;
    let ids: Vec<&str> = lines.iter().map(|l| l.id.as_str()).collect();
    let before = last_about(records, org, &ids).await?;
    let month = month_name(s(&run.values, "month"));
    let mut out = Sent::default();
    for line in &lines {
        let v = &line.values;
        let name = s(v, "employeeName");
        if i.lines
            .as_ref()
            .is_some_and(|only| !only.contains(&line.id))
        {
            continue;
        }
        if !b(v, "published") {
            out.skip(name, "The payslip is not released");
            continue;
        }
        let had = before.get(&line.id).is_some_and(|m| m.status != "failed");
        if had && !i.again {
            out.skip(name, "Already sent");
            continue;
        }
        let emp = records.get(org, "employees", s(v, "employee")).await?;
        let Some((emp, to)) = emp.as_ref().and_then(|e| Some((e, address_of(e, false)?))) else {
            out.skip(name, "No email on record");
            continue;
        };
        let subject = format!("Your payslip for {month}");
        let text = format!(
            "Hello {name},\n\nYour payslip for {month} is attached. You also find it on the Employee portal.\n\n{organization}"
        );
        let draft = Draft {
            kind: "payslip",
            category: "transactional",
            subject: &subject,
            body: paragraphs(&text),
            keep: "",
            about: &line.id,
            file: Some(("payslip", &line.id)),
        };
        out.count(name, queue(records, org, actor, (emp, to), draft).await);
    }
    Ok(out)
}

/// After a release: emails the payslips when the organization's settings say so. A problem here does not undo a release.
pub async fn after_release(records: &Records, org: &str, actor: &Actor, run: &str) {
    let done = async {
        let settings = store::settings(records, org, actor).await?;
        if b(&settings.values, "emailPayslips") {
            email_payslips(records, org, actor, run, &PayslipsInput::default()).await?;
        }
        Ok::<_, ApiError>(())
    };
    if let Err(e) = done.await {
        tracing::warn!(org, run, error = %e.message, "payslips not emailed");
    }
}

/// Each line's last payslip email: line id to its state.
pub async fn payslip_state(records: &Records, org: &str, run: &str) -> ApiResult<Value> {
    let (_, lines) = lines_of(records, org, run).await?;
    let ids: Vec<&str> = lines.iter().map(|l| l.id.as_str()).collect();
    let all = last_about(records, org, &ids).await?;
    let of = |(line, m): (String, Mail)| {
        let state = json!({ "status": m.status, "error": m.error, "to": m.to, "at": m.at });
        (line, state)
    };
    Ok(json!({ "lines": all.into_iter().map(of).collect::<Map<_, _>>() }))
}

// ---- routes ----

/// The file of one email, for the mail service.
pub async fn open_file(State(st): State<AppState>, Path(key): Path<String>) -> ApiResult<Response> {
    let records = &st.records;
    let gone = || ApiError::not_found(GONE);
    let find = doc! { "_id": token_hash(&key), "until": { "$gt": DateTime::now() } };
    let f = mail_files(records).find_one(find).await?.ok_or_else(gone)?;
    let (name, mime, bytes) = if f.kind == "payslip" {
        let line = records.get(&f.org_id, "payroll-lines", &f.record).await?;
        let line = line.filter(|l| l.deleted_at.is_none() && b(&l.values, "published"));
        let (name, bytes) = payslip_of(records, &f.org_id, &line.ok_or_else(gone)?).await?;
        (name, "application/pdf".to_owned(), bytes)
    } else {
        let doc = records.get(&f.org_id, "documents", &f.record).await?;
        let doc = doc.filter(|d| d.deleted_at.is_none()).ok_or_else(gone)?;
        let id = doc
            .values
            .get("file")
            .and_then(|x| x["id"].as_str().map(str::to_owned));
        let found = files::bytes(&records.db, &f.org_id, &id.ok_or_else(gone)?).await?;
        let (meta, bytes) = found.ok_or_else(gone)?;
        (meta.name, meta.mime, bytes)
    };
    Ok(files::made(&name, &mime, bytes))
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct ListQuery {
    pub employee: Option<String>,
}

pub async fn list(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    sent(&st.records, &org, q.employee.as_deref())
        .await
        .map(Json)
}

pub async fn send(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<MessageInput>,
) -> ApiResult<Response> {
    let actor = desk_user(&st, &headers, &org).await?;
    let out = write(&st.records, &org, &actor, &input).await?;
    Ok((StatusCode::CREATED, Json(out)).into_response())
}

pub async fn payslips(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, run)): Path<(String, String)>,
    Json(input): Json<PayslipsInput>,
) -> ApiResult<Json<Sent>> {
    let actor = desk_user(&st, &headers, &org).await?;
    email_payslips(&st.records, &org, &actor, &run, &input)
        .await
        .map(Json)
}

pub async fn payslips_sent(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, run)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    payslip_state(&st.records, &org, &run).await.map(Json)
}

/// The sign-in page of the platform, where people also ask for a new password.
pub fn sign_in_url(page: &str) -> String {
    let host = &portal_engine::catalog::catalog().superadmin.host;
    format!("https://{host}{page}")
}

/// Is there a message waiting or sent since `since` about this person of this kind?
pub async fn count_since(
    records: &Records,
    org: &str,
    (employee, kind): (&str, &str),
    since: &str,
) -> ApiResult<u64> {
    let find = doc! { "orgId": org, "employee": employee, "kind": kind, "at": { "$gte": since } };
    Ok(mails(records).count_documents(find).await?)
}
