//! The rules each organization sets for itself: how far apart the offered times are, and what clients hear.

use crate::kit::{invalid, load_rules, now_ms, save_rules, stamp};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const COLL: &str = "_salon_settings";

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

pub async fn load(records: &Records, org: &str) -> ApiResult<Settings> {
    load_rules(records, org, COLL).await
}

pub async fn save(records: &Records, org: &str, s: Settings, by: &str) -> ApiResult<Settings> {
    if !(5..=120).contains(&s.slot_minutes) {
        return Err(invalid("slotMinutes", "Use 5 to 120."));
    }
    if s.reminder_hours > 168 {
        return Err(invalid("reminderHours", "Use 0 to 168."));
    }
    let s = Settings {
        saved_at: stamp(now_ms()),
        saved_by: by.to_owned(),
        ..s
    };
    save_rules(records, org, COLL, &s).await?;
    Ok(s)
}
