//! Reported content: someone says a post, a comment, a photo or a listing should not be there. A report arrives from
//! the organization's app (`apps.rs`), its public form (`intake.rs`) or the team, gets a number, and is answered with a
//! verdict on the content: taken down, or fine. A verdict answers every report about the same content, and may be
//! changed later. Legal does not touch the content itself: whoever keeps it hears `legal.reports.updated` with
//! `status` `taken-down` or `dismissed`, or asks for the verdicts with a key.

use crate::mail::Letter;
use crate::routes::{
    Arrived, clash, create_numbered, field_error, find, having, manager, save, viewer,
};
use crate::rules::{self, text};
use crate::settings::{self, Settings};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const MODULE: &str = "reports";
pub const ALREADY: &str = "That is the verdict already";
const DETAILS_MAX: usize = 2000;
/// The longest internal note, and the longest email to somebody.
const NOTE_MAX: usize = 5000;
const URL_MAX: usize = 2000;
/// Entries a report's history keeps, and reports about the same content its page shows.
const HISTORY_MAX: usize = 100;
/// Bytes of the history field.
const HISTORY_ROOM: usize = 90_000;
const SAME_SHOWN: usize = 50;
/// The reason nobody can pick without saying more.
const OTHER: &str = "other";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/legal/reports", post(create))
        .route("/o/{org}/legal/reports/{id}/detail", get(detail_route))
        .route("/o/{org}/legal/reports/{id}/review", post(review_route))
        .route("/o/{org}/legal/reports/{id}/verdict", post(verdict_route))
        .route("/o/{org}/legal/reports/{id}/mail", post(mail_route))
}

#[derive(Debug, Default, Clone, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase", default)]
pub struct ReportInput {
    /// A value of the organization's list of content kinds, such as `post`.
    pub content_kind: String,
    /// The content's id in the app it is in. Without one, `contentUrl` says which content it is.
    pub content_id: String,
    pub content_url: String,
    /// What the content said when it was reported.
    pub content_text: String,
    /// Address of a picture of it.
    pub content_image: String,
    /// Whose content it is.
    pub owner_id: String,
    pub owner_name: String,
    pub owner_email: String,
    pub reporter_id: String,
    pub reporter_name: String,
    pub reporter_email: String,
    /// The MCP tool calls it `reportReason`: `reason` is the engine's own argument.
    #[schemars(skip)]
    pub reason: String,
    pub details: String,
}

/// Whether a reason must come with details.
fn needs_details(reason: &str, settings: &Settings) -> bool {
    reason == OTHER || settings.details_reasons.iter().any(|r| r == reason)
}

/// What a form offers: the reasons, each with whether it needs details, and the kinds of content.
pub async fn choices(records: &Records, org: &str) -> ApiResult<Value> {
    let chosen = settings::read(records, org).await?;
    let reasons: Vec<Value> = records
        .offered(org, MODULE, "reason")
        .iter()
        .map(|(v, l)| json!({ "value": v, "label": l, "needsDetails": needs_details(v, &chosen) }))
        .collect();
    let kinds: Vec<Value> = records
        .offered(org, MODULE, "contentKind")
        .iter()
        .map(|(v, l)| json!({ "value": v, "label": l }))
        .collect();
    Ok(json!({ "reasons": reasons, "contentKinds": kinds }))
}

fn cut(s: &str, most: usize) -> String {
    s.trim().chars().take(most).collect()
}

fn web_address(s: &str) -> bool {
    (s.starts_with("https://") || s.starts_with("http://"))
        && s.len() <= URL_MAX
        && !s.contains(char::is_whitespace)
}

fn bad_email(s: &str) -> bool {
    !s.trim().is_empty() && !rules::is_grievance_email(s.trim())
}

impl ReportInput {
    fn errors(&self, reasons: &rules::Choices, settings: &Settings) -> FieldErrors {
        let mut e = FieldErrors::new();
        let (id, url) = (self.content_id.trim(), self.content_url.trim());
        let image = self.content_image.trim();
        let reason = self.reason.trim();
        let details = self.details.trim();
        let address = "Enter a web address (https://…)";
        let email = "Enter a valid email address";
        let picked = reasons.iter().any(|(v, _)| v == reason);
        let silent = picked && needs_details(reason, settings) && details.is_empty();
        for (wrong, key, say) in [
            (
                id.is_empty() && url.is_empty(),
                "contentUrl",
                "Say which content it is about",
            ),
            (!url.is_empty() && !web_address(url), "contentUrl", address),
            (
                !image.is_empty() && !web_address(image),
                "contentImage",
                address,
            ),
            (
                id.chars().count() > 200,
                "contentId",
                "Keep it under 200 characters",
            ),
            (!picked, "reason", "Pick a reason"),
            (silent, "details", "Tell us more about it"),
            (
                details.chars().count() > DETAILS_MAX,
                "details",
                "Keep it under 2000 characters",
            ),
            (bad_email(&self.owner_email), "ownerEmail", email),
            (bad_email(&self.reporter_email), "reporterEmail", email),
        ] {
            if wrong {
                e.insert(key.into(), say.into());
            }
        }
        e
    }

    /// The report as it is kept, once it has no errors. `kinds` is the organization's own list.
    fn values(&self, kinds: &rules::Choices) -> Map<String, Value> {
        let (id, url) = (self.content_id.trim(), self.content_url.trim());
        let kind = self.content_kind.trim();
        let known = kinds.iter().any(|(v, _)| v == kind);
        let kind = if known { kind } else { OTHER };
        let said = cut(&self.content_text, 5000);
        let first = said.lines().next().unwrap_or_default();
        let title = [first, url, id].into_iter().find(|s| !s.is_empty());
        let key = if id.is_empty() {
            format!("url:{}", rules::content_hash(url))
        } else {
            format!("{kind}:{id}")
        };
        Map::from_iter(
            [
                ("title", cut(title.unwrap_or_default(), 120)),
                ("contentKey", key),
                ("contentKind", kind.to_owned()),
                ("contentId", id.to_owned()),
                ("contentUrl", url.to_owned()),
                ("contentText", said),
                ("contentImage", self.content_image.trim().to_owned()),
                ("ownerId", cut(&self.owner_id, 200)),
                ("ownerName", cut(&self.owner_name, 200)),
                ("ownerEmail", self.owner_email.trim().to_lowercase()),
                ("reporterId", cut(&self.reporter_id, 200)),
                ("reporterName", cut(&self.reporter_name, 200)),
                ("reporterEmail", self.reporter_email.trim().to_lowercase()),
                ("reason", self.reason.trim().to_owned()),
                ("details", self.details.trim().to_owned()),
                ("status", "received".to_owned()),
            ]
            .map(|(k, v)| (k.to_owned(), json!(v))),
        )
    }
}

fn of(r: &RecordView, key: &str) -> String {
    text(&r.values, key).unwrap_or_default()
}

fn is_open(r: &RecordView) -> bool {
    matches!(of(r, "status").as_str(), "received" | "in-review")
}

/// A report's history with what just happened.
fn happened(r: &RecordView, by: &str, action: &str, note: &str) -> Value {
    let mut all: Vec<Value> = serde_json::from_str(&of(r, "history")).unwrap_or_default();
    let extra = (all.len() + 1).saturating_sub(HISTORY_MAX);
    all.drain(..extra);
    all.push(json!({ "at": rules::now_rfc3339(), "by": by, "action": action, "note": note }));
    // Long notes make room for themselves: the oldest entries go first.
    while all.len() > 1 && Value::from(all.clone()).to_string().len() > HISTORY_ROOM {
        all.remove(0);
    }
    json!(Value::from(all).to_string())
}

/// Takes in a report. The same person reporting the same content again while the first report is open gets that one
/// back. The person gets a receipt; the team is alerted by the first open report about a piece of content.
pub async fn receive(
    records: &Records,
    org: &str,
    by: &str,
    input: &ReportInput,
    via: &str,
) -> ApiResult<RecordView> {
    let chosen = settings::read(records, org).await?;
    let reasons = records.offered(org, MODULE, "reason");
    let errors = input.errors(&reasons, &chosen);
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    let mut values = input.values(&records.offered(org, MODULE, "contentKind"));
    let get = |key: &str| text(&values, key).unwrap_or_default();
    let (email, who) = (get("reporterEmail"), get("reporterId"));
    let mut open = having(records, org, MODULE, "contentKey", &get("contentKey")).await?;
    open.retain(is_open);
    let same_person = |r: &RecordView| {
        (!email.is_empty() && of(r, "reporterEmail") == email)
            || (!who.is_empty() && of(r, "reporterId") == who)
    };
    if let Some(i) = open.iter().position(same_person) {
        return Ok(open.swap_remove(i));
    }
    values.insert("raisedVia".into(), json!(via));
    let r = create_numbered(records, org, MODULE, values, by).await?;
    let reason = of(&r, "reason");
    let label = reasons.into_iter().find(|(v, _)| *v == reason);
    let name = of(&r, "reporterName");
    Arrived {
        kind: "report",
        what: "report",
        section: "reports",
        number: of(&r, "reportNo"),
        subject: &of(&r, "title"),
        name: &name,
        email: &email,
        story: &of(&r, "details"),
        facts: vec![("Reason", label.map(|(_, l)| l).unwrap_or_default())],
        alert: open.is_empty(),
    }
    .tell(records, org, by)
    .await?;
    Ok(r)
}

async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<ReportInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let by = viewer(&state, &headers, &org).await?;
    let r = receive(&state.records, &org, &by, &input, "portal").await?;
    Ok((StatusCode::CREATED, Json(r.json())))
}

/// How many pieces of content of this report's owner are taken down.
async fn taken_from_owner(records: &Records, org: &str, r: &RecordView) -> ApiResult<usize> {
    let known = ["ownerId", "ownerEmail"]
        .into_iter()
        .find(|key| !of(r, key).is_empty());
    let Some(key) = known else {
        return Ok(0);
    };
    let mut theirs = having(records, org, MODULE, key, &of(r, key)).await?;
    theirs.retain(|t| of(t, "status") == "taken-down");
    let mut content: Vec<String> = theirs.iter().map(|t| of(t, "contentKey")).collect();
    content.sort();
    content.dedup();
    Ok(content.len())
}

/// A report with its history, the other reports about the same content, and how often its owner had content taken down.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let r = find(records, org, MODULE, id).await?;
    let mut same = having(records, org, MODULE, "contentKey", &of(&r, "contentKey")).await?;
    same.retain(|s| s.id != r.id);
    same.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    let count = same.len();
    let shown = |s: &RecordView| {
        json!({ "id": s.id, "reportNo": of(s, "reportNo"), "reason": of(s, "reason"), "details": of(s, "details"),
            "reporterName": of(s, "reporterName"), "status": of(s, "status"), "createdAt": s.created_at })
    };
    let history: Value = serde_json::from_str(&of(&r, "history")).unwrap_or_else(|_| json!([]));
    Ok(json!({
        "report": r.json(),
        "history": history,
        "sameCount": count,
        "same": same.iter().take(SAME_SHOWN).map(shown).collect::<Vec<_>>(),
        "ownerTakenDown": taken_from_owner(records, org, &r).await?,
    }))
}

async fn detail_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    Ok(Json(detail(&state.records, &org, &id).await?))
}

fn note_of(note: &str) -> ApiResult<&str> {
    let note = note.trim();
    if note.chars().count() > NOTE_MAX {
        return Err(field_error("note", "Keep it under 5000 characters"));
    }
    Ok(note)
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct ReviewInput {
    /// True while somebody looks at it, false to put it back in the queue; left out, only the note is added.
    #[serde(default)]
    looking: Option<bool>,
    /// Internal note for the history.
    #[serde(default)]
    note: String,
}

/// Says that an open report is being looked at (or not), or adds a note to any report.
pub async fn review(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    input: &ReviewInput,
) -> ApiResult<RecordView> {
    let r = find(records, org, MODULE, id).await?;
    let note = note_of(&input.note)?;
    let before = of(&r, "status");
    let (action, status) = match input.looking {
        None if note.is_empty() => return Err(field_error("note", "Write a note")),
        None => ("noted", before.as_str()),
        Some(_) if !is_open(&r) => return Err(clash("This report has its verdict already")),
        Some(true) => ("in-review", "in-review"),
        Some(false) => ("received", "received"),
    };
    let set = Map::from_iter([
        ("status".to_owned(), json!(status)),
        ("history".to_owned(), happened(&r, by, action, note)),
    ]);
    save(records, org, MODULE, &r, set, None, by).await
}

async fn review_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ReviewInput>,
) -> ApiResult<Json<Value>> {
    let by = viewer(&state, &headers, &org).await?;
    let r = review(&state.records, &org, &by, &id, &input).await?;
    Ok(Json(r.json()))
}

#[derive(Deserialize, Default, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase", default)]
pub struct VerdictInput {
    /// take-down or keep.
    verdict: String,
    /// Internal note: why. It is not emailed.
    note: String,
    /// What the people who are emailed read.
    message: String,
    /// Email everybody who reported it.
    tell_reporters: bool,
    /// Email the owner, when the content is taken down or comes back.
    tell_owner: bool,
}

/// The verdict on a report's content: it answers every open report about the same content, and turns those that had the
/// other verdict. `closed` is how many reports it changed.
pub async fn decide(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    input: &VerdictInput,
) -> ApiResult<Value> {
    let down = match input.verdict.as_str() {
        "take-down" => true,
        "keep" => false,
        _ => {
            return Err(field_error(
                "verdict",
                "Choose to take it down or to keep it",
            ));
        }
    };
    let status = if down { "taken-down" } else { "dismissed" };
    let note = note_of(&input.note)?;
    let message = input.message.trim();
    if message.chars().count() > rules::NOTE_MAX {
        return Err(field_error("message", "Keep it under 1000 characters"));
    }
    let r = find(records, org, MODULE, id).await?;
    if of(&r, "status") == status {
        return Err(clash(ALREADY));
    }
    let mut same = having(records, org, MODULE, "contentKey", &of(&r, "contentKey")).await?;
    let was_down = same.iter().any(|s| of(s, "status") == "taken-down");
    same.retain(|s| s.id != r.id && of(s, "status") != status);
    let closed = same.len() + 1;
    let now = rules::now_rfc3339();
    let set = |s: &RecordView| {
        Map::from_iter([
            ("status".to_owned(), json!(status)),
            ("note".to_owned(), json!(note)),
            ("decidedBy".to_owned(), json!(by)),
            ("decidedAt".to_owned(), json!(now)),
            ("history".to_owned(), happened(s, by, status, note)),
        ])
    };
    // The report that was looked at goes first: when somebody else just decided it, nothing else is touched.
    let first = save(records, org, MODULE, &r, set(&r), None, by).await?;
    for s in &same {
        save(records, org, MODULE, s, set(s), None, by).await?;
    }
    if input.tell_reporters {
        same.insert(0, r);
        tell_reporters(records, org, by, &same, down, message).await?;
    }
    if input.tell_owner && down != was_down {
        tell_owner(records, org, by, &first, down, message).await?;
    }
    Ok(json!({ "report": first.json(), "closed": closed }))
}

/// Tells everybody who reported a piece of content what became of it, once each.
async fn tell_reporters(
    records: &Records,
    org: &str,
    by: &str,
    reports: &[RecordView],
    down: bool,
    message: &str,
) -> ApiResult<()> {
    let news = if down {
        "We looked at what you reported and took it down. Thank you for telling us."
    } else {
        "We looked at what you reported. It does not break our rules, so it stays."
    };
    let mut told: Vec<String> = vec![String::new()];
    for r in reports {
        let (email, number) = (of(r, "reporterEmail"), of(r, "reportNo"));
        if told.contains(&email) {
            continue;
        }
        Letter {
            kind: "report",
            subject: format!("About your report {number}"),
            name: of(r, "reporterName"),
            lines: vec![news.into()],
            quote: message.to_owned(),
            facts: vec![("Reference", number)],
            ..Letter::default()
        }
        .send(records, org, &email, &[], by)
        .await?;
        told.push(email);
    }
    Ok(())
}

/// Tells whose content it is that it was taken down, and where to appeal, or that it is back.
async fn tell_owner(
    records: &Records,
    org: &str,
    by: &str,
    r: &RecordView,
    down: bool,
    message: &str,
) -> ApiResult<()> {
    let to = of(r, "ownerEmail");
    if to.is_empty() {
        return Ok(());
    }
    let appeals = settings::read(records, org).await?.public_appeals;
    let appeal = format!("{}/appeal", settings::public_url(org));
    let title = of(r, "title");
    let (subject, news) = if down {
        (
            "Your content was taken down",
            format!("We took down “{title}”."),
        )
    } else {
        (
            "Your content is back",
            format!("We looked again at “{title}”. It is back."),
        )
    };
    Letter {
        kind: "report",
        subject: subject.into(),
        name: of(r, "ownerName"),
        lines: vec![news],
        quote: message.to_owned(),
        button: (down && appeals).then_some(("Appeal", appeal)),
        facts: vec![("Where", of(r, "contentUrl"))],
        ..Letter::default()
    }
    .send(records, org, &to, &[], by)
    .await
}

async fn verdict_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<VerdictInput>,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    Ok(Json(decide(&state.records, &org, &by, &id, &input).await?))
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct MailInput {
    /// reporter or owner.
    to: String,
    #[serde(default)]
    subject: String,
    #[serde(default)]
    message: String,
}

/// Emails the person who reported it, or whose content it is, and writes that down.
pub async fn write_to(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    input: &MailInput,
) -> ApiResult<RecordView> {
    let r = find(records, org, MODULE, id).await?;
    let side = match input.to.as_str() {
        side @ ("reporter" | "owner") => side,
        _ => return Err(field_error("to", "Choose the reporter or the owner")),
    };
    let email = of(&r, &format!("{side}Email"));
    let (subject, message) = (input.subject.trim(), input.message.trim());
    let mut e = FieldErrors::new();
    if email.is_empty() {
        e.insert("to".into(), "We do not have their email address".into());
    }
    if !(1..=200).contains(&subject.chars().count()) {
        let say = "Write a subject of at most 200 characters".into();
        e.insert("subject".into(), say);
    }
    if !(1..=NOTE_MAX).contains(&message.chars().count()) {
        let say = "Write a message of at most 5000 characters".into();
        e.insert("message".into(), say);
    }
    if !e.is_empty() {
        return Err(ApiError::invalid(e));
    }
    // The owner is not told that there is a report, only what the letter says.
    let number = if side == "reporter" {
        of(&r, "reportNo")
    } else {
        String::new()
    };
    let said = message.lines().map(str::trim).filter(|l| !l.is_empty());
    Letter {
        kind: "report",
        subject: subject.to_owned(),
        name: of(&r, &format!("{side}Name")),
        lines: said.map(str::to_owned).collect(),
        facts: vec![("Reference", number)],
        ..Letter::default()
    }
    .send(records, org, &email, &[], by)
    .await?;
    let note = format!("{subject}\n{message}");
    let entry = happened(&r, by, &format!("mail-{side}"), &note);
    let set = Map::from_iter([("history".to_owned(), entry)]);
    save(records, org, MODULE, &r, set, None, by).await
}

async fn mail_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<MailInput>,
) -> ApiResult<Json<Value>> {
    let by = manager(&state, &headers, &org).await?;
    let r = write_to(&state.records, &org, &by, &id, &input).await?;
    Ok(Json(r.json()))
}

/// What became of reported content, once for each piece of it, in the order it was decided, from where the caller
/// stopped (`after`). What was decided in the second `now` waits for the next call: more of it may follow.
pub fn verdicts(all: &[RecordView], after: &str, now: &str, most: usize) -> Value {
    let mut decided: Vec<(String, &RecordView)> = all
        .iter()
        .filter(|r| !is_open(r) && of(r, "decidedAt").as_str() < now)
        .map(|r| (format!("{}~{}", of(r, "decidedAt"), of(r, "contentKey")), r))
        .filter(|(at, _)| at.as_str() > after)
        .collect();
    decided.sort_by(|a, b| a.0.cmp(&b.0));
    decided.dedup_by(|a, b| a.0 == b.0);
    let more = decided.len() > most;
    decided.truncate(most);
    let next = decided.last().map_or(after, |(at, _)| at);
    let shown = |r: &RecordView| {
        json!({ "contentKind": of(r, "contentKind"), "contentId": of(r, "contentId"), "contentUrl": of(r, "contentUrl"),
            "takenDown": of(r, "status") == "taken-down", "decidedAt": of(r, "decidedAt") })
    };
    json!({ "verdicts": decided.iter().map(|(_, r)| shown(r)).collect::<Vec<_>>(), "next": next, "more": more })
}
