//! The Tests portal's safety mode (`tests.safety-mode.created` and `.updated`): while an end to end run is on, real
//! people must not get its messages. When the mode turns on and asks for messages or codes to be held, every channel
//! that is not paused already is paused with a reason of its own, so what is queued waits on hold. When it turns off,
//! the messages held for the test accounts are cancelled if the mode says so (`purgeTestData`, by the accounts'
//! email domain and phone number), and the channels this paused are let go again, which sends the rest. A channel
//! somebody else paused is never touched, in either direction.

use crate::outbox::{self, CHANNELS, RuleChange};
use crate::rules::{flag, phone_digits, text};
use mongodb::bson::{Bson, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Map, Value};

pub const EVENTS: [&str; 2] = ["tests.safety-mode.created", "tests.safety-mode.updated"];
/// Why the channels are paused; the same words tell, when it ends, which pause is this one's.
pub const REASON: &str = "Safety mode: an end to end run is on";
const ACTOR: &str = "safety-mode@communications";

pub fn is_safety(ev: &Envelope) -> bool {
    ev.source == "tests" && EVENTS.contains(&ev.kind.as_str())
}

pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let org = &ev.org_id;
    if flag(v, "active") {
        if flag(v, "muteMessages") || flag(v, "holdOtp") {
            hold(records, org).await?;
        }
        return Ok(());
    }
    release(records, org, v).await
}

async fn hold(records: &Records, org: &str) -> ApiResult<()> {
    let change = RuleChange {
        paused: Some(true),
        pause_reason: Some(REASON.into()),
        ..RuleChange::default()
    };
    for channel in CHANNELS {
        if !outbox::rules_of(records, org, channel).await?.paused {
            outbox::save(records, org, channel, &change, None, &Actor::person(ACTOR)).await?;
        }
    }
    Ok(())
}

/// Is `to` one of the test accounts: an address of their domain, or their phone number however it is written?
fn is_test_account(to: &str, domain: &str, phone: &str) -> bool {
    let at = format!("@{}", domain.to_lowercase());
    let digits = phone_digits(phone);
    outbox::people(to).iter().any(|p| {
        (!domain.is_empty() && p.to_lowercase().ends_with(&at))
            || (!digits.is_empty() && phone_digits(p).ends_with(&digits))
    })
}

async fn release(records: &Records, org: &str, v: &Map<String, Value>) -> ApiResult<()> {
    let actor = Actor::person(ACTOR);
    let (domain, phone) = (text(v, "testDomain"), text(v, "testPhone"));
    let mut ours = Vec::new();
    for channel in CHANNELS {
        let rules = outbox::rules_of(records, org, channel).await?;
        if rules.paused && rules.pause_reason == REASON {
            ours.push(channel);
        }
    }
    if flag(v, "purgeTestData") {
        for channel in &ours {
            let mut held = records
                .coll("messages")
                .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.channel": *channel, "values.status": "held" })
                .await?;
            let mut rows = Vec::new();
            while held.advance().await? {
                rows.push(RecordView::from_doc(&held.deserialize_current()?));
            }
            for m in rows {
                if is_test_account(&text(&m.values, "recipient"), &domain, &phone) {
                    outbox::cancel(records, org, &m, &actor).await?;
                }
            }
        }
    }
    let change = RuleChange {
        paused: Some(false),
        ..RuleChange::default()
    };
    for channel in ours {
        outbox::save(records, org, channel, &change, None, &actor).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_accounts_are_found_however_they_are_written() {
        let is = |to: &str| is_test_account(to, "Test.Example.com", "+44 7946 095-800");
        assert!(is("qa@test.example.com") && is("a@x.com, QA@TEST.EXAMPLE.COM"));
        assert!(is("+447946095800") && is("+44 7946 095 800"));
        assert!(
            !is("qa@example.com") && !is("qa@xtest.example.com") && !is("+447946000000") && !is("")
        );
        assert!(
            !is_test_account("a@test.example.com", "", "") && !is_test_account("12345", "", "+1")
        );
    }
}
