//! The rules each organization sets for itself: which orders need a yes, how prices are written, how long a table is
//! kept, and what guests hear.

use crate::kit::{Rules, invalid, rules_of};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Settings {
    /// Orders from the table QR and the app go to the kitchen without a yes from the team.
    pub auto_accept: bool,
    /// Prices on the menu have the tax in them.
    pub tax_included: bool,
    /// Guests may pay online, through the gateway connected in Integrations.
    pub pay_online: bool,
    /// Guests may ask to pay the rider in cash.
    pub cash_on_delivery: bool,
    /// How long a reservation keeps its table.
    pub table_minutes: u32,
    /// The most guests an app may book a table for.
    pub most_guests: u32,
    /// Hours before a reservation at which its guest is reminded (0: never).
    pub remind_hours: u32,
    /// Guests get messages about their orders and reservations.
    pub notify_guests: bool,
    pub saved_at: String,
    pub saved_by: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_accept: false,
            tax_included: false,
            pay_online: false,
            cash_on_delivery: true,
            table_minutes: 90,
            most_guests: 10,
            remind_hours: 3,
            notify_guests: true,
            saved_at: String::new(),
            saved_by: String::new(),
        }
    }
}

impl Rules for Settings {
    const COLL: &'static str = "_dine_settings";

    fn check(&self) -> ApiResult<()> {
        if !(15..=600).contains(&self.table_minutes) {
            return Err(invalid("tableMinutes", "Use 15 to 600."));
        }
        if !(1..=100).contains(&self.most_guests) {
            return Err(invalid("mostGuests", "Use 1 to 100."));
        }
        if self.remind_hours > 72 {
            return Err(invalid("remindHours", "Use 0 to 72."));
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
