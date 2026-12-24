//! The legal team's own work: templates with variables, requests from the rest of the business, and the clock that
//! reminds people of obligations, filings, contracts about to end and signatures still owed.

use crate::compliance;
use crate::html::is_html;
use crate::mail::{Letter, org_name};
use crate::routes::{
    count, create_numbered, field_error, find, new_contract, new_document, page_url, save,
    tell_arrived, viewer, wording,
};
use crate::rules::{self, ContractInput, DocumentInput, text};
use crate::settings::{self, Settings};
use crate::signing;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{post, put};
use axum::{Json, Router};
use portal_engine::calendar::{day_number, days_in_month, parse_month, shift_month};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mail::escape;
use portal_engine::mcp::schemars;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::schedule::{self, Schedule};
use portal_engine::values::{FieldErrors, is_date};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::time::Duration;

/// Who the reminders are written by.
const CLOCK: &str = "reminders@legal";
const TEMPLATES: &str = "templates";
pub const ASKS: &str = "legal-requests";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/legal/templates", post(create_template))
        .route("/o/{org}/legal/templates/{id}", put(edit_template))
        .route("/o/{org}/legal/templates/{id}/use", post(use_route))
        .route("/o/{org}/legal/requests", post(create_request))
        .route("/o/{org}/legal/requests/{id}", put(edit_request))
}

fn part(r: &RecordView, key: &str) -> String {
    text(&r.values, key).unwrap_or_default()
}

fn trimmed(v: Option<&String>) -> String {
    v.map(|s| s.trim().to_owned()).unwrap_or_default()
}

// ---- Templates ----

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase", default)]
pub struct TemplateInput {
    pub title: String,
    /// document or contract.
    pub makes: String,
    pub document_type: Option<String>,
    pub category: Option<String>,
    pub contract_type: Option<String>,
    pub description: Option<String>,
    /// The wording. {{Names in double braces}} are asked for when the template is used; {{today}} and
    /// {{organization}} fill themselves.
    pub content: String,
    pub active: Option<bool>,
    pub version: Option<i64>,
}

/// Names the portal fills by itself.
const OWN_NAMES: [&str; 2] = ["today", "organization"];

/// Every variable of a wording, once each in order, or the first one written wrong.
fn variables(content: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for piece in content.split("{{").skip(1) {
        let name = piece.split_once("}}").map(|(n, _)| n.trim());
        let ok = name.filter(|n| {
            !n.is_empty()
                && n.chars().count() <= 60
                && n.chars().all(|c| c.is_alphanumeric() || " _-.".contains(c))
        });
        let Some(n) = ok else {
            let shown: String = piece.chars().take(30).collect();
            return Err(format!(
                "Write a variable as {{{{Customer name}}}}, with letters, numbers and spaces only (near “{shown}”)"
            ));
        };
        if !out.iter().any(|o| o.eq_ignore_ascii_case(n)) {
            out.push(n.to_owned());
        }
    }
    Ok(out)
}

fn check_template(
    input: &TemplateInput,
    categories: &rules::Choices,
    types: &rules::Choices,
) -> Result<Map<String, Value>, FieldErrors> {
    let mut e = FieldErrors::new();
    let title = input.title.trim();
    if title.is_empty() || title.chars().count() > 200 {
        e.insert(
            "title".into(),
            "Enter a name of at most 200 characters".into(),
        );
    }
    let kind = trimmed(input.document_type.as_ref());
    let makes = input.makes.trim();
    if !["document", "contract"].contains(&makes) {
        e.insert("makes".into(), "Choose a document or a contract".into());
    } else if makes == "document" && kind.is_empty() {
        e.insert("documentType".into(), "Document type is required".into());
    }
    if input.content.trim().is_empty() {
        e.insert("content".into(), "Write the wording".into());
    } else if let Err(m) = variables(&input.content) {
        e.insert("content".into(), m);
    }
    let mut out = Map::from_iter([
        ("title".into(), json!(title)),
        ("makes".into(), json!(makes)),
        ("documentType".into(), json!(kind)),
        (
            "description".into(),
            json!(trimmed(input.description.as_ref())),
        ),
        ("content".into(), json!(input.content)),
        ("active".into(), json!(input.active.unwrap_or(true))),
    ]);
    for (key, value, choices) in [
        ("category", &input.category, categories),
        ("contractType", &input.contract_type, types),
    ] {
        let v = trimmed(value.as_ref());
        if v.is_empty() {
            out.insert(key.into(), Value::Null);
        } else if choices.iter().any(|(c, _)| *c == v) {
            out.insert(key.into(), json!(v));
        } else {
            e.insert(key.into(), "Choose one from the list".into());
        }
    }
    if e.is_empty() { Ok(out) } else { Err(e) }
}

/// Makes a template, or saves over the one with `id`.
pub async fn save_template(
    records: &Records,
    org: &str,
    by: &str,
    id: Option<&str>,
    input: &TemplateInput,
) -> ApiResult<RecordView> {
    let values = check_template(
        input,
        &records.choices(org, "documents", "category"),
        &records.choices(org, "contracts", "type"),
    )
    .map_err(ApiError::invalid)?;
    match id {
        Some(id) => {
            let current = find(records, org, TEMPLATES, id).await?;
            let version = input.version;
            save(records, org, TEMPLATES, &current, values, version, by).await
        }
        None => {
            let actor = Actor::person(by);
            records.create(org, TEMPLATES, &values, None, &actor).await
        }
    }
}

async fn create_template(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<TemplateInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let by = viewer(&state, &headers, &org).await?;
    let made = save_template(&state.records, &org, &by, None, &input).await?;
    Ok((StatusCode::CREATED, Json(made.json())))
}

async fn edit_template(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<TemplateInput>,
) -> ApiResult<Json<Value>> {
    let by = viewer(&state, &headers, &org).await?;
    let saved = save_template(&state.records, &org, &by, Some(&id), &input).await?;
    Ok(Json(saved.json()))
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct UseInput {
    /// The new record's title; the template's name when left out.
    pub title: Option<String>,
    /// What each variable becomes, by its name in the template.
    pub values: HashMap<String, String>,
    /// A contract's other side.
    pub counterparty: Option<String>,
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// "2026-12-09" as it is written in an agreement: "9 December 2026".
fn written_date(day: &str) -> String {
    let parts: Vec<&str> = day.split('-').collect();
    let month = parts.get(1).and_then(|m| m.parse::<usize>().ok());
    match (parts.as_slice(), month.and_then(|m| MONTHS.get(m - 1))) {
        ([year, _, d], Some(name)) => format!("{} {name} {year}", d.trim_start_matches('0')),
        _ => day.to_owned(),
    }
}

/// Puts the values in place of the variables; the names still missing when some are.
fn fill(content: &str, values: &HashMap<String, String>) -> Result<String, FieldErrors> {
    let rich = is_html(content);
    let mut missing = FieldErrors::new();
    let mut pieces = content.split("{{");
    let mut out = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        let (name, rest) = piece.split_once("}}").unwrap_or((piece, ""));
        let name = name.trim();
        let value = values
            .iter()
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim())
            .unwrap_or_default();
        if value.is_empty() {
            missing.insert(format!("values.{name}"), format!("Fill in {name}"));
        } else if rich {
            out += &escape(value).replace('\n', "<br>");
        } else {
            out += value;
        }
        out += rest;
    }
    if missing.is_empty() {
        Ok(out)
    } else {
        Err(missing)
    }
}

/// Starts a document or contract from a template.
pub async fn use_template(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    input: &UseInput,
) -> ApiResult<Value> {
    let template = find(records, org, TEMPLATES, id).await?;
    let mut values = input.values.clone();
    values.retain(|k, _| !OWN_NAMES.contains(&k.trim().to_lowercase().as_str()));
    values.insert("today".into(), written_date(&rules::now_rfc3339()[..10]));
    values.insert("organization".into(), org_name(records, org).await?);
    let content = fill(wording(&template.values), &values).map_err(ApiError::invalid)?;
    let title = input
        .title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .or_else(|| text(&template.values, "title"));
    let makes = part(&template, "makes");
    let made = if makes == "contract" {
        let contract = ContractInput {
            title,
            counterparty: input.counterparty.clone(),
            kind: text(&template.values, "contractType"),
            content: Some(content),
            owner: Some(by.to_owned()),
            owner_email: Some(by.to_owned()),
            ..ContractInput::default()
        };
        new_contract(records, org, by, &contract).await?
    } else {
        let document = DocumentInput {
            title,
            category: text(&template.values, "category"),
            document_type: text(&template.values, "documentType"),
            content: Some(content),
            ..DocumentInput::default()
        };
        new_document(records, org, by, &document).await?
    };
    let used = count(&template.values, "used") + 1;
    let set = Map::from_iter([("used".to_owned(), json!(used))]);
    // Two people using it at once: the count is a hint, the records are what matters.
    let _ = save(records, org, TEMPLATES, &template, set, None, by).await;
    Ok(json!({ "makes": makes, "record": made.json() }))
}

async fn use_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<UseInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let by = viewer(&state, &headers, &org).await?;
    let made = use_template(&state.records, &org, &by, &id, &input).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

/// A template's variables as the MCP tool answers them.
pub async fn template_variables(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let template = find(records, org, TEMPLATES, id).await?;
    let asked: Vec<String> = variables(wording(&template.values))
        .unwrap_or_default()
        .into_iter()
        .filter(|n| !OWN_NAMES.contains(&n.to_lowercase().as_str()))
        .collect();
    Ok(json!({ "template": template.json(), "variables": asked }))
}

// ---- Requests to legal ----

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase", default)]
pub struct RequestInput {
    pub subject: String,
    /// A value of the organization's list of request kinds.
    pub kind: String,
    /// Who asks; the person logging it when left out.
    pub name: String,
    pub email: String,
    pub department: String,
    /// low, normal, high or urgent.
    pub priority: String,
    /// A date, `YYYY-MM-DD`.
    pub needed_by: String,
    pub description: String,
}

const PRIORITIES: [&str; 4] = ["low", "normal", "high", "urgent"];

fn check_request(input: &RequestInput, kinds: &rules::Choices) -> ApiResult<Map<String, Value>> {
    let mut e = FieldErrors::new();
    let email = input.email.trim().to_lowercase();
    for (key, value, most, message) in [
        (
            "subject",
            &input.subject,
            200,
            "Say what you need in a line",
        ),
        (
            "description",
            &input.description,
            5000,
            "Tell us more about it",
        ),
        ("name", &input.name, 120, "Enter your name"),
    ] {
        let n = value.trim().chars().count();
        if n == 0 {
            e.insert(key.into(), message.into());
        } else if n > most {
            e.insert(key.into(), format!("Keep it under {most} characters"));
        }
    }
    if !rules::is_grievance_email(&email) {
        e.insert("email".into(), "Enter a valid email address".into());
    }
    if !kinds.iter().any(|(k, _)| *k == input.kind) {
        e.insert("kind".into(), "Choose what you need".into());
    }
    let priority = if input.priority.is_empty() {
        "normal"
    } else {
        input.priority.as_str()
    };
    if !PRIORITIES.contains(&priority) {
        e.insert("priority".into(), "Unknown priority".into());
    }
    let needed_by = input.needed_by.trim();
    if !needed_by.is_empty() && !is_date(needed_by) {
        e.insert("neededBy".into(), "Invalid date".into());
    }
    if !e.is_empty() {
        return Err(ApiError::invalid(e));
    }
    Ok(Map::from_iter([
        ("subject".into(), json!(input.subject.trim())),
        ("kind".into(), json!(input.kind)),
        ("name".into(), json!(input.name.trim())),
        ("email".into(), json!(email)),
        ("department".into(), json!(input.department.trim())),
        ("priority".into(), json!(priority)),
        (
            "neededBy".into(),
            if needed_by.is_empty() {
                Value::Null
            } else {
                json!(needed_by)
            },
        ),
        ("description".into(), json!(input.description.trim())),
        ("status".into(), json!("new")),
    ]))
}

/// Logs a request, confirms it to whoever asked and alerts the team. `via` is `portal` or `website`.
pub async fn new_request(
    records: &Records,
    org: &str,
    by: &str,
    input: &RequestInput,
    via: &str,
) -> ApiResult<RecordView> {
    let mut values = check_request(input, &records.choices(org, ASKS, "kind"))?;
    values.insert("raisedVia".into(), json!(via));
    let r = create_numbered(records, org, ASKS, values, by).await?;
    tell_arrived(records, org, by, ASKS, &r).await?;
    Ok(r)
}

/// [`new_request`] by a person of the team: they ask for themselves unless they name someone.
pub async fn own_request(
    records: &Records,
    org: &str,
    by: &str,
    mut input: RequestInput,
) -> ApiResult<RecordView> {
    if input.email.trim().is_empty() {
        by.clone_into(&mut input.email);
        if input.name.trim().is_empty() {
            input.name = records.staff().name_of(by).await?;
        }
    }
    new_request(records, org, by, &input, "portal").await
}

async fn create_request(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<RequestInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let by = viewer(&state, &headers, &org).await?;
    let r = own_request(&state.records, &org, &by, input).await?;
    Ok((StatusCode::CREATED, Json(r.json())))
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase", default)]
pub struct RequestChange {
    /// new, in-progress, waiting, done or declined.
    pub status: Option<String>,
    /// The email address of who handles it; blank for nobody.
    pub assignee: Option<String>,
    /// What the person who asked will read.
    pub answer: Option<String>,
    pub priority: Option<String>,
    /// The id of the contract this is about.
    pub contract: Option<String>,
    /// The id of the document this is about.
    pub document: Option<String>,
    pub version: Option<i64>,
}

/// Moves a request along. Whoever asked is emailed when its status or answer changes, and a new handler when it
/// becomes theirs.
pub async fn change_request(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    input: &RequestChange,
) -> ApiResult<RecordView> {
    let current = find(records, org, ASKS, id).await?;
    let mut set = Map::new();
    for (key, value) in [
        ("status", &input.status),
        ("assignee", &input.assignee),
        ("answer", &input.answer),
        ("priority", &input.priority),
        ("contract", &input.contract),
        ("document", &input.document),
    ] {
        if let Some(v) = value {
            let v = v.trim();
            let v = if v.is_empty() { Value::Null } else { json!(v) };
            set.insert(key.to_owned(), v);
        }
    }
    let mut after = current.values.clone();
    after.extend(set.clone());
    let status = text(&after, "status").unwrap_or_default();
    if status == "declined" && text(&after, "answer").is_none() {
        return Err(field_error("answer", "Say why the request is declined"));
    }
    if let Some(a) = text(&set, "assignee")
        && !records.staff().is_staff(org, &a).await?
    {
        return Err(field_error(
            "assignee",
            "Choose someone of your organization",
        ));
    }
    let over = matches!(status.as_str(), "done" | "declined");
    let closed = text(&current.values, "closedAt").unwrap_or_else(rules::now_rfc3339);
    set.insert(
        "closedAt".into(),
        if over { json!(closed) } else { Value::Null },
    );
    let saved = save(records, org, ASKS, &current, set, input.version, by).await?;
    let changed = |key: &str| text(&saved.values, key) != text(&current.values, key);
    let (number, subject) = (part(&saved, "requestNo"), part(&saved, "subject"));
    if changed("status") || (changed("answer") && !part(&saved, "answer").is_empty()) {
        let news = match status.as_str() {
            "new" => "is in our queue",
            "in-progress" => "is being worked on",
            "waiting" => "needs something from you",
            "done" => "is done",
            _ => "was declined",
        };
        Letter {
            kind: "request",
            subject: format!("Your request {number} {news}"),
            name: part(&saved, "name"),
            lines: vec![format!("Your request “{subject}” {news}.")],
            quote: part(&saved, "answer"),
            facts: vec![
                ("Reference", number.clone()),
                ("Handled by", part(&saved, "assignee")),
            ],
            ..Letter::default()
        }
        .send(records, org, &part(&saved, "email"), &[], by)
        .await?;
    }
    let assignee = part(&saved, "assignee");
    if changed("assignee") && !assignee.is_empty() && assignee != by {
        Letter {
            kind: "alert",
            subject: format!("Request {number} is yours: {subject}"),
            lines: vec![format!("{by} gave you this request.")],
            quote: part(&saved, "description"),
            button: Some(("Open it", page_url(org, "requests"))),
            facts: vec![("Needed by", part(&saved, "neededBy"))],
            ..Letter::default()
        }
        .send(records, org, &assignee, &[], by)
        .await?;
    }
    Ok(saved)
}

async fn edit_request(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<RequestChange>,
) -> ApiResult<Json<Value>> {
    let by = viewer(&state, &headers, &org).await?;
    let saved = change_request(&state.records, &org, &by, &id, &input).await?;
    Ok(Json(saved.json()))
}

// ---- The clock ----

pub fn schedule() -> Schedule {
    Schedule::every(
        "legal-reminders",
        Duration::from_secs(3600),
        |records| async move {
            let mut problem = Ok(());
            for org in schedule::orgs(&records).await? {
                if let Err(e) = sweep(&records, &org, &rules::now_rfc3339()).await {
                    problem = Err(format!("{org}: {}", e.message));
                }
            }
            problem
        },
    )
}

/// The day `months` after `day`, on the same day of the month or the last one it has.
fn months_later(day: &str, months: i64) -> String {
    let (month, date) = day.split_at(7);
    let next = shift_month(month, months);
    let last = parse_month(&next).map_or(28, |(y, m)| days_in_month(y, m));
    let date = date.trim_start_matches('-').parse::<u32>().unwrap_or(1);
    format!("{next}-{:02}", date.min(last))
}

fn months_of(frequency: &str) -> Option<i64> {
    match frequency {
        "monthly" => Some(1),
        "quarterly" => Some(3),
        "half-yearly" => Some(6),
        "yearly" => Some(12),
        _ => None,
    }
}

/// Days from `today` to `day`; negative once it passed.
fn days_left(today: &str, day: &str) -> Option<i64> {
    Some(day_number(day)? - day_number(today)?)
}

/// One pass over an organization: everything due is said once, whatever the number of passes.
pub async fn sweep(records: &Records, org: &str, now: &str) -> ApiResult<()> {
    let chosen = settings::read(records, org).await?;
    let today = &now[..10];
    for (module, title) in [("obligations", "title"), ("compliance", "task")] {
        for task in records.all(org, module, &Map::new()).await? {
            let done = part(&task, "status") == "done";
            if matches!(part(&task, "status").as_str(), "pending" | "in-progress") {
                remind_task(records, org, &chosen, module, title, &task, today).await?;
            } else if done && task.values.get("nextMade") != Some(&json!(true)) {
                next_task(records, org, module, &task).await?;
            }
        }
    }
    let active = Map::from_iter([("status".to_owned(), json!("active"))]);
    for contract in records.all(org, "contracts", &active).await? {
        contract_ending(records, org, &chosen, &contract, today).await?;
    }
    let published = Map::from_iter([("status".to_owned(), json!("published"))]);
    for policy in records.all(org, "policies", &published).await? {
        policy_review(records, org, &chosen, &policy, today).await?;
    }
    compliance::sweep(records, org, &chosen, today).await?;
    signing::sweep(records, org, &chosen, now).await
}

/// Emails `letter` to the record's own reminder address, else to the organization's alert addresses, and notes
/// `key` so that it is said once. With nobody to tell it is not noted: it goes out once somebody is named.
async fn say_once(
    records: &Records,
    org: &str,
    chosen: &Settings,
    module: &str,
    record: &RecordView,
    key: &str,
    letter: Letter,
) -> ApiResult<()> {
    if part(record, "reminded") == key {
        return Ok(());
    }
    match text(&record.values, "ownerEmail") {
        Some(to) => letter.send(records, org, &to, &[], CLOCK).await?,
        None if chosen.alert_emails.is_empty() => return Ok(()),
        None => letter.alert(records, org, chosen, CLOCK).await?,
    }
    let set = Map::from_iter([("reminded".to_owned(), json!(key))]);
    save(records, org, module, record, set, None, CLOCK)
        .await
        .map(|_| ())
}

/// Emails `letter` to the record's owner and to every alert address, and notes `key` so that it is said once. With
/// nobody to tell it is not noted, like [`say_once`].
pub async fn tell_owner_and_team(
    records: &Records,
    org: &str,
    chosen: &Settings,
    module: &str,
    record: &RecordView,
    key: &str,
    letter: Letter,
) -> ApiResult<()> {
    let mut to = chosen.alert_emails.clone();
    if let Some(owner) = text(&record.values, "ownerEmail")
        && !to.iter().any(|a| rules::same_email(a, &owner))
    {
        to.push(owner);
    }
    if part(record, "reminded") == key || to.is_empty() {
        return Ok(());
    }
    for email in &to {
        letter.send(records, org, email, &[], CLOCK).await?;
    }
    let set = Map::from_iter([("reminded".to_owned(), json!(key))]);
    save(records, org, module, record, set, None, CLOCK)
        .await
        .map(|_| ())
}

/// How many days before its review a policy's owner hears of it.
const POLICY_DAYS: i64 = 14;

/// A published policy is looked at again: said two weeks before the day and once it passed.
async fn policy_review(
    records: &Records,
    org: &str,
    chosen: &Settings,
    policy: &RecordView,
    today: &str,
) -> ApiResult<()> {
    let due = part(policy, "nextReview");
    let Some(left) = days_left(today, &due).filter(|l| *l <= POLICY_DAYS) else {
        return Ok(());
    };
    let title = part(policy, "title");
    let (stage, news) = if left < 0 {
        ("over", format!("should have been reviewed by {due}"))
    } else {
        ("soon", format!("is to be reviewed by {due}"))
    };
    let letter = Letter {
        kind: "reminder",
        subject: format!("{title} {news}"),
        lines: vec![
            format!("The policy “{title}” {news}."),
            "Read it again, correct what is out of date and set the day of the next review.".into(),
        ],
        button: Some(("Open policies", page_url(org, "policies"))),
        facts: vec![
            ("Reference", part(policy, "policyNo")),
            ("Owner", part(policy, "ownerEmail")),
        ],
        ..Letter::default()
    };
    let key = format!("{due} {stage}");
    tell_owner_and_team(records, org, chosen, "policies", policy, &key, letter).await
}

async fn remind_task(
    records: &Records,
    org: &str,
    chosen: &Settings,
    module: &str,
    title: &str,
    task: &RecordView,
    today: &str,
) -> ApiResult<()> {
    let due = part(task, "dueDate");
    let Some(left) = days_left(today, &due) else {
        return Ok(());
    };
    let early = match count(&task.values, "remindDays") {
        0 => 7,
        n => n,
    };
    let (stage, when) = match left {
        i64::MIN..=-1 => ("overdue", format!("was due on {due}")),
        0 => ("today", "is due today".to_owned()),
        n if n <= early => ("soon", format!("is due on {due}")),
        _ => return Ok(()),
    };
    let name = part(task, title);
    let letter = Letter {
        kind: "reminder",
        subject: format!("{name} {when}"),
        lines: vec![format!("“{name}” {when}.")],
        quote: part(task, "notes"),
        button: Some(("Open it", page_url(org, module))),
        ..Letter::default()
    };
    say_once(
        records,
        org,
        chosen,
        module,
        task,
        &format!("{due} {stage}"),
        letter,
    )
    .await
}

/// The next occurrence of a repeating task that was done, once.
async fn next_task(records: &Records, org: &str, module: &str, task: &RecordView) -> ApiResult<()> {
    let due = part(task, "dueDate");
    let Some(months) = months_of(&part(task, "frequency")).filter(|_| is_date(&due)) else {
        return Ok(());
    };
    let source = format!("next:{}", task.id);
    if records
        .find_by_source(org, module, &source)
        .await?
        .is_none()
    {
        let mut values = task.values.clone();
        for key in ["reminded", "nextMade", "evidenceUrl"] {
            values.remove(key);
        }
        values.insert("status".into(), json!("pending"));
        values.insert("dueDate".into(), json!(months_later(&due, months)));
        records
            .create(org, module, &values, Some(source), &Actor::person(CLOCK))
            .await?;
    }
    let set = Map::from_iter([("nextMade".to_owned(), json!(true))]);
    save(records, org, module, task, set, None, CLOCK)
        .await
        .map(|_| ())
}

/// Tells about a contract near its end; one past it that does not renew by itself has expired.
async fn contract_ending(
    records: &Records,
    org: &str,
    chosen: &Settings,
    contract: &RecordView,
    today: &str,
) -> ApiResult<()> {
    let end = part(contract, "endDate");
    let Some(left) = days_left(today, &end).filter(|l| *l <= chosen.renewal_days) else {
        return Ok(());
    };
    let renews = contract.values.get("autoRenews") == Some(&json!(true));
    let title = part(contract, "title");
    let over = left < 0;
    let news = match (over, renews) {
        (true, true) => format!("reached its end date {end} and renewed by itself"),
        (true, false) => format!("ended on {end}"),
        (false, true) => format!("renews by itself on {end}"),
        (false, false) => format!("ends on {end}"),
    };
    let letter = Letter {
        kind: "reminder",
        subject: format!("{title} {news}"),
        lines: vec![
            format!("The contract “{title}” {news}."),
            if renews {
                "Give notice in time if you do not want it to go on, and update its end date."
                    .into()
            } else {
                "Renew it, or agree on what happens next.".into()
            },
        ],
        button: Some(("Open contracts", page_url(org, "contracts"))),
        facts: vec![
            ("Reference", part(contract, "contractNo")),
            ("With", part(contract, "counterparty")),
        ],
        ..Letter::default()
    };
    let key = format!("{end} {}", if over { "over" } else { "soon" });
    say_once(records, org, chosen, "contracts", contract, &key, letter).await?;
    if over && !renews {
        let fresh = find(records, org, "contracts", &contract.id).await?;
        let set = Map::from_iter([("status".to_owned(), json!("expired"))]);
        save(records, org, "contracts", &fresh, set, None, CLOCK).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_fills_the_variables_of_a_template() {
        let text =
            "Between {{organization}} and {{ Customer name }} ({{customer NAME}}) on {{today}}";
        assert_eq!(
            variables(text).unwrap(),
            ["organization", "Customer name", "today"]
        );
        for bad in ["{{}}", "{{a<b>c</b>}}", "{{open", "{{a|b}}"] {
            assert!(variables(bad).is_err(), "{bad}");
        }
        let mut values = HashMap::from([
            ("customer name".to_owned(), "Asha & Co".to_owned()),
            ("today".to_owned(), "9 May 2026".to_owned()),
        ]);
        let e = fill(text, &values).unwrap_err();
        assert_eq!(e["values.organization"], "Fill in organization");
        values.insert("organization".into(), "Acme".into());
        assert_eq!(
            fill(text, &values).unwrap(),
            "Between Acme and Asha & Co (Asha & Co) on 9 May 2026"
        );
        assert_eq!(
            fill("<p>{{Customer name}}!</p>", &values).unwrap(),
            "<p>Asha &amp; Co!</p>"
        );
    }

    #[test]
    fn writes_dates_and_moves_them_by_months() {
        assert_eq!(written_date("2026-12-09"), "9 December 2026");
        assert_eq!(written_date("soon"), "soon");
        assert_eq!(months_later("2026-01-31", 1), "2026-02-28");
        assert_eq!(months_later("2026-11-15", 3), "2027-02-15");
        assert_eq!(days_left("2026-01-31", "2026-02-02"), Some(2));
        assert_eq!(days_left("2026-01-31", ""), None);
        assert_eq!(months_of("one-time"), None);
        assert_eq!(months_of("half-yearly"), Some(6));
    }
}
