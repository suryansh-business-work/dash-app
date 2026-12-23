//! The rules each organization sets for itself: what a worker earns for a piece at each stage, what a rider earns for
//! a stop, loyalty points, who hears about low stock, and whether customers get WhatsApp updates.

use crate::kit::{Desk, invalid, now_ms, stamp};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use mongodb::bson::{self, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

const COLL: &str = "_laundry_settings";

/// Stages a worker is paid for, piece by piece.
pub const PAID_STAGES: [&str; 8] = [
    "sorting",
    "stain",
    "washing",
    "dry-cleaning",
    "drying",
    "ironing",
    "quality",
    "packing",
];

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Settings {
    /// What a worker earns for one piece finished at a stage, such as { "ironing": 4 }.
    pub stage_rates: BTreeMap<String, f64>,
    /// An express piece pays this many times the rate (1 to 3).
    pub express_factor: f64,
    /// What a rider earns for each pickup or delivery done.
    pub stop_rate: f64,
    /// Taken from the responsible worker's wages for each piece quality sends back.
    pub rework_penalty: f64,
    /// Loyalty points a customer earns for every 100 of an order's total.
    pub points_per_100: f64,
    /// Where low stock, machine breakdowns and new claims are mailed (empty: nobody).
    pub alert_email: String,
    /// Customers hear by WhatsApp (or email when they have no phone) when an order moves.
    pub notify_customers: bool,
    /// Address of the customer page, such as https://laundry.example.com/track (empty: this portal's own page).
    pub tracking_url: String,
    pub saved_at: String,
    pub saved_by: String,
}

impl Default for Settings {
    fn default() -> Self {
        let rates = [
            ("sorting", 0.5),
            ("stain", 3.0),
            ("washing", 1.0),
            ("dry-cleaning", 4.0),
            ("drying", 0.5),
            ("ironing", 3.0),
            ("quality", 0.5),
            ("packing", 0.5),
        ];
        Self {
            stage_rates: rates.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
            express_factor: 1.5,
            stop_rate: 15.0,
            rework_penalty: 5.0,
            points_per_100: 1.0,
            alert_email: String::new(),
            notify_customers: true,
            tracking_url: String::new(),
            saved_at: String::new(),
            saved_by: String::new(),
        }
    }
}

impl Settings {
    pub fn rate(&self, stage: &str) -> f64 {
        self.stage_rates.get(stage).copied().unwrap_or(0.0)
    }

    /// Checks what an owner saves.
    pub fn check(&self) -> ApiResult<()> {
        for (stage, rate) in &self.stage_rates {
            if !PAID_STAGES.contains(&stage.as_str()) {
                return Err(invalid(
                    "stageRates",
                    format!("{stage} is not a stage that is paid by the piece."),
                ));
            }
            if !(0.0..=10_000.0).contains(rate) {
                return Err(invalid("stageRates", "Rates are 0 to 10000."));
            }
        }
        if !(1.0..=3.0).contains(&self.express_factor) {
            return Err(invalid("expressFactor", "Use 1 to 3."));
        }
        for (field, v) in [
            ("stopRate", self.stop_rate),
            ("reworkPenalty", self.rework_penalty),
            ("pointsPer100", self.points_per_100),
        ] {
            if !(0.0..=10_000.0).contains(&v) {
                return Err(invalid(field, "Use 0 to 10000."));
            }
        }
        let mail = self.alert_email.trim();
        if !mail.is_empty() && !portal_engine::values::is_email(mail) {
            return Err(invalid("alertEmail", "Enter an email address."));
        }
        let url = self.tracking_url.trim();
        if !url.is_empty() && !url.starts_with("https://") {
            return Err(invalid("trackingUrl", "Use an https:// address."));
        }
        Ok(())
    }
}

pub async fn load(records: &Records, org: &str) -> ApiResult<Settings> {
    let found = records
        .db
        .collection::<Document>(COLL)
        .find_one(doc! { "_id": org })
        .await?;
    let Some(mut d) = found else {
        return Ok(Settings::default());
    };
    d.remove("_id");
    Ok(bson::from_document(d).unwrap_or_default())
}

pub async fn get(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Settings>> {
    Desk::of(&st, &h, &org).await?;
    Ok(Json(load(&st.records, &org).await?))
}

pub async fn put(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Json<Settings>> {
    let desk = Desk::of(&st, &h, &org).await?;
    desk.boss("change the rules and wages")?;
    Ok(Json(save(&st.records, &org, body, &desk.email).await?))
}

pub async fn save(records: &Records, org: &str, body: Value, by: &str) -> ApiResult<Settings> {
    let mut s: Settings =
        serde_json::from_value(body).map_err(|e| invalid("settings", e.to_string()))?;
    s.check()?;
    s.alert_email = s.alert_email.trim().to_lowercase();
    s.tracking_url = s.tracking_url.trim().to_owned();
    s.saved_at = stamp(now_ms());
    s.saved_by = by.to_owned();
    let d = bson::to_document(&s).map_err(|e| ApiError::internal(&e))?;
    records
        .db
        .collection::<Document>(COLL)
        .replace_one(doc! { "_id": org }, d)
        .upsert(true)
        .await?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_what_is_saved() {
        let ok = Settings::default();
        assert!(ok.check().is_ok());
        assert!((ok.rate("ironing") - 3.0).abs() < 1e-9 && ok.rate("delivered") == 0.0);
        let bad = |f: &dyn Fn(&mut Settings)| {
            let mut s = Settings::default();
            f(&mut s);
            s.check().is_err()
        };
        assert!(bad(&|s| {
            s.stage_rates.insert("delivered".into(), 1.0);
        }));
        assert!(bad(&|s| {
            s.stage_rates.insert("ironing".into(), -1.0);
        }));
        assert!(bad(&|s| s.express_factor = 4.0));
        assert!(bad(&|s| s.stop_rate = -2.0));
        assert!(bad(&|s| s.alert_email = "nope".into()));
        assert!(bad(&|s| s.tracking_url = "http://x".into()));
    }
}
