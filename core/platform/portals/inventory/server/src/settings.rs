//! The rules each organization sets for itself: whether stock may go below zero, and what happens when an item runs low.

use crate::kit::{Rules, invalid, rules_of};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Settings {
    /// The team may take out more than the portal knows of. Other portals always may: they used it already.
    pub below_zero: bool,
    /// Drafts of purchase orders are made every day for what runs low.
    pub auto_order: bool,
    /// Who hears what runs low, once a day; empty for nobody.
    pub low_email: String,
    /// Purchase orders go to the supplier by email or WhatsApp when they are sent.
    pub tell_suppliers: bool,
    pub saved_at: String,
    pub saved_by: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            below_zero: false,
            auto_order: false,
            low_email: String::new(),
            tell_suppliers: true,
            saved_at: String::new(),
            saved_by: String::new(),
        }
    }
}

impl Rules for Settings {
    const COLL: &'static str = "_inventory_settings";

    fn check(&self) -> ApiResult<()> {
        if self.low_email.is_empty() || is_email(&self.low_email) {
            Ok(())
        } else {
            Err(invalid("lowEmail", "Enter an email address."))
        }
    }

    fn sign(&mut self, at: String, by: String) {
        self.saved_at = at;
        self.saved_by = by;
    }
}

pub async fn load(records: &Records, org: &str) -> ApiResult<Settings> {
    rules_of(records, org).await
}
