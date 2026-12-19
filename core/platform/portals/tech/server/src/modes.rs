//! Which of DashApp's own portals are closed for a while: maintenance, or not open yet. Only the platform team sets
//! it, with the words people read and, when wanted, a beginning and an end. Tech keeps the setting and tells every
//! portal who is closed now (`tech.portal-modes.snapshot`): when it changes, when a time comes, and when a portal
//! starts and asks (`platform.snapshot.requested`). Closing the door is up to each portal's engine.
//!
//! Tech itself is never closed, or nobody could open anything again.

use crate::clock::{format, now_ms, parse};
use crate::monitors::whole;
use crate::routes::{field_error, platform};
use crate::trail;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, put};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};

const MODES: &str = "tech_portal_modes";
/// The row that remembers what the portals were told last.
const TOLD: &str = "told";
/// The place of DashApp's own history.
const PLACE: &str = "platform";
const KINDS: [&str; 3] = ["live", "maintenance", "coming-soon"];

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(MODES)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    mode: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    starts_at: Option<String>,
    #[serde(default)]
    ends_at: Option<String>,
}

/// Whether a setting counts at `now`.
fn counts(d: &Document, now: i64) -> bool {
    let (from, to) = (whole(d, "startsAt"), whole(d, "endsAt"));
    d.get_str("mode").is_ok_and(|m| m != "live") && from <= now && (to == 0 || now < to)
}

fn shown(d: &Document, now: i64) -> Value {
    let word = |k: &str| d.get_str(k).unwrap_or_default();
    let at = |k: &str| Some(whole(d, k)).filter(|t| *t > 0).map(format);
    json!({
        "portal": word("_id"), "mode": word("mode"), "message": word("message"), "startsAt": at("startsAt"),
        "endsAt": at("endsAt"), "by": word("by"), "at": at("at"), "now": counts(d, now),
    })
}

async fn kept(records: &Records) -> ApiResult<Vec<Document>> {
    let rows = table(records)
        .find(doc! { "_id": { "$ne": TOLD } })
        .sort(doc! { "_id": 1 })
        .await?;
    Ok(rows.try_collect().await?)
}

/// Every portal with its setting.
pub async fn all(records: &Records) -> ApiResult<Value> {
    let (rows, now) = (kept(records).await?, now_ms());
    let items: Vec<Value> = catalog()
        .apps
        .iter()
        .filter(|a| a.id != records.def.id)
        .map(|a| {
            let row = rows.iter().find(|d| d.get_str("_id") == Ok(&a.id));
            let mut v = row.map_or_else(
                || json!({ "portal": a.id, "mode": "live", "message": "", "now": false }),
                |d| shown(d, now),
            );
            v["name"] = json!(a.name);
            v
        })
        .collect();
    Ok(json!({ "items": items, "history": trail::under(records, PLACE, "mode:").await? }))
}

pub async fn change(records: &Records, portal: &str, c: &Change, by: &str) -> ApiResult<Value> {
    let known = catalog().apps.iter().find(|a| a.id == portal);
    let Some(app) = known.filter(|a| a.id != records.def.id) else {
        return Err(ApiError::not_found("This portal cannot be closed here."));
    };
    if !KINDS.contains(&c.mode.as_str()) {
        return Err(field_error("mode", "Choose one of the listed modes."));
    }
    let message = c.message.trim();
    if message.chars().count() > 400 {
        return Err(field_error("message", "Use at most 400 characters."));
    }
    let time = |key: &str, raw: &Option<String>| match raw.as_deref().map(str::trim) {
        None | Some("") => Ok(0),
        Some(t) => parse(t).ok_or_else(|| field_error(key, "Pick a day and a time.")),
    };
    let (from, to) = (time("startsAt", &c.starts_at)?, time("endsAt", &c.ends_at)?);
    if to > 0 && to <= from.max(now_ms()) {
        return Err(field_error(
            "endsAt",
            "It ends later than now, and after it starts.",
        ));
    }
    let at = |t: i64| {
        if t > 0 {
            Bson::DateTime(DateTime::from_millis(t))
        } else {
            Bson::Null
        }
    };
    let row = doc! { "mode": &c.mode, "message": message, "startsAt": at(from), "endsAt": at(to), "by": by, "at": DateTime::now() };
    table(records)
        .update_one(doc! { "_id": portal }, doc! { "$set": row })
        .upsert(true)
        .await?;
    let mut what = format!("{}: {}", app.name, c.mode.replace('-', " "));
    if from > 0 {
        what += &format!(" from {}", format(from));
    }
    if to > 0 {
        what += &format!(" until {}", format(to));
    }
    trail::note(records, PLACE, &format!("mode:{portal}"), &what, by).await?;
    tell(records, true).await?;
    all(records).await
}

/// Tells every portal which ones are closed now; without `anyway` only when that is not what they heard last.
pub async fn tell(records: &Records, anyway: bool) -> ApiResult<()> {
    let now = now_ms();
    let closed: Vec<Value> = kept(records)
        .await?
        .iter()
        .filter(|d| counts(d, now))
        .map(|d| {
            let v = shown(d, now);
            json!({ "portal": v["portal"], "mode": v["mode"], "message": v["message"], "endsAt": v["endsAt"] })
        })
        .collect();
    let said = json!(closed).to_string();
    let last = table(records).find_one(doc! { "_id": TOLD }).await?;
    let last = last.as_ref().and_then(|d| d.get_str("said").ok());
    if !anyway && last.unwrap_or("[]") == said {
        return Ok(());
    }
    let data = json!({ "closed": closed, "at": format(now) });
    let ev = Envelope::new("tech.portal-modes.snapshot", "tech", PLACE, "", 0, data);
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    table(records)
        .update_one(doc! { "_id": TOLD }, doc! { "$set": { "said": said } })
        .upsert(true)
        .await?;
    Ok(())
}

pub fn router() -> Router<AppState> {
    let t = "/o/{org}/tech/portal-modes";
    Router::new()
        .route(t, get(list))
        .route(&format!("{t}/{{portal}}"), put(save))
}

type Answer = ApiResult<Json<Value>>;

async fn list(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    platform(&s, &h, &org).await?;
    Ok(Json(all(&s.records).await?))
}

async fn save(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, portal)): Path<(String, String)>,
    Json(c): Json<Change>,
) -> Answer {
    let by = platform(&s, &h, &org).await?.email;
    Ok(Json(change(&s.records, &portal, &c, &by).await?))
}
