//! Problem reports: what visitors of the status page and colleagues say is broken, until it is solved. Someone looks
//! into a report, writes what helped and closes it; from a report an incident or an issue is made in one step, once.

use crate::clock::{DAY_MS, format, now_ms, text};
use crate::incidents::{self, INCIDENTS};
use crate::mails::Letter;
use crate::routes::{every, field_error, refuse};
use crate::status::{PAGE, VISITOR, accepts_reports};
use crate::store::SETTINGS;
use crate::subscribers::first_time;
use crate::{desk::Answer, routes::member, trail};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::extension::{Draft, WriteKind};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_email;
use portal_engine::writes::{live, save};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub const REPORTS: &str = "status-reports";
const ISSUES: &str = "issues";
pub const STATES: [&str; 4] = ["open", "investigating", "resolved", "dismissed"];
const PICTURE_MAX: usize = 240 * 1024;
/// Pictures one visitor, and all visitors of one page, may send.
const PICTURES: Limit = Limit::per_minute(10, 120);

fn thing(id: &str) -> String {
    format!("report:{id}")
}

fn closed(status: &str) -> bool {
    matches!(status, "resolved" | "dismissed")
}

/// A closed report says what helped, or why nothing was done; it also keeps the moment.
fn settle(status: &str, values: &mut Map<String, Value>) -> ApiResult<()> {
    if !closed(status) {
        values.insert("closedAt".into(), Value::Null);
    } else if text(values, "resolution").is_none() {
        return Err(field_error(
            "resolution",
            "Say what helped, or why nothing is done.",
        ));
    } else if text(values, "closedAt").is_none() {
        values.insert("closedAt".into(), json!(format(now_ms())));
    }
    Ok(())
}

/// The number of a report: whoever holds it reads how the report stands, so it cannot be guessed.
pub fn number() -> String {
    const SIGNS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let random = portal_engine::seal::token(24);
    let signs: String = random
        .bytes()
        .take(12)
        .map(|b| char::from(SIGNS[usize::from(b) % SIGNS.len()]))
        .collect();
    format!("PR-{}-{}-{}", &signs[..4], &signs[4..8], &signs[8..])
}

/// The same rule for a report saved with the plain form or by an assistant.
pub fn before_write(draft: &mut Draft) -> ApiResult<()> {
    if draft.kind == WriteKind::Create {
        draft.values.insert("number".into(), json!(number()));
    }
    if matches!(draft.kind, WriteKind::Create | WriteKind::Update) {
        let status = draft.text("status").to_owned();
        settle(&status, &mut draft.values)?;
    }
    Ok(())
}

/// The figures above the list, and which services are reported most in the last 30 days.
pub async fn summary(records: &Records, org: &str) -> ApiResult<Value> {
    let all = every(records, org, REPORTS).await?;
    let is = |r: &RecordView, key: &str, v: &str| text(&r.values, key).as_deref() == Some(v);
    let count = |status: &str| all.iter().filter(|r| is(r, "status", status)).count();
    let waits = |r: &&RecordView| is(r, "status", "open") || is(r, "status", "investigating");
    let urgent = |r: &&RecordView| is(r, "severity", "critical") || is(r, "severity", "high");
    let (day, month) = (format(now_ms() - DAY_MS), format(now_ms() - 30 * DAY_MS));
    let mut by: BTreeMap<String, u64> = BTreeMap::new();
    for r in all.iter().filter(|r| r.created_at > month) {
        if let Some(service) = text(&r.values, "service") {
            *by.entry(service).or_default() += 1;
        }
    }
    let mut services: Vec<(String, u64)> = by.into_iter().collect();
    services.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    services.truncate(5);
    let services: Vec<Value> = services
        .iter()
        .map(|(name, n)| json!({ "name": name, "count": n }))
        .collect();
    Ok(json!({
        "open": count("open"), "investigating": count("investigating"),
        "urgent": all.iter().filter(waits).filter(urgent).count(),
        "newToday": all.iter().filter(|r| r.created_at > day).count(), "services": services,
    }))
}

/// One report, what happened to it, and the other open reports about the same service.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let mut one = [live(records, org, REPORTS, id).await?];
    records
        .with_refs(org, records.module(REPORTS)?, &mut one)
        .await?;
    let [r] = one;
    let service = text(&r.values, "service");
    let mut like = every(records, org, REPORTS).await?;
    like.retain(|o| {
        let status = text(&o.values, "status").unwrap_or_default();
        o.id != r.id
            && !closed(&status)
            && service.is_some()
            && text(&o.values, "service") == service
    });
    like.reverse();
    like.truncate(10);
    let history = trail::of(records, org, &thing(id)).await?;
    Ok(json!({ "report": r, "similar": like, "history": history }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    pub status: String,
    /// low, medium, high or critical; left out, it stays.
    pub severity: Option<String>,
    pub resolution: Option<String>,
    pub version: Option<i64>,
}

/// Moves a report along. `version`: what the person saw, so two people never overwrite each other.
pub async fn advance(
    records: &Records,
    org: &str,
    id: &str,
    m: &Move,
    by: &str,
) -> ApiResult<Value> {
    if !STATES.contains(&m.status.as_str()) {
        return Err(field_error("status", "Choose one of the listed states."));
    }
    let mut r = live(records, org, REPORTS, id).await?;
    r.version = m.version.unwrap_or(r.version);
    let mut changes = Map::new();
    changes.insert("status".into(), json!(m.status));
    if let Some(severity) = &m.severity {
        changes.insert("severity".into(), json!(severity));
    }
    if let Some(words) = m.resolution.as_deref().map(str::trim) {
        changes.insert(
            "resolution".into(),
            json!(Some(words).filter(|w| !w.is_empty())),
        );
    }
    let mut after = r.values.clone();
    after.extend(changes);
    settle(&m.status, &mut after)?;
    let words = text(&after, "resolution").unwrap_or_default();
    save(records, org, REPORTS, &r, after, by).await?;
    let what = match m.status.as_str() {
        "open" => "Open again".to_owned(),
        "investigating" => "Looking into it".to_owned(),
        "resolved" => format!("Resolved. {words}"),
        _ => format!("Dismissed. {words}"),
    };
    trail::note(records, org, &thing(id), &what, by).await?;
    detail(records, org, id).await
}

// ---- What the person who reported it hears ----

/// A report as its reporter reads it, by its number: nothing about who works on it.
pub async fn look_up(records: &Records, org: &str, typed: &str) -> ApiResult<Value> {
    accepts_reports(records, org).await?;
    let typed = typed.trim().to_uppercase();
    let mut which = Map::new();
    which.insert("number".into(), json!(typed));
    let found = if typed.len() == number().len() {
        records.all(org, REPORTS, &which).await?.into_iter().next()
    } else {
        None
    };
    let r = found.filter(|r| r.deleted_at.is_none()).ok_or_else(|| {
        field_error(
            "number",
            "There is no report with this number. It looks like PR-ABCD-EFGH-JKLM.",
        )
    })?;
    let status = text(&r.values, "status").unwrap_or_default();
    let said = text(&r.values, "resolution").filter(|_| closed(&status));
    Ok(
        json!({ "number": typed, "summary": r.values.get("summary"), "status": status, "said": said,
        "reportedAt": r.created_at, "changedAt": r.updated_at }),
    )
}

/// Somebody moved a report along: the person who reported it gets an email, once for every step.
pub const HEARD: &str = "tech.status-reports.updated";

pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let moved = ev.data["changed"].as_array();
    if ev.kind != HEARD
        || ev.source != "tech"
        || !moved.is_some_and(|c| c.iter().any(|k| k == "status"))
    {
        return Ok(());
    }
    let word = |key: &str| ev.data["values"][key].as_str().unwrap_or_default();
    let (number, email) = (word("number"), word("reportedBy"));
    // Nobody hears about what they did themselves.
    if number.is_empty() || !is_email(email) || email.eq_ignore_ascii_case(&ev.actor) {
        return Ok(());
    }
    let stands = match word("status") {
        "open" => "It is open again.",
        "investigating" => "We are looking into it.",
        "resolved" => "It is solved.",
        _ => "We closed it.",
    };
    if !first_time(records, &ev.org_id, &format!("mail:{}", ev.id)).await? {
        return Ok(());
    }
    let page = PAGE.link(records, &ev.org_id).await?;
    let letter = Letter {
        kind: "status-report",
        about: thing(ev.data["id"].as_str().unwrap_or_default()),
        subject: format!("Your report {number}: {stands}"),
        lines: vec![
            format!("You told us: {}", word("summary")),
            stands.to_owned(),
        ],
        text: if closed(word("status")) {
            word("resolution").to_owned()
        } else {
            String::new()
        },
        button: page
            .as_ref()
            .and_then(|l| l["url"].as_str())
            .map(|u| ("See how it stands", format!("{u}?report={number}"))),
    };
    let to = [(email.to_owned(), None)];
    letter
        .send(records, &ev.org_id, &to, crate::monitors::SYSTEM)
        .await
}

/// What a report says, for the incident or the issue made from it.
fn told(r: &RecordView) -> String {
    let v = &r.values;
    let line = |label: &str, key: &str| text(v, key).map(|t| format!("{label}: {t}"));
    let lines = [
        text(v, "details"),
        line("Service", "service"),
        line("Page", "page"),
        line("Reported by", "reportedBy"),
    ];
    lines.into_iter().flatten().collect::<Vec<_>>().join("\n")
}

/// Makes the one `field` (an incident or an issue) of a report and links it.
async fn make(
    records: &Records,
    org: &str,
    id: &str,
    field: &str,
    by: &str,
) -> ApiResult<RecordView> {
    let r = live(records, org, REPORTS, id).await?;
    if text(&r.values, field).is_some() {
        return Err(refuse(format!("This report has an {field} already.")));
    }
    let v = &r.values;
    let severity = text(v, "severity").unwrap_or_default();
    let (module, values) = if field == "issue" {
        let priority = if severity == "critical" {
            "urgent"
        } else {
            &severity
        };
        (
            ISSUES,
            json!({ "title": v.get("summary"), "type": "bug", "priority": priority, "status": "to-do", "reportedBy": by,
                "description": told(&r) }),
        )
    } else {
        let level = match severity.as_str() {
            "critical" => "sev1",
            "high" => "sev2",
            "low" => "sev4",
            _ => "sev3",
        };
        (
            INCIDENTS,
            json!({ "title": v.get("summary"), "severity": level, "status": "investigating", "service": v.get("service"),
                "startedAt": format(now_ms()), "commander": by, "public": false }),
        )
    };
    let values = values.as_object().cloned().unwrap_or_default();
    let source = format!("tech.{REPORTS}:{id}");
    let made = records
        .create(org, module, &values, Some(source), &Actor::person(by))
        .await?;
    let mut link = Map::new();
    link.insert(field.into(), json!(made.id));
    if text(v, "status").as_deref() == Some("open") {
        link.insert("status".into(), json!("investigating"));
    }
    save(records, org, REPORTS, &r, link, by).await?;
    let what = format!("Made an {field} from it");
    trail::note(records, org, &thing(id), &what, by).await?;
    Ok(made)
}

pub async fn issue(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    make(records, org, id, "issue", by).await?;
    detail(records, org, id).await
}

pub async fn incident(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    let made = make(records, org, id, "incident", by).await?;
    let said = "We look into a problem that was reported.";
    incidents::note(records, org, &made.id, "investigating", said, by).await?;
    detail(records, org, id).await
}

// ---- The routes ----

pub fn router() -> Router<AppState> {
    let t = "/o/{org}/tech/reports";
    Router::new()
        .route(&format!("{t}/summary"), get(figures))
        .route(&format!("{t}/{{id}}"), get(one).put(moved))
        .route(&format!("{t}/{{id}}/issue"), post(to_issue))
        .route(&format!("{t}/{{id}}/incident"), post(to_incident))
}

type One = Path<(String, String)>;

async fn figures(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    member(&s, &h, &org).await?;
    summary(&s.records, &org).await.map(Json)
}

async fn one(State(s): State<AppState>, h: HeaderMap, Path((org, id)): One) -> Answer {
    member(&s, &h, &org).await?;
    detail(&s.records, &org, &id).await.map(Json)
}

async fn moved(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): One,
    Json(m): Json<Move>,
) -> Answer {
    let (user, _) = member(&s, &h, &org).await?;
    advance(&s.records, &org, &id, &m, &user.email)
        .await
        .map(Json)
}

async fn to_issue(State(s): State<AppState>, h: HeaderMap, Path((org, id)): One) -> Answer {
    let (user, _) = member(&s, &h, &org).await?;
    issue(&s.records, &org, &id, &user.email).await.map(Json)
}

async fn to_incident(State(s): State<AppState>, h: HeaderMap, Path((org, id)): One) -> Answer {
    let (user, _) = member(&s, &h, &org).await?;
    incident(&s.records, &org, &id, &user.email).await.map(Json)
}

// ---- A visitor's picture ----

pub fn public_router() -> Router<AppState> {
    Router::new().route("/tech/status/{token}/screenshots", post(picture))
}

/// `POST /api/tech/status/{token}/screenshots`: one picture as the whole body, at most 240 KB (the page makes it
/// smaller first). The answer's id goes into the report; a picture no report uses is removed by the engine.
async fn picture(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(token): Path<String>,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let missing = || ApiError::not_found("There is no status page at this address.");
    let fits = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if !(20..=100).contains(&token.len()) || !token.chars().all(fits) {
        return Err(missing());
    }
    s.limiter
        .check("tech-picture", client_ip(&h).as_deref(), &token, PICTURES)?;
    let ends = format!("/s/{token}$");
    let row = s
        .records
        .db
        .collection::<Document>(SETTINGS)
        .find_one(doc! { "statusLink.url": { "$regex": ends } })
        .await?
        .ok_or_else(missing)?;
    let org = row.get_str("_id").unwrap_or_default();
    accepts_reports(&s.records, org).await?;
    let mime = files::sniff(&body, "")
        .filter(|m| m.starts_with("image/"))
        .ok_or_else(|| field_error("screenshots", "Use a picture (PNG, JPEG, WebP or GIF)."))?;
    if body.len() > PICTURE_MAX {
        return Err(field_error(
            "screenshots",
            "Use a picture of at most 240 KB.",
        ));
    }
    let name = format!("screenshot.{}", mime.trim_start_matches("image/"));
    let kept = files::save(&s.records, org, VISITOR, &name, mime, &body).await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": kept.id }))))
}
