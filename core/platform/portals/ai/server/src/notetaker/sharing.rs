//! Sharing a meeting: its owner (or a manager) names colleagues who may read it, its notes, transcript and trail, but
//! change nothing. The organization can switch sharing off; a shared meeting is then read by its owner and the managers
//! only, and nothing new can be shared (a list can still be emptied). The people are kept apart from the meeting
//! record, which has no room for a list of its own.

use super::{access, settings, store};
use crate::desk::{Desk, bad_field, refuse};
use crate::util::{same_email, text_or};
use portal_engine::error::ApiResult;
use portal_engine::records::RecordView;
use serde_json::{Value, json};

/// The most people one meeting is shared with.
pub const MAX_SHARED: usize = 20;

impl Desk {
    /// What the sharing of a meeting looks like to this person: the people only to those who may change it.
    pub async fn sharing_of(&self, m: &RecordView, enabled: bool) -> ApiResult<Value> {
        let people = store::read_shares(&self.records, &self.org, &m.id).await?;
        let owner = text_or(&m.values, "owner");
        let can = self.may_change(m);
        Ok(json!({
            "enabled": enabled, "canShare": can, "max": MAX_SHARED,
            "sharedWithMe": !same_email(&owner, &self.email) && people.iter().any(|p| same_email(p, &self.email)),
            "sharedWith": if can { json!(people) } else { json!([]) },
        }))
    }

    /// The people a meeting is shared with (for the owner and the managers).
    pub async fn read_sharing(&self) -> ApiResult<Value> {
        let m = self.meeting_readable().await?;
        let on = settings::load(&self.records, &self.org)
            .await?
            .allow_sharing;
        self.sharing_of(&m, on).await
    }

    /// Replaces the people a meeting is shared with. Each must be a member who can use the Note Taker.
    pub async fn share_meeting(&self, emails: &[String]) -> ApiResult<Value> {
        let m = self.meeting_writable().await?;
        let on = settings::load(&self.records, &self.org)
            .await?
            .allow_sharing;
        let owner = text_or(&m.values, "owner");
        let mut people = settings::emails(Some(&json!(emails)));
        people.retain(|p| !same_email(p, &owner));
        if !people.is_empty() && !on {
            return Err(refuse(
                "Sharing meetings is switched off for this organization.",
            ));
        }
        if people.len() > MAX_SHARED {
            return Err(bad_field(
                "emails",
                format!("Share a meeting with {MAX_SHARED} people at most."),
            ));
        }
        for p in &people {
            if !settings::is_email(p) {
                return Err(bad_field(
                    "emails",
                    format!("\"{p}\" is not an email address."),
                ));
            }
            if let Err(why) = access::use_refusal(&self.records, &self.org, p).await? {
                return Err(bad_field("emails", why));
            }
        }
        let before = store::read_shares(&self.records, &self.org, &m.id).await?;
        if before == people {
            return self.sharing_of(&m, on).await;
        }
        store::save_shares(&self.records, &self.org, &m.id, &people, &self.email).await?;
        let note = if people.is_empty() {
            String::new()
        } else {
            people.join(", ")
        };
        let action = if people.is_empty() {
            "unshared"
        } else {
            "shared"
        };
        store::log(&self.records, &self.org, &m.id, &self.email, action, &note).await;
        self.sharing_of(&m, on).await
    }
}
