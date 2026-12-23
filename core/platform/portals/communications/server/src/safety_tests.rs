//! The Tests portal's safety mode as Communications reacts to it: channels are held while it is on, the messages held
//! for the test accounts are thrown away when it ends (if it says so), the rest go, and a pause somebody else made
//! stays as it was.

use crate::outbox;
use crate::safety::{self, REASON};
use crate::tests::{ORG, World, world};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

impl World {
    async fn mode(&self, kind: &str, source: &str, values: Value) {
        let data = json!({ "id": "m1", "title": "Safety mode", "values": values, "changed": [], "source": null });
        self.h
            .send(Envelope::new(kind, source, ORG, "tests@events", 0, data))
            .await;
    }

    async fn status_of(&self, id: &str) -> String {
        let (_, r) = self.get(&format!("/m/messages/{id}")).await;
        r["values"]["status"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    async fn paused(&self, channel: &str) -> (bool, String) {
        let r = outbox::rules_of(&self.h.records, ORG, channel)
            .await
            .unwrap();
        (r.paused, r.pause_reason)
    }

    async fn mail(&self, to: &str) -> String {
        let made = self.queue("email", "transactional", to).await;
        made["id"].as_str().unwrap().to_owned()
    }
}

fn on(extra: Value) -> Value {
    let mut v = json!({ "scope": "org", "active": true, "muteMessages": true, "holdOtp": false, "purgeTestData": true,
        "testDomain": "test.example.com", "testPhone": "", "run": "r1", "reason": "On" });
    v.as_object_mut()
        .unwrap()
        .extend(extra.as_object().cloned().unwrap_or_default());
    v
}

#[test]
fn it_hears_the_safety_mode() {
    use portal_engine::extension::Extension;
    let heard = crate::Communications.bindings();
    for kind in safety::EVENTS {
        assert!(heard.iter().any(|e| e == kind), "{kind}");
    }
}

#[tokio::test]
async fn messages_wait_while_the_mode_is_on_and_the_test_accounts_are_cleared_after() {
    let (w, _, _) = world().await;
    // SMS was paused by a person before the run.
    outbox::save(
        &w.h.records,
        ORG,
        "sms",
        &outbox::RuleChange {
            paused: Some(true),
            pause_reason: Some("Provider outage".into()),
            ..Default::default()
        },
        None,
        &portal_engine::records::Actor::person("asha@acme.com"),
    )
    .await
    .unwrap();
    // Nothing happens for another portal's event of the same name, or when nothing is asked to be held.
    w.mode("tests.safety-mode.created", "crm", on(json!({})))
        .await;
    w.mode(
        "tests.safety-mode.created",
        "tests",
        on(json!({ "muteMessages": false })),
    )
    .await;
    assert_eq!(w.paused("email").await, (false, String::new()));

    w.mode("tests.safety-mode.created", "tests", on(json!({})))
        .await;
    assert_eq!(w.paused("email").await, (true, REASON.to_owned()));
    assert_eq!(w.paused("whatsapp").await, (true, REASON.to_owned()));
    assert_eq!(w.paused("sms").await, (true, "Provider outage".to_owned()));

    let qa = w.mail("QA@test.example.com").await;
    let real = w.mail("real@customer.com").await;
    assert_eq!(
        (w.status_of(&qa).await, w.status_of(&real).await),
        ("held".into(), "held".into())
    );
    // A code cannot wait: while the mode is on it is skipped, never sent.
    let code = w
        .queue("email", "authentication", "real@customer.com")
        .await;
    assert_eq!(code["values"]["status"], "skipped");
    // The same event again changes nothing.
    w.mode("tests.safety-mode.updated", "tests", on(json!({})))
        .await;
    assert_eq!(w.paused("email").await, (true, REASON.to_owned()));

    w.mode(
        "tests.safety-mode.updated",
        "tests",
        on(json!({ "active": false })),
    )
    .await;
    assert_eq!(w.paused("email").await, (false, String::new()));
    assert_eq!(w.paused("whatsapp").await, (false, String::new()));
    assert_eq!(w.paused("sms").await, (true, "Provider outage".to_owned()));
    assert_eq!(w.status_of(&qa).await, "cancelled");
    assert_ne!(w.status_of(&real).await, "held");
    assert_ne!(w.status_of(&real).await, "cancelled");
    w.h.drop().await;
}

#[tokio::test]
async fn without_purge_everything_held_goes_and_codes_can_be_held_alone() {
    let (w, _, _) = world().await;
    w.mode(
        "tests.safety-mode.created",
        "tests",
        on(json!({ "muteMessages": false, "holdOtp": true, "purgeTestData": false })),
    )
    .await;
    assert_eq!(w.paused("email").await, (true, REASON.to_owned()));
    let qa = w.mail("qa@test.example.com").await;
    assert_eq!(w.status_of(&qa).await, "held");
    w.mode("tests.safety-mode.updated", "tests", on(json!({ "active": false, "muteMessages": false, "holdOtp": true, "purgeTestData": false }))).await;
    assert_ne!(w.status_of(&qa).await, "held");
    assert_ne!(w.status_of(&qa).await, "cancelled");
    // Ending a mode that held nothing of ours touches nothing.
    w.mode(
        "tests.safety-mode.updated",
        "tests",
        on(json!({ "active": false })),
    )
    .await;
    assert_eq!(w.paused("email").await, (false, String::new()));
    w.h.drop().await;
}
