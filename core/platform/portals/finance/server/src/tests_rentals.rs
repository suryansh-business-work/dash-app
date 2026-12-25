//! Rentals from the booking to the deposit that goes back, and draft invoices from tracked time.

use crate::intake::BY;
use crate::rentals;
use crate::rules::today;
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use portal_engine::calendar::add_days;
use portal_engine::events::Envelope;
use portal_engine::testing::sso;
use serde_json::{Map, Value, json};

const FORBIDDEN: StatusCode = StatusCode::FORBIDDEN;

impl World {
    /// Priya books a rental that is over since `ago` days: rent 400, deposit 1000.
    async fn rental(&self, ago: i64, more: Value) -> String {
        let mut v = json!({
            "item": "Projector", "renter": "Kiran", "renterEmail": "kiran@x.com", "owner": "Asha", "ownerEmail": "asha@x.com",
            "startDate": add_days(&today(), -ago - 1), "endDate": add_days(&today(), -ago), "rentAmount": 400, "depositAmount": 1000,
        });
        for (k, value) in more.as_object().unwrap() {
            v[k] = value.clone();
        }
        let made = self.post("/new/rentals", json!({ "values": v })).await;
        made["id"].as_str().unwrap().to_owned()
    }

    async fn rent_payment(&self, gateway: Value) -> String {
        self.seed("payments", json!({
            "reference": "PAY-7", "customer": "Kiran", "customerEmail": "kiran@x.com", "method": "card", "total": 1400,
            "refundedAmount": 0, "status": "success", "gatewayPaymentId": gateway,
        }))
        .await
    }

    async fn rental_now(&self, id: &str) -> Map<String, Value> {
        self.values("rentals", id).await
    }

    async fn close(&self, id: &str, body: Value) -> (StatusCode, Value) {
        let path = format!("/rentals/{id}/close");
        self.ask(&self.priya, Method::POST, &path, body).await
    }

    async fn step(&self, refund: &str, body: Value) {
        self.post(&format!("/refunds/{refund}/step"), body).await;
    }

    /// The deliverer is not part of the test: the refund's own event is handed in by the test.
    async fn refund_told(&self, refund: &str) {
        let v = Value::Object(self.values("refunds", refund).await);
        self.event("finance.refunds.updated", refund, v, &["status"])
            .await;
    }

    async fn sweep_rentals(&self) -> usize {
        rentals::sweep(&self.h.records, ORG).await.unwrap()
    }
}

fn returned() -> Value {
    json!({ "outcome": "returned" })
}

#[tokio::test]
async fn booking_keeps_to_the_rules() {
    let w = world().await;
    let book = |v: Value| json!({ "values": v });
    let ask = |start: &str| json!({ "item": "Tripod", "rentAmount": 100, "startDate": start, "endDate": start });
    let soon = add_days(&today(), 5);
    let late = add_days(&today(), -1);

    // A member keeps to the cutoff.
    let (s, e) = w
        .ask(&w.dev, Method::POST, "/new/rentals", book(ask(&late)))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["startDate"],
        "Booking closes 2 hours before the start."
    );
    let (s, v) = w
        .ask(&w.dev, Method::POST, "/new/rentals", book(ask(&soon)))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    // 168 hours before a start in five days is over.
    w.put("/settings", json!({ "rentalCutoffHours": 168 }))
        .await;
    let (s, _) = w
        .ask(&w.dev, Method::POST, "/new/rentals", book(ask(&soon)))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    // An owner or admin writes a late one down, and it says so.
    let made = w.post("/new/rentals", book(ask(&late))).await;
    let log = made["values"]["log"].as_str().unwrap();
    assert!(log.contains("after booking had closed"), "{log}");

    let bad = json!({ "item": "Tripod", "rentAmount": -1, "depositAmount": 1, "startDate": soon, "endDate": late, "payment": "nope" });
    let e = w.no("/new/rentals", book(bad)).await;
    for key in ["rentAmount", "endDate", "payment"] {
        assert!(e["fields"][key].is_string(), "{key}: {e}");
    }
    assert!(
        w.no(
            "/new/rentals",
            book(json!({ "item": "T", "rentAmount": 1 }))
        )
        .await["fields"]["startDate"]
            .is_string()
    );
    w.put("/settings", json!({ "rentalsEnabled": false })).await;
    let e = w.no("/new/rentals", book(ask(&soon))).await;
    assert!(e["error"].as_str().unwrap().contains("switched off"));
    w.h.drop().await;
}

#[tokio::test]
async fn a_deposit_goes_back_once_even_when_two_people_close() {
    let w = world().await;
    let pay = w.rent_payment(json!("pay_7")).await;
    let id = w.rental(0, json!({ "payment": pay })).await;
    let (a, b) = tokio::join!(w.close(&id, returned()), w.close(&id, returned()));
    let ok = [&a, &b].iter().filter(|r| r.0 == StatusCode::OK).count();
    assert_eq!(ok, 1, "{a:?} {b:?}");
    let refunds = w.rows("refunds").await;
    assert_eq!(refunds.len(), 1);
    let f = &refunds[0].values;
    assert_eq!(
        (&f["kind"], &f["mode"], &f["amount"], &f["rental"]),
        (
            &json!("rental-deposit"),
            &json!("to-source"),
            &json!(1000.0),
            &json!(id)
        )
    );
    let p = w.values("payments", &pay).await;
    assert_eq!(p["refundedAmount"], 1000.0);
    assert_eq!(w.rental_now(&id).await["refundStatus"], "in-payment");
    // A round of the job finds nothing left to do.
    assert_eq!(w.sweep_rentals().await, 0);
    assert_eq!(w.rows("refunds").await.len(), 1);

    // Both are told: the renter of the money, the owner of the share.
    let told = w.messages("rental-renter").await;
    assert_eq!(told[0]["to"], "kiran@x.com");
    assert!(
        told[0]["body"].as_str().unwrap().contains("1,000"),
        "{told:?}"
    );
    assert_eq!(w.messages("rental-owner").await[0]["to"], "asha@x.com");

    let refund = refunds[0].id.clone();
    w.step(
        &refund,
        json!({ "outcome": "refunded", "reference": "rfnd_1" }),
    )
    .await;
    w.refund_told(&refund).await;
    let now = w.rental_now(&id).await;
    assert_eq!(
        (
            &now["refundStatus"],
            &now["refundedAmount"],
            &now["refundReference"]
        ),
        (&json!("refunded"), &json!(1000.0), &json!("rfnd_1"))
    );
    let page = w.read(&format!("/rentals/{id}")).await;
    assert_eq!(page["payment"]["id"], pay);
    assert_eq!(page["refunds"].as_array().unwrap().len(), 1);
    assert_eq!(page["releasesOn"], Value::Null);
    let story = page["story"].to_string();
    for word in [
        "Booked",
        "Returned",
        "asked",
        "refunded",
        "Email to kiran@x.com",
    ] {
        assert!(story.contains(word), "{word}: {story}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_dropped_refund_is_looked_at_and_asked_again() {
    let w = world().await;
    let id = w.rental(0, json!({})).await;
    let again = format!("/rentals/{id}/refund");
    w.no(&again, json!({})).await;
    let damaged = json!({ "outcome": "damaged", "damageClaim": 300, "notes": "Broken lens" });
    let (s, v) = w.close(&id, damaged).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let first = w.rows("refunds").await.remove(0);
    assert_eq!(
        (&first.values["mode"], &first.values["amount"]),
        (&json!("manual"), &json!(700.0))
    );
    let mail = w.messages("rental-renter").await[0]["body"].to_string();
    assert!(mail.contains("300") && mail.contains("700"), "{mail}");
    // One that is open is not asked for twice, and its way back cannot change.
    w.no(&again, json!({})).await;
    let pay = w.rent_payment(Value::Null).await;
    let with = format!("/rentals/{id}/payment");
    w.no(&with, json!({ "payment": pay })).await;

    w.step(
        &first.id,
        json!({ "outcome": "dropped", "note": "Wrong account" }),
    )
    .await;
    w.refund_told(&first.id).await;
    assert_eq!(w.rental_now(&id).await["refundStatus"], "requires-review");
    assert!(w.no(&with, json!({ "payment": "nope" })).await["fields"]["payment"].is_string());
    w.post(&with, json!({ "payment": pay })).await;
    let ask = || w.ask(&w.priya, Method::POST, &again, json!({}));
    let (a, b) = tokio::join!(ask(), ask());
    assert_eq!(
        [a.0, b.0].iter().filter(|s| **s == StatusCode::OK).count(),
        1
    );
    let all = w.rows("refunds").await;
    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|r| r.values["mode"] == "to-source"));
    assert_eq!(w.rental_now(&id).await["refundStatus"], "in-payment");
    w.h.drop().await;
}

#[tokio::test]
async fn rentals_nobody_closed_close_by_themselves() {
    let w = world().await;
    w.put("/settings", json!({ "rentalAutoReleaseDays": 4 }))
        .await;
    let old = w.rental(4, json!({})).await;
    let fresh = w.rental(3, json!({})).await;
    let open = w.rental(40, json!({ "endDate": null })).await;
    let page = w.read(&format!("/rentals/{fresh}")).await;
    assert_eq!(page["releasesOn"], add_days(&today(), 1));
    // Two replicas at once, and a person in between: each is closed once.
    let r = &w.h.records;
    let (a, b) = tokio::join!(rentals::sweep(r, ORG), rentals::sweep(r, ORG));
    assert_eq!(a.unwrap() + b.unwrap(), 1);
    let now = w.rental_now(&old).await;
    assert_eq!(
        (&now["status"], &now["autoClosed"], &now["refundDue"]),
        (&json!("returned"), &json!(true), &json!(1000.0))
    );
    assert!(now["log"].as_str().unwrap().contains(BY));
    for id in [&fresh, &open] {
        assert_eq!(w.rental_now(id).await["status"], "booked");
    }
    assert_eq!(w.rows("refunds").await.len(), 1);
    // One that stopped between closing and giving back is finished by the next round.
    let half = json!({ "item": "Tent", "rentAmount": 1, "depositAmount": 50, "status": "returned", "refundDue": 50, "refundStatus": "due" });
    let half = w.seed("rentals", half).await;
    assert_eq!(w.sweep_rentals().await, 0);
    assert_eq!(w.rental_now(&half).await["refundStatus"], "in-payment");
    assert_eq!(w.rows("refunds").await.len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn photos_terms_and_who_may_do_what() {
    let w = world().await;
    w.put(
        "/settings",
        json!({ "rentalTerms": "Bring it back clean." }),
    )
    .await;
    let id = w.rental(-2, json!({})).await;
    let photos = format!("/rentals/{id}/photos");
    let e = w
        .no(&photos, json!({ "files": [], "note": "x".repeat(501) }))
        .await;
    assert!(e["fields"]["files"].is_string() && e["fields"]["note"].is_string());
    // A file that was never uploaded is refused under the form's own field.
    let e = w
        .no(
            &photos,
            json!({ "files": [{ "id": "nope", "name": "a.png" }] }),
        )
        .await;
    assert!(e["fields"]["files"].is_string(), "{e}");

    let by_ai = w.rental(1, json!({})).await;
    let mut mcp = w.h.mcp().await;
    let yes = json!({ "org": "acme", "reason": "Asked for them", "confirm": true, "id": by_ai });
    mcp.call("send_rental_terms", yes).await.unwrap();

    let terms = format!("/rentals/{id}/terms");
    w.post(&terms, json!({})).await;
    let body = w.messages("rental-renter").await[0]["body"].to_string();
    assert!(body.contains("Bring it back clean."), "{body}");
    w.no(&terms, json!({})).await;
    let silent = w.rental(0, json!({ "renterEmail": null })).await;
    w.no(&format!("/rentals/{silent}/terms"), json!({})).await;

    for path in ["close", "refund", "payment", "terms"] {
        let path = format!("/rentals/{id}/{path}");
        let body = json!({ "outcome": "returned" });
        let (s, _) = w
            .ask(
                &w.dev,
                Method::POST,
                &path,
                if path.ends_with("close") {
                    body
                } else {
                    json!({})
                },
            )
            .await;
        assert_eq!(s, FORBIDDEN, "{path}");
    }
    // Another organization sees none of it, also when it knows the id.
    let eve = sso("eve@other.com", false);
    let (s, _) = w
        .ask(&eve, Method::GET, &format!("/rentals/{id}"), Value::Null)
        .await;
    assert_eq!(s, FORBIDDEN);
    assert!(rentals::detail(&w.h.records, "other", &id).await.is_err());
    assert!(
        rentals::close(
            &w.h.records,
            "other",
            BY,
            &id,
            &serde_json::from_value(returned()).unwrap()
        )
        .await
        .is_err()
    );
    assert_eq!(w.rental_now(&id).await["status"], "booked");
    w.h.drop().await;
}

fn asked(org: &str, id: &str, more: Value) -> Envelope {
    let mut v = json!({
        "client": "Globex", "projectName": "Website", "project": "p1", "from": "2026-12-01", "to": "2026-12-15", "hours": 12.5,
        "amount": 1250, "currency": "INR", "askedBy": "dev@acme.com", "reference": "Website, 2026-12-01 to 2026-12-15 (INR)",
    });
    for (k, value) in more.as_object().unwrap() {
        v[k] = value.clone();
    }
    let data = json!({ "id": id, "title": "Website", "changed": [], "values": v });
    Envelope::new(
        "tracker.invoice-requests.created",
        "tracker",
        org,
        "dev@acme.com",
        0,
        data,
    )
}

#[tokio::test]
async fn tracked_time_makes_one_draft_invoice() {
    let w = world().await;
    w.seed("invoices", json!({ "customer": "globex", "customerEmail": "pay@globex.com", "amount": 5, "status": "draft" })).await;
    let r = &w.h.records;
    let ev = asked(ORG, "q1", json!({}));
    let (a, b) = tokio::join!(
        crate::time_invoices::take(r, &ev),
        crate::time_invoices::take(r, &ev)
    );
    assert!(a.is_ok() && b.is_ok());
    w.h.send(asked(ORG, "q1", json!({}))).await;
    let made = || async {
        let all = w.rows("invoices").await;
        all.into_iter()
            .filter(|r| r.source.is_some())
            .collect::<Vec<_>>()
    };
    let drafts = made().await;
    assert_eq!(drafts.len(), 1);
    let d = &drafts[0];
    assert_eq!(
        (
            &d.values["status"],
            &d.values["amount"],
            &d.values["customerEmail"]
        ),
        (&json!("draft"), &json!(1250.0), &json!("pay@globex.com"))
    );
    assert!(d.values.get("number").is_none_or(Value::is_null));
    assert_eq!(d.created_by, "dev@acme.com");

    // Deleted by a person, it does not come back.
    let (s, v) = w
        .call(
            &w.priya,
            Method::DELETE,
            &format!("/m/invoices/{}?version={}", d.id, d.version),
            None,
        )
        .await;
    assert!(s.is_success(), "{v}");
    w.h.send(asked(ORG, "q1", json!({}))).await;
    let left = made().await;
    assert!(left.is_empty(), "{v} {left:?}");

    // Another currency is not taken for ours; no client or amount makes nothing.
    w.h.send(asked(ORG, "q2", json!({ "currency": "USD" })))
        .await;
    let d = made().await.remove(0);
    assert_eq!(d.values["amount"], 0.0);
    assert!(d.values["notes"].as_str().unwrap().contains("1250.00 USD"));
    // With a rate somebody wrote down it is, at the one of its day.
    let put = async |body: Value| {
        w.call(&w.priya, Method::PUT, "/finance/rates", Some(body))
            .await
    };
    for (body, field) in [
        (
            json!({ "currency": "dollar", "day": "2026-01-01", "rate": 80 }),
            "currency",
        ),
        (
            json!({ "currency": "inr", "day": "2026-01-01", "rate": 80 }),
            "currency",
        ),
        (
            json!({ "currency": "EUR", "day": "soon", "rate": 80 }),
            "day",
        ),
        (
            json!({ "currency": "EUR", "day": "2026-01-01", "rate": 0 }),
            "rate",
        ),
    ] {
        let (_, v) = put(body).await;
        assert!(v["fields"][field].is_string(), "{v}");
    }
    for (day, rate) in [
        ("2020-01-01", 70.0),
        ("2020-06-01", 83.5),
        ("2999-01-01", 1.0),
    ] {
        let (_, v) = put(json!({ "currency": "eur", "day": day, "rate": rate })).await;
        assert_eq!(v["own"], "INR", "{v}");
    }
    let old = json!({ "currency": "EUR", "day": "2020-01-01" });
    let (s, v) = put(old.clone()).await;
    assert!(s.is_success());
    assert_eq!(v["rates"].as_array().unwrap().len(), 2);
    assert_eq!(put(old.clone()).await.0, StatusCode::NOT_FOUND);
    let (s, _) = w
        .call(&w.dev, Method::PUT, "/finance/rates", Some(old))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.send(asked(ORG, "q6", json!({ "currency": "EUR" })))
        .await;
    let all = made().await;
    let d = all.iter().find(|d| d.values["amount"] != 0.0).unwrap();
    assert_eq!(d.values["amount"], 104_375.0);
    let notes = d.values["notes"].as_str().unwrap();
    assert!(notes.contains("at 83.5 INR each (rate of 2020-06-01)"));
    for (id, more) in [
        ("q3", json!({ "client": " " })),
        ("q4", json!({ "amount": 0 })),
        ("q5", json!({ "amount": -5 })),
    ] {
        w.h.send(asked(ORG, id, more)).await;
    }
    assert_eq!(made().await.len(), 2);
    // The other organization's request is the other organization's draft.
    w.h.send(asked("other", "q1", json!({}))).await;
    assert_eq!(made().await.len(), 2);
    w.h.drop().await;
}
