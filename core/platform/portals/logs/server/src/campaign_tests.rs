//! Campaign logs end to end against MongoDB: the rows follow the events of Marketing and CRM, the counts of a campaign
//! move with its people, and nobody writes or deletes them by hand.

use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const CAMPAIGNS: &str = "campaign-logs";
const PEOPLE: &str = "campaign-recipient-logs";

async fn told(w: &World, kind: &str, source: &str, id: &str, values: Value) {
    let data =
        json!({ "id": id, "title": values["title"], "values": values, "changed": ["status"] });
    w.h.send(Envelope::new(kind, source, ORG, "asha@acme.com", 0, data))
        .await;
}

fn person(campaign: &str, status: &str, more: Value) -> Value {
    let mut v = json!({ "title": "Mia", "campaign": campaign, "campaignName": "Spring", "channel": "email", "email": "mia@x.in", "status": status });
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

async fn campaign_of(w: &World, key: &str) -> Value {
    let found = w
        .find(
            CAMPAIGNS,
            json!({ "filters": [{ "field": "key", "op": "eq", "value": key }] }),
        )
        .await;
    assert_eq!(found["total"], 1, "{found}");
    found["items"][0]["values"].clone()
}

#[tokio::test]
async fn a_marketing_campaign_and_each_person_it_went_to_are_logged_with_counts() {
    let w = world().await;
    let key = "marketing.campaigns:c1";
    told(&w, "marketing.campaigns.created", "marketing", "c1", json!({ "name": "Spring", "channel": "email", "status": "active", "recipients": 3, "subject": "Hello", "launchedAt": "2026-12-01T09:00:00Z" })).await;
    for (id, status) in [("r1", "queued"), ("r2", "queued"), ("r3", "failed")] {
        told(
            &w,
            "marketing.campaign-recipients.created",
            "marketing",
            id,
            person(
                "c1",
                status,
                json!({ "reason": if status == "failed" { "Bounced" } else { "" } }),
            ),
        )
        .await;
    }
    let c = campaign_of(&w, key).await;
    assert_eq!(
        (
            c["name"].clone(),
            c["origin"].clone(),
            c["recipients"].clone()
        ),
        (json!("Spring"), json!("marketing"), json!(3))
    );
    assert_eq!(
        (c["queued"].clone(), c["failed"].clone()),
        (json!(2), json!(1))
    );

    // One person moves on: the count leaves "queued" and arrives where the person is. The same word again changes nothing.
    let sent = person(
        "c1",
        "delivered",
        json!({ "sentAt": "2026-12-01T09:01:00Z", "openedAt": "2026-12-01T10:00:00Z" }),
    );
    for _ in 0..2 {
        told(
            &w,
            "marketing.campaign-recipients.updated",
            "marketing",
            "r1",
            sent.clone(),
        )
        .await;
    }
    let c = campaign_of(&w, key).await;
    assert_eq!(
        (
            c["queued"].clone(),
            c["delivered"].clone(),
            c["opened"].clone(),
            c["failed"].clone()
        ),
        (json!(1), json!(1), json!(1), json!(1))
    );

    // The people of the campaign are found by its key, and only them.
    let people = w.find(PEOPLE, json!({ "filters": [{ "field": "campaign", "op": "eq", "value": key }], "sort": { "field": "summary", "dir": "asc" } })).await;
    assert_eq!(people["total"], 3);
    let failed = w
        .find(
            PEOPLE,
            json!({ "filters": [{ "field": "status", "op": "eq", "value": "failed" }] }),
        )
        .await;
    assert_eq!(failed["items"][0]["values"]["reason"], "Bounced");
    assert_eq!(failed["items"][0]["values"]["recipient"], "mia@x.in");
    let none = w.find(PEOPLE, json!({ "filters": [{ "field": "campaign", "op": "eq", "value": "marketing.campaigns:other" }] })).await;
    assert_eq!(none["total"], 0);

    // The campaign changes later (it finished): its numbers stay.
    told(&w, "marketing.campaigns.updated", "marketing", "c1", json!({ "name": "Spring", "channel": "email", "status": "completed", "sentAt": "2026-12-02T09:00:00Z" })).await;
    let c = campaign_of(&w, key).await;
    assert_eq!(
        (
            c["status"].clone(),
            c["delivered"].clone(),
            c["recipients"].clone()
        ),
        (json!("completed"), json!(1), json!(3))
    );
    assert_eq!(c["finishedAt"], "2026-12-02T09:00:00Z");
}

#[tokio::test]
async fn a_crm_broadcast_counts_its_messages_but_not_a_chat_with_one_lead() {
    let w = world().await;
    let key = "crm.broadcasts:b1";
    told(&w, "crm.broadcasts.created", "crm", "b1", json!({ "name": "Offer", "channel": "whatsapp", "status": "running", "total": 2, "replied": 1 })).await;
    let message = |status: &str, broadcast: &str| json!({ "title": "+91 98765 43210", "recipient": "919876543210", "broadcast": broadcast, "channel": "whatsapp", "status": status, "error": if status == "failed" { "Not on WhatsApp" } else { "" } });
    told(
        &w,
        "crm.broadcast-messages.created",
        "crm",
        "m1",
        message("sent", "b1"),
    )
    .await;
    told(
        &w,
        "crm.broadcast-messages.created",
        "crm",
        "m2",
        message("failed", "b1"),
    )
    .await;
    told(
        &w,
        "crm.broadcast-messages.created",
        "crm",
        "m3",
        message("queued", ""),
    )
    .await;
    told(
        &w,
        "crm.broadcast-messages.updated",
        "crm",
        "m1",
        message("read", "b1"),
    )
    .await;
    let c = campaign_of(&w, key).await;
    assert_eq!(
        (
            c["recipients"].clone(),
            c["replied"].clone(),
            c["origin"].clone()
        ),
        (json!(2), json!(1), json!("crm"))
    );
    assert_eq!(
        (
            c["sent"].clone(),
            c["read"].clone(),
            c["failed"].clone(),
            c["queued"].clone()
        ),
        (json!(0), json!(1), json!(1), json!(null))
    );
    let all = w.find(PEOPLE, json!({})).await;
    assert_eq!(
        all["total"], 2,
        "a message to one lead alone is no campaign"
    );
    assert_eq!(all["items"][0]["values"]["campaignName"], "Offer");
}

#[tokio::test]
async fn a_person_told_before_the_campaign_starts_it_and_the_campaign_fills_it_in() {
    let w = world().await;
    told(
        &w,
        "marketing.campaign-recipients.created",
        "marketing",
        "r1",
        person("late", "sent", json!({})),
    )
    .await;
    let key = "marketing.campaigns:late";
    let c = campaign_of(&w, key).await;
    assert_eq!(
        (c["name"].clone(), c["sent"].clone()),
        (json!("Spring"), json!(1))
    );
    told(
        &w,
        "marketing.campaigns.created",
        "marketing",
        "late",
        json!({ "name": "Spring sale", "channel": "carrier-pigeon", "status": "active" }),
    )
    .await;
    let c = campaign_of(&w, key).await;
    assert_eq!(
        (c["name"].clone(), c["sent"].clone(), c["channel"].clone()),
        (json!("Spring sale"), json!(1), json!("other"))
    );
}

#[tokio::test]
async fn what_is_not_a_campaign_event_changes_nothing_and_nobody_deletes_the_rows() {
    let w = world().await;
    told(
        &w,
        "marketing.campaigns.deleted",
        "marketing",
        "c1",
        json!({ "name": "Gone" }),
    )
    .await;
    // Another portal telling in Marketing's name, a person without a campaign, and a record without values.
    told(
        &w,
        "crm.campaigns.created",
        "crm",
        "c1",
        json!({ "name": "Not it" }),
    )
    .await;
    told(
        &w,
        "marketing.campaign-recipients.created",
        "marketing",
        "r1",
        json!({ "title": "Mia", "status": "sent" }),
    )
    .await;
    w.h.send(Envelope::new(
        "marketing.campaigns.created",
        "crm",
        ORG,
        "x@acme.com",
        0,
        json!({ "id": "c9", "values": { "name": "Fake" } }),
    ))
    .await;
    w.h.send(Envelope::new(
        "marketing.campaigns.created",
        "marketing",
        ORG,
        "x@acme.com",
        0,
        json!({ "id": "c8" }),
    ))
    .await;
    assert_eq!(w.find(CAMPAIGNS, json!({})).await["total"], 0);
    assert_eq!(w.find(PEOPLE, json!({})).await["total"], 0);

    told(
        &w,
        "marketing.campaigns.created",
        "marketing",
        "c1",
        json!({ "name": "Spring", "status": "active" }),
    )
    .await;
    let found = w.find(CAMPAIGNS, json!({})).await;
    let id = found["items"][0]["id"].as_str().unwrap().to_owned();
    for module in [CAMPAIGNS, PEOPLE] {
        let (s, v) = w
            .call(
                &w.owner,
                Method::POST,
                &format!("/logs/{module}/delete"),
                Some(json!({ "ids": [id] })),
            )
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    }
    // Nobody makes one by hand either.
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            "/m/campaign-logs",
            Some(json!({ "name": "Mine" })),
        )
        .await;
    assert_ne!(s, StatusCode::CREATED);
}

#[tokio::test]
async fn an_app_can_search_campaign_logs_with_the_tool() {
    let w = world().await;
    w.ai_for_everyone().await;
    told(
        &w,
        "marketing.campaigns.created",
        "marketing",
        "c1",
        json!({ "name": "Spring", "status": "active" }),
    )
    .await;
    let mut max = w.h.mcp_as(ORG, "max@acme.com", true).await;
    let found = max
        .call(
            "search_logs",
            json!({ "org": ORG, "kind": "campaign-logs", "q": "Spring" }),
        )
        .await
        .unwrap();
    assert_eq!(found["total"], 1, "{found}");
}

#[tokio::test]
async fn every_payment_of_finance_is_logged_whatever_became_of_it() {
    let w = world().await;
    let paying = json!({ "title": "PAY-1", "reference": "PAY-1", "customer": "Mia", "customerEmail": "mia@x.in", "method": "upi", "gateway": "razorpay", "total": 1180, "status": "pending", "gatewayFee": 20 });
    told(
        &w,
        "finance.payments.created",
        "finance",
        "p1",
        paying.clone(),
    )
    .await;
    let mut now = paying.clone();
    now["status"] = json!("success");
    now["paidAt"] = json!("2026-12-01T10:00:00Z");
    now["gatewayPaymentId"] = json!("pay_abc");
    told(&w, "finance.payments.updated", "finance", "p1", now.clone()).await;
    now["status"] = json!("partially-refunded");
    now["refundedAmount"] = json!(100);
    told(&w, "finance.payments.updated", "finance", "p1", now).await;
    let mut bad = paying.clone();
    bad["status"] = json!("failed");
    bad["error"] = json!("Card declined");
    bad["method"] = json!("barter");
    told(&w, "finance.payments.created", "finance", "p2", bad).await;

    let all = w.find("payment-logs", json!({})).await;
    assert_eq!(
        all["total"], 2,
        "one row for each payment, however often it changed"
    );
    let one = w.find("payment-logs", json!({ "filters": [{ "field": "status", "op": "eq", "value": "partially-refunded" }] })).await;
    let v = &one["items"][0]["values"];
    assert_eq!(
        (
            v["summary"].as_str(),
            v["amount"].as_f64(),
            v["fee"].as_f64(),
            v["refundedAmount"].as_f64()
        ),
        (Some("PAY-1 · Mia"), Some(1180.0), Some(20.0), Some(100.0))
    );
    assert_eq!(
        (
            v["reference"].as_str(),
            v["method"].as_str(),
            v["payerEmail"].as_str(),
            v["occurredAt"].as_str()
        ),
        (
            Some("pay_abc"),
            Some("upi"),
            Some("mia@x.in"),
            Some("2026-12-01T10:00:00Z")
        )
    );
    let failed = w
        .find(
            "payment-logs",
            json!({ "filters": [{ "field": "status", "op": "eq", "value": "failed" }] }),
        )
        .await;
    assert_eq!(failed["items"][0]["values"]["error"], "Card declined");
    assert_eq!(failed["totals"][0]["count"].as_f64(), Some(1.0));

    // A state Finance may add later, a payment told by somebody else, and a record without values change nothing.
    told(
        &w,
        "finance.payments.updated",
        "finance",
        "p3",
        json!({ "status": "held" }),
    )
    .await;
    told(
        &w,
        "finance.payments.created",
        "crm",
        "p4",
        json!({ "status": "success" }),
    )
    .await;
    w.h.send(Envelope::new(
        "finance.payments.created",
        "finance",
        ORG,
        "x@acme.com",
        0,
        json!({ "id": "p5" }),
    ))
    .await;
    told(
        &w,
        "finance.payments.created",
        "finance",
        "p6",
        json!({ "status": "success", "customer": "Ola" }),
    )
    .await;
    told(
        &w,
        "finance.payments.created",
        "finance",
        "p7",
        json!({ "status": "success" }),
    )
    .await;
    assert_eq!(w.find("payment-logs", json!({})).await["total"], 4);
    let ola = w.find("payment-logs", json!({ "q": "Ola" })).await;
    assert_eq!(ola["items"][0]["values"]["summary"], "Ola");
    let bare = w.find("payment-logs", json!({ "q": "Payment" })).await;
    assert_eq!(bare["total"], 1);
}

#[tokio::test]
async fn a_message_that_was_skipped_is_logged_and_one_that_was_sent_is_left_to_integrations() {
    let w = world().await;
    let said = |status: &str| json!({ "title": "Welcome", "recipient": "mia@x.in", "channel": "email", "status": status, "error": "Mia asked for no email", "template": "welcome" });
    told(
        &w,
        "communications.messages.created",
        "communications",
        "m1",
        said("skipped"),
    )
    .await;
    told(
        &w,
        "communications.messages.created",
        "communications",
        "m2",
        said("queued"),
    )
    .await;
    told(
        &w,
        "communications.messages.updated",
        "communications",
        "m2",
        said("sent"),
    )
    .await;
    let all = w.find("message-logs", json!({})).await;
    assert_eq!(all["total"], 1);
    let v = &all["items"][0]["values"];
    assert_eq!(
        (
            v["status"].as_str(),
            v["template"].as_str(),
            v["error"].as_str()
        ),
        (
            Some("skipped"),
            Some("welcome"),
            Some("Mia asked for no email")
        )
    );
    // A message that never got made is logged as failed, once; one that failed at the provider is Integrations' to log.
    told(
        &w,
        "communications.messages.created",
        "communications",
        "m4",
        said("failed"),
    )
    .await;
    told(
        &w,
        "communications.messages.updated",
        "communications",
        "m2",
        said("failed"),
    )
    .await;
    assert_eq!(w.find("message-logs", json!({})).await["total"], 2);
    // A message that is held first and skipped later comes in when it is skipped.
    told(
        &w,
        "communications.messages.updated",
        "communications",
        "m3",
        said("skipped"),
    )
    .await;
    assert_eq!(w.find("message-logs", json!({})).await["total"], 3);
}

#[tokio::test]
async fn a_delivery_keeps_the_template_it_used() {
    let w = world().await;
    let sent = json!({ "title": "Booking", "channel": "whatsapp", "status": "sent", "recipient": "919876543210", "template": "booking", "provider": "meta" });
    told(
        &w,
        "integrations.deliveries.created",
        "integrations",
        "d1",
        sent,
    )
    .await;
    let found = w
        .find(
            "message-logs",
            json!({ "filters": [{ "field": "channel", "op": "eq", "value": "whatsapp" }] }),
        )
        .await;
    assert_eq!(found["items"][0]["values"]["template"], "booking");
}
