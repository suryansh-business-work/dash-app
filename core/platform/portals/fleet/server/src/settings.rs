//! The rules each organization sets for itself: how riders are found, how a delivery is proven, what a rider earns, and
//! what customers hear.

use crate::kit::{Rules, invalid, rules_of};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const PROOFS: [&str; 4] = ["code", "photo", "signature", "none"];

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Settings {
    /// New jobs are offered to the nearest free rider by themselves.
    pub auto_offer: bool,
    /// How long a rider may think about an offer.
    pub offer_seconds: u32,
    /// The most jobs a rider has at once.
    pub most_jobs: u32,
    /// Riders further away than this get no offer.
    pub radius_km: f64,
    /// How a drop is proven: code, photo, signature or none.
    pub proof: String,
    pub pay_per_job: f64,
    pub pay_per_km: f64,
    /// A rider also earns with a job that could not be delivered.
    pub pay_failed: bool,
    /// Customers get messages about their deliveries.
    pub notify_customers: bool,
    pub saved_at: String,
    pub saved_by: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_offer: true,
            offer_seconds: 60,
            most_jobs: 2,
            radius_km: 8.0,
            proof: "code".into(),
            pay_per_job: 30.0,
            pay_per_km: 5.0,
            pay_failed: true,
            notify_customers: true,
            saved_at: String::new(),
            saved_by: String::new(),
        }
    }
}

impl Rules for Settings {
    const COLL: &'static str = "_fleet_settings";

    fn check(&self) -> ApiResult<()> {
        if !(15..=900).contains(&self.offer_seconds) {
            return Err(invalid("offerSeconds", "Use 15 to 900."));
        }
        if !(1..=20).contains(&self.most_jobs) {
            return Err(invalid("mostJobs", "Use 1 to 20."));
        }
        if !(0.5..=200.0).contains(&self.radius_km) {
            return Err(invalid("radiusKm", "Use 0.5 to 200."));
        }
        if !PROOFS.contains(&self.proof.as_str()) {
            let why = "Choose code, photo, signature or none.";
            return Err(invalid("proof", why));
        }
        for (field, pay) in [
            ("payPerJob", self.pay_per_job),
            ("payPerKm", self.pay_per_km),
        ] {
            if !(0.0..=100_000.0).contains(&pay) {
                return Err(invalid(field, "Use 0 to 100000."));
            }
        }
        Ok(())
    }

    fn sign(&mut self, at: String, by: String) {
        self.saved_at = at;
        self.saved_by = by;
    }
}

pub async fn load(records: &Records, org: &str) -> ApiResult<Settings> {
    rules_of(records, org).await
}
