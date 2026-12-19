//! Sign-in and portal access of the people on record. Accounts belong to Admin, and HR never changes one: it asks.
//! Every request goes into Admin's approvals (`hr.approval-requests.asked`, type `access`) with what is wanted in
//! `access: { action, email, name, role, portals }`, and what came of it as `admin.approvals.updated`: the decision
//! first, then how the change itself went (`accessStatus`, `accessAnswer`). Who really has access is read from the
//! membership that every portal knows, so this page shows what is, not what was asked for (`_access_asks`). Someone
//! blocked or removed is in no membership: Admin's profiles say so (`_past_accounts`).

use crate::mails::{self, Draft, paragraphs, sign_in_url};
use crate::routes::{desk_user, not_own};
use crate::rules::input::{AccountInput, Check};
use crate::rules::now;
use crate::rules::payroll::NOTE_MAX;
use crate::store::{self, Entry, conflict, opt, s};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::mail::button;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::seal::token;
use portal_engine::tenancy::{Member, members, org_name};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const STORE: &str = "_access_asks";
const PAST: &str = "_past_accounts";
/// Admin answered a request, or did what it approved.
pub const ANSWERED: &str = "admin.approvals.updated";
/// What Admin keeps about everyone who is or was a member.
pub const PROFILES: &str = "admin.member-profiles.";
const MAILS_AN_HOUR: u64 = 5;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Ask {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    employee: String,
    email: String,
    action: String,
    role: String,
    portals: Vec<String>,
    note: String,
    /// asked, approved, declined or closed
    status: String,
    by: String,
    at: String,
    answer: String,
    answered_by: String,
    answered_at: String,
    /// The day it should happen; empty for at once.
    due: String,
    /// What became of an approved change: planned, asked (of the DashApp team), done, refused or cancelled.
    access_status: String,
    access_answer: String,
    access_at: String,
}

/// An account that opens nothing today, with what it opened before.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Past {
    /// `<org>.<profile id>`
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    email: String,
    /// suspended or left
    status: String,
    role: String,
    portals: Vec<String>,
}

/// What can be asked, and how the request and the history call it.
const ACTIONS: [(&str, &str); 5] = [
    ("invite", "Create an account"),
    ("access", "Change the portals"),
    ("suspend", "Block sign-in"),
    ("restore", "Allow sign-in again"),
    ("remove", "Remove the account"),
];

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AskInput {
    pub action: String,
    /// member or admin
    pub role: String,
    pub portals: Vec<String>,
    pub note: String,
}

impl AskInput {
    pub fn new(action: &str, account: &AccountInput) -> Self {
        Self {
            action: action.to_owned(),
            role: account.role.clone(),
            portals: account.portals.clone(),
            note: String::new(),
        }
    }
}

fn asks(records: &Records) -> Collection<Ask> {
    records.db.collection(STORE)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let index = IndexModel::builder()
        .keys(doc! { "orgId": 1, "employee": 1, "at": -1 })
        .build();
    asks(records).create_index(index).await?;
    let of_person = IndexModel::builder()
        .keys(doc! { "orgId": 1, "email": 1 })
        .build();
    past(records).create_index(of_person).await.map(|_| ())
}

fn past(records: &Records) -> Collection<Past> {
    records.db.collection(PAST)
}

/// The account of someone who is no member now.
async fn past_of(records: &Records, org: &str, email: &str) -> ApiResult<Option<Past>> {
    let find = doc! { "orgId": org, "email": email.to_lowercase() };
    Ok(past(records).find_one(find).await?)
}

/// Admin's profile of someone changed: blocked and removed people are remembered, members are not.
pub async fn on_profile(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let id = ev.data["id"].as_str().unwrap_or_default();
    if id.is_empty() || ev.source != "admin" {
        return Ok(());
    }
    let v = &ev.data["values"];
    let text = |key: &str| v[key].as_str().unwrap_or_default().to_owned();
    let portals = v["heldPortals"].as_array().into_iter().flatten();
    let it = Past {
        id: format!("{}.{id}", ev.org_id),
        org_id: ev.org_id.clone(),
        email: text("email").to_lowercase(),
        status: text("status"),
        role: text("heldRole"),
        portals: portals
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    };
    let one = doc! { "_id": &it.id };
    let gone = matches!(it.status.as_str(), "suspended" | "left");
    if gone && !ev.kind.ends_with(".deleted") {
        past(records).replace_one(one, &it).upsert(true).await?;
    } else {
        past(records).delete_one(one).await?;
    }
    Ok(())
}

async fn member_of(records: &Records, org: &str, email: &str) -> ApiResult<Option<Member>> {
    let all = members(&records.db, org).await?;
    Ok(all
        .into_iter()
        .find(|m| m.email.eq_ignore_ascii_case(email)))
}

async fn asked_for(records: &Records, org: &str, employee: &str) -> ApiResult<Vec<Ask>> {
    Ok(asks(records)
        .find(doc! { "orgId": org, "employee": employee })
        .sort(doc! { "at": -1, "_id": 1 })
        .limit(20)
        .await?
        .try_collect()
        .await?)
}

/// What someone can open today, what was asked for them, and what can be asked.
pub async fn state(records: &Records, org: &str, emp: &RecordView) -> ApiResult<Value> {
    let email = s(&emp.values, "email");
    let member = member_of(records, org, email).await?;
    let blocked = member.is_none() && is_blocked(past_of(records, org, email).await?.as_ref());
    let rows: Vec<Value> = asked_for(records, org, &emp.id)
        .await?
        .iter()
        .map(|a| {
            json!({ "id": a.id, "action": a.action, "role": a.role, "portals": a.portals, "note": a.note, "status": a.status,
                "by": a.by, "at": a.at, "answer": a.answer, "answeredBy": a.answered_by, "answeredAt": a.answered_at,
                "due": a.due, "accessStatus": a.access_status, "accessAnswer": a.access_answer, "accessAt": a.access_at })
        })
        .collect();
    let apps: Vec<Value> = catalog()
        .apps
        .iter()
        .map(|a| json!({ "value": a.id, "label": a.name }))
        .collect();
    Ok(json!({
        "member": member, "blocked": blocked, "requests": rows, "portals": apps,
        "admin": format!("{}/", portal_engine::config::portal_url("admin")),
    }))
}

fn is_blocked(past: Option<&Past>) -> bool {
    past.is_some_and(|p| p.status == "suspended")
}

/// Checks what is asked against what they have now.
fn check(i: &AskInput, member: Option<&Member>, blocked: bool, c: &mut Check) {
    if !ACTIONS.iter().any(|(id, _)| *id == i.action) {
        c.fail("action", "Choose what Admin should do");
        return;
    }
    match (i.action.as_str(), member) {
        ("invite", Some(_)) => c.fail("action", "They already have an account"),
        ("restore", Some(_)) => c.fail("action", "They can sign in already"),
        ("restore", None) if blocked => {}
        (_, None) if blocked => c.fail(
            "action",
            "Their sign-in is blocked. Ask to allow it again first",
        ),
        ("invite", None) | (_, Some(_)) => {}
        (_, None) => c.fail("action", "They have no account in this organization"),
    }
    if member.is_some_and(|m| m.role == "owner") {
        c.fail("action", "An owner's account is changed by the owners only");
    }
    if matches!(i.action.as_str(), "invite" | "access") {
        c.one_of("role", &i.role, &["member", "admin"], "Choose a role");
        if i.portals.is_empty() {
            c.fail("portals", "Choose at least one portal");
        } else if i.portals.iter().any(|p| catalog().app(p).is_none()) {
            c.fail("portals", "Choose portals from the list");
        }
    }
    c.max("note", &i.note, NOTE_MAX);
}

/// Asks Admin to change someone's access. `due`: the day it should happen.
pub async fn ask(
    records: &Records,
    org: &str,
    actor: &Actor,
    (emp, due): (&RecordView, Option<&str>),
    i: &AskInput,
) -> ApiResult<()> {
    let (name, email) = (s(&emp.values, "name"), s(&emp.values, "email"));
    let member = member_of(records, org, email).await?;
    let blocked = is_blocked(past_of(records, org, email).await?.as_ref());
    let mut c = Check::default();
    check(i, member.as_ref(), blocked, &mut c);
    c.done()?;
    let before = asked_for(records, org, &emp.id).await?;
    if before.iter().any(|a| a.status == "asked") {
        return Err(conflict("Admin has not answered the last request yet"));
    }
    let wide = matches!(i.action.as_str(), "invite" | "access");
    let label = ACTIONS
        .iter()
        .find(|(id, _)| *id == i.action)
        .map_or("", |(_, l)| l);
    let it = Ask {
        id: token(12),
        org_id: org.to_owned(),
        employee: emp.id.clone(),
        email: email.to_owned(),
        action: i.action.clone(),
        role: if wide { i.role.clone() } else { String::new() },
        portals: if wide { i.portals.clone() } else { Vec::new() },
        note: i.note.trim().to_owned(),
        status: "asked".into(),
        by: actor.email.clone(),
        at: now(),
        due: due.unwrap_or_default().to_owned(),
        ..Ask::default()
    };
    asks(records).insert_one(&it).await?;
    let named = |id: &String| {
        catalog()
            .app(id)
            .map_or_else(|| id.clone(), |a| a.name.clone())
    };
    let portals = it.portals.iter().map(named).collect::<Vec<_>>().join(", ");
    let mut details = vec![format!("{label}: {email}")];
    if wide {
        details.push(format!("Role: {}. Portals: {portals}", it.role));
    }
    if let Some(day) = due {
        details.push(format!("On {day}"));
    }
    if !it.note.is_empty() {
        details.push(it.note.clone());
    }
    let data = json!({
        "ref": it.id, "type": "access", "title": format!("{label} for {name}"), "requestedBy": actor.email,
        "summary": details[0], "details": details.join("\n"), "subjectName": name, "subjectEmail": email,
        "dueDate": due, "link": format!("/o/{org}/people?employee={}", emp.id),
        "access": { "action": it.action, "email": email, "name": name, "role": it.role, "portals": it.portals },
    });
    store::tell(records, org, "hr.approval-requests.asked", data, actor).await?;
    let entry = Entry {
        kind: "access-asked",
        summary: &format!("Asked Admin: {}", label.to_lowercase()),
        effective: due,
        reason: None,
        note: None,
    };
    entry.write(records, org, &emp.id, &[], actor).await?;
    Ok(())
}

/// Takes back what `only` finds among the requests that Admin has not answered, or approved for a later day: they are
/// no longer needed. Whether there was one.
pub async fn take_back(
    records: &Records,
    org: &str,
    actor: &Actor,
    (employee, only): (&str, Document),
) -> ApiResult<bool> {
    let mut open = doc! { "orgId": org, "employee": employee, "$or": [
        { "status": "asked" }, { "status": "approved", "accessStatus": "planned" },
    ] };
    open.extend(only);
    let set =
        doc! { "$set": { "status": "closed", "answeredBy": &actor.email, "answeredAt": now() } };
    let mut any = false;
    while let Some(a) = asks(records)
        .find_one_and_update(open.clone(), set.clone())
        .await?
    {
        let data = json!({ "ref": a.id });
        store::tell(records, org, "hr.approval-requests.closed", data, actor).await?;
        any = true;
    }
    Ok(any)
}

/// The removal that was asked for someone's last day: they stay, come back, or leave on another day.
pub async fn keep_account(
    records: &Records,
    org: &str,
    actor: &Actor,
    employee: &str,
) -> ApiResult<()> {
    take_back(records, org, actor, (employee, doc! { "action": "remove" }))
        .await
        .map(|_| ())
}

/// Something that happens next to a hire, an exit or a rehire: it must not undo them.
pub async fn ask_beside(
    records: &Records,
    org: &str,
    actor: &Actor,
    (emp, due): (&RecordView, Option<&str>),
    i: &AskInput,
) -> Value {
    match ask(records, org, actor, (emp, due), i).await {
        Ok(()) => json!({ "asked": true }),
        Err(e) => {
            let fields = e.extra.as_ref().and_then(|(_, f)| f.as_object());
            let why = fields.and_then(|f| f.values().find_map(Value::as_str));
            json!({ "asked": false, "why": why.unwrap_or(&e.message) })
        }
    }
}

/// What to ask for someone who comes back: to unblock their account, or for a new one that opens what it opened before.
/// Nothing when they never lost it.
pub async fn back_again(
    records: &Records,
    org: &str,
    emp: &RecordView,
) -> ApiResult<Option<AskInput>> {
    let email = s(&emp.values, "email");
    if member_of(records, org, email).await?.is_some() {
        return Ok(None);
    }
    let past = past_of(records, org, email).await?;
    if is_blocked(past.as_ref()) {
        return Ok(Some(AskInput::new("restore", &AccountInput::default())));
    }
    let before = asked_for(records, org, &emp.id).await?;
    let had = past.map(|p| (p.role, p.portals)).into_iter();
    let had = had.chain(before.into_iter().map(|a| (a.role, a.portals)));
    let had = had.map(|(role, mut portals)| {
        portals.retain(|p| catalog().app(p).is_some());
        // Owners are made by owners only.
        let role = if role == "member" { "member" } else { "admin" }.to_owned();
        AccountInput { role, portals }
    });
    let account = match had.into_iter().find(|a| !a.portals.is_empty()) {
        Some(a) => a,
        None => AccountInput {
            role: "member".into(),
            portals: usual_portals(records, org, s(&emp.values, "department")).await?,
        },
    };
    Ok(Some(AskInput::new("invite", &account)))
}

/// Admin's answer to a request from here, and later how the change itself went.
pub async fn on_answer(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let source = ev.data["source"].as_str().unwrap_or_default();
    let Some(id) = source.strip_prefix("hr:") else {
        return Ok(());
    };
    let v = &ev.data["values"];
    let text = |key: &str| v[key].as_str().unwrap_or_default().to_owned();
    let became = text("accessStatus");
    if !became.is_empty() {
        // Also on one that was taken back here too late: what happened is what counts.
        let set = doc! { "accessStatus": became, "accessAnswer": text("accessAnswer"), "accessAt": now() };
        let one = doc! { "_id": id, "orgId": &ev.org_id };
        asks(records).update_one(one, doc! { "$set": set }).await?;
    }
    let status = match v["status"].as_str().unwrap_or_default() {
        "approved" => "approved",
        "denied" => "declined",
        "withdrawn" => "closed",
        _ => return Ok(()),
    };
    let set = doc! { "status": status, "answer": text("reviewNotes"), "answeredBy": text("reviewedBy"), "answeredAt": now() };
    asks(records)
        .update_one(
            doc! { "_id": id, "orgId": &ev.org_id, "status": "asked" },
            doc! { "$set": set },
        )
        .await?;
    Ok(())
}

/// Emails someone how to sign in, with the page where they choose a new password. HR never sees or sets one.
pub async fn mail_sign_in(
    records: &Records,
    org: &str,
    actor: &Actor,
    emp: &RecordView,
) -> ApiResult<Value> {
    let v = &emp.values;
    let (name, email) = (s(v, "name"), s(v, "email"));
    if s(v, "status") == "exited" {
        return Err(conflict("They no longer work here"));
    }
    if member_of(records, org, email).await?.is_none() {
        return Err(conflict(
            "They have no account that opens now. Ask Admin for it first",
        ));
    }
    let hour_ago = mongodb::bson::DateTime::from_millis(
        mongodb::bson::DateTime::now().timestamp_millis() - 3_600_000,
    );
    let hour_ago = hour_ago.try_to_rfc3339_string().unwrap_or_default();
    let sent = mails::count_since(records, org, (&emp.id, "access"), &hour_ago).await?;
    if sent >= MAILS_AN_HOUR {
        return Err(ApiError::new(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "Five of these were sent in the last hour. Try again later.",
        ));
    }
    let organization = org_name(&records.db, org).await?;
    let text = format!(
        "Hello {name},\n\nYou sign in to {organization} with {email}. To choose a new password, open the page below and enter this address: you get a link that works once."
    );
    let after = format!("Know your password? Sign in at {}", sign_in_url("/"));
    let body = [
        paragraphs(&text),
        button("Choose a new password", &sign_in_url("/forgot-password")),
        paragraphs(&after),
    ]
    .concat();
    let draft = Draft {
        kind: "access",
        category: "authentication",
        subject: &format!("How to sign in to {organization}"),
        body,
        keep: "",
        about: "",
        file: None,
    };
    let mail = mails::queue(records, org, actor, (emp, email), draft).await?;
    let entry = Entry {
        kind: "access-asked",
        summary: "Sign-in help was emailed",
        effective: None,
        reason: None,
        note: None,
    };
    entry.write(records, org, &emp.id, &[], actor).await?;
    Ok(json!({ "to": mail.to }))
}

/// The portals someone in a new job usually gets: what most people of the department have.
pub async fn usual_portals(
    records: &Records,
    org: &str,
    department: &str,
) -> ApiResult<Vec<String>> {
    let people = records
        .all(org, "employees", &serde_json::Map::new())
        .await?;
    let mates: Vec<&str> = people
        .iter()
        .filter(|p| !department.is_empty() && s(&p.values, "department") == department)
        .filter_map(|p| opt(&p.values, "email"))
        .collect();
    let all = members(&records.db, org).await?;
    let near: Vec<&Member> = all
        .iter()
        .filter(|m| mates.iter().any(|e| m.email.eq_ignore_ascii_case(e)))
        .collect();
    let half =
        |id: &&String| near.iter().filter(|m| m.portals.contains(id)).count() * 2 > near.len();
    let ids = catalog().ids();
    let mut usual: Vec<String> = ids.iter().filter(half).cloned().collect();
    if usual.is_empty() {
        usual.push("employee".into());
    }
    Ok(usual)
}

// ---- routes ----

pub async fn read(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    let emp = store::employee(&st.records, &org, &id).await?;
    state(&st.records, &org, &emp).await.map(Json)
}

pub async fn send(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(i): Json<AskInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let emp = store::employee(&st.records, &org, &id).await?;
    let email = s(&emp.values, "email");
    not_own(&st, &org, &actor, email, "change your own access").await?;
    ask(&st.records, &org, &actor, (&emp, None), &i).await?;
    state(&st.records, &org, &emp).await.map(Json)
}

pub async fn withdraw(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<WhichQuery>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let emp = store::employee(&st.records, &org, &id).await?;
    let only = match q.request.as_str() {
        "" => doc! {},
        one => doc! { "_id": one },
    };
    if !take_back(&st.records, &org, &actor, (&id, only)).await? {
        return Err(conflict("There is no open request"));
    }
    state(&st.records, &org, &emp).await.map(Json)
}

pub async fn sign_in_mail(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let emp = store::employee(&st.records, &org, &id).await?;
    mail_sign_in(&st.records, &org, &actor, &emp)
        .await
        .map(Json)
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct WhichQuery {
    /// One request; all that can be taken back when left out.
    pub request: String,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct UsualQuery {
    pub department: String,
}

/// What the hire form offers: every portal, the usual ones, and the members nobody has a record of.
pub async fn offered(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<UsualQuery>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    let records = &st.records;
    let people = records
        .all(&org, "employees", &serde_json::Map::new())
        .await?;
    let on_record = |m: &Member| {
        people
            .iter()
            .any(|p| s(&p.values, "email").eq_ignore_ascii_case(&m.email))
    };
    let free: Vec<Member> = members(&records.db, &org)
        .await?
        .into_iter()
        .filter(|m| !on_record(m))
        .collect();
    let apps: Vec<Value> = catalog()
        .apps
        .iter()
        .map(|a| json!({ "value": a.id, "label": a.name }))
        .collect();
    Ok(Json(json!({
        "portals": apps, "usual": usual_portals(records, &org, q.department.trim()).await?, "members": free,
    })))
}
