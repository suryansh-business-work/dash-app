//! The rules an organization sets once for all its projects: how long a hold lasts, how long a channel partner owns a
//! buyer, the discount a sales person may give alone, when demands and reminders go out, which purchase orders need
//! an approval, the name on letters, and the key property portals send leads with.

use crate::kit::{Cx, bad};
use mongodb::bson::{self, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::token_hash;
use serde::{Deserialize, Serialize};

const COLL: &str = "_realstate_settings";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// How long a sales person may hold a unit for a buyer.
    pub hold_hours: i64,
    /// How many units one buyer may have on hold at once.
    pub holds_per_buyer: i64,
    /// How long a buyer a partner registered stays that partner's.
    pub lead_days: i64,
    /// The discount (percent of the base price) members may give without an approval.
    pub discount_limit: f64,
    /// How long a cost sheet holds.
    pub quote_days: i64,
    /// Days a buyer has to pay after a demand.
    pub demand_days: i64,
    /// Days from the due day on which reminders go: -3 is three days before.
    pub reminder_days: Vec<i64>,
    /// Purchase orders above this total (whole rupees) need an owner or admin.
    pub po_limit: f64,
    /// Where notes for the team go.
    pub team_email: String,
    /// The name, address and signature on letters and emails.
    pub company: String,
    pub address: String,
    pub signatory: String,
    /// Hash of the key property portals send leads with; empty when none was made.
    pub lead_key: String,
    pub version: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hold_hours: 48,
            holds_per_buyer: 2,
            lead_days: 90,
            discount_limit: 2.0,
            quote_days: 15,
            demand_days: 15,
            reminder_days: vec![-3, 0, 7, 15, 30],
            po_limit: 100_000.0,
            team_email: String::new(),
            company: String::new(),
            address: String::new(),
            signatory: String::new(),
            lead_key: String::new(),
            version: 0,
        }
    }
}

impl Settings {
    pub async fn load(cx: &Cx<'_>) -> ApiResult<Self> {
        let found =
            cx.r.db
                .collection::<Document>(COLL)
                .find_one(doc! { "_id": cx.org })
                .await?;
        match found.and_then(|d| d.get_document("s").ok().cloned()) {
            Some(d) => bson::from_document(d).map_err(|e| ApiError::internal(&e)),
            None => Ok(Self::default()),
        }
    }

    /// The name letters are signed with.
    pub fn from(&self) -> String {
        [self.signatory.as_str(), self.company.as_str()]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn check(&self) -> ApiResult<()> {
        let within = |field: &str, n: i64, least: i64, most: i64| {
            if (least..=most).contains(&n) {
                Ok(())
            } else {
                Err(bad(
                    field,
                    format!("Use a whole number from {least} to {most}."),
                ))
            }
        };
        within("holdHours", self.hold_hours, 1, 720)?;
        within("holdsPerBuyer", self.holds_per_buyer, 1, 20)?;
        within("leadDays", self.lead_days, 1, 730)?;
        within("quoteDays", self.quote_days, 1, 180)?;
        within("demandDays", self.demand_days, 0, 90)?;
        if !(0.0..=100.0).contains(&self.discount_limit) {
            return Err(bad("discountLimit", "Use a percent from 0 to 100."));
        }
        if self.po_limit < 0.0 {
            return Err(bad("poLimit", "Use an amount from 0."));
        }
        if self.reminder_days.len() > 10
            || self.reminder_days.iter().any(|d| !(-60..=365).contains(d))
        {
            return Err(bad(
                "reminderDays",
                "At most 10 days, each from -60 to 365.",
            ));
        }
        let email = self.team_email.trim();
        if !email.is_empty() && !portal_engine::values::is_email(email) {
            return Err(bad("teamEmail", "Use an email address."));
        }
        for (field, text, most) in [
            ("company", &self.company, 200),
            ("address", &self.address, 500),
            ("signatory", &self.signatory, 200),
        ] {
            if text.chars().count() > most {
                return Err(bad(field, format!("Use at most {most} characters.")));
            }
        }
        Ok(())
    }

    /// Saves what owners and admins changed; the key stays as it was. 409 when someone saved in between.
    pub async fn save(cx: &Cx<'_>, mut next: Self) -> ApiResult<Self> {
        cx.boss_only("change the settings")?;
        let now = Self::load(cx).await?;
        if next.version != now.version {
            return Err(crate::kit::refuse(
                "Someone else changed the settings. Reload them and try again.",
            ));
        }
        next.reminder_days.sort_unstable();
        next.reminder_days.dedup();
        next.team_email = next.team_email.trim().to_owned();
        next.check()?;
        next.lead_key = now.lead_key;
        Self::write(cx, next).await
    }

    async fn write(cx: &Cx<'_>, mut next: Self) -> ApiResult<Self> {
        let was = next.version;
        next.version += 1;
        let stored = bson::to_document(&next).map_err(|e| ApiError::internal(&e))?;
        let coll = cx.r.db.collection::<Document>(COLL);
        let mine = if was == 0 {
            doc! { "_id": cx.org, "s.version": { "$in": [0_i64, mongodb::bson::Bson::Null] } }
        } else {
            doc! { "_id": cx.org, "s.version": was }
        };
        let done = coll
            .update_one(mine, doc! { "$set": { "s": stored } })
            .upsert(was == 0)
            .await;
        match done {
            Ok(r) if r.matched_count > 0 || r.upserted_id.is_some() => Ok(next),
            Err(e) if !e.to_string().contains("E11000") => Err(ApiError::internal(&e)),
            _ => Err(crate::kit::refuse(
                "Someone else changed the settings. Reload them and try again.",
            )),
        }
    }

    /// A new key for property portals; the old one stops working. Only its hash is kept, so it is shown once.
    pub async fn new_lead_key(cx: &Cx<'_>) -> ApiResult<String> {
        cx.boss_only("make a key for property portals")?;
        let key = format!(
            "est_{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let mut now = Self::load(cx).await?;
        now.lead_key = token_hash(&key);
        Self::write(cx, now).await?;
        Ok(key)
    }

    /// Whether `key` is the organization's key.
    pub fn takes(&self, key: &str) -> bool {
        !self.lead_key.is_empty() && !key.is_empty() && token_hash(key) == self.lead_key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_every_rule() {
        assert!(Settings::default().check().is_ok());
        let wrong = [
            Settings {
                hold_hours: 0,
                ..Settings::default()
            },
            Settings {
                lead_days: 1000,
                ..Settings::default()
            },
            Settings {
                discount_limit: 101.0,
                ..Settings::default()
            },
            Settings {
                po_limit: -1.0,
                ..Settings::default()
            },
            Settings {
                reminder_days: vec![400],
                ..Settings::default()
            },
            Settings {
                team_email: "nope".into(),
                ..Settings::default()
            },
            Settings {
                company: "x".repeat(201),
                ..Settings::default()
            },
        ];
        for s in wrong {
            assert_eq!(s.check().unwrap_err().status, 422, "{s:?}");
        }
        let s = Settings {
            signatory: "Asha".into(),
            company: "Sky Homes".into(),
            ..Settings::default()
        };
        assert_eq!(s.from(), "Asha, Sky Homes");
        assert!(!s.takes("x"));
        let keyed = Settings {
            lead_key: token_hash("k"),
            ..Settings::default()
        };
        assert!(keyed.takes("k") && !keyed.takes("") && !keyed.takes("j"));
    }
}
