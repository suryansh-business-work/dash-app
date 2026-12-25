//! The status page: what an organization's visitors see without signing in, at a link only its owners and admins make.
//! It shows the monitors marked "On the status page" with 90 days of uptime, the incidents and planned work marked the
//! same way, and takes reports of problems, which arrive as status reports.

use crate::clock::{DAY_MS, MINUTE_MS, flag, format, list, now_ms, parse, text};
use crate::incidents::{self, INCIDENTS, MAINTENANCE};
use crate::monitors::{self, Watched, touches};
use crate::pages::Online;
use crate::reports::{self, REPORTS};
use crate::routes::{every, field_error};
use crate::settings;
use crate::{store, subscribers};
use mongodb::bson::{DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::{PageCtx, PublicPage};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_email;
use serde_json::{Map, Value, json};

/// The page and its link.
pub const PAGE: Online = Online {
    kind: "status",
    field: "statusLink",
};
/// Pictures one report may hold.
const SCREENSHOTS: usize = 3;
/// Reports the page takes in one day, so a script cannot fill the portal.
const REPORTS_A_DAY: u64 = 200;
pub const VISITOR: &str = "status-page@visitor";

pub fn page() -> PublicPage {
    PublicPage::new(PAGE.kind, |ctx: PageCtx| async move {
        seen(&ctx.records, &ctx.org).await
    })
    .on_submit(|ctx, body| async move {
        match body["step"].as_str() {
            Some("subscribe") => subscribers::ask(&ctx.records, &ctx.org, &body).await,
            Some("look-up") => {
                let number = body["number"].as_str().unwrap_or_default();
                reports::look_up(&ctx.records, &ctx.org, number).await
            }
            _ => report(&ctx.records, &ctx.org, &body).await,
        }
    })
}

// ---- What it shows ----

/// What a service says: planned work first, then an outage, then an open incident about it.
fn service_state(w: &Watched, planned: &[RecordView], open: &[RecordView]) -> &'static str {
    let name = w.name();
    if planned.iter().any(|p| touches(p, &name)) {
        "maintenance"
    } else if w.state.up == Some(false) {
        "down"
    } else if open.iter().any(|i| touches(i, &name)) {
        "degraded"
    } else if w.state.up.is_none() {
        "unknown"
    } else {
        "operational"
    }
}

/// The whole page in one word: the worst a visitor should know.
fn overall(states: &[&str], open: &[RecordView]) -> &'static str {
    let down = states.iter().filter(|s| **s == "down").count();
    if down > 0 && down == states.len() {
        "down"
    } else if down > 0
        || open
            .iter()
            .any(|i| text(&i.values, "severity").as_deref() == Some("sev1"))
    {
        "partial"
    } else if !open.is_empty() || states.contains(&"degraded") {
        "degraded"
    } else if states.contains(&"maintenance") {
        "maintenance"
    } else {
        "operational"
    }
}

/// The page as its visitors see it. Nothing internal is in it: no addresses, leads, notes or names of people.
pub async fn seen(records: &Records, org: &str) -> ApiResult<Value> {
    let now = now_ms();
    let kept = settings::merged(store::settings(&records.db, org).await?.as_ref());
    let words = &kept["status-page"];
    let watched = monitors::watched(records, org).await?;
    let planned: Vec<RecordView> = shown_of(records, org, MAINTENANCE).await?;
    let under_way: Vec<RecordView> = planned
        .iter()
        .filter(|w| incidents::maintenance_status(w, now) == "in-progress")
        .cloned()
        .collect();
    let mut all = shown_of(records, org, INCIDENTS).await?;
    let when = |r: &RecordView, key: &str| text(&r.values, key).as_deref().and_then(parse);
    all.retain(|i| {
        text(&i.values, "status").as_deref() != Some("resolved")
            || when(i, "resolvedAt").is_some_and(|t| now - t < monitors::SHOWN_DAYS * DAY_MS)
    });
    all.sort_by_key(|i| std::cmp::Reverse(when(i, "startedAt")));
    all.truncate(30);
    let (done, open): (Vec<RecordView>, Vec<RecordView>) = all
        .into_iter()
        .partition(|i| text(&i.values, "status").as_deref() == Some("resolved"));
    let public: Vec<&Watched> = watched
        .iter()
        .filter(|w| flag(&w.record.values, "public") && flag(&w.record.values, "enabled"))
        .collect();
    let states: Vec<&str> = public
        .iter()
        .map(|w| service_state(w, &under_way, &open))
        .collect();
    let services: Vec<Value> = public
        .iter()
        .zip(&states)
        .map(|(w, state)| {
            let v = &w.record.values;
            json!({ "name": w.name(), "group": text(v, "group"), "description": text(v, "description"),
                "state": state, "uptime": w.uptime(monitors::SHOWN_DAYS), "days": w.bars() })
        })
        .collect();
    let ids: Vec<String> = open.iter().chain(&done).map(|i| i.id.clone()).collect();
    let lines = incidents::timelines(records, org, &ids).await?;
    let said = |i: &RecordView| {
        let v = &i.values;
        let updates: Vec<Value> = lines
            .get(&i.id)
            .into_iter()
            .flatten()
            .map(|u| json!({ "status": u["status"], "message": u["message"], "at": u["at"] }))
            .collect();
        json!({ "title": v.get("title"), "severity": v.get("severity"), "status": v.get("status"),
            "impact": v.get("impact"), "services": v.get("services"), "startedAt": v.get("startedAt"),
            "resolvedAt": v.get("resolvedAt"), "updates": updates })
    };
    let mut coming: Vec<&RecordView> = planned
        .iter()
        .filter(|w| {
            ["scheduled", "in-progress"].contains(&incidents::maintenance_status(w, now).as_str())
        })
        .collect();
    coming.sort_by_key(|w| when(w, "startsAt"));
    let maintenance: Vec<Value> = coming
        .iter()
        .map(|w| {
            let v = &w.values;
            json!({ "title": v.get("title"), "details": v.get("details"), "services": v.get("services"),
                "startsAt": v.get("startsAt"), "endsAt": v.get("endsAt"), "status": incidents::maintenance_status(w, now) })
        })
        .collect();
    let checked = public
        .iter()
        .map(|w| w.state.checked_at)
        .max()
        .filter(|t| *t > 0);
    Ok(json!({
        "title": words["title"], "intro": words["intro"], "acceptReports": words["acceptReports"],
        "acceptSubscribers": words["acceptSubscribers"],
        "overall": overall(&states, &open), "checkedAt": checked.map(format), "services": services,
        "open": open.iter().map(said).collect::<Vec<_>>(), "past": done.iter().map(said).collect::<Vec<_>>(),
        "maintenance": maintenance,
    }))
}

async fn shown_of(records: &Records, org: &str, module: &str) -> ApiResult<Vec<RecordView>> {
    let mut all = every(records, org, module).await?;
    all.retain(|r| flag(&r.values, "public"));
    Ok(all)
}

// ---- What visitors send ----

/// The page's words, when it takes reports.
pub async fn accepts_reports(records: &Records, org: &str) -> ApiResult<()> {
    let kept = settings::merged(store::settings(&records.db, org).await?.as_ref());
    if kept["status-page"]["acceptReports"] == json!(true) {
        Ok(())
    } else {
        Err(ApiError::forbidden("This page takes no reports."))
    }
}

/// The pictures a report names, when they are there.
async fn pictures(records: &Records, org: &str, body: &Value) -> ApiResult<Vec<Value>> {
    let ids: Vec<String> = list(body.as_object().unwrap_or(&Map::new()), "screenshots");
    if ids.len() > SCREENSHOTS {
        return Err(field_error("screenshots", "Send at most 3 pictures."));
    }
    let found = portal_engine::files::lookup(&records.db, org, &ids).await?;
    Ok(ids
        .iter()
        .filter_map(|id| found.get(id).map(portal_engine::files::FileMeta::json))
        .collect())
}

/// A visitor's problem, kept as a status report. A filled `website` field is a robot's: it hears "thanks" and nothing
/// is kept.
async fn report(records: &Records, org: &str, body: &Value) -> ApiResult<Value> {
    accepts_reports(records, org).await?;
    let said = |key: &str| body[key].as_str().unwrap_or_default().trim().to_owned();
    if !said("website").is_empty() {
        return Ok(json!({ "saved": true }));
    }
    let (summary, details, email, service) = (
        said("summary"),
        said("details"),
        said("email"),
        said("service"),
    );
    let long = |s: &str, max: usize| s.chars().count() > max;
    if summary.is_empty() || long(&summary, 150) {
        return Err(field_error(
            "summary",
            "Say what is wrong in one line, at most 150 characters.",
        ));
    }
    if long(&details, 4000) {
        return Err(field_error("details", "Use at most 4000 characters."));
    }
    if !email.is_empty() && !is_email(&email) {
        return Err(field_error(
            "email",
            "Enter an email address like name@example.com.",
        ));
    }
    if long(&service, 80) {
        return Err(field_error("service", "Choose one of the services."));
    }
    let day_ago = DateTime::from_millis(now_ms() - DAY_MS);
    let today = records
        .coll(REPORTS)
        .count_documents(
            doc! { "orgId": org, "createdBy": VISITOR, "createdAt": { "$gte": day_ago } },
        )
        .await?;
    if today >= REPORTS_A_DAY {
        return Err(ApiError::new(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "We have many reports already, so the team is surely on it. Try again later.",
        ));
    }
    let screenshots = pictures(records, org, body).await?;
    let some = |s: &str| if s.is_empty() { Value::Null } else { json!(s) };
    let number = reports::number();
    let values = json!({ "number": number, "summary": summary, "details": some(&details), "reportedBy": some(&email),
        "service": some(&service), "page": "Status page", "status": "open", "severity": "medium",
        "screenshots": screenshots });
    let values = values.as_object().cloned().unwrap_or_default();
    records
        .create(org, REPORTS, &values, None, &Actor::person(VISITOR))
        .await?;
    Ok(json!({ "saved": true, "number": number }))
}

/// The status page as its own people see it: the link, what visitors see, and the open incidents with every update.
pub async fn desk(records: &Records, org: &str) -> ApiResult<Value> {
    let mut open = every(records, org, INCIDENTS).await?;
    open.retain(|i| text(&i.values, "status").as_deref() != Some("resolved"));
    open.reverse();
    let ids: Vec<String> = open.iter().map(|i| i.id.clone()).collect();
    let mut lines = incidents::timelines(records, org, &ids).await?;
    let open: Vec<Value> = open
        .iter()
        .map(|i| json!({ "incident": i, "updates": lines.remove(&i.id).unwrap_or_default() }))
        .collect();
    let late = now_ms() - 70 * MINUTE_MS;
    let quiet = monitors::watched(records, org)
        .await?
        .iter()
        .filter(|w| {
            flag(&w.record.values, "enabled") && w.state.checked_at > 0 && w.state.checked_at < late
        })
        .count();
    Ok(
        json!({ "link": PAGE.link(records, org).await?, "subscribers": subscribers::count(records, org).await?, "page": seen(records, org).await?, "open": open, "quiet": quiet }),
    )
}
