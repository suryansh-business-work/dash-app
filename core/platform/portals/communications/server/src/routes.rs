//! The Communications API (under /api, behind the engine's write guard): the email dashboard and template usage
//! from the message log, rendering and sending email templates, mail preferences, OTP analytics, the calls
//! dashboard and the Slack summary. Every route needs access to the organization in this portal.

use crate::rules::{self, CallRow, Change, Fragment, LogRow, OtpRow, Turn};
use crate::{
    design, desk, library, mailboxes, mjml, outbox, preferences, secrets, traffic, whatsapp_routes,
};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// The routes; the ones over several logs, the sending rules and the ready-made templates are in [`desk`].
pub fn router() -> Router<AppState> {
    desk::router()
        .merge(whatsapp_routes::router())
        .merge(mailboxes::router())
        .route("/o/{org}/email/dashboard", get(email_dashboard))
        .route("/o/{org}/email/usage", get(email_usage))
        .route("/o/{org}/email/render", post(render))
        .route("/o/{org}/email/templates/{id}/test", post(send_test))
        .route("/o/{org}/email/send", post(send))
        .route("/o/{org}/preferences", post(change_preference))
        .route("/o/{org}/preferences/summary", get(preference_summary))
        .route("/o/{org}/preferences/person", get(person))
        .route("/o/{org}/otp/analytics", get(otp_analytics))
        .route("/o/{org}/calls/stats", get(call_stats))
        .route("/o/{org}/slack/summary", get(slack_summary))
}

/// The longest message body the records keep (a longtext field).
pub const BODY_MAX: usize = 10_000;

pub type Params = Query<HashMap<String, String>>;

/// The signed-in person's email, once they may open this portal in the organization.
pub async fn viewer(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    Ok(state.org(headers, org).await?.0.email)
}

async fn every(records: &Records, org: &str, module: &str) -> ApiResult<Vec<RecordView>> {
    records.all(org, module, &Map::new()).await
}

pub fn now_ms() -> i64 {
    mongodb::bson::DateTime::now().timestamp_millis()
}

pub fn created(r: &RecordView) -> i64 {
    rules::millis(&r.created_at).unwrap_or(0)
}

pub fn int(params: &HashMap<String, String>, key: &str) -> Option<i64> {
    params.get(key).and_then(|v| v.trim().parse().ok())
}

pub fn invalid(pairs: &[(&str, String)]) -> ApiError {
    let fields: FieldErrors = pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    ApiError::invalid(fields)
}

pub fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

/// Email messages, as the log reads them.
async fn email_log(records: &Records, org: &str) -> ApiResult<Vec<LogRow>> {
    let matching = json!({ "channel": "email" });
    Ok(records
        .all(org, "messages", matching.as_object().expect("object"))
        .await?
        .iter()
        .map(|r| LogRow::from_values(&r.values, created(r)))
        .collect())
}

async fn email_dashboard(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    Ok(Json(
        dashboard_of(&state.records, &org, int(&q, "days")).await?,
    ))
}

pub async fn dashboard_of(records: &Records, org: &str, days: Option<i64>) -> ApiResult<Value> {
    let days = rules::clamp_email_days(days);
    let rows = email_log(records, org).await?;
    let mut board = json!(rules::email_dashboard(&rows, days, now_ms()));
    board["alerts"] = json!(traffic::health(records, org, "email").await?);
    Ok(board)
}

async fn email_usage(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    Ok(Json(usage_of(&state.records, &org).await?))
}

pub async fn usage_of(records: &Records, org: &str) -> ApiResult<Value> {
    let rows = email_log(records, org).await?;
    Ok(json!({ "items": rules::template_usage(&rows) }))
}

/// The fragment a template names: Ok when it exists, Err(the id) when it is gone.
pub async fn fragment(
    records: &Records,
    org: &str,
    id: Option<&str>,
) -> ApiResult<Option<Result<Fragment, String>>> {
    let Some(id) = id.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    Ok(Some(
        match records
            .get(org, "fragments", id)
            .await?
            .filter(|r| r.deleted_at.is_none())
        {
            Some(r) => Ok(library::as_sent(records, org, &r.values).await?),
            None => Err(id.to_owned()),
        },
    ))
}

pub fn rendered(
    template: &Map<String, Value>,
    frag: Option<Result<Fragment, String>>,
    vars: &HashMap<String, String>,
) -> rules::Rendered {
    rules::render(
        &rules::text(template, "body"),
        &rules::text(template, "subject"),
        frag.as_ref().map(|f| f.as_ref().map_err(String::as_str)),
        &rules::text(template, "footerNote"),
        vars,
    )
}

pub fn vars_of(value: &Value) -> ApiResult<HashMap<String, String>> {
    rules::parse_vars(value).map_err(|e| invalid(&[("vars", e)]))
}

#[derive(Default, Deserialize, portal_engine::mcp::schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct RenderBody {
    /// The template's HTML with {{variables}}.
    body: String,
    /// The blocks it is made of, instead of HTML.
    design: Option<design::Design>,
    /// The MJML it is written in, instead of HTML.
    mjml: String,
    subject: String,
    /// The fragment's id, for its header and footer.
    fragment: Option<String>,
    footer_note: String,
    /// The values by name, as an object or its JSON text.
    vars: Value,
}

/// The editor's preview: the template as it stands on screen, not as saved.
async fn render(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<RenderBody>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    Ok(Json(render_of(&state.records, &org, &b).await?))
}

pub async fn render_of(records: &Records, org: &str, b: &RenderBody) -> ApiResult<Value> {
    let vars = vars_of(&b.vars)?;
    let frag = fragment(records, org, b.fragment.as_deref()).await?;
    // The HTML of the blocks or the MJML is answered too, for whoever goes on by hand.
    let made = match &b.design {
        Some(d) => Some(design::html(d).map_err(refuse)?),
        None => None,
    };
    let mjml = match (&made, b.mjml.trim()) {
        (None, source) if !source.is_empty() => Some(mjml::html(source).map_err(refuse)?),
        _ => None,
    };
    let (made, odd) = match mjml {
        Some(m) => (Some(m.html), m.warnings),
        None => (made, Vec::new()),
    };
    let body = made.clone().unwrap_or_else(|| b.body.clone());
    let mut template = Map::new();
    template.insert("body".into(), json!(body));
    template.insert("subject".into(), json!(b.subject));
    template.insert("footerNote".into(), json!(b.footer_note));
    let mut shown = rendered(&template, frag, &vars);
    shown.warnings.splice(0..0, odd);
    let mut out = json!(shown);
    if made.is_some() {
        out["body"] = json!(body);
    }
    Ok(out)
}

#[derive(Deserialize)]
pub struct TestBody {
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub vars: Value,
}

/// A message record for one rendered email, queued for Integrations (or skipped / failed with the reason).
pub fn message(
    to: &str,
    template: &Map<String, Value>,
    r: &rules::Rendered,
    vars: &HashMap<String, String>,
    status: &str,
    error: &str,
    origin: &str,
) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("recipient".into(), json!(to));
    m.insert("channel".into(), json!("email"));
    m.insert(
        "category".into(),
        json!(rules::message_category(&rules::text(template, "category"))),
    );
    m.insert("subject".into(), json!(r.subject));
    m.insert("template".into(), json!(rules::text(template, "name")));
    let vars: std::collections::BTreeMap<_, _> = vars.iter().collect();
    m.insert(
        "variables".into(),
        json!(serde_json::to_string(&vars).unwrap_or_default()),
    );
    if status == "queued" {
        m.insert("body".into(), json!(r.html));
    }
    m.insert("status".into(), json!(status));
    m.insert("origin".into(), json!(origin));
    if !error.is_empty() {
        m.insert("error".into(), json!(error));
    }
    m
}

pub fn too_long(r: &rules::Rendered) -> Option<String> {
    (r.html.chars().count() > BODY_MAX).then(|| {
        format!(
            "The rendered email is {} characters; messages keep at most {BODY_MAX}. Shorten the template or its fragment.",
            r.html.chars().count()
        )
    })
}

/// The organization's email templates.
pub async fn email_templates(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    let matching = json!({ "channel": "email" });
    records
        .all(org, "templates", matching.as_object().expect("object"))
        .await
}

/// The template of a name, in the language asked for or else any.
pub fn pick_template<'a>(
    all: &'a [RecordView],
    name: &str,
    language: &str,
) -> Option<&'a RecordView> {
    let named = || {
        all.iter()
            .filter(|t| rules::text(&t.values, "name") == name)
    };
    named()
        .find(|t| rules::text(&t.values, "language") == language)
        .or_else(|| named().next())
}

pub async fn email_template(
    records: &Records,
    org: &str,
    name: &str,
    language: &str,
) -> ApiResult<Option<RecordView>> {
    let all = email_templates(records, org).await?;
    Ok(pick_template(&all, name, language).cloned())
}

pub async fn template(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, "templates", id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("This template no longer exists."))
}

/// "Send test" from the editor: the saved template, rendered with the typed (or sample) values, queued to one
/// address and logged like any other email.
async fn send_test(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<TestBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let email = viewer(&state, &headers, &org).await?;
    let done = test_email(&state.records, &org, &id, &b, &Actor::person(&email)).await?;
    Ok((StatusCode::CREATED, Json(done)))
}

pub async fn test_email(
    records: &Records,
    org: &str,
    id: &str,
    b: &TestBody,
    actor: &Actor,
) -> ApiResult<Value> {
    let Some(to) = rules::single_email(&b.to) else {
        return Err(invalid(&[("to", rules::TEST_REFUSED.to_owned())]));
    };
    let t = template(records, org, id).await?;
    if rules::text(&t.values, "channel") != "email" {
        return Err(refuse("Only email templates send a test email."));
    }
    let mut vars = vars_of(&b.vars)?;
    if vars.is_empty() {
        vars = rules::sample_vars(&rules::template_variables(&rules::text(
            &t.values,
            "variables",
        )));
    }
    let frag = fragment(
        records,
        org,
        t.values.get("fragment").and_then(Value::as_str),
    )
    .await?;
    let mut r = rendered(&t.values, frag, &vars);
    if let Some(e) = r.errors.first().cloned().or_else(|| too_long(&r)) {
        return Err(refuse(e));
    }
    r.subject = format!("[Test] {}", r.subject);
    let values = message(&to, &t.values, &r, &vars, "queued", "", "test");
    let made = outbox::create(records, org, values, actor).await?;
    let said = if secrets::on_its_way(&rules::text(&made.values, "status")) {
        format!("Test queued to {to}.")
    } else {
        format!(
            "The test was not sent: {}.",
            rules::text(&made.values, "error")
        )
    };
    Ok(json!({ "ok": true, "message": said, "record": made, "warnings": r.warnings }))
}

#[derive(Default, Deserialize, portal_engine::mcp::schemars::JsonSchema)]
#[serde(default)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct SendBody {
    /// The template's name, e.g. "welcome".
    template: String,
    /// One or more addresses, separated by commas.
    to: String,
    /// The values by name, as an object or its JSON text.
    vars: Value,
    /// Which language of the template (default en).
    language: String,
}

/// Sends an email template to an address, the way every automated send should: a missing or switched-off
/// template, a missing address or an opted-out recipient is logged with its reason instead of being sent.
async fn send(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<SendBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let email = viewer(&state, &headers, &org).await?;
    let made = send_email(&state.records, &org, &b, &Actor::person(&email)).await?;
    Ok((StatusCode::CREATED, Json(json!({ "message": made }))))
}

pub async fn send_email(
    records: &Records,
    org: &str,
    b: &SendBody,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let vars = vars_of(&b.vars)?;
    let name = b.template.trim().to_owned();
    if name.is_empty() {
        return Err(invalid(&[("template", "Choose a template".to_owned())]));
    }
    let mut to = b.to.trim().to_owned();
    let language = if b.language.trim().is_empty() {
        "en".to_owned()
    } else {
        b.language.trim().to_owned()
    };
    let found = email_template(records, org, &name, &language).await?;
    let mut stub = Map::new();
    stub.insert("name".into(), json!(name));
    let (tpl, status, reason, r) = match &found {
        None => (
            stub,
            "failed",
            format!("Template \"{name}\" does not exist"),
            None,
        ),
        Some(t) if t.values.get("active").and_then(Value::as_bool) == Some(false) => (
            t.values.clone(),
            "skipped",
            format!("Template \"{name}\" is not active"),
            None,
        ),
        Some(t) => {
            let frag = fragment(
                records,
                org,
                t.values.get("fragment").and_then(Value::as_str),
            )
            .await?;
            let r = rendered(&t.values, frag, &vars);
            let category = rules::message_category(&rules::text(&t.values, "category")).to_owned();
            let changes = changes(records, org).await?;
            let wanted = rules::still_wanted(&changes, "email", &to, &category);
            if to.is_empty() {
                (
                    t.values.clone(),
                    "failed",
                    "No recipient address".to_owned(),
                    Some(r),
                )
            } else if let Some(e) = r.errors.first().cloned().or_else(|| too_long(&r)) {
                (t.values.clone(), "failed", e, Some(r))
            } else if wanted.as_ref().is_some_and(Vec::is_empty) {
                (
                    t.values.clone(),
                    "skipped",
                    rules::opted_out_reason("email", &category),
                    Some(r),
                )
            } else {
                if let Some(kept) = wanted {
                    to = kept.join(", ");
                }
                (t.values.clone(), "queued", String::new(), Some(r))
            }
        }
    };
    let r = r.unwrap_or_else(|| rules::Rendered {
        html: String::new(),
        subject: String::new(),
        errors: vec![],
        warnings: vec![],
        variables: vec![],
        wrapped: false,
    });
    let mut values = message(&to, &tpl, &r, &vars, status, &reason, "template");
    if to.is_empty() {
        values.insert("recipient".into(), json!("(no address)"));
    }
    outbox::create(records, org, values, actor).await
}

/// Every preference change, oldest first.
pub async fn changes(records: &Records, org: &str) -> ApiResult<Vec<Change>> {
    Ok(every(records, org, "preference-changes")
        .await?
        .iter()
        .map(|r| Change::from_values(&r.values, created(r)))
        .collect())
}

fn channel_param(q: &HashMap<String, String>) -> &'static str {
    if q.get("channel").map(String::as_str) == Some("whatsapp") {
        "whatsapp"
    } else {
        "email"
    }
}

async fn preference_summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let days = int(&q, "days");
    Ok(Json(
        summary_of(&state.records, &org, channel_param(&q), days).await?,
    ))
}

pub async fn summary_of(
    records: &Records,
    org: &str,
    channel: &str,
    days: Option<i64>,
) -> ApiResult<Value> {
    let days = rules::clamp_preference_days(days);
    let changes = changes(records, org).await?;
    Ok(json!(rules::preference_summary(
        &changes,
        channel,
        days,
        now_ms()
    )))
}

/// The most changes one person's details list.
const HISTORY_LIMIT: usize = 100;

/// One person: what they receive today, category by category, and every change they made (newest first).
async fn person(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let email = q.get("email").cloned().unwrap_or_default();
    Ok(Json(
        person_of(&state.records, &org, &email, channel_param(&q)).await?,
    ))
}

pub async fn person_of(
    records: &Records,
    org: &str,
    email: &str,
    channel: &str,
) -> ApiResult<Value> {
    let email = email.trim().to_lowercase();
    if email.is_empty() {
        return Err(invalid(&[("email", "Enter an email address".to_owned())]));
    }
    let all = every(records, org, "preference-changes").await?;
    let mine: Vec<&RecordView> = all
        .iter()
        .filter(|r| rules::text(&r.values, "email").to_lowercase() == email)
        .collect();
    let changes: Vec<Change> = mine
        .iter()
        .map(|r| Change::from_values(&r.values, created(r)))
        .collect();
    let out = rules::opted_out_now(&changes, channel);
    let off = out.get(&email).cloned().unwrap_or_default();
    let categories: Vec<Value> = rules::preference_categories()
        .into_iter()
        .map(|c| {
            let last = mine.iter().rev().find(|r| {
                rules::text(&r.values, "category") == c
                    && Change::from_values(&r.values, 0).channel == channel
            });
            json!({
                "category": c,
                "optional": rules::is_optional_category(c),
                "subscribed": !off.iter().any(|o| o == c),
                "changedAt": last.map(|r| r.created_at.clone()),
            })
        })
        .collect();
    let history: Vec<&RecordView> = mine.iter().rev().take(HISTORY_LIMIT).copied().collect();
    Ok(json!({ "email": email, "channel": channel, "categories": categories, "history": history }))
}

/// Records a change someone asked for (by phone, by reply).
async fn change_preference(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<preferences::ChangeInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let actor = viewer(&state, &headers, &org).await?;
    let made = preferences::record(&state.records, &org, &b, &Actor::person(&actor)).await?;
    Ok((StatusCode::CREATED, Json(json!(made))))
}

/// Today as YYYY-MM-DD in UTC, or the viewer's own `today` when it is a date.
pub fn today(q: &HashMap<String, String>) -> String {
    q.get("today")
        .filter(|t| portal_engine::calendar::day_number(t).is_some())
        .cloned()
        .unwrap_or_else(|| rules::iso(now_ms()).chars().take(10).collect())
}

async fn otp_analytics(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let text = |k: &str| q.get(k).map_or("", String::as_str);
    Ok(Json(
        otp_of(&state.records, &org, text("start"), text("end"), &today(&q)).await?,
    ))
}

pub async fn otp_of(
    records: &Records,
    org: &str,
    start: &str,
    end: &str,
    today: &str,
) -> ApiResult<Value> {
    if let Err(errors) = rules::check_window(start, end, today, rules::OTP_MAX_DAYS) {
        let pairs: Vec<(&str, String)> = errors.into_iter().collect();
        return Err(invalid(&pairs));
    }
    let rows: Vec<OtpRow> = every(records, org, "otp-logs")
        .await?
        .iter()
        .map(|r| OtpRow::from_values(&r.values, &r.created_at))
        .collect();
    Ok(json!(rules::otp_analytics(&rows, start, end)))
}

async fn call_stats(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Params,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    Ok(Json(calls_of(&state.records, &org, int(&q, "days")).await?))
}

pub async fn calls_of(records: &Records, org: &str, days: Option<i64>) -> ApiResult<Value> {
    let days = rules::clamp_call_days(days);
    let to = now_ms();
    let from = to - days * rules::DAY_MS;
    let calls: Vec<CallRow> = every(records, org, "calls")
        .await?
        .iter()
        .map(|r| CallRow::from_values(&r.values, created(r)))
        .collect();
    let turns: Vec<Turn> = records
        .all(
            org,
            "call-events",
            json!({ "kind": "ai-turn" }).as_object().expect("object"),
        )
        .await?
        .iter()
        .map(|r| Turn::from_values(&r.values, created(r)))
        .collect();
    Ok(json!({
        "days": days,
        "from": rules::iso(from),
        "to": rules::iso(to),
        "providers": rules::provider_stats(&calls, from),
        "aiLatency": rules::latency_stats(&turns, from),
    }))
}

async fn slack_summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    Ok(Json(slack_of(&state.records, &org).await?))
}

pub async fn slack_of(records: &Records, org: &str) -> ApiResult<Value> {
    let rows: Vec<Map<String, Value>> = every(records, org, "slack-messages")
        .await?
        .into_iter()
        .map(|r| r.values)
        .collect();
    Ok(json!(rules::slack_summary(&rows)))
}
