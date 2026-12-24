//! Who sees which meeting. People see the meetings they own and those somebody shared with them; owners and admins see
//! every meeting; the organization may name more people who read every meeting (they cannot change one). Only the owner
//! and the managers change a meeting or say who it is shared with. A meeting somebody may not see answers "not found",
//! the same as one that is not there.
//!
//! Who may use the Note Taker at all is asked of an event too (a portal asking for a meeting): see [`use_refusal`].

use super::{settings, store};
use crate::desk::Desk;
use crate::util::{same_email, text_or};
use portal_engine::access;
use portal_engine::auth::User;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy::{self, Member};

const NOT_YOURS: &str =
    "Only the owner of this meeting, or an owner or admin of the organization, can do this.";
/// The page of the portal that holds the Note Taker: a member limited to other pages cannot use it.
const PAGE: &str = "notetaker";

impl Desk {
    /// Whether this person reads every meeting of the organization.
    pub async fn reads_all_meetings(&self) -> ApiResult<bool> {
        if self.manages {
            return Ok(true);
        }
        let s = settings::load(&self.records, &self.org).await?;
        Ok(s.viewers.iter().any(|v| same_email(v, &self.email)))
    }

    /// Whether this person owns the meeting or manages the organization.
    pub fn may_change(&self, meeting: &RecordView) -> bool {
        self.manages || same_email(&text_or(&meeting.values, "owner"), &self.email)
    }

    /// Whether somebody shared this meeting with this person (it counts only while sharing is switched on).
    async fn shared_here(&self, meeting: &str) -> ApiResult<bool> {
        if !settings::load(&self.records, &self.org)
            .await?
            .allow_sharing
        {
            return Ok(false);
        }
        let people = store::read_shares(&self.records, &self.org, meeting).await?;
        Ok(people.iter().any(|p| same_email(p, &self.email)))
    }

    /// The meetings other people shared with this person (none while sharing is switched off).
    pub async fn shared_to_me(&self) -> ApiResult<Vec<String>> {
        if !settings::load(&self.records, &self.org)
            .await?
            .allow_sharing
        {
            return Ok(Vec::new());
        }
        store::shared_with(&self.records, &self.org, &self.email).await
    }

    /// The meeting of the address, when this person may read it.
    pub async fn meeting_readable(&self) -> ApiResult<RecordView> {
        let meeting = store::meeting(&self.records, &self.org, &self.id).await?;
        let mine = same_email(&text_or(&meeting.values, "owner"), &self.email);
        if mine || self.reads_all_meetings().await? || self.shared_here(&meeting.id).await? {
            Ok(meeting)
        } else {
            Err(ApiError::not_found("That meeting no longer exists."))
        }
    }

    /// The meeting of the address, when this person may read and change it.
    pub async fn meeting_writable(&self) -> ApiResult<RecordView> {
        let meeting = self.meeting_readable().await?;
        if self.may_change(&meeting) {
            Ok(meeting)
        } else {
            Err(ApiError::forbidden(NOT_YOURS))
        }
    }
}

/// The Note Taker as this member uses it, for work that comes from an event or a schedule and not from their screen.
pub async fn desk_of(records: &Records, org: &str, member: Member) -> ApiResult<Desk> {
    Ok(Desk {
        records: records.clone(),
        org: org.to_owned(),
        email: member.email.to_lowercase(),
        platform: false,
        manages: member.role == "owner" || member.role == "admin",
        id: String::new(),
        org_name: tenancy::org_name(&records.db, org).await?,
        portals: member.portals,
    })
}

/// The member of the organization, or why this person may not use the Note Taker: not a member, not let into the AI
/// portal, only allowed to read there, or limited to other pages. The answer is a sentence a person can read.
pub async fn use_refusal(
    records: &Records,
    org: &str,
    email: &str,
) -> ApiResult<Result<Member, String>> {
    let member = tenancy::members(&records.db, org)
        .await?
        .into_iter()
        .find(|m| same_email(&m.email, email));
    let Some(member) = member else {
        return Ok(Err(format!(
            "{email} is not a member of this organization."
        )));
    };
    let manages = member.role == "owner" || member.role == "admin";
    if !manages && !member.portals.iter().any(|p| p == "ai") {
        return Ok(Err(format!(
            "{email} cannot open the AI portal. Ask an owner or admin to give access."
        )));
    }
    let user = User {
        email: member.email.to_lowercase(),
        name: String::new(),
        admin: false,
    };
    if let Some(limits) = access::of(records, &user, org).await? {
        if limits.read_only {
            return Ok(Err(format!(
                "{email} can only read in the AI portal, so they cannot book the Note Taker."
            )));
        }
        if limits.pages.is_some_and(|p| !p.iter().any(|id| id == PAGE)) {
            return Ok(Err(format!(
                "{email} has no access to the Note Taker pages. Ask an owner or admin to give it."
            )));
        }
    }
    Ok(Ok(member))
}
