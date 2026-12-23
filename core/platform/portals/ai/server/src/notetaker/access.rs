//! Who sees which meeting. People see the meetings they own; owners and admins see every meeting; the organization may
//! name more people who read every meeting (they cannot change one). Only the owner and the managers change a meeting.
//! A meeting somebody may not see answers "not found", the same as one that is not there.

use super::{settings, store};
use crate::desk::Desk;
use crate::util::{same_email, text_or};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::RecordView;

const NOT_YOURS: &str =
    "Only the owner of this meeting, or an owner or admin of the organization, can do this.";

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

    /// The meeting of the address, when this person may read it.
    pub async fn meeting_readable(&self) -> ApiResult<RecordView> {
        let meeting = store::meeting(&self.records, &self.org, &self.id).await?;
        let mine = same_email(&text_or(&meeting.values, "owner"), &self.email);
        if mine || self.reads_all_meetings().await? {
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
