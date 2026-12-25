//! Staff PINs. A PIN is four to eight digits, kept only as a salted hash in the record's `detail`; five wrong tries lock
//! that person for ten minutes. A manager's PIN approves what a cashier may not do alone.

use crate::activity;
use crate::desk::{Desk, bad, flag, now_ms, text};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::token_hash;
use portal_engine::records::RecordView;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

pub const MODULE: &str = "staff";
const TRIES: i64 = 5;
const LOCK_MS: i64 = 10 * 60 * 1000;

/// A manager's yes: who they are and their PIN.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Approval {
    /// The manager's staff id.
    pub staff: String,
    pub pin: String,
}

fn hash(org: &str, id: &str, pin: &str) -> String {
    token_hash(&format!("pos-pin:{org}:{id}:{pin}"))
}

fn pin_ok(pin: &str) -> bool {
    (4..=8).contains(&pin.len()) && pin.chars().all(|c| c.is_ascii_digit())
}

/// Who may set PINs: owners and admins.
pub async fn set_pin(d: &Desk<'_>, id: &str, pin: &str) -> ApiResult<RecordView> {
    d.boss_only("set a PIN")?;
    if !pin_ok(pin) {
        return Err(bad("pin", "Use 4 to 8 digits."));
    }
    let rec = d.get(MODULE, id).await?;
    let detail = doc! { "pin": { "hash": hash(d.org, id, pin), "fails": 0_i64, "until": 0_i64 } };
    d.put_detail(MODULE, id, detail).await?;
    let set = crate::desk::values(json!({ "pinSet": true }));
    let rec = d.change(MODULE, &rec, set).await?;
    let said = format!("Set the PIN of {}", text(&rec.values, "name"));
    activity::note(d, "staff", &said, id).await;
    Ok(rec)
}

fn denied() -> ApiError {
    ApiError::forbidden("That PIN is not right.")
}

/// The staff member whose PIN this is, or 403. Counts the wrong tries.
pub async fn check(d: &Desk<'_>, id: &str, pin: &str) -> ApiResult<RecordView> {
    let Some(rec) = d.maybe(MODULE, id).await? else {
        return Err(denied());
    };
    if !flag(&rec.values, "active") {
        return Err(ApiError::forbidden(
            "This person no longer works at the counter.",
        ));
    }
    let pins: Document = d
        .detail(MODULE, id)
        .await?
        .get_document("pin")
        .cloned()
        .unwrap_or_default();
    if pins.get_i64("until").unwrap_or(0) > now_ms() {
        return Err(ApiError::forbidden(
            "Too many wrong PINs. Try again in ten minutes.",
        ));
    }
    let want = pins.get_str("hash").unwrap_or_default();
    let coll = d.r.coll(MODULE);
    let key = doc! { "_id": id, "orgId": d.org };
    if want.is_empty() || hash(d.org, id, pin) != want {
        let fails = pins.get_i64("fails").unwrap_or(0) + 1;
        let until = if fails >= TRIES {
            now_ms() + LOCK_MS
        } else {
            0
        };
        let set = doc! { "detail.pin.fails": if fails >= TRIES { 0 } else { fails }, "detail.pin.until": until };
        coll.update_one(key, doc! { "$set": set }).await?;
        return Err(denied());
    }
    if pins.get_i64("fails").unwrap_or(0) > 0 {
        coll.update_one(key, doc! { "$set": { "detail.pin.fails": 0_i64 } })
            .await?;
    }
    Ok(rec)
}

/// A manager's approval; returns the manager's name. 428 when it is missing, 403 when it is wrong.
pub async fn approve(d: &Desk<'_>, a: Option<&Approval>, what: &str) -> ApiResult<String> {
    let Some(a) = a.filter(|a| !a.staff.is_empty() || !a.pin.is_empty()) else {
        return Err(ApiError::new(
            axum::http::StatusCode::PRECONDITION_REQUIRED,
            format!("A manager's PIN is needed {what}."),
        ));
    };
    let rec = check(d, &a.staff, &a.pin).await?;
    if text(&rec.values, "role") != "manager" {
        return Err(ApiError::forbidden("Only a manager can approve this."));
    }
    Ok(text(&rec.values, "name").to_owned())
}

/// The people who can approve: active managers with a PIN.
pub async fn managers(d: &Desk<'_>) -> ApiResult<Vec<serde_json::Value>> {
    let found = d
        .find(
            MODULE,
            doc! { "values.role": "manager", "values.active": true, "values.pinSet": true },
        )
        .await?;
    Ok(found
        .iter()
        .map(|m| json!({ "id": m.id, "name": text(&m.values, "name") }))
        .collect())
}

/// Stops a hand edit from setting or clearing the PIN flag: only [`set_pin`] does.
pub fn keep_pin_flag(values: &mut crate::desk::Values, current: Option<&RecordView>) {
    let was = current.is_some_and(|c| flag(&c.values, "pinSet"));
    values.insert("pinSet".into(), json!(was));
}
