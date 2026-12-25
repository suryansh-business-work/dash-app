//! The public forms of an organization's live site: applying for a job, the newsletter and the contact form.
//! Every form is rate limited, has a hidden field only a robot fills (it is told "thank you" and nothing is kept) and
//! can ask a small sum. A person applies once for a job. What a form sends by email is in `mail.rs`.

use crate::mail;
use crate::public::{FORM_LIMIT, VIEW_LIMIT, job_by_slug, limit, open_org};
use crate::routes::{career_settings, merge};
use crate::rules::{self, ApplicationInput, text};
use crate::settings::{self, FormSettings};
use crate::uploads;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Database, IndexModel};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::mail::escape;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::seal;
use portal_engine::values::is_email;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::time::Duration;

const CHALLENGES: &str = "_challenges";
const CLAIMS: &str = "_application_claims";
const UNSUBSCRIBE: &str = "_unsubscribe_links";
const CHALLENGE_MS: i64 = 30 * 60_000;
const CLAIM_MS: i64 = 60_000;
/// Files one message may bring.
const MAX_FILES: usize = 5;
/// Web addresses one message may hold.
const MAX_LINKS: usize = 5;

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    for name in [CHALLENGES, CLAIMS] {
        db.collection::<Document>(name)
            .create_index(
                IndexModel::builder()
                    .keys(doc! { "expireAt": 1 })
                    .options(
                        IndexOptions::builder()
                            .expire_after(Duration::from_secs(0))
                            .build(),
                    )
                    .build(),
            )
            .await?;
    }
    Ok(())
}

fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

fn one(field: &str, message: impl Into<String>) -> ApiError {
    ApiError::invalid([(field.to_owned(), message.into())].into())
}

/// What every form sends besides its own fields.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Guard {
    /// The trap: the live site hides this field from people.
    website: String,
    /// The sum's id and what the visitor answered, when the form settings ask one.
    challenge: String,
    answer: Value,
}

impl Guard {
    /// A robot filled the field nobody sees.
    pub fn trapped(&self) -> bool {
        !self.website.trim().is_empty()
    }

    pub async fn check(&self, records: &Records, org: &str, s: &FormSettings) -> ApiResult<()> {
        if !s.ask_question {
            return Ok(());
        }
        // One sum, one try: a wrong answer needs a new one.
        let asked = records
            .db
            .collection::<Document>(CHALLENGES)
            .find_one_and_delete(doc! {
                "_id": &self.challenge, "org": org, "expireAt": { "$gt": DateTime::from_millis(rules::now_millis()) },
            })
            .await?;
        let given = match &self.answer {
            Value::Number(n) => n.as_i64(),
            Value::String(t) => t.trim().parse().ok(),
            _ => None,
        };
        match asked.and_then(|d| d.get_i64("answer").ok()) {
            Some(right) if given == Some(right) => Ok(()),
            _ => Err(one("answer", "That is not the sum. Try the new one.")),
        }
    }
}

/// What a form needs before it is shown: whether files may be attached and the sum to ask, when one is asked.
pub async fn challenge(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    limit(&state, &headers, "website-challenge", &org, VIEW_LIMIT)?;
    let records = &state.records;
    open_org(records, &org).await?;
    let s = settings::load(records, &org).await?;
    if !s.ask_question {
        return Ok(Json(json!({ "ask": false, "files": s.allow_files })));
    }
    let id = seal::token(18);
    let digit = |at: usize| i64::from(id.as_bytes()[at] % 9) + 1;
    let (a, b) = (digit(0), digit(1));
    records
        .db
        .collection::<Document>(CHALLENGES)
        .insert_one(doc! {
            "_id": &id, "org": &org, "answer": a + b,
            "expireAt": DateTime::from_millis(rules::now_millis() + CHALLENGE_MS),
        })
        .await?;
    Ok(Json(json!({
        "ask": true, "files": s.allow_files, "challenge": id, "question": format!("How much is {a} plus {b}?"),
    })))
}

/// What a robot reads: the same as a person, and nothing was kept.
pub fn thanks(message: &str) -> Response {
    let body = json!({ "ok": true, "id": seal::token(12), "message": message });
    (StatusCode::CREATED, Json(body)).into_response()
}

// ---- Applying ----

const APPLIED: &str = "Thanks for applying. We will be in touch.";

#[derive(Deserialize)]
pub struct ApplyBody {
    #[serde(flatten)]
    input: ApplicationInput,
    #[serde(flatten)]
    guard: Guard,
}

pub async fn apply(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, slug)): Path<(String, String)>,
    Json(body): Json<ApplyBody>,
) -> ApiResult<Response> {
    limit(&state, &headers, "website-apply", &org, FORM_LIMIT)?;
    let records = &state.records;
    open_org(records, &org).await?;
    if body.guard.trapped() {
        return Ok(thanks(APPLIED));
    }
    let a = body.input.clean();
    rules::check_application(&a).map_err(ApiError::invalid)?;
    let j = job_by_slug(records, &org, &slug).await?;
    let (careers, _) = career_settings(records, &org).await?;
    let standing = rules::status_of(&j.values, rules::now_millis());
    rules::can_apply(standing, &careers, &a).map_err(refuse)?;
    let form = settings::load(records, &org).await?;
    body.guard.check(records, &org, &form).await?;
    let claim = format!("{org}:{}:{}", j.id, a.email);
    claim_application(records, &claim).await?;
    let made = keep_application(records, &org, &j, &a).await;
    let claims = records.db.collection::<Document>(CLAIMS);
    claims.delete_one(doc! { "_id": &claim }).await?;
    let made = made?;
    // The application is in: an email that could not be queued is logged and changes nothing for the applicant.
    let _ = mail::applied(records, &org, &careers, &j, &made).await;
    let done = json!({ "ok": true, "id": made.id, "message": APPLIED });
    Ok((StatusCode::CREATED, Json(done)).into_response())
}

fn applied_already() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "You have already applied for this role.",
    )
}

/// Two sends of one form at the same moment must not both pass the check for an earlier application.
async fn claim_application(records: &Records, claim: &str) -> ApiResult<()> {
    let until = DateTime::from_millis(rules::now_millis() + CLAIM_MS);
    let taken = records
        .db
        .collection::<Document>(CLAIMS)
        .insert_one(doc! { "_id": claim, "expireAt": until })
        .await;
    match taken {
        Ok(_) => Ok(()),
        Err(e) if e.to_string().contains("E11000") => Err(applied_already()),
        Err(e) => Err(e.into()),
    }
}

async fn keep_application(
    records: &Records,
    org: &str,
    j: &RecordView,
    a: &ApplicationInput,
) -> ApiResult<RecordView> {
    let mut of_job = Map::new();
    of_job.insert("job".into(), json!(j.id));
    let before = records.all(org, "applications", &of_job).await?;
    let again =
        |r: &RecordView| text(&r.values, "email").is_some_and(|e| rules::same_email(&e, &a.email));
    if before.iter().any(again) {
        return Err(applied_already());
    }
    let resume = if a.resume_file.is_empty() {
        Value::Null
    } else {
        let sent = uploads::take(records, org, &a.resume_file).await?;
        let mime = uploads::judge(&sent)
            .ok()
            .filter(|m| m.contains("pdf") || m.contains("word"))
            .ok_or_else(|| one("resumeFile", "Send your resume as a PDF or a Word file."))?;
        files::save(records, org, &a.email, &sent.name, mime, &sent.bytes)
            .await?
            .json()
    };
    // Where HR opens the uploaded file: it stays here, for those who may open this portal.
    let file_link = resume["id"]
        .as_str()
        .map(|id| format!("{}/api/o/{org}/files/{id}", portal_url("website")));
    let mut values = Map::new();
    values.insert("name".into(), json!(a.name));
    values.insert("email".into(), json!(a.email));
    values.insert("phone".into(), json!(a.phone));
    values.insert("job".into(), json!(j.id));
    values.insert("role".into(), json!(text(&j.values, "title")));
    values.insert("resumeUrl".into(), json!(a.resume_url));
    values.insert("resume".into(), resume);
    values.insert("resumeFileUrl".into(), json!(file_link));
    values.insert("experience".into(), json!(a.experience));
    values.insert("noticePeriod".into(), json!(a.notice_period));
    values.insert("expectedPay".into(), json!(a.expected_pay));
    values.insert("portfolioUrl".into(), json!(a.portfolio_url));
    values.insert("coverNote".into(), json!(a.cover_note));
    values.insert("status".into(), json!("new"));
    let by = Actor::person(&a.email);
    records
        .create(org, "applications", &values, None, &by)
        .await
}

// ---- Newsletter ----

const SOURCES: [&str; 4] = ["website-footer", "website-page", "mobile-web", "other"];
const SUBSCRIBED: &str = "You are subscribed.";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscribeBody {
    email: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(flatten)]
    guard: Guard,
}

async fn subscriber(records: &Records, org: &str, email: &str) -> ApiResult<Option<RecordView>> {
    Ok(records
        .all(org, "subscribers", &Map::new())
        .await?
        .into_iter()
        .find(|s| text(&s.values, "email").is_some_and(|e| rules::same_email(&e, email))))
}

/// Signs someone up and welcomes them; signing up again after opting out subscribes them again.
pub async fn subscribe(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<SubscribeBody>,
) -> ApiResult<Json<Value>> {
    limit(&state, &headers, "website-newsletter", &org, FORM_LIMIT)?;
    let records = &state.records;
    open_org(records, &org).await?;
    let done = Json(json!({ "ok": true, "message": SUBSCRIBED }));
    if body.guard.trapped() {
        return Ok(done);
    }
    let form = settings::load(records, &org).await?;
    body.guard.check(records, &org, &form).await?;
    let source = body.source.filter(|s| SOURCES.contains(&s.as_str()));
    let source = source.unwrap_or_else(|| "website-footer".into());
    join(records, &org, &form, &body.email, body.name, &source).await?;
    Ok(done)
}

/// Adds an address to the newsletter and welcomes it; one that is on it already changes nothing.
async fn join(
    records: &Records,
    org: &str,
    form: &FormSettings,
    email: &str,
    name: Option<String>,
    source: &str,
) -> ApiResult<()> {
    let email = email.trim().to_lowercase();
    let now_in = match subscriber(records, org, &email).await? {
        Some(s) if text(&s.values, "status").as_deref() == Some("unsubscribed") => {
            let mut set = Map::new();
            set.insert("status".into(), json!("subscribed"));
            set.insert("unsubscribedAt".into(), Value::Null);
            Some(merge(records, org, "subscribers", &s.id, set, &email).await?)
        }
        Some(_) => None,
        None => {
            let mut values = Map::new();
            values.insert("email".into(), json!(email));
            let name = name.map(|n| settings::one_line(&n));
            values.insert("name".into(), json!(name));
            values.insert("signupSource".into(), json!(source));
            values.insert("status".into(), json!("subscribed"));
            let by = Actor::person(&email);
            let made = records.create(org, "subscribers", &values, None, &by);
            Some(made.await?)
        }
    };
    if let Some(s) = now_in.filter(|_| form.welcome) {
        // They are subscribed either way: a welcome that could not be queued is only logged.
        let _ = welcome(records, org, form, &s, &email).await;
    }
    Ok(())
}

/// Somebody signed up at the foot of the shop.
pub const SHOP_SIGNUP: &str = "ecomm.newsletter-signups.created";

pub async fn shop_signup(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let email = ev.data["values"]["email"].as_str().unwrap_or_default();
    if !is_email(email) {
        return Ok(());
    }
    let form = settings::load(records, &ev.org_id).await?;
    join(records, &ev.org_id, &form, email, None, "shop").await
}

async fn welcome(
    records: &Records,
    org: &str,
    form: &FormSettings,
    s: &RecordView,
    email: &str,
) -> ApiResult<()> {
    let token = seal::token(24);
    records
        .db
        .collection::<Document>(UNSUBSCRIBE)
        .insert_one(doc! { "_id": token_hash(&token), "org": org, "subscriber": &s.id })
        .await?;
    let link = format!(
        "{}/api/public/o/{org}/newsletter/u/{token}",
        portal_url("website")
    );
    let name = text(&s.values, "name").unwrap_or_default();
    mail::welcome(records, org, form, email, &name, link).await
}

async fn opt_out(records: &Records, org: &str, s: &RecordView) -> ApiResult<()> {
    if text(&s.values, "status").as_deref() != Some("unsubscribed") {
        let mut set = Map::new();
        set.insert("status".into(), json!("unsubscribed"));
        set.insert("unsubscribedAt".into(), json!(rules::now_rfc3339()));
        let by = text(&s.values, "email").unwrap_or_default();
        merge(records, org, "subscribers", &s.id, set, &by).await?;
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct EmailBody {
    email: String,
}

pub async fn unsubscribe(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<EmailBody>,
) -> ApiResult<Json<Value>> {
    limit(&state, &headers, "website-newsletter", &org, FORM_LIMIT)?;
    let records = &state.records;
    open_org(records, &org).await?;
    let email = body.email.trim().to_lowercase();
    let Some(s) = subscriber(records, &org, &email).await? else {
        return Ok(Json(json!({ "ok": false })));
    };
    opt_out(records, &org, &s).await?;
    Ok(Json(json!({ "ok": true })))
}

/// The subscriber an unsubscribe link belongs to, as long as their record is there.
async fn link_owner(records: &Records, org: &str, token: &str) -> ApiResult<Option<RecordView>> {
    let found = records
        .db
        .collection::<Document>(UNSUBSCRIBE)
        .find_one(doc! { "_id": token_hash(token), "org": org })
        .await?;
    let Some(id) = found.and_then(|d| d.get_str("subscriber").ok().map(str::to_owned)) else {
        return Ok(None);
    };
    Ok(records
        .get(org, "subscribers", &id)
        .await?
        .filter(|s| s.deleted_at.is_none()))
}

fn page(status: StatusCode, org_name: &str, text: &str, button: bool) -> Response {
    let button = if button {
        "<form method=\"post\"><button type=\"submit\">Unsubscribe</button></form>"
    } else {
        ""
    };
    let html = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <meta name=\"robots\" content=\"noindex\"><title>Newsletter</title><style>body{{font-family:system-ui,sans-serif;line-height:1.5;color:#1f2933;\
         background:#f5f7fa;margin:0;padding:48px 16px}}main{{max-width:440px;margin:0 auto;background:#fff;border:1px solid #cbd2d9;border-radius:8px;padding:24px}}\
         h1{{font-size:20px;margin:0 0 8px}}button{{font:inherit;min-height:44px;padding:0 20px;border:0;border-radius:6px;background:#1f2933;color:#fff;cursor:pointer}}\
         button:focus-visible{{outline:3px solid #2f80ed;outline-offset:2px}}</style></head><body><main><h1>{}</h1><p>{}</p>{button}</main></body></html>",
        escape(org_name),
        escape(text),
    );
    (status, Html(html)).into_response()
}

const ENDED: &str = "This link does not work any more. Use the link in a newer email.";

/// The page behind the link in an email. It only asks: mail programs open links to check them, and that must not end
/// anyone's newsletter.
pub async fn unsubscribe_page(
    State(state): State<AppState>,
    Path((org, token)): Path<(String, String)>,
) -> ApiResult<Response> {
    let records = &state.records;
    open_org(records, &org).await?;
    let name = mail::org_name(records, &org).await?;
    Ok(match link_owner(records, &org, &token).await? {
        None => page(StatusCode::NOT_FOUND, &name, ENDED, false),
        Some(s) if text(&s.values, "status").as_deref() == Some("unsubscribed") => {
            page(StatusCode::OK, &name, "You are unsubscribed.", false)
        }
        Some(s) => {
            let email = text(&s.values, "email").unwrap_or_default();
            let ask = format!("Stop sending our newsletter to {email}?");
            page(StatusCode::OK, &name, &ask, true)
        }
    })
}

pub async fn unsubscribe_by_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, token)): Path<(String, String)>,
) -> ApiResult<Response> {
    limit(&state, &headers, "website-unsubscribe", &org, FORM_LIMIT)?;
    let records = &state.records;
    open_org(records, &org).await?;
    let name = mail::org_name(records, &org).await?;
    let Some(s) = link_owner(records, &org, &token).await? else {
        return Ok(page(StatusCode::NOT_FOUND, &name, ENDED, false));
    };
    opt_out(records, &org, &s).await?;
    let done = "You are unsubscribed. We will not send you the newsletter again.";
    Ok(page(StatusCode::OK, &name, done, false))
}

// ---- Contact ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactBody {
    name: String,
    email: String,
    #[serde(default)]
    phone: Option<String>,
    #[serde(default)]
    company: Option<String>,
    #[serde(default)]
    subject: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    form_type: Option<String>,
    #[serde(default)]
    page_url: Option<String>,
    /// The uploads (`uploads.rs`) that belong to it.
    #[serde(default)]
    files: Vec<String>,
    #[serde(flatten)]
    guard: Guard,
}

/// What the message and its files must be before anything is kept.
fn check_contact(body: &ContactBody, email: &str, s: &FormSettings) -> ApiResult<()> {
    let mut e = rules::Errors::new();
    if body.name.trim().is_empty() {
        e.insert("name".into(), "Name is required".into());
    }
    if !portal_engine::values::is_email(email) {
        e.insert("email".into(), "Enter a valid email".into());
    }
    if settings::links_in(body.message.as_deref().unwrap_or_default()) > MAX_LINKS {
        let most = format!("Use at most {MAX_LINKS} web addresses in a message");
        e.insert("message".into(), most);
    }
    if body.files.len() > MAX_FILES {
        e.insert("files".into(), format!("Attach at most {MAX_FILES} files"));
    } else if !body.files.is_empty() && !s.allow_files {
        let no = "Files cannot be attached to this form";
        e.insert("files".into(), no.into());
    }
    if e.is_empty() {
        Ok(())
    } else {
        Err(ApiError::invalid(e))
    }
}

/// The contact form. Contact, demo and quote requests also become CRM leads (the CRM portal's reaction).
pub async fn contact(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<ContactBody>,
) -> ApiResult<Response> {
    limit(&state, &headers, "website-contact", &org, FORM_LIMIT)?;
    let records = &state.records;
    open_org(records, &org).await?;
    let thank = "Thank you. Your message has arrived.";
    if body.guard.trapped() {
        return Ok(thanks(thank));
    }
    let form = settings::load(records, &org).await?;
    let email = body.email.trim().to_lowercase();
    check_contact(&body, &email, &form)?;
    body.guard.check(records, &org, &form).await?;
    let (mut kept, mut held) = (Vec::new(), Vec::new());
    for token in &body.files {
        let sent = uploads::take(records, &org, token).await?;
        match uploads::judge(&sent) {
            Ok(mime) => {
                let file = files::save(records, &org, &email, &sent.name, mime, &sent.bytes);
                kept.push(file.await?.json());
            }
            Err(reason) => held.push((sent, reason)),
        }
    }
    let kind = body
        .form_type
        .filter(|f| ["contact", "demo", "quote", "other"].contains(&f.as_str()))
        .unwrap_or_else(|| "contact".into());
    let mut values = Map::new();
    values.insert("name".into(), json!(settings::one_line(&body.name)));
    values.insert("email".into(), json!(email));
    values.insert("phone".into(), json!(body.phone));
    values.insert("company".into(), json!(body.company));
    values.insert("subject".into(), json!(body.subject));
    values.insert("message".into(), json!(body.message));
    values.insert("formType".into(), json!(kind));
    values.insert("pageUrl".into(), json!(body.page_url));
    values.insert("attachments".into(), json!(kept));
    values.insert("status".into(), json!("new"));
    let by = Actor::person(&email);
    let made = records
        .create(&org, "submissions", &values, None, &by)
        .await?;
    for (file, reason) in &held {
        uploads::hold(records, &org, &made.id, file, reason).await?;
    }
    // The message is in: an email that could not be queued is logged and changes nothing for the visitor.
    let _ = mail::wrote(records, &org, &form, &made).await;
    let names: Vec<&str> = held.iter().map(|(f, _)| f.name.as_str()).collect();
    let done = json!({ "ok": true, "id": made.id, "message": thank, "held": names });
    Ok((StatusCode::CREATED, Json(done)).into_response())
}
