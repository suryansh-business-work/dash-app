//! Asking people to sign. Anybody with an email address gets a link of their own to a document, a contract or a
//! policy; what they do with it (opened, signed, declined) is kept on one record per person, with when, from where
//! and the fingerprint of the exact text they were shown. While anyone has been asked, the wording cannot change.

use crate::copies;
use crate::mail::Letter;
use crate::routes::{
    clash, count, field_error, find, having, is_signed, manager, page_url, record_acceptance,
    refuse, save, viewer, wording,
};
use crate::rules::{self, AcceptanceInput, CleanSignature, Signatory, SignatureInput, text};
use crate::settings::{self, Settings};
use crate::snapshots;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::calendar::{add_days, calendar_days};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::links::{LINKS, NewLink, PageCtx, PublicPage, token_hash};
use portal_engine::mcp::schemars;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::tenancy;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::time::Duration;

/// The kind of link a person signs through.
pub const SIGN: &str = "sign";
pub const REQUESTS: &str = "signature-requests";
/// The signature images of a record are a file field of ten.
const MAX_SIGNERS: usize = 10;
const MAX_ASKED: usize = 500;
/// A signature image arrives inside the JSON body (256 KB at most).
const IMAGE_MAX: usize = 150 * 1024;
const PUBLIC: Limit = Limit::per_minute(20, 600);

pub const ALREADY_ANSWERED: &str = "You have already answered this request";
pub const LINK_OVER: &str = "This link no longer works. Ask the sender for a new one.";
pub const WORDING_CHANGED: &str = "The wording changed since you opened it. Read it again first.";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/legal/sign/{module}/{id}", post(sign))
        .route("/o/{org}/legal/{module}/{id}/ask", post(ask_route))
        .route("/o/{org}/legal/{module}/{id}/signing", get(state_route))
        .route(
            "/o/{org}/legal/{module}/{id}/signing/stop",
            post(stop_route),
        )
        .route(
            "/o/{org}/legal/signature-requests/{id}/remind",
            post(remind_route),
        )
        .route(
            "/o/{org}/legal/signature-requests/{id}/cancel",
            post(cancel_route),
        )
}

pub fn public_router() -> Router<AppState> {
    Router::new().route("/signing/{token}", post(answer_route))
}

pub fn page() -> PublicPage {
    PublicPage::new(SIGN, show)
}

/// The field of a request that names what is signed.
fn field_of(module: &str) -> ApiResult<&'static str> {
    match module {
        "documents" => Ok("document"),
        "contracts" => Ok("contract"),
        "policies" => Ok("policy"),
        _ => Err(ApiError::not_found(
            "Only documents, contracts and policies are signed",
        )),
    }
}

fn module_of(request: &RecordView) -> &'static str {
    match text(&request.values, "kind").as_deref() {
        Some("document") => "documents",
        Some("contract") => "contracts",
        _ => "policies",
    }
}

fn get_text(r: &RecordView, key: &str) -> String {
    text(&r.values, key).unwrap_or_default()
}

/// Whether the person can still answer.
pub fn waiting(request: &RecordView) -> bool {
    matches!(get_text(request, "status").as_str(), "sent" | "opened")
}

/// Handed over only to read: there is nothing to answer, and it stays readable until it is taken back.
pub const TO_READ: &str = "to-read";
/// How long the link to a paper to read works.
const READ_DAYS: i64 = 365;

pub fn to_read(request: &RecordView) -> bool {
    get_text(request, "status") == TO_READ
}

/// Not answered, and not taken back: one whose time is up can still be reminded.
pub fn unanswered(request: &RecordView) -> bool {
    waiting(request) || get_text(request, "status") == "expired"
}

fn one(key: &str, value: Value) -> Map<String, Value> {
    Map::from_iter([(key.to_owned(), value)])
}

// ---- Asking ----

#[derive(Debug, Default, Clone, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase")]
pub struct Person {
    #[serde(default)]
    pub name: String,
    pub email: String,
    /// What they sign as: "Director".
    #[serde(default)]
    pub designation: String,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase", default)]
pub struct AskInput {
    /// Who signs: at most 10 for a document or contract, 500 for a policy.
    pub people: Vec<Person>,
    /// A policy only: ask every member of the organization too.
    pub everyone: bool,
    /// A few words for the email.
    pub message: String,
    /// Days they have; the organization's setting when left out.
    pub expires_in_days: Option<i64>,
    /// A document or contract only: they get it to read. Nobody signs it, it is not locked, and it can be taken back.
    pub read_only: bool,
    /// The record of another portal that asks (`<portal>.<module>:<id>`), for one person.
    #[serde(skip)]
    pub source: Option<String>,
}

/// The people asked, checked: a name and an address each, nobody twice.
pub fn check_people(input: &AskInput, names_needed: bool) -> ApiResult<Vec<Person>> {
    let mut out: Vec<Person> = Vec::new();
    for (i, p) in input.people.iter().enumerate() {
        let person = Person {
            name: p.name.trim().to_owned(),
            email: p.email.trim().to_lowercase(),
            designation: p.designation.trim().to_owned(),
        };
        let wrong = |key: &str, m: &str| Err(field_error(&format!("people.{i}.{key}"), m));
        if names_needed && person.name.is_empty() {
            return wrong("name", "Name is required");
        }
        if person.name.chars().count() > 160 || person.designation.chars().count() > 160 {
            return wrong("name", "Keep names and roles under 160 characters");
        }
        if !rules::is_grievance_email(&person.email) {
            return wrong("email", "Enter a valid email address");
        }
        if out.iter().any(|o| o.email == person.email) {
            return wrong("email", "This person is listed twice");
        }
        out.push(person);
    }
    if input.message.chars().count() > rules::NOTE_MAX {
        return Err(field_error(
            "message",
            "Keep the message under 1000 characters",
        ));
    }
    if input
        .expires_in_days
        .is_some_and(|d| !(1..=365).contains(&d))
    {
        return Err(field_error("expiresInDays", "Enter 1 to 365 days"));
    }
    Ok(out)
}

/// Who asked, what for, and until when: the same for everyone asked at once.
struct Round<'a> {
    org: &'a str,
    by: &'a str,
    module: &'a str,
    target: &'a RecordView,
    message: &'a str,
    days: i64,
    status: &'a str,
    source: Option<&'a String>,
}

impl Round<'_> {
    async fn ask(&self, records: &Records, person: &Person) -> ApiResult<RecordView> {
        let field = field_of(self.module)?;
        let values = Map::from_iter([
            ("title".to_owned(), json!(get_text(self.target, "title"))),
            ("kind".to_owned(), json!(field)),
            (field.to_owned(), json!(self.target.id)),
            ("signerName".to_owned(), json!(person.name)),
            ("signerEmail".to_owned(), json!(person.email)),
            ("designation".to_owned(), json!(person.designation)),
            ("message".to_owned(), json!(self.message.trim())),
            ("status".to_owned(), json!(self.status)),
            ("sentAt".to_owned(), json!(rules::now_rfc3339())),
            ("expiresAt".to_owned(), json!(last_moment(self.days))),
            ("reminders".to_owned(), json!(0)),
            (
                "wordingHash".to_owned(),
                json!(copies::fingerprint(self.module, self.target)),
            ),
        ]);
        let actor = Actor::person(self.by);
        let request = records
            .create(self.org, REQUESTS, &values, self.source.cloned(), &actor)
            .await?;
        invite(records, self.org, &request, self.by, false).await?;
        snapshots::offer(records, self.org, &request, self.module, self.target).await?;
        Ok(request)
    }
}

/// The end of the day `days` from today.
fn last_moment(days: i64) -> String {
    format!("{}T23:59:59Z", add_days(&rules::now_rfc3339()[..10], days))
}

/// Emails the person a link of their own. A reminder gets a new link (a token is only ever known when it is
/// made); the ones sent before keep working.
async fn invite(
    records: &Records,
    org: &str,
    request: &RecordView,
    by: &str,
    again: bool,
) -> ApiResult<()> {
    let until = get_text(request, "expiresAt");
    let today = &rules::now_rfc3339()[..10];
    let left = until
        .get(..10)
        .map_or(1, |last| calendar_days(today, last))
        .max(1);
    let seconds = u64::try_from(left).unwrap_or(1) * 86_400;
    let link = records
        .links()
        .create(
            org,
            NewLink::new(SIGN, &request.id, by).expires_in(Duration::from_secs(seconds)),
        )
        .await?;
    let title = get_text(request, "title");
    let last = until.chars().take(10).collect();
    let (todo, label, fact) = if to_read(request) {
        ("read", "Read it", "The link works until")
    } else if module_of(request) == "policies" {
        ("read and accept", "Read and accept", "Answer by")
    } else {
        ("read and sign", "Read and sign", "Answer by")
    };
    Letter {
        kind: if again { "reminder" } else { "signature" },
        subject: format!(
            "{}lease {todo}: {title}",
            if again { "Reminder: p" } else { "P" }
        ),
        name: get_text(request, "signerName"),
        lines: vec![
            format!("{} asks you to {todo} “{title}”.", request.created_by),
            "The link below is yours alone: do not forward it.".into(),
        ],
        quote: get_text(request, "message"),
        button: link.url.map(|url| (label, url)),
        facts: vec![(fact, last)],
        ..Letter::default()
    }
    .send(records, org, &get_text(request, "signerEmail"), &[], by)
    .await
}

async fn requests_of(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
) -> ApiResult<Vec<RecordView>> {
    having(records, org, REQUESTS, field_of(module)?, id).await
}

/// Asks people to sign a document or contract, only to read it, or to accept a published policy.
pub async fn ask(
    records: &Records,
    org: &str,
    by: &str,
    module: &str,
    id: &str,
    input: &AskInput,
) -> ApiResult<Value> {
    field_of(module)?;
    let target = find(records, org, module, id).await?;
    let mut people = check_people(input, module != "policies")?;
    if module == "policies" && input.everyone {
        for m in tenancy::members(&records.db, org).await? {
            if !people.iter().any(|p| p.email == m.email) {
                people.push(Person {
                    email: m.email,
                    ..Person::default()
                });
            }
        }
    }
    if people.is_empty() {
        return Err(field_error("people", "Add at least one person"));
    }
    let days = match input.expires_in_days {
        Some(d) => d,
        None if input.read_only => READ_DAYS,
        None => settings::read(records, org).await?.expiry_days,
    };
    let has = if input.read_only { to_read } else { waiting };
    let open: Vec<String> = requests_of(records, org, module, id)
        .await?
        .iter()
        .filter(|r| has(r))
        .map(|r| get_text(r, "signerEmail"))
        .collect();
    let (target, skipped) = if input.read_only {
        let skipped = readers(module, &target, &mut people, &open)?;
        (target, skipped)
    } else if module == "policies" {
        let skipped = policy_audience(records, org, &target, &mut people, &open).await?;
        (target, skipped)
    } else {
        let listed = list_signers(records, org, by, module, &target, &people, &open).await?;
        (listed, 0)
    };
    let round = Round {
        org,
        by,
        module,
        target: &target,
        message: &input.message,
        days,
        status: if input.read_only { TO_READ } else { "sent" },
        source: input.source.as_ref(),
    };
    for person in &people {
        round.ask(records, person).await?;
    }
    Ok(json!({ "asked": people.len(), "skipped": skipped, "record": target.json() }))
}

/// Leaves out everyone who has this paper to read already; how many that was.
fn readers(
    module: &str,
    target: &RecordView,
    people: &mut Vec<Person>,
    open: &[String],
) -> ApiResult<usize> {
    if module == "policies" {
        return Err(refuse("A policy is accepted, not only read"));
    }
    if people.len() > MAX_ASKED {
        return Err(field_error("people", "Ask at most 500 people at a time"));
    }
    if wording(&target.values).trim().is_empty() && copies::attached(target).is_none() {
        return Err(refuse("Add the wording or attach the file first"));
    }
    let all = people.len();
    people.retain(|p| !open.contains(&p.email));
    Ok(all - people.len())
}

/// The wording changed: who has it to read on the Employee portal gets the new one.
pub async fn tell_readers(
    records: &Records,
    org: &str,
    module: &str,
    target: &RecordView,
) -> ApiResult<()> {
    for r in requests_of(records, org, module, &target.id).await? {
        if to_read(&r) {
            snapshots::offer(records, org, &r, module, target).await?;
        }
    }
    Ok(())
}

/// Leaves out everyone who accepted this wording or is already being asked; how many that was.
async fn policy_audience(
    records: &Records,
    org: &str,
    policy: &RecordView,
    people: &mut Vec<Person>,
    open: &[String],
) -> ApiResult<usize> {
    if get_text(policy, "status") != "published" {
        return Err(refuse(
            "Publish the policy before asking people to accept it",
        ));
    }
    if people.len() > MAX_ASKED {
        return Err(field_error("people", "Ask at most 500 people at a time"));
    }
    let good = rules::good_hashes(&policy.values);
    let mut done: Vec<String> = open.to_vec();
    for a in having(records, org, "acceptances", "policy", &policy.id).await? {
        if good.contains(&get_text(&a, "contentHash")) {
            done.push(get_text(&a, "email"));
        }
    }
    let all = people.len();
    people.retain(|p| !done.contains(&p.email));
    Ok(all - people.len())
}

/// Writes the signers onto the record as still owed, which locks its wording.
async fn list_signers(
    records: &Records,
    org: &str,
    by: &str,
    module: &str,
    target: &RecordView,
    people: &[Person],
    open: &[String],
) -> ApiResult<RecordView> {
    let status = get_text(target, "status");
    if is_signed(target) {
        return Err(clash("Everyone has already signed this."));
    }
    if module == "contracts" && !rules::is_pending(&status) {
        return Err(refuse(
            "Only a contract that is still being agreed on can be signed",
        ));
    }
    if wording(&target.values).trim().is_empty() && copies::attached(target).is_none() {
        return Err(refuse("Add the wording or attach the file to sign first"));
    }
    let mut list = rules::signatories_of(&target.values);
    for (i, p) in people.iter().enumerate() {
        let row = list
            .iter()
            .position(|s| rules::same_email(&s.email, &p.email));
        let signed = row.is_some_and(|r| list[r].signed_at.is_some());
        if signed || open.contains(&p.email) {
            let message = if signed {
                "This person has already signed"
            } else {
                "This person has already been asked"
            };
            return Err(field_error(&format!("people.{i}.email"), message));
        }
        let owed = Signatory {
            full_name: p.name.clone(),
            designation: p.designation.clone(),
            email: p.email.clone(),
            ..Signatory::default()
        };
        match row {
            Some(r) => list[r] = owed,
            None => list.push(owed),
        }
    }
    if list.len() > MAX_SIGNERS {
        return Err(field_error(
            "people",
            "At most 10 people can sign one record",
        ));
    }
    let mut set = one("signatories", json!(stored(&list)));
    if module == "contracts" {
        set.insert("status".into(), json!("sent-for-signature"));
    }
    save(records, org, module, target, set, None, by).await
}

fn stored(list: &[Signatory]) -> String {
    serde_json::to_string(list).unwrap_or_default()
}

async fn ask_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
    Json(input): Json<AskInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let by = if module == "policies" {
        manager(&state, &headers, &org).await?
    } else {
        viewer(&state, &headers, &org).await?
    };
    let answer = ask(&state.records, &org, &by, &module, &id, &input).await?;
    Ok((StatusCode::CREATED, Json(answer)))
}

/// Where signing stands: who was asked, what each did and the evidence of it.
pub async fn standing(records: &Records, org: &str, module: &str, id: &str) -> ApiResult<Value> {
    let target = find(records, org, module, id).await?;
    let requests = requests_of(records, org, module, id).await?;
    let chosen = settings::read(records, org).await?;
    Ok(json!({
        "signatories": rules::signatories_of(&target.values),
        "requests": requests.iter().map(RecordView::json).collect::<Vec<_>>(),
        "signed": is_signed(&target),
        "fingerprint": copies::fingerprint(module, &target),
        "methods": chosen.methods(),
        "expiryDays": chosen.expiry_days,
    }))
}

async fn state_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    Ok(Json(standing(&state.records, &org, &module, &id).await?))
}

/// Emails the person again; an expired request gets a new end date.
pub async fn remind(records: &Records, org: &str, by: &str, id: &str) -> ApiResult<RecordView> {
    let request = find(records, org, REQUESTS, id).await?;
    let expired = get_text(&request, "status") == "expired";
    if to_read(&request) {
        return Err(refuse("This person has it only to read"));
    }
    if !expired && !waiting(&request) {
        return Err(refuse("This person has already answered"));
    }
    let now = rules::now_rfc3339();
    let mut set = Map::from_iter([
        (
            "reminders".to_owned(),
            json!(count(&request.values, "reminders") + 1),
        ),
        ("lastReminderAt".to_owned(), json!(now)),
    ]);
    if expired {
        let days = settings::read(records, org).await?.expiry_days;
        set.insert("status".into(), json!("sent"));
        set.insert("expiresAt".into(), json!(last_moment(days)));
    }
    let saved = save(records, org, REQUESTS, &request, set, None, by).await?;
    invite(records, org, &saved, by, true).await?;
    Ok(saved)
}

async fn remind_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let by = viewer(&state, &headers, &org).await?;
    Ok(Json(remind(&state.records, &org, &by, &id).await?.json()))
}

/// Ends a request and its links.
async fn close(
    records: &Records,
    org: &str,
    by: &str,
    request: &RecordView,
    status: &str,
) -> ApiResult<RecordView> {
    for link in records
        .links()
        .list(org, Some(SIGN), Some(&request.id))
        .await?
    {
        records.links().revoke(org, &link.id).await?;
    }
    let set = one("status", json!(status));
    save(records, org, REQUESTS, request, set, None, by).await
}

/// Takes one person off: they can no longer sign. When everyone else has signed, that completes the record.
pub async fn cancel(records: &Records, org: &str, by: &str, id: &str) -> ApiResult<RecordView> {
    let request = find(records, org, REQUESTS, id).await?;
    if matches!(
        get_text(&request, "status").as_str(),
        "signed" | "cancelled"
    ) {
        return Err(refuse("This request is already closed"));
    }
    let closed = close(records, org, by, &request, "cancelled").await?;
    let module = module_of(&request);
    if module != "policies" && !to_read(&request) {
        let email = get_text(&request, "signerEmail");
        let target_id = get_text(&request, field_of(module)?);
        let target = find(records, org, module, &target_id).await?;
        let mut list = rules::signatories_of(&target.values);
        list.retain(|s| s.signed_at.is_some() || !rules::same_email(&s.email, &email));
        let mut set = one("signatories", json!(stored(&list)));
        let complete = !list.is_empty() && list.iter().all(|s| s.signed_at.is_some());
        if complete {
            set.extend(completed(module, &target));
        } else if list.is_empty() && module == "contracts" && out(&target) {
            set.insert("status".into(), json!("draft"));
        }
        let saved = save(records, org, module, &target, set, None, by).await?;
        if complete {
            finished(records, org, module, &saved, by).await?;
        }
    }
    Ok(closed)
}

fn out(target: &RecordView) -> bool {
    get_text(target, "status") == "sent-for-signature"
}

async fn cancel_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let by = viewer(&state, &headers, &org).await?;
    Ok(Json(cancel(&state.records, &org, &by, &id).await?.json()))
}

/// Closes every request still open on a record that was deleted or archived, and takes it back from who reads it.
pub async fn withdraw(
    records: &Records,
    org: &str,
    by: &str,
    module: &str,
    id: &str,
) -> ApiResult<()> {
    if field_of(module).is_err() {
        return Ok(());
    }
    end(records, org, by, module, id, |r| {
        unanswered(r) || to_read(r)
    })
    .await
}

async fn end(
    records: &Records,
    org: &str,
    by: &str,
    module: &str,
    id: &str,
    which: fn(&RecordView) -> bool,
) -> ApiResult<()> {
    for r in requests_of(records, org, module, id).await? {
        if which(&r) {
            close(records, org, by, &r, "cancelled").await?;
        }
    }
    Ok(())
}

/// Stops signing: nobody can sign any more, the signatures so far are dropped and the wording can change again.
pub async fn stop(
    records: &Records,
    org: &str,
    by: &str,
    module: &str,
    id: &str,
) -> ApiResult<RecordView> {
    let target = find(records, org, module, id).await?;
    if is_signed(&target) {
        return Err(refuse("Everyone has signed: this can no longer be undone"));
    }
    end(records, org, by, module, id, unanswered).await?;
    let mut set = Map::from_iter([
        ("signatories".to_owned(), Value::Null),
        ("signatures".to_owned(), Value::Null),
    ]);
    if module == "contracts" && out(&target) {
        set.insert("status".into(), json!("draft"));
    }
    save(records, org, module, &target, set, None, by).await
}

async fn stop_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    if module == "policies" {
        return Err(refuse("Cancel the requests of a policy one by one"));
    }
    let saved = stop(&state.records, &org, &by, &module, &id).await?;
    Ok(Json(saved.json()))
}

// ---- Signing ----

/// What changes on the record once nobody is left to sign: it locks, and a contract comes into force.
fn completed(module: &str, target: &RecordView) -> Map<String, Value> {
    let mut set = Map::from_iter([
        ("signingStatus".to_owned(), json!("signed")),
        ("signedAt".to_owned(), json!(rules::now_rfc3339())),
    ]);
    if module == "contracts" {
        let status = get_text(target, "status");
        set.insert("status".into(), json!(rules::status_after_signing(&status)));
    }
    set
}

/// Puts one signature on the record. Two people signing at once both count: the second reads the record again.
pub async fn put_signature(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    email: &str,
    clean: &CleanSignature,
) -> ApiResult<RecordView> {
    let what = field_of(module)?;
    let mut tries = 0;
    loop {
        let current = find(records, org, module, id).await?;
        if is_signed(&current) {
            return Err(clash(format!("This {what} is already signed.")));
        }
        let mut list = rules::signatories_of(&current.values);
        let finalized = rules::apply_signature(&mut list, email, clean, &rules::now_rfc3339());
        if list.len() > MAX_SIGNERS {
            return Err(refuse("At most 10 people can sign one record"));
        }
        // Only the images of the signatures on the list are kept.
        let images: Vec<Value> = list
            .iter()
            .filter_map(|s| s.signature.as_ref())
            .map(|f| json!({ "id": f }))
            .collect();
        let mut set = one("signatories", json!(stored(&list)));
        set.insert("signatures".into(), Value::Array(images));
        if finalized {
            set.extend(completed(module, &current));
        }
        match save(records, org, module, &current, set, None, email).await {
            Err(e) if e.status == StatusCode::CONFLICT && tries < 5 => tries += 1,
            Ok(saved) => {
                if finalized {
                    finished(records, org, module, &saved, email).await?;
                }
                return Ok(saved);
            }
            other => return other,
        }
    }
}

/// Everyone has signed what they were asked to: each signer and whoever asked gets the signed copy.
async fn finished(
    records: &Records,
    org: &str,
    module: &str,
    target: &RecordView,
    by: &str,
) -> ApiResult<()> {
    let mut requests = requests_of(records, org, module, &target.id).await?;
    requests.retain(|r| !to_read(r));
    if requests.is_empty() {
        return Ok(());
    }
    let mut people: Vec<(String, String)> = rules::signatories_of(&target.values)
        .into_iter()
        .map(|s| (s.email, s.full_name))
        .collect();
    for r in &requests {
        if !people.iter().any(|p| p.0 == r.created_by) {
            people.push((r.created_by.clone(), String::new()));
        }
    }
    copies::send(records, org, by, module, target, &people, "").await
}

pub fn allowed(chosen: &Settings, method: &str) -> ApiResult<()> {
    if chosen.methods().contains(&method) {
        Ok(())
    } else {
        Err(field_error("method", "This way of signing is switched off"))
    }
}

/// The signed-in person signs a document or contract. Once nobody listed is left unsigned the record locks: a
/// draft contract becomes active. A request they were sent is answered by it.
async fn sign(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
    Json(input): Json<SignatureInput>,
) -> ApiResult<Json<Value>> {
    if module == "policies" || field_of(&module).is_err() {
        return Err(ApiError::not_found(
            "Only documents and contracts are signed",
        ));
    }
    let email = viewer(&state, &headers, &org).await?;
    let records = &state.records;
    let clean = rules::check_signature(&input).map_err(ApiError::invalid)?;
    allowed(&settings::read(records, &org).await?, &clean.method)?;
    let saved = put_signature(records, &org, &module, &id, &email, &clean).await?;
    for r in requests_of(records, &org, &module, &id).await? {
        if waiting(&r) && rules::same_email(&get_text(&r, "signerEmail"), &email) {
            let how = Evidence::of(&headers, &clean.method, &clean.full_name);
            answered(records, &org, &r, "signed", how.values()).await?;
        }
    }
    Ok(Json(saved.json()))
}

/// How a request was answered, kept with it.
pub struct Evidence {
    ip: String,
    agent: String,
    method: String,
    name: String,
}

impl Evidence {
    fn of(headers: &HeaderMap, method: &str, name: &str) -> Self {
        let agent = headers
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        Self {
            ip: client_ip(headers).unwrap_or_default(),
            agent: agent.chars().take(300).collect(),
            method: method.to_owned(),
            name: name.to_owned(),
        }
    }

    /// In another portal, whose people are signed in: there is no address to keep.
    pub fn at(place: &str, method: &str, name: &str) -> Self {
        Self {
            ip: String::new(),
            agent: place.to_owned(),
            method: method.to_owned(),
            name: name.to_owned(),
        }
    }

    pub fn values(self) -> Map<String, Value> {
        Map::from_iter([
            ("ip".to_owned(), json!(self.ip)),
            ("userAgent".to_owned(), json!(self.agent)),
            ("method".to_owned(), json!(self.method)),
            ("signedName".to_owned(), json!(self.name)),
        ])
    }
}

pub async fn answered(
    records: &Records,
    org: &str,
    request: &RecordView,
    status: &str,
    mut set: Map<String, Value>,
) -> ApiResult<RecordView> {
    set.insert("status".into(), json!(status));
    set.insert("closedAt".into(), json!(rules::now_rfc3339()));
    let by = get_text(request, "signerEmail");
    save(records, org, REQUESTS, request, set, None, &by).await
}

// ---- The public page ----

/// What a link opens: whose organization, which record, and what else the link carries.
pub struct Visit {
    pub org: String,
    pub kind: String,
    pub subject: String,
    pub data: Value,
}

/// The link behind a token, while it works.
pub async fn visit(state: &AppState, headers: &HeaderMap, token: &str) -> ApiResult<Visit> {
    let ip = client_ip(headers);
    state.limiter.check("signing", ip.as_deref(), "-", PUBLIC)?;
    let now = DateTime::now();
    let row = state
        .records
        .db
        .collection::<Document>(LINKS)
        .find_one(doc! {
            "tokenHash": token_hash(token), "revokedAt": Bson::Null,
            "$or": [{ "expiresAt": Bson::Null }, { "expiresAt": { "$gt": now } }],
        })
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::GONE, LINK_OVER))?;
    let get = |key: &str| row.get_str(key).unwrap_or_default().to_owned();
    Ok(Visit {
        org: get("orgId"),
        kind: get("kind"),
        subject: get("subject"),
        data: serde_json::from_str(&get("data")).unwrap_or(Value::Null),
    })
}

/// The request of a link and what it asks to sign.
pub async fn asked(
    records: &Records,
    org: &str,
    id: &str,
) -> ApiResult<(RecordView, &'static str, RecordView)> {
    let gone = || ApiError::new(StatusCode::GONE, LINK_OVER);
    let request = find(records, org, REQUESTS, id).await.map_err(|_| gone())?;
    let module = module_of(&request);
    let target_id = get_text(&request, field_of(module)?);
    let target = find(records, org, module, &target_id)
        .await
        .map_err(|_| gone())?;
    Ok((request, module, target))
}

/// What the person sees: the text, who signs, and whether they already answered. The first look is noted.
async fn show(ctx: PageCtx) -> ApiResult<Value> {
    let (records, org) = (&ctx.records, ctx.org.as_str());
    let (mut request, module, target) = asked(records, org, &ctx.link.subject).await?;
    let first = to_read(&request) && text(&request.values, "openedAt").is_none();
    if first || get_text(&request, "status") == "sent" {
        let mut set = Map::new();
        if !first {
            set.insert("status".into(), json!("opened"));
        }
        set.insert("openedAt".into(), json!(rules::now_rfc3339()));
        let by = get_text(&request, "signerEmail");
        // Two tabs at once: the other one noted it.
        if let Ok(saved) = save(records, org, REQUESTS, &request, set, None, &by).await {
            request = saved;
        }
    }
    Ok(json!({
        "paper": copies::paper(module, &target),
        "name": get_text(&request, "signerName"),
        "email": get_text(&request, "signerEmail"),
        "designation": get_text(&request, "designation"),
        "message": get_text(&request, "message"),
        "from": request.created_by,
        "status": get_text(&request, "status"),
        "closedAt": text(&request.values, "closedAt"),
        "expiresAt": get_text(&request, "expiresAt"),
        "methods": settings::read(records, org).await?.methods(),
    }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AnswerInput {
    /// `sign` (accept, for a policy) or `decline`.
    action: String,
    full_name: String,
    designation: String,
    initials: String,
    method: String,
    /// The signature as a picture: base64 of a JPEG or PNG, with or without its `data:` prefix.
    image: String,
    /// The box "I have read this and agree to sign it electronically".
    agree: bool,
    /// The fingerprint of the text the page showed.
    fingerprint: String,
    /// Why they decline.
    reason: String,
}

/// Standard base64, strictly; `None` for anything else.
pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let digits = text.trim_end_matches('=');
    if digits.len() % 4 == 1 || text.len() - digits.len() > 2 {
        return None;
    }
    let mut out = Vec::with_capacity(digits.len() * 3 / 4);
    let (mut bits, mut held) = (0_u32, 0_u32);
    for c in digits.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push(u8::try_from((bits >> held) & 0xFF).unwrap_or_default());
        }
    }
    Some(out)
}

/// The signature picture, checked by its first bytes.
fn picture(image: &str) -> ApiResult<(Vec<u8>, &'static str)> {
    let raw = image.split_once("base64,").map_or(image, |(_, b)| b);
    let bytes = from_base64(raw.trim())
        .filter(|b| !b.is_empty())
        .ok_or_else(|| field_error("signature", "A signature is required"))?;
    if bytes.len() > IMAGE_MAX {
        return Err(field_error("signature", "The signature image is too large"));
    }
    match files::sniff(&bytes, "signature") {
        Some(mime @ ("image/jpeg" | "image/png")) => Ok((bytes, mime)),
        _ => Err(field_error("signature", "Use a JPEG or PNG image")),
    }
}

async fn answer_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Json(input): Json<AnswerInput>,
) -> ApiResult<Json<Value>> {
    let v = visit(&state, &headers, &token).await?;
    if v.kind != SIGN {
        return Err(ApiError::new(StatusCode::GONE, LINK_OVER));
    }
    let records = &state.records;
    let (request, module, target) = asked(records, &v.org, &v.subject).await?;
    if !waiting(&request) {
        return Err(clash(ALREADY_ANSWERED));
    }
    if input.action == "decline" {
        let proof = Evidence::of(&headers, "", "");
        let saved = declined(records, &v.org, &request, &input.reason, proof).await?;
        return Ok(Json(json!({
            "status": "declined", "closedAt": text(&saved.values, "closedAt"),
        })));
    }
    if input.fingerprint != copies::fingerprint(module, &target) {
        return Err(clash(WORDING_CHANGED));
    }
    let email = get_text(&request, "signerEmail");
    let name = input.full_name.trim();
    let mut set;
    if module == "policies" {
        if !input.agree {
            return Err(field_error("agree", "Tick the box to accept"));
        }
        if name.is_empty() {
            return Err(field_error("fullName", "Type your full name"));
        }
        let consent = get_text(&target, "category") == "consent";
        let acceptance = AcceptanceInput {
            email: Some(email.clone()),
            name: Some(name.to_owned()),
            policy_ids: Some(vec![target.id.clone()]),
            method: Some(if consent { "consent" } else { "account" }.into()),
            surface: Some("website".into()),
            signed_name: Some(name.to_owned()),
            organization: None,
        };
        record_acceptance(records, &v.org, &email, &acceptance).await?;
        set = Evidence::of(&headers, "accept", name).values();
        set.insert("wordingHash".into(), json!(input.fingerprint));
    } else {
        let checked = SignatureInput {
            full_name: Some(input.full_name.clone()),
            designation: Some(input.designation.clone()),
            initials: Some(input.initials.clone()),
            method: Some(input.method.clone()),
            signature: Some(json!("picture")),
        };
        let mut clean = rules::check_signature(&checked).map_err(ApiError::invalid)?;
        if !input.agree {
            return Err(field_error("agree", "Tick the box to sign"));
        }
        allowed(&settings::read(records, &v.org).await?, &clean.method)?;
        let (bytes, mime) = picture(&input.image)?;
        let file = files::save(records, &v.org, &email, "signature", mime, &bytes).await?;
        clean.file_id = file.id;
        put_signature(records, &v.org, module, &target.id, &email, &clean).await?;
        set = Evidence::of(&headers, &clean.method, name).values();
    }
    let saved = answered(records, &v.org, &request, "signed", set).await?;
    Ok(Json(json!({
        "status": "signed", "closedAt": text(&saved.values, "closedAt"),
    })))
}

/// The person says no: whoever asked is told why.
pub async fn declined(
    records: &Records,
    org: &str,
    request: &RecordView,
    reason: &str,
    proof: Evidence,
) -> ApiResult<RecordView> {
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > rules::NOTE_MAX {
        return Err(field_error("reason", "Say why, in at most 1000 characters"));
    }
    let mut set = proof.values();
    set.remove("method");
    set.insert("declineReason".into(), json!(reason));
    let saved = answered(records, org, request, "declined", set).await?;
    let who = get_text(request, "signerEmail");
    Letter {
        kind: "alert",
        subject: format!("{who} declined: {}", get_text(request, "title")),
        lines: vec![format!(
            "{} <{who}> declined “{}” and wrote:",
            get_text(request, "signerName"),
            get_text(request, "title")
        )],
        quote: reason.to_owned(),
        button: Some(("See the request", page_url(org, "signatures"))),
        ..Letter::default()
    }
    .send(records, org, &request.created_by, &[], &who)
    .await?;
    Ok(saved)
}

// ---- The clock ----

/// Ends the requests whose time is up and reminds the people who still have some.
pub async fn sweep(records: &Records, org: &str, chosen: &Settings, now: &str) -> ApiResult<()> {
    let mut open = having(records, org, REQUESTS, "status", "sent").await?;
    open.extend(having(records, org, REQUESTS, "status", "opened").await?);
    for r in open {
        let by = r.created_by.clone();
        if get_text(&r, "expiresAt").as_str() < now {
            let set = one("status", json!("expired"));
            save(records, org, REQUESTS, &r, set, None, &by).await?;
            continue;
        }
        let last = text(&r.values, "lastReminderAt").unwrap_or_else(|| get_text(&r, "sentAt"));
        let since = calendar_days(last.get(..10).unwrap_or(now), &now[..10]) - 1;
        if chosen.reminder_days > 0
            && since >= chosen.reminder_days
            && count(&r.values, "reminders") < 5
        {
            remind(records, org, &by, &r.id).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_base64_and_refuses_the_rest() {
        assert_eq!(from_base64("SGVsbG8=").unwrap(), b"Hello");
        assert_eq!(from_base64("SGVsbG8h").unwrap(), b"Hello!");
        assert_eq!(from_base64("+/A").unwrap(), [0xFB, 0xF0]);
        for bad in ["S", "SG=V", "a b=", "YQ===", "\u{e9}"] {
            assert!(from_base64(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn takes_only_small_pictures_for_signatures() {
        let (bytes, mime) = picture("data:image/png;base64,iVBORw0KGgo=").unwrap();
        assert_eq!((bytes.len(), mime), (8, "image/png"));
        assert!(picture("").is_err());
        assert!(picture("SGVsbG8=").is_err());
        assert!(picture(&"AAAA".repeat(60_000)).is_err());
    }
}
