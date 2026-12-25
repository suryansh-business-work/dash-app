//! A parcel from a portal's request to its delivery, against MongoDB and a local mock of the courier's API.

use crate::health_tests::{MEMBER, ORG, OWNER, STRANGER, by, company};
use crate::inbound_tests::{harness_with, sent};
use crate::mock_tests::{Replies, Seen, answer, mock_live, ok, tested};
use crate::routes_tests::{LIST, add};
use crate::shipping;
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const API: &str = "/v1/external";

fn places() -> Value {
    json!({ "data": { "shipping_address": [
        { "pickup_location": "Main", "pin_code": "400001" }, { "pickup_location": "Back", "pin_code": 400_002 }] } })
}

async fn courier() -> (crate::http::Ctx, Arc<Mutex<Vec<Seen>>>, Replies) {
    mock_live(vec![
        ("/v1/external/auth/login", ok(json!({ "token": "tok-1" }))),
        ("/v1/external/settings/company/pickup", ok(places())),
        (
            "/v1/external/courier/serviceability/",
            ok(json!({ "data": { "recommended_courier_company_id": 7, "available_courier_companies": [
                { "courier_company_id": 3, "courier_name": "Slow", "rate": 40, "estimated_delivery_days": "6", "cod": 0 },
                { "courier_company_id": 9, "courier_name": "No price" },
                { "courier_company_id": 7, "courier_name": "Quick", "rate": "62.5", "estimated_delivery_days": 2, "cod": 1 }] } })),
        ),
        (
            "/v1/external/orders/create/adhoc",
            ok(json!({ "order_id": 501, "shipment_id": 601 })),
        ),
        (
            "/v1/external/courier/assign/awb",
            ok(json!({ "awb_assign_status": 1, "response": { "data": { "awb_code": "AWB1", "courier_name": "Quick" } } })),
        ),
        (
            "/v1/external/courier/generate/pickup",
            ok(json!({ "response": { "pickup_scheduled_date": "2026-12-20 12:00:00" } })),
        ),
        (
            "/v1/external/courier/generate/label",
            ok(json!({ "label_url": "https://files.example/label.pdf" })),
        ),
        ("/v1/external/orders/cancel", ok(json!({ "message": "ok" }))),
        (
            "/v1/external/ndr/AWB1/action",
            ok(json!({ "message": "ok" })),
        ),
        ("/v1/external/orders", ok(json!({ "data": [] }))),
        track("PICKED UP", "2026-12-20 15:00:00"),
    ])
    .await
}

fn track(now: &str, at: &str) -> (&'static str, crate::mock_tests::Reply) {
    (
        "/v1/external/courier/track/awb/AWB1",
        ok(
            json!({ "tracking_data": { "etd": "2026-12-23 20:00:00", "shipment_track": [{ "current_status": now }],
            "shipment_track_activities": [{ "date": at, "sr-status-label": now, "location": "Pune" }] } }),
        ),
    )
}

fn parcel(more: Value) -> Value {
    let mut v = json!({ "status": "queued", "kind": "book", "order": "A-1", "weightKg": 0.5, "cod": 301,
        "orderDate": "2026-12-19T10:30:00Z",
        "to": { "name": "Asha Rao", "phone": "+91 98765 43210", "line1": "1 Main Road", "city": "Pune",
            "state": "Maharashtra", "postcode": "411001" },
        "items": [{ "name": "Mug", "quantity": 2, "price": 150.5 }] });
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

fn request(org: &str, id: &str, values: &Value) -> Envelope {
    Envelope::new(
        "ecomm.shipping-requests.created",
        "ecomm",
        org,
        "asha@acme.com",
        0,
        json!({ "id": id, "title": "book", "values": values, "changed": [] }),
    )
}

/// Asks as a shop does and waits for the answer.
async fn ask(h: &Harness, id: &str, values: &Value) -> Value {
    h.send(request("demo", id, values)).await;
    for _ in 0..1200 {
        let source = format!("ecomm.shipping-requests:{id}");
        let found = sent(h, shipping::ANSWER).await;
        if let Some(a) = found.iter().find(|a| a["data"]["source"] == json!(source)) {
            return a["data"]["values"].clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("no answer to {id}");
}

async fn connected(h: &Harness) -> String {
    let keys = json!({ "email": "api@shop.example", "password": "pass-word", "pickup_location": "back", "environment": "live" });
    let id = add(h, "shiprocket", "Main", keys).await;
    let (s, t) = h.post(&format!("{LIST}/{id}/test"), json!({})).await;
    assert_eq!((s, &t["ok"]), (StatusCode::OK, &json!(true)), "{t}");
    assert!(t["message"].as_str().unwrap().contains("Back (400002)"));
    id
}

fn asked(seen: &Mutex<Vec<Seen>>, path: &str) -> Vec<Seen> {
    let path = format!("{API}{path}");
    let all = seen.lock().unwrap();
    all.iter().filter(|s| s.path == path).cloned().collect()
}

async fn record(h: &Harness) -> Value {
    let (_, v) = h.get("/api/o/demo/m/shipments").await;
    v["items"][0].clone()
}

#[tokio::test]
async fn a_portal_asks_for_rates_and_books_once() {
    let (ctx, seen, _) = courier().await;
    let (h, _) = harness_with(ctx).await;
    connected(&h).await;

    let want =
        json!({ "status": "queued", "kind": "rates", "toPostcode": "411001", "weightKg": "0.5" });
    let a = ask(&h, "q1", &want).await;
    assert_eq!(a["status"], "completed", "{a}");
    assert_eq!(a["data"]["currency"], "INR");
    assert_eq!(a["data"]["fromPostcode"], "400002");
    let rates = a["data"]["rates"].as_array().unwrap();
    assert_eq!(
        rates[0],
        json!({ "courier": "7", "name": "Quick", "price": 62.5, "days": 2.0, "cod": true, "recommended": true })
    );
    assert_eq!((rates.len(), &rates[1]["courier"]), (2, &json!("3")));
    let q = &asked(&seen, "/courier/serviceability/")[0];
    assert!(q.query.contains("pickup_postcode=400002") && q.query.contains("cod=0"));
    assert_eq!(q.auth, "Bearer tok-1");

    let a = ask(&h, "b1", &parcel(json!({ "courier": "7" }))).await;
    assert_eq!(a["status"], "completed", "{a}");
    let d = &a["data"];
    assert_eq!(
        json!([
            d["status"],
            d["awb"],
            d["courier"],
            d["labelUrl"],
            d["trackingUrl"],
            d["pickupAt"]
        ]),
        json!([
            "booked",
            "AWB1",
            "Quick",
            "https://files.example/label.pdf",
            "https://shiprocket.co/tracking/AWB1",
            "2026-12-20 12:00:00"
        ])
    );
    let made = asked(&seen, "/orders/create/adhoc");
    let body = made[0].json();
    assert_eq!(
        json!([
            body["order_id"],
            body["billing_phone"],
            body["payment_method"],
            body["sub_total"],
            body["pickup_location"],
            body["billing_last_name"],
            body["order_date"]
        ]),
        json!([
            "A-1",
            "9876543210",
            "COD",
            301.0,
            "Back",
            "Rao",
            "2026-12-19 10:30"
        ])
    );
    assert_eq!(
        asked(&seen, "/courier/assign/awb")[0].json(),
        json!({ "shipment_id": 601, "courier_id": 7 })
    );

    // Asked again, by another request or by the same event: one parcel, the same answer.
    let again = ask(&h, "b2", &parcel(json!({}))).await;
    assert_eq!(again["data"], a["data"]);
    h.send(request("demo", "b1", &parcel(json!({})))).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(sent(&h, shipping::ANSWER).await.len(), 3);
    assert_eq!(asked(&seen, "/orders/create/adhoc").len(), 1);

    // The parcel carries the request that booked it, and nothing of the customer. One session served all of it.
    let news = sent(&h, "integrations.shipments.created").await;
    assert_eq!(news.len(), 1);
    assert_eq!(news[0]["data"]["source"], "ecomm.shipping-requests:b1");
    let (_, log) = h.get("/api/o/demo/m/deliveries").await;
    assert_eq!(log["items"][0]["values"]["channel"], "shipping");
    let kept = format!("{} {log}", record(&h).await);
    for private in ["Asha", "98765", "Main Road", "pass-word", "tok-1"] {
        assert!(!kept.contains(private), "{private}");
    }
    let test_and_one = asked(&seen, "/auth/login").len();
    assert_eq!(test_and_one, 2);
    h.drop().await;
}

#[tokio::test]
async fn a_booking_that_broke_off_goes_on() {
    let (ctx, seen, replies) = courier().await;
    let (h, _) = harness_with(ctx).await;
    connected(&h).await;
    let refuse = |why: &str| (422, json!({ "message": why }), vec![]);

    // The order may have been made although the answer was an error.
    answer(
        &replies,
        "/v1/external/orders/create/adhoc",
        (500, json!({ "message": "down" }), vec![]),
    );
    let a = ask(&h, "b1", &parcel(json!({}))).await;
    assert_eq!(a["status"], "failed");
    assert!(a["error"].as_str().unwrap().contains("down"), "{a}");
    answer(
        &replies,
        "/v1/external/orders",
        ok(
            json!({ "data": [{ "id": 777, "channel_order_id": "A-1", "shipments": [{ "id": 888 }] }] }),
        ),
    );
    // Found, but no courier takes it.
    answer(
        &replies,
        "/v1/external/courier/assign/awb",
        refuse("Wallet is empty"),
    );
    let a = ask(&h, "b2", &parcel(json!({}))).await;
    assert!(a["error"].as_str().unwrap().contains("Wallet is empty"));
    assert_eq!(asked(&seen, "/orders/create/adhoc").len(), 1);
    let r = record(&h).await;
    assert_eq!(r["values"]["status"], "created");
    assert!(r["values"]["error"].as_str().unwrap().contains("Wallet"));

    // The courier was given after all, its answer got lost; no pickup and no label are told, not fatal.
    answer(
        &replies,
        "/v1/external/shipments/888",
        ok(json!({ "data": { "awb": "AWB1", "courier": "Quick" } })),
    );
    answer(
        &replies,
        "/v1/external/courier/generate/pickup",
        refuse("Already asked"),
    );
    answer(
        &replies,
        "/v1/external/courier/generate/label",
        ok(json!({ "response": "No label yet" })),
    );
    let a = ask(&h, "b3", &parcel(json!({}))).await;
    assert_eq!(a["status"], "completed", "{a}");
    assert_eq!(a["data"]["awb"], "AWB1");
    assert_eq!(a["data"]["labelUrl"], Value::Null);
    let why = a["data"]["error"].as_str().unwrap();
    assert!(
        why.contains("Already asked") && why.contains("No label yet"),
        "{why}"
    );
    let id = record(&h).await["id"].as_str().unwrap().to_owned();
    assert_eq!(a["data"]["shipment"], json!(id));

    // The label later.
    answer(
        &replies,
        "/v1/external/courier/generate/label",
        ok(json!({ "label_url": "https://files.example/2.pdf" })),
    );
    let (s, r) = h
        .post(&format!("/api/o/demo/shipments/{id}/label"), json!({}))
        .await;
    assert_eq!(
        (s, &r["labelUrl"]),
        (StatusCode::OK, &json!("https://files.example/2.pdf")),
        "{r}"
    );
    h.drop().await;
}

#[tokio::test]
async fn a_parcel_is_followed_until_it_arrives() {
    let (ctx, seen, replies) = courier().await;
    let (h, ext) = harness_with(ctx).await;
    connected(&h).await;
    ask(&h, "b1", &parcel(json!({}))).await;
    let claims = h.records.db.collection::<Document>("_shipment_claims");
    let due = async || {
        let soon = doc! { "$set": { "nextAt": DateTime::now() } };
        claims
            .update_many(doc! { "nextAt": { "$exists": true } }, soon)
            .await
            .unwrap();
        shipping::sweep(&ext, &h.records).await.unwrap();
        record(&h).await["values"].clone()
    };
    // Not due yet.
    shipping::sweep(&ext, &h.records).await.unwrap();
    assert!(asked(&seen, "/courier/track/awb/AWB1").is_empty());
    let v = due().await;
    assert_eq!(
        json!([v["status"], v["statusText"]]),
        json!(["picked-up", "PICKED UP"])
    );
    assert!(
        v["eta"]
            .as_str()
            .unwrap()
            .starts_with("2026-12-23T14:30:00")
    );

    // The courier has it: too late to call it back.
    let a = ask(
        &h,
        "c1",
        &json!({ "status": "queued", "kind": "cancel", "order": "A-1" }),
    )
    .await;
    assert!(
        a["error"]
            .as_str()
            .unwrap()
            .contains("already has the parcel")
    );

    let (path, reply) = track("SOMETHING NEW", "");
    answer(&replies, path, reply);
    assert_eq!(
        due().await["status"],
        "picked-up",
        "an unknown word changes nothing"
    );
    let (path, reply) = track("Delivered", "2026-12-22 11:00:00");
    answer(&replies, path, reply);
    let a = ask(
        &h,
        "t1",
        &json!({ "status": "queued", "kind": "track", "order": "A-1" }),
    )
    .await;
    assert_eq!(a["data"]["status"], "delivered", "{a}");
    assert_eq!(a["data"]["steps"][0]["place"], "Pune");
    assert!(
        a["data"]["deliveredAt"]
            .as_str()
            .unwrap()
            .starts_with("2026-12-22T05:30:00")
    );
    let news = sent(&h, "integrations.shipments.updated").await;
    assert_eq!(
        news.last().unwrap()["data"]["source"],
        "ecomm.shipping-requests:b1"
    );
    assert_eq!(
        news.last().unwrap()["data"]["values"]["status"],
        "delivered"
    );

    // Arrived is the end: late news change nothing, and nobody asks again.
    let (path, reply) = track("In Transit", "");
    answer(&replies, path, reply);
    let before = asked(&seen, "/courier/track/awb/AWB1").len();
    assert_eq!(due().await["status"], "delivered");
    assert_eq!(asked(&seen, "/courier/track/awb/AWB1").len(), before);
    h.drop().await;
}

#[tokio::test]
async fn a_parcel_without_news_is_given_up() {
    let (ctx, seen, _) = courier().await;
    let (h, ext) = harness_with(ctx).await;
    connected(&h).await;
    ask(&h, "b1", &parcel(json!({}))).await;
    let claims = h.records.db.collection::<Document>("_shipment_claims");
    let old = DateTime::from_millis(DateTime::now().timestamp_millis() - 46 * 86_400_000);
    let set = doc! { "$set": { "nextAt": DateTime::now(), "bookedAt": old } };
    claims.update_many(doc! {}, set).await.unwrap();
    shipping::sweep(&ext, &h.records).await.unwrap();
    assert!(asked(&seen, "/courier/track/awb/AWB1").is_empty());
    let left = claims
        .count_documents(doc! { "nextAt": { "$exists": true } })
        .await;
    assert_eq!(left.unwrap(), 0);
    h.drop().await;
}

#[tokio::test]
async fn a_cancelled_order_can_be_booked_anew() {
    let (ctx, seen, _) = courier().await;
    let (h, _) = harness_with(ctx).await;
    connected(&h).await;
    let order = |kind: &str| json!({ "status": "queued", "kind": kind, "order": "A-1" });
    let a = ask(&h, "c0", &order("cancel")).await;
    assert!(
        a["error"].as_str().unwrap().contains("no parcel yet"),
        "{a}"
    );
    ask(&h, "b1", &parcel(json!({}))).await;
    let a = ask(&h, "c1", &order("cancel")).await;
    assert_eq!(a["data"]["status"], "cancelled", "{a}");
    assert_eq!(
        asked(&seen, "/orders/cancel")[0].json(),
        json!({ "ids": [501] })
    );
    let a = ask(&h, "l1", &order("label")).await;
    assert!(
        a["error"]
            .as_str()
            .unwrap()
            .contains("no parcel that is on its way"),
        "{a}"
    );
    let a = ask(&h, "b2", &parcel(json!({}))).await;
    assert_eq!(a["data"]["status"], "booked", "{a}");
    let made = asked(&seen, "/orders/create/adhoc");
    assert_eq!(made[1].json()["order_id"], "A-1-2");
    h.drop().await;
}

#[tokio::test]
async fn a_failed_delivery_is_tried_again_or_sent_back() {
    let (ctx, seen, replies) = courier().await;
    let (h, _) = harness_with(ctx).await;
    connected(&h).await;
    let order = |kind: &str| json!({ "status": "queued", "kind": kind, "order": "A-1" });
    ask(&h, "b1", &parcel(json!({}))).await;
    let a = ask(&h, "r0", &order("retry")).await;
    assert!(a["error"].as_str().unwrap().contains("could not be"), "{a}");
    let (path, reply) = track("UNDELIVERED", "2026-12-21 15:00:00");
    answer(&replies, path, reply);
    let a = ask(&h, "t1", &order("track")).await;
    assert_eq!(a["data"]["status"], "failed-delivery", "{a}");
    let mut again = order("retry");
    again["note"] = json!("Call first.");
    again["date"] = json!("2026-12-23");
    let a = ask(&h, "r1", &again).await;
    assert_eq!(a["data"]["status"], "in-transit", "{a}");
    let a = ask(&h, "t2", &order("track")).await;
    assert_eq!(a["data"]["status"], "failed-delivery", "{a}");
    let a = ask(&h, "r2", &order("return")).await;
    assert_eq!(a["data"]["status"], "returning", "{a}");
    let asked: Vec<Value> = asked(&seen, "/ndr/AWB1/action")
        .iter()
        .map(|r| r.json())
        .collect();
    assert_eq!(
        asked,
        [
            json!({ "action": "re-attempt", "comments": "Call first. Preferred day: 2026-12-23." }),
            json!({ "action": "return", "comments": "Please bring it back." }),
        ]
    );
    h.drop().await;
}

#[tokio::test]
async fn bad_requests_are_answered_with_the_reason() {
    let (ctx, seen, replies) = courier().await;
    let (h, _) = harness_with(ctx).await;
    let a = ask(&h, "x0", &parcel(json!({}))).await;
    assert!(
        a["error"]
            .as_str()
            .unwrap()
            .contains("No default Courier connection"),
        "{a}"
    );
    let id = connected(&h).await;
    let before = seen.lock().unwrap().len();
    for (n, (more, why)) in [
        (json!({ "kind": "fly" }), "Unknown kind"),
        (json!({ "order": "" }), "order number"),
        (json!({ "weightKg": null }), "weight"),
        (json!({ "to": {} }), "name is missing"),
        (json!({ "items": "[]" }), "at least one item"),
        (
            json!({ "kind": "rates", "toPostcode": "" }),
            "postcode it goes to",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let a = ask(&h, &format!("x{}", n + 1), &parcel(more)).await;
        assert!(a["error"].as_str().unwrap().contains(why), "{why}: {a}");
    }
    assert_eq!(
        seen.lock().unwrap().len(),
        before,
        "nothing was asked of the courier"
    );
    let mut late = request("demo", "x9", &parcel(json!({})));
    late.occurred_at = "2026-01-01T00:00:00Z".into();
    h.send(late).await;
    let a = ask(&h, "x9", &parcel(json!({}))).await;
    assert!(a["error"].as_str().unwrap().contains("waited too long"));

    // No carrier goes there: an empty list, not an error.
    let none = (404, json!({ "message": "No courier serviceable" }), vec![]);
    answer(&replies, "/v1/external/courier/serviceability/", none);
    let rates = format!("{LIST}/{id}/rates");
    let (s, r) = h
        .post(&rates, json!({ "toPostcode": "999999", "weightKg": 1 }))
        .await;
    assert_eq!((s, &r["rates"]), (StatusCode::OK, &json!([])), "{r}");

    // A new password, and the old token is not used any more; a refused one stops the connection.
    let no = (
        403,
        json!({ "message": "Invalid email and password combination" }),
        vec![],
    );
    answer(&replies, "/v1/external/auth/login", no);
    let (_, all) = h.get(LIST).await;
    let version = all["connections"][0]["version"].clone();
    let change = json!({ "name": "Main", "version": version, "values": { "email": "api@shop.example", "password": "other", "environment": "live" } });
    let (s, e) = h
        .call(Method::PUT, &format!("{LIST}/{id}"), Some(change), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{e}");
    let (s, e) = h
        .post(&rates, json!({ "toPostcode": "411001", "weightKg": 1 }))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        e["error"].as_str().unwrap().contains("Invalid email"),
        "{e}"
    );
    let tried = asked(&seen, "/auth/login").len();
    let a = ask(&h, "x10", &parcel(json!({}))).await;
    assert!(
        a["error"].as_str().unwrap().contains("is not working"),
        "{a}"
    );
    assert_eq!(
        asked(&seen, "/auth/login").len(),
        tried,
        "not tried again by itself"
    );
    h.drop().await;
}

#[tokio::test]
async fn a_token_that_ran_out_is_renewed_once() {
    let keys = || json!({ "email": "a@b.example", "environment": "sandbox" });
    let (said, seen, _) = tested(
        "shiprocket",
        keys(),
        json!({ "password": "p" }),
        vec![
            ("/v1/external/auth/login", ok(json!({ "token": "t" }))),
            (
                "/v1/external/settings/company/pickup",
                (401, json!({ "message": "Token has expired" }), vec![]),
            ),
        ],
    )
    .await;
    assert!(said.unwrap_err().contains("Token has expired"));
    assert_eq!(
        seen.len(),
        2,
        "a fresh token that is refused is not exchanged again"
    );
    let (said, _, _) = tested(
        "shiprocket",
        keys(),
        json!({ "password": "p" }),
        vec![("/v1/external/auth/login", ok(json!({ "company": 1 })))],
    )
    .await;
    assert!(said.unwrap_err().contains("API user"));
    let mut wrong = keys();
    wrong["pickup_location"] = json!("Moon");
    let (said, _, _) = tested(
        "shiprocket",
        wrong,
        json!({ "password": "p" }),
        vec![
            ("/v1/external/auth/login", ok(json!({ "token": "t" }))),
            ("/v1/external/settings/company/pickup", ok(places())),
        ],
    )
    .await;
    assert!(said.unwrap_err().contains("Moon"));
}

#[tokio::test]
async fn only_managers_touch_parcels_of_their_organization() {
    let (ctx, _, _) = courier().await;
    let h = company(ctx).await;
    let body = json!({ "provider": "shiprocket", "name": "Main", "values": { "email": "a@b.example", "password": "pass-word", "environment": "live" } });
    let (s, c) = by(
        &h,
        OWNER,
        Method::POST,
        "/api/o/acme/connections",
        Some(body),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    let conn = c["id"].as_str().unwrap().to_owned();
    let test = format!("/api/o/acme/connections/{conn}/test");
    let (_, t) = by(&h, OWNER, Method::POST, &test, Some(json!({}))).await;
    assert_eq!(t["ok"], true, "{t}");
    h.send(request(ORG, "b1", &parcel(json!({})))).await;
    let list = "/api/o/acme/m/shipments";
    let mut id = String::new();
    for _ in 0..200 {
        let (_, v) = by(&h, OWNER, Method::GET, list, None).await;
        if v["items"][0]["values"]["status"] == "booked" {
            id = v["items"][0]["id"].as_str().unwrap().to_owned();
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(!id.is_empty());
    for path in [
        format!("connections/{conn}/rates"),
        format!("shipments/{id}/track"),
        format!("shipments/{id}/label"),
        format!("shipments/{id}/cancel"),
    ] {
        for who in [MEMBER, STRANGER] {
            let url = format!("/api/o/acme/{path}");
            let (s, _) = by(&h, who, Method::POST, &url, Some(json!({}))).await;
            assert!(
                matches!(s, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND),
                "{who} {path}: {s}"
            );
        }
        let url = format!("/api/o/other/{path}");
        let (s, _) = by(&h, STRANGER, Method::POST, &url, Some(json!({}))).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}");
    }
    let odd = format!("/api/o/acme/shipments/{id}/burn");
    let (s, _) = by(&h, OWNER, Method::POST, &odd, Some(json!({}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let mut mcp = h.mcp_as(ORG, OWNER, true).await;
    let ask = json!({ "org": ORG, "connection": conn, "to_postcode": "411001", "weight_kg": 0.5, "cod": 100 });
    let v = mcp.call("get_shipping_rates", ask).await.unwrap();
    assert_eq!(v["rates"][0]["name"], "Quick", "{v}");
    let one = json!({ "org": ORG, "parcel": id, "reason": "The owner asked." });
    let v = mcp.call("get_shipping_label", one.clone()).await.unwrap();
    assert_eq!(v["labelUrl"], "https://files.example/label.pdf");
    let e = mcp.call("cancel_shipment", one.clone()).await.unwrap_err();
    assert!(e.contains("confirm"), "{e}");
    let v = mcp.call("track_shipment", one.clone()).await.unwrap();
    assert_eq!(v["status"], "picked-up");
    let mut sure = one;
    sure["confirm"] = json!(true);
    let e = mcp.call("cancel_shipment", sure).await.unwrap_err();
    assert!(e.contains("already has the parcel"), "{e}");
    let mut other = h.mcp_as("other", STRANGER, true).await;
    let theirs = json!({ "org": "other", "parcel": id, "reason": "Mine?" });
    assert!(other.call("track_shipment", theirs).await.is_err());
    h.drop().await;
}

#[tokio::test]
async fn an_address_is_registered_for_pickups() {
    let (ctx, seen, replies) = courier().await;
    let (h, _) = harness_with(ctx).await;
    let at = |more: Value| {
        let mut v = json!({ "status": "queued", "kind": "pickup", "pickup": "Store 2", "name": "Ravi Das", "phone": "+91 98220 00000",
            "email": "", "line1": "5 Hill Road", "line2": "", "city": "Pune", "state": "Maharashtra", "postcode": "411002",
            "country": "India" });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let a = ask(&h, "p0", &at(json!({}))).await;
    assert_eq!(a["status"], "failed", "no courier is connected: {a}");
    connected(&h).await;

    // Taken, but not in the list yet.
    let add = "/v1/external/settings/company/addpickup";
    answer(&replies, add, ok(json!({ "success": true })));
    let a = ask(&h, "p1", &at(json!({}))).await;
    let why = a["error"].as_str().unwrap();
    assert!(why.contains("does not list it yet"), "{a}");
    let body = asked(&seen, "/settings/company/addpickup")[0].json();
    assert_eq!(
        json!([
            body["pickup_location"],
            body["name"],
            body["phone"],
            body["email"],
            body["address"],
            body["pin_code"]
        ]),
        json!([
            "Store 2",
            "Ravi Das",
            "9822000000",
            "api@shop.example",
            "5 Hill Road",
            "411002"
        ]),
        "without an email of its own the account's is given"
    );

    // Listed and not checked yet, then checked: it is added once.
    let listed = |verified: u8| {
        let mut all = places();
        let one = json!({ "pickup_location": "Store 2", "address": "5, Hill road", "pin_code": 411_002, "phone_verified": verified });
        let list = all["data"]["shipping_address"].as_array_mut().unwrap();
        list.push(one);
        ok(all)
    };
    let list = "/v1/external/settings/company/pickup";
    answer(&replies, list, listed(0));
    let a = ask(&h, "p2", &at(json!({}))).await;
    assert_eq!(
        (&a["status"], &a["data"]["status"]),
        (&json!("completed"), &json!("waiting")),
        "{a}"
    );
    assert!(a["data"]["note"].as_str().unwrap().contains("phone number"));
    answer(&replies, list, listed(1));
    let a = ask(&h, "p3", &at(json!({ "pickup": "store 2" }))).await;
    assert_eq!(a["data"], json!({ "status": "ready", "note": "" }), "{a}");
    assert_eq!(asked(&seen, "/settings/company/addpickup").len(), 1);

    // The courier cannot change an address, and what is missing is said before it is asked.
    for (id, more, why) in [
        ("p4", json!({ "line1": "9 Lake Road" }), "another address"),
        ("p5", json!({ "postcode": "411009" }), "another address"),
        ("p6", json!({ "pickup": "" }), "Name the pickup address"),
        ("p7", json!({ "city": "" }), "The pickup city is missing"),
        ("p8", json!({ "phone": "12" }), "too few digits"),
        ("p9", json!({ "postcode": "" }), "postcode"),
    ] {
        let a = ask(&h, id, &at(more)).await;
        let e = a["error"].as_str().unwrap_or_default();
        assert!(e.contains(why), "{id}: {a}");
    }
    assert_eq!(asked(&seen, "/settings/company/addpickup").len(), 1);
    let (_, log) = h.get("/api/o/demo/m/deliveries").await;
    for private in ["Ravi", "98220 0", "9822000000", "Hill"] {
        assert!(!log.to_string().contains(private), "{private}");
    }
    h.drop().await;
}

#[tokio::test]
async fn a_return_is_fetched_from_the_customer() {
    let (ctx, seen, replies) = courier().await;
    answer(
        &replies,
        "/v1/external/orders/create/return",
        ok(json!({ "order_id": 701, "shipment_id": 801 })),
    );
    let (h, _) = harness_with(ctx).await;
    connected(&h).await;
    let want = json!({ "status": "queued", "kind": "rates", "back": true, "fromPostcode": "411001", "weightKg": 0.5 });
    let a = ask(&h, "q1", &want).await;
    assert_eq!(
        json!([a["data"]["fromPostcode"], a["data"]["toPostcode"]]),
        json!(["411001", "400002"]),
        "{a}"
    );
    let q = &asked(&seen, "/courier/serviceability/")[0].query;
    assert!(
        q.contains("is_return=1") && q.contains("delivery_postcode=400002"),
        "{q}"
    );
    let mut open = want.clone();
    open["fromPostcode"] = json!("");
    let a = ask(&h, "q2", &open).await;
    assert!(
        a["error"].as_str().unwrap().contains("it starts from"),
        "{a}"
    );

    ask(&h, "b1", &parcel(json!({}))).await;
    let back = |order: &str| {
        let mut v = parcel(json!({ "kind": "book-return", "order": order, "courier": "7" }));
        let who = v.as_object_mut().unwrap().remove("to").unwrap();
        v["from"] = who;
        v
    };
    let a = ask(&h, "r1", &back("A-1")).await;
    assert!(
        a["error"].as_str().unwrap().contains("a number of its own"),
        "{a}"
    );
    let a = ask(&h, "r2", &back("R-1")).await;
    assert_eq!(a["status"], "completed", "{a}");
    assert_eq!(
        json!([
            a["data"]["status"],
            a["data"]["awb"],
            a["data"]["order"],
            a["data"]["labelUrl"]
        ]),
        json!(["booked", "AWB1", "R-1", "https://files.example/label.pdf"])
    );
    let body = asked(&seen, "/orders/create/return")[0].json();
    assert_eq!(
        json!([
            body["order_id"],
            body["pickup_customer_name"],
            body["pickup_phone"],
            body["pickup_pincode"],
            body["shipping_pincode"],
            body["payment_method"]
        ]),
        json!(["R-1", "Asha", "9876543210", "411001", "400002", "Prepaid"]),
        "a return is never paid at the door: {body}"
    );
    let assigned = asked(&seen, "/courier/assign/awb");
    assert_eq!(assigned[1].json()["is_return"], 1);
    assert_eq!(
        asked(&seen, "/courier/generate/pickup").len(),
        1,
        "only the parcel out is asked to be fetched"
    );

    // Asked again: one return. It cannot go back once more, and its number is not one for a parcel.
    let again = ask(&h, "r3", &back("R-1")).await;
    assert_eq!(again["data"], a["data"]);
    assert_eq!(asked(&seen, "/orders/create/return").len(), 1);
    let a = ask(&h, "b2", &parcel(json!({ "order": "R-1" }))).await;
    assert!(
        a["error"].as_str().unwrap().contains("Another parcel"),
        "{a}"
    );
    let turn = json!({ "status": "queued", "kind": "return", "order": "R-1" });
    let a = ask(&h, "r4", &turn).await;
    assert!(a["error"].as_str().unwrap().contains("is a return"), "{a}");
    let (_, all) = h.get("/api/o/demo/m/shipments").await;
    let of = |order: &str| {
        let items = all["items"].as_array().unwrap();
        let one = items.iter().find(|p| p["values"]["order"] == json!(order));
        one.unwrap()["values"]["direction"].clone()
    };
    assert_eq!((of("A-1"), of("R-1")), (json!("out"), json!("return")));

    // A label that is not there yet is no problem of a return; calling it back works as for a parcel.
    answer(
        &replies,
        "/v1/external/courier/generate/label",
        ok(json!({})),
    );
    let a = ask(&h, "r5", &back("R-2")).await;
    assert_eq!(
        (&a["status"], &a["data"]["error"]),
        (&json!("completed"), &Value::Null),
        "{a}"
    );
    let a = ask(
        &h,
        "r6",
        &json!({ "status": "queued", "kind": "cancel", "order": "R-2" }),
    )
    .await;
    assert_eq!(a["data"]["status"], "cancelled", "{a}");
    h.drop().await;
}

#[tokio::test]
async fn a_return_that_broke_off_is_looked_for_among_the_returns() {
    let (ctx, seen, replies) = courier().await;
    let create = "/v1/external/orders/create/return";
    let down = (500, json!({ "message": "down" }), vec![]);
    answer(&replies, create, down);
    let (h, _) = harness_with(ctx).await;
    connected(&h).await;
    let mut back = parcel(json!({ "kind": "book-return", "order": "R-1" }));
    back["from"] = back["to"].clone();
    let a = ask(&h, "r1", &back).await;
    assert!(a["error"].as_str().unwrap().contains("down"), "{a}");
    let made =
        json!({ "data": [{ "id": 701, "channel_order_id": "R-1", "shipments": [{ "id": 801 }] }] });
    answer(&replies, "/v1/external/orders/processing/return", ok(made));
    let a = ask(&h, "r2", &back).await;
    assert_eq!(a["status"], "completed", "{a}");
    assert_eq!(asked(&seen, "/orders/create/return").len(), 1);
    assert!(asked(&seen, "/orders").is_empty());
    h.drop().await;
}

#[tokio::test]
async fn the_wallet_of_the_courier_is_watched() {
    let (ctx, seen, replies) = courier().await;
    let left = "/v1/external/account/details/wallet-balance";
    answer(
        &replies,
        left,
        ok(json!({ "data": { "balance_amount": "1,240.50" } })),
    );
    let (h, _) = harness_with(ctx).await;
    let id = connected(&h).await;
    let at = format!("{LIST}/{id}/balance");
    let signed_in = asked(&seen, "/auth/login").len();
    let (s, b) = h.get(&at).await;
    assert_eq!(
        (s, &b["balance"]),
        (
            StatusCode::OK,
            &json!({ "amount": 1240.5, "currency": "INR" })
        ),
        "{b}"
    );
    h.get(&at).await;
    assert!(
        asked(&seen, "/auth/login").len() <= signed_in + 1,
        "one session is kept"
    );
    answer(&replies, left, ok(json!({ "data": {} })));
    let (s, e) = h.get(&at).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
    h.drop().await;
}
