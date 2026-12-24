//! What dashapp's platform team sets in Tech for every organization's note taker, and what Tech hears back.

use super::*;
use crate::notetaker::platform::tell;
use portal_engine::events::{Envelope, OUTBOX};

impl World {
    async fn rules(&self, rules: Value) {
        self.h
            .send(Envelope::new(
                "tech.notetaker.snapshot",
                "tech",
                "platform",
                "",
                0,
                rules,
            ))
            .await;
    }

    async fn told(&self) -> Vec<Value> {
        tell(self.h.records.clone()).await.unwrap();
        let mut rows = self
            .h
            .records
            .db
            .collection::<Document>(OUTBOX)
            .find(doc! { "routingKey": "ai.notetaker-health.snapshot" })
            .await
            .unwrap();
        let mut out = Vec::new();
        while rows.advance().await.unwrap() {
            let d = rows.deserialize_current().unwrap();
            let ev: Value = serde_json::from_str(d.get_str("body").unwrap()).unwrap();
            out.push(ev["data"].clone());
        }
        out
    }
}

#[tokio::test]
async fn the_rules_of_the_platform_hold_every_organization() {
    let w = world().await;
    let fake = w.fake();
    w.settings(json!({ "maxMinutes": 200, "transcriptRetentionDays": 0 }))
        .await;
    w.rules(json!({ "maxMinutes": 60, "transcriptRetentionDays": 30, "segmentSeconds": 120, "aloneMinutes": 9, "defaultLanguage": "hi",
        "consentMessage": "We take notes.", "names": { "ai": "Dash Notes" } })).await;
    // Somebody else cannot set them.
    let other = Envelope::new(
        "tech.notetaker.snapshot",
        "crm",
        "platform",
        "",
        0,
        json!({ "off": true }),
    );
    w.h.send(other).await;
    let id = w.booked().await;
    w.tick().await;
    {
        let started = fake.started.lock().unwrap();
        let req = &started[0];
        assert_eq!(
            (
                req.max_minutes,
                req.segment_seconds,
                req.alone_minutes,
                req.language.as_str(),
                req.display_name.as_str(),
                req.consent_message.as_str()
            ),
            (60, 120, 9, "hi", "Dash Notes", "We take notes.")
        );
    }
    assert_eq!(w.meeting(&w.asha, &id).await["status"], "joining");
    // The organization still sees what it chose itself.
    let (_, own) = w.get(&w.admin, &nt("/settings")).await;
    assert_eq!(
        (&own["maxMinutes"], &own["transcriptRetentionDays"]),
        (&json!(200), &json!(0))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_pause_keeps_new_meetings_waiting_and_leaves_the_running_ones() {
    let w = world().await;
    let fake = w.fake();
    let first = w.booked().await;
    w.tick().await;
    w.rules(json!({ "paused": "The server's memory is 95% full." }))
        .await;
    let (_, m) = w
        .book(
            &w.asha,
            json!({ "title": "Next", "meetUrl": "https://meet.google.com/xyz-defg-hij", "consent": true }),
        )
        .await;
    let next = m["id"].as_str().unwrap();
    w.tick().await;
    assert_eq!(w.meeting(&w.asha, &first).await["status"], "joining");
    assert_eq!(w.meeting(&w.asha, next).await["status"], "queued");
    // As many as allowed are in a meeting: it waits too.
    w.rules(json!({ "maxActive": 1 })).await;
    w.tick().await;
    assert_eq!(w.meeting(&w.asha, next).await["status"], "queued");
    w.rules(json!({ "maxActive": 2 })).await;
    w.tick().await;
    assert_eq!(w.meeting(&w.asha, next).await["status"], "joining");
    assert_eq!(fake.started.lock().unwrap().len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn a_portal_switched_off_gets_no_note_taker() {
    let w = world().await;
    w.fake();
    let id = w.booked().await;
    w.rules(json!({ "offPortals": ["ai"] })).await;
    w.tick().await;
    assert_eq!(w.meeting(&w.asha, &id).await["status"], "queued");
    w.age(&id, json!({ "scheduledAt": iso(now_ms() - HOUR) }))
        .await;
    w.tick().await;
    let m = w.meeting(&w.asha, &id).await;
    assert_eq!(m["status"], "failed");
    assert!(
        m["failureReason"]
            .as_str()
            .unwrap()
            .contains("switched off for meetings of this portal"),
        "{m}"
    );
    // The switch for everyone.
    w.rules(json!({ "off": true })).await;
    let (_, options) = w.get(&w.asha, &nt("/options")).await;
    assert_eq!(options["enabled"], false);
    w.h.drop().await;
}

#[tokio::test]
async fn tech_hears_numbers_and_no_word_of_a_meeting() {
    let w = world_with_events().await;
    w.fake();
    w.booked().await;
    w.tick().await;
    let feature = w
        .seed(
            "features",
            json!({ "key": "ai.notetaker.notes.general", "name": "Notes" }),
        )
        .await;
    w.seed("usage", json!({ "task": "t", "feature": feature, "model": "gpt-4o-mini", "status": "success", "channel": "portal", "at": iso(now_ms()), "date": "2026-12-24", "cost": 0.25 })).await;
    let told = w.told().await;
    assert_eq!(told.len(), 1);
    let h = &told[0];
    assert_eq!(
        h["service"],
        json!({ "configured": true, "reachable": true, "active": 1, "max": 4 })
    );
    assert_eq!(
        (&h["now"]["joining"], &h["lastDay"]["joining"]),
        (&json!(1.0), &json!(1.0))
    );
    assert_eq!(h["costUsd"], 0.25);
    let all = h.to_string();
    assert!(!all.contains("Weekly") && !all.contains("meet.google"));
    // The same news is not told twice in a minute.
    assert_eq!(w.told().await.len(), 1);
    w.h.drop().await;
}
