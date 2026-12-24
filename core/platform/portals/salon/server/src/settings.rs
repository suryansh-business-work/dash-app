//! The rules each organization sets for itself: how far apart the offered times are, and what clients hear.

use crate::kit::{Rules, invalid, rules_of};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Settings {
    /// Minutes between the times offered for an appointment (5 to 120).
    pub slot_minutes: u32,
    /// Hours before an appointment its reminder is sent (0: no reminders).
    pub reminder_hours: u32,
    /// Clients get messages about their appointments, packages and bills.
    pub notify_clients: bool,
    pub saved_at: String,
    pub saved_by: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            slot_minutes: 15,
            reminder_hours: 24,
            notify_clients: true,
            saved_at: String::new(),
            saved_by: String::new(),
        }
    }
}

impl Rules for Settings {
    const COLL: &'static str = "_salon_settings";

    fn check(&self) -> ApiResult<()> {
        if !(5..=120).contains(&self.slot_minutes) {
            return Err(invalid("slotMinutes", "Use 5 to 120."));
        }
        if self.reminder_hours > 168 {
            return Err(invalid("reminderHours", "Use 0 to 168."));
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
