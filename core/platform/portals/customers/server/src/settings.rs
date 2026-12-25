//! The rules each organization sets for itself: what earns points, how long they last, and what customers hear.

use crate::kit::{Rules, invalid, rules_of};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The portals whose sales can earn points here. The shop and the laundry keep points of their own.
pub const EARNERS: [&str; 5] = ["pos", "salon", "bookings", "dine", "realstate"];

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Settings {
    /// Customers earn points for what they buy.
    pub loyalty_on: bool,
    /// How much a customer spends for one point.
    pub spend_per_point: f64,
    /// Portals whose sales earn points.
    pub earn_in: Vec<String>,
    /// Days after which points that were not used are lost (0: never).
    pub expire_days: u32,
    /// Days before points are lost at which their owner is told (0: never).
    pub remind_days: u32,
    /// Points for a customer who signs up in an app.
    pub welcome_points: u32,
    /// Points on a customer's birthday.
    pub birthday_points: u32,
    /// Customers can send friends, and both get points after the friend's first order or visit.
    pub referrals_on: bool,
    /// Points for a customer whose friend came.
    pub referral_points: u32,
    /// Points for the friend.
    pub friend_points: u32,
    /// Customers get messages about points, vouchers and answers to their feedback.
    pub notify_customers: bool,
    pub saved_at: String,
    pub saved_by: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            loyalty_on: false,
            spend_per_point: 100.0,
            earn_in: ["pos", "salon", "bookings", "dine"]
                .map(str::to_owned)
                .to_vec(),
            expire_days: 0,
            remind_days: 7,
            welcome_points: 0,
            birthday_points: 0,
            referrals_on: false,
            referral_points: 50,
            friend_points: 50,
            notify_customers: true,
            saved_at: String::new(),
            saved_by: String::new(),
        }
    }
}

impl Rules for Settings {
    const COLL: &'static str = "_customers_settings";

    fn check(&self) -> ApiResult<()> {
        if !(0.01..=1_000_000.0).contains(&self.spend_per_point) {
            return Err(invalid("spendPerPoint", "Use 0.01 to 1000000."));
        }
        if self.earn_in.iter().any(|p| !EARNERS.contains(&p.as_str())) {
            return Err(invalid("earnIn", "Choose from the list."));
        }
        if self.expire_days > 3650 {
            return Err(invalid("expireDays", "Use 0 to 3650."));
        }
        for (field, n) in [
            ("welcomePoints", self.welcome_points),
            ("birthdayPoints", self.birthday_points),
            ("referralPoints", self.referral_points),
            ("friendPoints", self.friend_points),
        ] {
            if n > 100_000 {
                return Err(invalid(field, "Use 0 to 100000."));
            }
        }
        if self.remind_days > 90 {
            return Err(invalid("remindDays", "Use 0 to 90."));
        }
        if self.referrals_on && !self.loyalty_on {
            return Err(invalid("referralsOn", "Turn on points first."));
        }
        if self.referrals_on && self.referral_points + self.friend_points == 0 {
            return Err(invalid("referralPoints", "Give points to one of the two."));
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
