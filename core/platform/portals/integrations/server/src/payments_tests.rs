//! Payment gateways end to end: what they post, refunds, payouts, checks of bank accounts and settlements, against
//! MongoDB and a local mock of their APIs.

use crate::gateway;
use crate::health_tests::{ORG, OWNER, by, company};
use crate::inbound_tests::{harness_with, sent};
use crate::mock_tests::{Replies, Seen, answer, basic, mock_live, ok};
use crate::payments::{self, ANSWER, SETTLED};
use crate::routes_tests::{LIST, add};
use crate::signatures::hmac256;
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::seal::{DEV_KEY, Sealer};
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const PAID: &str = "integrations.payments.updated";
const REFUNDED: &str = "integrations.refunds.updated";
const PAYOUTS: &str = "integrations.payouts.updated";
const CHECKS: &str = "integrations.account-checks.updated";
const ACCOUNT: &str = "123456789012";

type Asked = Arc<Mutex<Vec<Seen>>>;

async fn gateways(
    more: Vec<(&'static str, crate::mock_tests::Reply)>,
) -> (Harness, Arc<crate::Integrations>, Asked, Replies) {
    let mut all = vec![
        ("/v1/payments", ok(json!({ "items": [] }))),
        ("/v1/payouts", ok(json!({ "items": [] }))),
        ("/v1/balance", ok(json!({ "livemode": false }))),
    ];
    all.retain(|(path, _)| !more.iter().any(|(p, _)| p == path));
    all.extend(more);
    let (ctx, seen, replies) = mock_live(all).await;
    let (h, ext) = harness_with(ctx).await;
    (h, ext, seen, replies)
}

/// Adds a gateway that passed its test; its id.
async fn connected(h: &Harness, provider: &str) -> String {
    let keys = match provider {
        "stripe" => json!({ "secret_key": "sk_test_1", "webhook_secret": "whsec_1" }),
        "paypal" => json!({ "client_id": "c", "client_secret": "s", "mode": "test" }),
        "razorpayx" => {
            json!({ "key_id": "rzp_test_1", "key_secret": "ks", "webhook_secret": "hush", "account_number": "7878" })
        }
        _ => json!({ "key_id": "rzp_test_1", "key_secret": "ks", "webhook_secret": "hush" }),
    };
    let id = add(h, provider, provider, keys).await;
    let (s, t) = h.post(&format!("{LIST}/{id}/test"), json!({})).await;
    assert_eq!((s, &t["ok"]), (StatusCode::OK, &json!(true)), "{t}");
    assert!(t["message"].as_str().unwrap().contains("no real money"));
    id
}

/// The path of the connection's address.
async fn address(h: &Harness, id: &str) -> String {
    let (s, a) = h.post(&format!("{LIST}/{id}/inbound"), json!({})).await;
    assert_eq!((s, &a["payments"]), (StatusCode::OK, &json!(true)), "{a}");
    let url = a["url"].as_str().unwrap();
    url[url.find("/api/").unwrap()..].to_owned()
}

async fn post(h: &Harness, path: &str, headers: &[(&str, &str)], body: &Value) -> StatusCode {
    use tower::ServiceExt;
    let mut req = axum::http::Request::builder()
        .method(Method::POST)
        .uri(path);
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let req = req.body(axum::body::Body::from(body.to_string())).unwrap();
    h.app.clone().oneshot(req).await.unwrap().status()
}

/// Posts an event as Razorpay does, signed.
async fn razorpay(h: &Harness, path: &str, event: &str, body: &Value) -> StatusCode {
    let sign = hex::encode(hmac256(b"hush", &[body.to_string().as_bytes()]));
    let headers = [
        ("x-razorpay-signature", sign.as_str()),
        ("x-razorpay-event-id", event),
    ];
    post(h, path, &headers, body).await
}

fn seconds(ago: i64) -> i64 {
    gateway::now() / 1000 - ago
}

fn payment(status: &str, ago: i64) -> Value {
    json!({ "event": format!("payment.{status}"), "created_at": seconds(ago), "payload": { "payment": { "entity": {
        "id": "pay_1", "order_id": "order_1", "status": status, "amount": 50_000, "currency": "INR", "method": "upi",
        "fee": 1180, "tax": 180, "notes": { "reference": "A-1" }, "acquirer_data": { "rrn": "R1" } } } } })
}

async fn told(h: &Harness, kind: &str) -> Vec<Value> {
    let all = sent(h, kind).await;
    all.iter().map(|e| e["data"]["values"].clone()).collect()
}

/// Every request that was sent is written down, in the log too: that comes after its event.
async fn written(h: &Harness) -> bool {
    let claims = h.records.db.collection::<Document>("_money_requests");
    let open = doc! { "status": { "$exists": false } };
    let logged = h.records.db.collection::<Document>("deliveries");
    let all = claims.count_documents(doc! {}).await.unwrap();
    claims.count_documents(open).await.unwrap() == 0
        && logged.count_documents(doc! {}).await.unwrap() >= all
}

async fn until(h: &Harness, kind: &str, count: usize) -> Vec<Value> {
    for _ in 0..1200 {
        let all = told(h, kind).await;
        if all.len() >= count && written(h).await {
            return all;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("{count} of {kind} never came: {:?}", told(h, kind).await);
}

fn request(portal: &str, id: &str, values: Value) -> Envelope {
    let mut v = json!({ "status": "queued", "currency": "INR", "reference": id, "requestId": id });
    v.as_object_mut()
        .unwrap()
        .extend(values.as_object().unwrap().clone());
    Envelope::new(
        &format!("{portal}.payment-requests.created"),
        portal,
        "demo",
        "asha@acme.com",
        0,
        json!({ "id": id, "title": id, "values": v, "changed": [] }),
    )
}

fn refund(id: &str) -> Envelope {
    request(
        "finance",
        id,
        json!({ "kind": "refund", "paymentId": "pay_1", "amount": 2000 }),
    )
}

/// A payout or a check, its account sealed as Finance seals it.
fn to_bank(kind: &str, id: &str) -> Envelope {
    let key = Sealer::from_base64(DEV_KEY, "").unwrap();
    let account = json!({ "method": "imps", "holder": "Asha Rao", "number": ACCOUNT, "code": "HDFC0001234", "name": "Asha Rao", "email": "asha@x.com" });
    let sealed = key
        .seal_text(&account.to_string(), &payments::place("demo", id))
        .unwrap();
    let v = json!({ "kind": kind, "amount": 150_050, "account": sealed, "last4": "9012", "purpose": "salary" });
    request("finance", id, v)
}

fn asked(seen: &Asked, method: &str, path: &str) -> Vec<Seen> {
    let all = seen.lock().unwrap();
    let mine = all.iter().filter(|s| s.method == method && s.path == path);
    mine.cloned().collect()
}

/// Makes every open request due, its first try `minutes` ago.
async fn due(h: &Harness, minutes: i64) {
    let at = DateTime::from_millis(gateway::now() - minutes * 60_000);
    let set = doc! { "$set": { "nextAt": at, "triedAt": at } };
    let open = doc! { "nextAt": { "$exists": true } };
    let coll = h.records.db.collection::<Document>("_money_requests");
    coll.update_many(open, set).await.unwrap();
}

async fn deliveries(h: &Harness) -> Vec<Value> {
    let (_, v) = h.get("/api/o/demo/m/deliveries").await;
    v["items"].as_array().unwrap().clone()
}

#[tokio::test]
async fn a_gateways_news_is_proven_told_once_and_never_goes_back() {
    let (h, _, _, _) = gateways(vec![]).await;
    let id = connected(&h, "razorpay").await;
    let path = address(&h, &id).await;

    let body = payment("captured", 5);
    let wrong = [
        ("x-razorpay-signature", "00"),
        ("x-razorpay-event-id", "e1"),
    ];
    assert_eq!(post(&h, &path, &wrong, &body).await, StatusCode::FORBIDDEN);
    assert_eq!(post(&h, &path, &[], &body).await, StatusCode::FORBIDDEN);
    let old = payment("captured", 30 * 3600);
    assert_eq!(
        razorpay(&h, &path, "e0", &old).await,
        StatusCode::FORBIDDEN,
        "a copy of an old post"
    );
    assert!(told(&h, PAID).await.is_empty());

    for _ in 0..2 {
        assert_eq!(razorpay(&h, &path, "e1", &body).await, StatusCode::OK);
    }
    let all = told(&h, PAID).await;
    assert_eq!(all.len(), 1, "one event for each of the gateway's");
    let v = &all[0];
    for (key, value) in [
        ("provider", json!("razorpay")),
        ("providerPaymentId", json!("pay_1")),
        ("providerOrderId", json!("order_1")),
        ("reference", json!("A-1")),
        ("status", json!("captured")),
        ("amount", json!(50_000)),
        ("currency", json!("INR")),
        ("fee", json!(1180)),
        ("tax", json!(180)),
        ("method", json!("upi")),
        ("bankReference", json!("R1")),
        ("error", Value::Null),
    ] {
        assert_eq!(v[key], value, "{key}");
    }
    assert!(v["occurredAt"].as_str().unwrap().starts_with("20"));

    // What happened before comes in late.
    for (event, status, ago) in [("e2", "authorized", 60), ("e3", "failed", 90)] {
        assert_eq!(
            razorpay(&h, &path, event, &payment(status, ago)).await,
            StatusCode::OK
        );
    }
    assert_eq!(told(&h, PAID).await.len(), 1, "captured stays captured");
    let (_, log) = h.get("/api/o/demo/webhooks").await;
    let newest = &log["webhooks"][0];
    assert_eq!(
        (&newest["kind"], &newest["result"]),
        (&json!("payments"), &json!("handled"))
    );
    assert_eq!(newest["items"][0]["what"], "payment");

    // Read again from the log, nothing is told twice.
    let again = format!(
        "/api/o/demo/webhooks/{}/replay",
        newest["id"].as_str().unwrap()
    );
    assert_eq!(h.post(&again, json!({})).await.0, StatusCode::OK);
    assert_eq!(told(&h, PAID).await.len(), 1);
    h.drop().await;
}

#[tokio::test]
async fn a_gateway_without_a_webhook_secret_is_not_believed() {
    let (h, _, _, _) = gateways(vec![]).await;
    let keys = json!({ "key_id": "rzp_live_1", "key_secret": "ks" });
    let id = add(&h, "razorpay", "Shop", keys).await;
    let (_, t) = h.post(&format!("{LIST}/{id}/test"), json!({})).await;
    assert!(
        t["message"].as_str().unwrap().contains("real money moves"),
        "{t}"
    );
    let path = address(&h, &id).await;
    let s = razorpay(&h, &path, "e1", &payment("captured", 1)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    h.drop().await;
}

#[tokio::test]
async fn stripe_signs_the_time_and_says_what_failed() {
    let (h, _, _, _) = gateways(vec![]).await;
    let path = address(&h, &connected(&h, "stripe").await).await;
    let event = |id: &str, kind: &str, object: Value| json!({ "id": id, "type": kind, "created": seconds(3), "data": { "object": object } });
    let send = async |body: &Value, ago: i64| {
        let t = seconds(ago).to_string();
        let sign = hex::encode(hmac256(
            b"whsec_1",
            &[t.as_bytes(), b".", body.to_string().as_bytes()],
        ));
        let header = format!("t={t},v1=00,v1={sign}");
        post(&h, &path, &[("stripe-signature", &header)], body).await
    };
    let declined = event(
        "evt_1",
        "payment_intent.payment_failed",
        json!({ "id": "pi_1", "status": "requires_payment_method", "amount": 900, "currency": "eur",
            "last_payment_error": { "message": "Your card was declined." } }),
    );
    assert_eq!(
        send(&declined, 600).await,
        StatusCode::FORBIDDEN,
        "ten minutes old"
    );
    assert_eq!(send(&declined, 1).await, StatusCode::OK);
    let other = event("evt_2", "customer.created", json!({ "id": "cus_1" }));
    assert_eq!(send(&other, 1).await, StatusCode::OK);
    let back = json!({ "id": "re_1", "payment_intent": "pi_1", "amount": 100, "currency": "eur", "status": "succeeded" });
    assert_eq!(
        send(&event("evt_3", "refund.updated", back), 1).await,
        StatusCode::OK
    );
    let v = &told(&h, PAID).await[0];
    assert_eq!(
        (&v["status"], &v["error"]),
        (&json!("failed"), &json!("Your card was declined."))
    );
    assert_eq!(v["currency"], "EUR");
    let r = &told(&h, REFUNDED).await[0];
    assert_eq!(
        (&r["providerRefundId"], &r["status"]),
        (&json!("re_1"), &json!("refunded"))
    );
    h.drop().await;
}

#[tokio::test]
async fn a_refund_goes_to_the_gateway_once() {
    let made = json!({ "id": "rfnd_1", "payment_id": "pay_1", "amount": 2000, "currency": "INR", "status": "pending" });
    let (h, ext, seen, replies) =
        gateways(vec![("/v1/payments/pay_1/refund", ok(made.clone()))]).await;
    let id = connected(&h, "razorpay").await;
    let path = address(&h, &id).await;
    h.send(refund("r1")).await;
    let first = until(&h, REFUNDED, 1).await;
    assert_eq!(
        (&first[0]["status"], &first[0]["reference"]),
        (&json!("processing"), &json!("r1"))
    );
    assert_eq!(first[0]["providerRefundId"], "rfnd_1");

    // The same request again only tells how it stands.
    h.send(refund("r1")).await;
    assert_eq!(until(&h, REFUNDED, 2).await[1]["status"], "processing");
    let calls = asked(&seen, "POST", "/v1/payments/pay_1/refund");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].auth, basic("rzp_test_1", "ks"));
    let key = calls[0].header("x-refund-idempotency").to_owned();
    assert_eq!(
        (calls[0].json()["amount"].clone(), key.len()),
        (json!(2000), 32)
    );
    assert_eq!(deliveries(&h).await[0]["values"]["status"], "processing");

    // The gateway says that it is done; what it said before cannot undo that.
    let news = |status: &str, ago: i64| {
        let mut r = made.clone();
        r["status"] = json!(status);
        json!({ "event": format!("refund.{status}"), "created_at": seconds(ago), "payload": { "refund": { "entity": r } } })
    };
    assert_eq!(
        razorpay(&h, &path, "e1", &news("processed", 0)).await,
        StatusCode::OK
    );
    assert_eq!(
        razorpay(&h, &path, "e2", &news("created", 50)).await,
        StatusCode::OK
    );
    let all = told(&h, REFUNDED).await;
    assert_eq!((all.len(), &all[2]["status"]), (3, &json!("refunded")));
    assert_eq!(all[2]["reference"], "r1", "known by the gateway's id");
    let d = &deliveries(&h).await[0]["values"];
    assert_eq!(
        (&d["status"], &d["channel"]),
        (&json!("completed"), &json!("payment"))
    );
    due(&h, 60).await;
    payments::sweep(&ext, &h.records).await.unwrap();
    assert!(
        asked(&seen, "GET", "/v1/refunds/rfnd_1").is_empty(),
        "it ended: nobody asks"
    );

    // Refused, the reason is the gateway's.
    let no = json!({ "error": { "code": "BAD_REQUEST_ERROR", "description": "The payment has been fully refunded already" } });
    answer(&replies, "/v1/payments/pay_1/refund", (400, no, vec![]));
    h.send(refund("r2")).await;
    let last = until(&h, REFUNDED, 4).await[3].clone();
    assert_eq!(last["status"], "failed");
    assert!(
        last["error"]
            .as_str()
            .unwrap()
            .contains("fully refunded already"),
        "{last}"
    );
    h.drop().await;
}

#[tokio::test]
async fn an_answer_that_got_lost_is_asked_for_and_nothing_is_sent_twice() {
    const POSTED: &str = "/v1/payments/pay_1/refund";
    const LISTED: &str = "/v1/payments/pay_1/refunds";
    let (h, ext, seen, replies) = gateways(vec![
        (POSTED, (502, json!({}), vec![])),
        (LISTED, ok(json!({ "items": [] }))),
    ])
    .await;
    connected(&h, "razorpay").await;
    h.send(refund("r1")).await;
    let first = until(&h, REFUNDED, 1).await;
    assert_eq!(
        first[0]["status"], "processing",
        "nobody knows whether it was taken"
    );
    assert!(first[0]["error"].as_str().unwrap().contains("asked again"));

    // Soon after, the gateway not knowing it proves nothing yet.
    due(&h, 5).await;
    payments::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(told(&h, REFUNDED).await.len(), 1);
    let key = asked(&seen, "POST", POSTED)[0]
        .header("x-refund-idempotency")
        .to_owned();
    let found = json!({ "items": [{ "id": "rfnd_0", "status": "processed", "notes": { "request": "other" } },
        { "id": "rfnd_9", "status": "processed", "amount": 2000, "currency": "INR", "notes": { "request": key } }] });
    answer(&replies, LISTED, ok(found));
    due(&h, 10).await;
    payments::sweep(&ext, &h.records).await.unwrap();
    let all = told(&h, REFUNDED).await;
    assert_eq!(
        (&all[1]["status"], &all[1]["providerRefundId"]),
        (&json!("refunded"), &json!("rfnd_9"))
    );

    // One the gateway never got is given up, not sent again.
    answer(&replies, LISTED, ok(json!({ "items": [] })));
    h.send(refund("r2")).await;
    until(&h, REFUNDED, 3).await;
    due(&h, 20).await;
    payments::sweep(&ext, &h.records).await.unwrap();
    let all = told(&h, REFUNDED).await;
    assert_eq!(
        (&all[3]["status"], &all[3]["reference"]),
        (&json!("failed"), &json!("r2"))
    );
    assert!(all[3]["error"].as_str().unwrap().contains("never got"));
    assert_eq!(
        asked(&seen, "POST", POSTED).len(),
        2,
        "one for each request"
    );
    h.drop().await;
}

#[tokio::test]
async fn a_request_that_broke_off_before_the_call_is_sent_later() {
    let made = json!({ "id": "rfnd_1", "payment_id": "pay_1", "amount": 2000, "currency": "INR", "status": "processed" });
    let (h, ext, seen, _) = gateways(vec![("/v1/payments/pay_1/refund", ok(made))]).await;
    connected(&h, "razorpay").await;
    let claims = h.records.db.collection::<Document>("_money_requests");
    let kept = |id: &str, ago: i64| {
        let at = DateTime::from_millis(gateway::now() - ago * 60_000);
        doc! { "_id": id, "org": "demo", "portal": "finance", "name": "Finance", "kind": "refund", "requestId": id,
        "reference": id, "payment": "pay_1", "amount": 2000_i64, "currency": "INR", "state": "new",
        "source": format!("finance.payment-requests:{id}"), "createdAt": at, "nextAt": at }
    };
    claims.insert_one(kept("new", 3)).await.unwrap();
    claims.insert_one(kept("old", 600)).await.unwrap();
    payments::sweep(&ext, &h.records).await.unwrap();
    let all = told(&h, REFUNDED).await;
    let of = |id: &str| all.iter().find(|v| v["reference"] == id).unwrap();
    assert_eq!(of("new")["status"], "refunded");
    assert_eq!(of("old")["status"], "failed");
    assert!(
        of("old")["error"]
            .as_str()
            .unwrap()
            .contains("Nothing was sent")
    );
    assert_eq!(asked(&seen, "POST", "/v1/payments/pay_1/refund").len(), 1);
    h.drop().await;
}

#[tokio::test]
async fn a_payout_opens_its_account_only_for_the_bank() {
    let made =
        json!({ "id": "pout_1", "status": "processing", "amount": 150_050, "currency": "INR" });
    let (h, ext, seen, replies) = gateways(vec![("/v1/payouts", ok(made))]).await;
    let path = address(&h, &connected(&h, "razorpayx").await).await;
    h.send(to_bank("payout", "p1")).await;
    let first = until(&h, PAYOUTS, 1).await;
    assert_eq!(
        (&first[0]["status"], &first[0]["providerPayoutId"]),
        (&json!("processing"), &json!("pout_1"))
    );
    let calls = asked(&seen, "POST", "/v1/payouts");
    let body = calls[0].json();
    assert_eq!(
        body["fund_account"]["bank_account"]["account_number"],
        ACCOUNT
    );
    assert_eq!(
        (&body["amount"], &body["mode"]),
        (&json!(150_050), &json!("IMPS"))
    );
    assert_eq!(
        (&body["purpose"], &body["account_number"]),
        (&json!("salary"), &json!("7878"))
    );
    let key = calls[0].header("x-payout-idempotency").to_owned();
    assert_eq!(body["reference_id"], json!(key));

    let news = |status: &str, ago: i64| {
        json!({ "event": format!("payout.{status}"), "created_at": seconds(ago), "payload": { "payout": { "entity": {
            "id": "pout_1", "reference_id": key, "status": status, "amount": 150_050, "currency": "INR", "utr": "UTR1",
            "fees": 590, "tax": 90, "status_details": { "description": "Beneficiary bank is offline" } } } } })
    };
    assert_eq!(
        razorpay(&h, &path, "e1", &news("processed", 1)).await,
        StatusCode::OK
    );
    assert_eq!(
        razorpay(&h, &path, "e2", &news("reversed", 0)).await,
        StatusCode::OK
    );
    assert_eq!(
        razorpay(&h, &path, "e3", &news("processed", 1)).await,
        StatusCode::OK
    );
    let all = told(&h, PAYOUTS).await;
    let states: Vec<&Value> = all.iter().map(|v| &v["status"]).collect();
    assert_eq!(states, ["processing", "paid", "reversed"]);
    assert_eq!(
        (&all[1]["bankReference"], &all[1]["reference"]),
        (&json!("UTR1"), &json!("p1"))
    );
    assert!(all[2]["error"].as_str().unwrap().contains("offline"));

    // Too little in the account, and the error repeats the number.
    let no = json!({ "error": { "description": format!("No money for {ACCOUNT}") } });
    answer(&replies, "/v1/payouts", (400, no, vec![]));
    h.send(to_bank("payout", "p2")).await;
    let last = until(&h, PAYOUTS, 4).await[3].clone();
    assert_eq!(last["status"], "failed");
    assert!(last["error"].as_str().unwrap().contains("•••"), "{last}");

    // The number is in no collection and in no event.
    for name in h.records.db.list_collection_names().await.unwrap() {
        let rows: Vec<Document> = futures::TryStreamExt::try_collect(
            h.records
                .db
                .collection::<Document>(&name)
                .find(doc! {})
                .await
                .unwrap(),
        )
        .await
        .unwrap();
        assert!(!format!("{rows:?}").contains(ACCOUNT), "{name}");
    }
    payments::sweep(&ext, &h.records).await.unwrap();
    h.drop().await;
}

#[tokio::test]
async fn a_bank_account_is_checked_by_its_name() {
    const AT: &str = "/v1/fund_accounts/validations";
    let made = json!({ "id": "fav_1", "status": "created" });
    let (h, ext, _, replies) = gateways(vec![(AT, ok(made))]).await;
    connected(&h, "razorpayx").await;
    h.send(to_bank("account-check", "c1")).await;
    assert_eq!(until(&h, CHECKS, 1).await[0]["status"], "processing");
    let done = json!({ "id": "fav_1", "status": "completed",
        "validation_results": { "account_status": "active", "registered_name": "ASHA RAO" } });
    answer(&replies, "/v1/fund_accounts/validations/fav_1", ok(done));
    due(&h, 5).await;
    payments::sweep(&ext, &h.records).await.unwrap();
    let v = &told(&h, CHECKS).await[1];
    assert_eq!(
        (&v["status"], &v["registeredName"]),
        (&json!("verified"), &json!("ASHA RAO"))
    );
    assert_eq!(
        (&v["last4"], &v["reference"]),
        (&json!("9012"), &json!("c1"))
    );

    // Asked again, it tells the name again.
    h.send(to_bank("account-check", "c1")).await;
    let v = until(&h, CHECKS, 3).await[2].clone();
    assert_eq!(
        (&v["status"], &v["registeredName"]),
        (&json!("verified"), &json!("ASHA RAO"))
    );
    h.drop().await;
}

#[tokio::test]
async fn what_cannot_be_sent_is_said_and_only_finance_moves_money() {
    let (h, ext, seen, _) = gateways(vec![]).await;
    // Nothing is connected.
    h.send(refund("r1")).await;
    let v = until(&h, REFUNDED, 1).await[0].clone();
    assert_eq!(
        (&v["status"], &v["sent"]),
        (&json!("failed"), &json!(false))
    );
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("No default Payment gateway connection"),
        "{v}"
    );

    connected(&h, "stripe").await;
    connected(&h, "razorpayx").await;
    let spoiled = |id: &str, change: Value| {
        let mut ev = to_bank("payout", id);
        let v = ev.data["values"].as_object_mut().unwrap();
        v.extend(change.as_object().unwrap().clone());
        ev
    };
    for (id, change, why) in [
        ("p1", json!({ "amount": 0 }), "amount"),
        (
            "p2",
            json!({ "account": "" }),
            "bank account to send to is missing",
        ),
        (
            "p3",
            json!({ "account": "open-123456" }),
            "could not be read",
        ),
        ("p4", json!({ "currency": "USD" }), "rupees only"),
    ] {
        h.send(spoiled(id, change)).await;
        let n = id[1..].parse().unwrap();
        let v = until(&h, PAYOUTS, n).await[n - 1].clone();
        assert_eq!(
            (&v["status"], &v["reference"]),
            (&json!("failed"), &json!(id))
        );
        assert!(v["error"].as_str().unwrap().contains(why), "{v}");
    }
    let none = request("finance", "r2", json!({ "kind": "refund", "amount": 5 }));
    h.send(none).await;
    assert!(
        until(&h, REFUNDED, 2).await[1]["error"]
            .as_str()
            .unwrap()
            .contains("id of the payment")
    );

    // A server without the shared key says so and sends nothing.
    let mut bare = (*ext).clone();
    bare.transit = None;
    payments::on_request(&bare, &h.records, &to_bank("payout", "p5"))
        .await
        .unwrap();
    assert!(
        until(&h, PAYOUTS, 5).await[4]["error"]
            .as_str()
            .unwrap()
            .contains("no key")
    );

    // Another portal, an unknown kind, a request without an id or one that is not open.
    let theirs = request(
        "crm",
        "x1",
        json!({ "kind": "refund", "paymentId": "pay_1", "amount": 5 }),
    );
    assert!(
        payments::on_request(&ext, &h.records, &theirs)
            .await
            .unwrap_err()
            .contains("may not")
    );
    let odd = request("finance", "x2", json!({ "kind": "gift" }));
    assert!(payments::on_request(&ext, &h.records, &odd).await.is_err());
    let nameless = request(
        "finance",
        "x3",
        json!({ "kind": "refund", "requestId": "" }),
    );
    assert!(
        payments::on_request(&ext, &h.records, &nameless)
            .await
            .is_err()
    );
    let closed = request(
        "finance",
        "x4",
        json!({ "kind": "refund", "status": "done" }),
    );
    payments::on_request(&ext, &h.records, &closed)
        .await
        .unwrap();
    let paths: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.method == "POST")
        .map(|s| s.path.clone())
        .collect();
    assert!(paths.is_empty(), "{paths:?}");
    h.drop().await;
}

#[tokio::test]
async fn a_portal_asks_what_a_payment_is_now() {
    let now = json!({ "id": "pay_1", "status": "captured", "amount": 50_000, "currency": "INR", "fee": 1180, "tax": 180 });
    let (h, _, _, replies) = gateways(vec![("/v1/payments/pay_1", ok(now))]).await;
    connected(&h, "razorpay").await;
    let ask = |id: &str, payment: &str| {
        request(
            "ecomm",
            id,
            json!({ "kind": "status", "paymentId": payment }),
        )
    };
    h.send(ask("q1", "pay_1")).await;
    let all = until(&h, ANSWER, 1).await;
    assert_eq!(
        (&all[0]["status"], &all[0]["requestId"]),
        (&json!("completed"), &json!("q1"))
    );
    assert_eq!(all[0]["payment"]["status"], "captured");
    assert_eq!(
        told(&h, PAID).await.len(),
        1,
        "news for the other portals too"
    );
    h.send(ask("q2", "pay_1")).await;
    until(&h, ANSWER, 2).await;
    assert_eq!(told(&h, PAID).await.len(), 1, "nothing new");

    h.send(ask("q3", "pay_9")).await;
    assert_eq!(
        until(&h, ANSWER, 3).await[2]["payment"],
        Value::Null,
        "it does not know it"
    );
    h.send(ask("q4", "")).await;
    assert_eq!(until(&h, ANSWER, 4).await[3]["status"], "failed");
    answer(&replies, "/v1/payments/pay_1", (500, json!({}), vec![]));
    h.send(ask("q5", "pay_1")).await;
    assert_eq!(until(&h, ANSWER, 5).await[4]["status"], "failed");
    h.drop().await;
}

#[tokio::test]
async fn settlements_are_read_daily_and_told_once() {
    let day = seconds(86_400);
    let rows = json!({ "items": [
        { "type": "payment", "entity_id": "pay_1", "amount": 50_000, "fee": 1180, "tax": 180, "currency": "INR", "settlement_id": "setl_1" },
        { "type": "refund", "entity_id": "rfnd_1", "debit": 2000, "currency": "INR", "settlement_id": "setl_1" },
        { "type": "adjustment", "entity_id": "adj_1", "currency": "INR", "settlement_id": "setl_1" }] });
    let (h, ext, seen, replies) = gateways(vec![
        (
            "/v1/settlements",
            ok(json!({ "items": [
                { "id": "setl_1", "status": "processed", "amount": 46_820, "utr": "U1", "created_at": day },
                { "id": "setl_2", "status": "failed", "amount": 5, "created_at": day }] })),
        ),
        ("/v1/settlements/recon/combined", (500, json!({}), vec![])),
    ])
    .await;
    let id = connected(&h, "razorpay").await;
    payments::sweep_settlements(&ext, &h.records).await.unwrap();
    assert!(told(&h, SETTLED).await.is_empty(), "read again in an hour");
    answer(&replies, "/v1/settlements/recon/combined", ok(rows));

    // The gateway says that it paid out: read at once.
    let path = address(&h, &id).await;
    let news = json!({ "event": "settlement.processed", "created_at": seconds(1), "payload": {} });
    assert_eq!(razorpay(&h, &path, "e1", &news).await, StatusCode::OK);
    payments::sweep_settlements(&ext, &h.records).await.unwrap();
    let all = told(&h, SETTLED).await;
    assert_eq!(all.len(), 1);
    let v = &all[0];
    let both = v["payments"].as_array().unwrap();
    assert_eq!(
        both[0],
        json!({ "providerPaymentId": "pay_1", "amount": 50_000, "fee": 1180, "tax": 180 })
    );
    assert_eq!(
        (&v["settlementId"], &v["total"]),
        (&json!("setl_1"), &json!(46_820))
    );
    assert_eq!(
        (&v["refunds"], &v["parts"]),
        (&json!(4000), &json!(1)),
        "both days of the report name it"
    );
    assert_eq!(
        (&v["currency"], &v["bankReference"]),
        (&json!("INR"), &json!("U1"))
    );

    let count = || asked(&seen, "GET", "/v1/settlements").len();
    let before = count();
    payments::sweep_settlements(&ext, &h.records).await.unwrap();
    assert_eq!(count(), before, "read today already");
    assert_eq!(razorpay(&h, &path, "e2", &news).await, StatusCode::OK);
    payments::sweep_settlements(&ext, &h.records).await.unwrap();
    assert_eq!((count(), told(&h, SETTLED).await.len()), (before + 1, 1));
    h.drop().await;
}

#[tokio::test]
async fn stripe_refunds_and_settles() {
    let charge = |id: &str, intent: Option<&str>| {
        json!({ "id": id, "type": "charge", "amount": 900, "fee": 30, "fee_details": [{ "type": "tax", "amount": 5 }],
            "source": { "id": "ch_1", "payment_intent": intent } })
    };
    let (h, ext, seen, replies) = gateways(vec![
        ("/v1/refunds", ok(json!({ "id": "re_1", "payment_intent": "pi_1", "status": "succeeded", "amount": 2000, "currency": "usd" }))),
        (
            "/v1/balance_transactions",
            ok(json!({ "has_more": false, "data": [charge("t1", Some("pi_1")), charge("t2", None),
                { "id": "t3", "type": "refund", "amount": -100 }, { "id": "t4", "type": "payout", "amount": -1 }] })),
        ),
        ("/v1/payment_intents/pi_1", (404, json!({ "error": { "message": "No such payment_intent" } }), vec![])),
    ])
    .await;
    connected(&h, "stripe").await;
    let ask = request(
        "finance",
        "r1",
        json!({ "kind": "refund", "paymentId": "pi_1", "amount": 2000, "currency": "usd" }),
    );
    h.send(ask).await;
    let v = until(&h, REFUNDED, 1).await[0].clone();
    assert_eq!(
        (&v["status"], &v["currency"]),
        (&json!("refunded"), &json!("USD"))
    );
    let call = &asked(&seen, "POST", "/v1/refunds")[0];
    assert!(
        call.body.contains("payment_intent=pi_1") && call.body.contains("amount=2000"),
        "{}",
        call.body
    );
    assert_eq!(
        (call.auth.as_str(), call.header("idempotency-key").len()),
        ("Bearer sk_test_1", 32)
    );

    // Its answer lost, the refund is found by our number; then asked for by Stripe's own.
    answer(&replies, "/v1/refunds", (500, json!({}), vec![]));
    h.send(request(
        "finance",
        "r2",
        json!({ "kind": "refund", "paymentId": "pi_1", "amount": 5, "currency": "USD" }),
    ))
    .await;
    until(&h, REFUNDED, 2).await;
    let key = asked(&seen, "POST", "/v1/refunds")[1]
        .header("idempotency-key")
        .to_owned();
    let listed = json!({ "data": [{ "id": "re_2", "status": "pending", "amount": 5, "currency": "usd", "metadata": { "request": key } }] });
    answer(&replies, "/v1/refunds", ok(listed));
    due(&h, 5).await;
    payments::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(told(&h, REFUNDED).await[2]["providerRefundId"], "re_2");
    answer(
        &replies,
        "/v1/refunds/re_2",
        ok(json!({ "id": "re_2", "status": "failed", "failure_reason": "lost_or_stolen_card" })),
    );
    due(&h, 5).await;
    payments::sweep(&ext, &h.records).await.unwrap();
    let last = told(&h, REFUNDED).await[3].clone();
    assert_eq!(
        (&last["status"], &last["error"]),
        (&json!("failed"), &json!("lost or stolen card"))
    );

    answer(
        &replies,
        "/v1/payouts",
        ok(
            json!({ "data": [{ "id": "po_1", "amount": 1640, "currency": "usd", "arrival_date": seconds(9) }] }),
        ),
    );
    payments::sweep_settlements(&ext, &h.records).await.unwrap();
    let v = &told(&h, SETTLED).await[0];
    assert_eq!(
        v["payments"][0],
        json!({ "providerPaymentId": "pi_1", "amount": 900, "fee": 30, "tax": 5 })
    );
    assert_eq!(v["payments"][1]["providerPaymentId"], "ch_1");
    assert_eq!((&v["refunds"], &v["total"]), (&json!(100), &json!(1640)));

    // Stripe pays nobody else out, so this connection is in no slot for it.
    h.send(to_bank("payout", "p1")).await;
    let v = until(&h, PAYOUTS, 1).await[0].clone();
    assert!(v["error"].as_str().unwrap().contains("Bank payouts"), "{v}");
    h.drop().await;
}

#[tokio::test]
async fn an_agent_asks_a_gateway_and_reads_settlements() {
    let now = json!({ "id": "pay_1", "status": "created", "amount": 500, "currency": "INR" });
    let (ctx, _, _) = mock_live(vec![
        ("/v1/payments/pay_1", ok(now)),
        ("/v1/settlements", ok(json!({ "items": [] }))),
    ])
    .await;
    let h = company(ctx).await;
    let keys = json!({ "key_id": "rzp_test_1", "key_secret": "ks-secret" });
    let body = json!({ "provider": "razorpay", "name": "Shop", "values": keys });
    let path = format!("/api/o/{ORG}/connections");
    let (_, c) = by(&h, OWNER, Method::POST, &path, Some(body)).await;
    let id = c["id"].as_str().unwrap().to_owned();
    let mut mcp = h.mcp_as(ORG, OWNER, true).await;
    let ask = json!({ "org": ORG, "connection": id, "payment": "pay_1" });
    let v = mcp.call("get_gateway_payment", ask).await.unwrap();
    assert_eq!(v["payment"]["status"], "pending", "{v}");
    let read = json!({ "org": ORG, "connection": id, "reason": "Month end" });
    assert_eq!(
        mcp.call("read_gateway_settlements", read).await.unwrap()["new"],
        0
    );
    h.drop().await;
}

const PAGES: &str = "integrations.checkouts.updated";

/// A page to be paid on, as a shop asks for it.
fn page(portal: &str, id: &str) -> Envelope {
    let back = format!("{}/p/demo/pay", portal_engine::config::portal_url("ecomm"));
    let v = json!({ "kind": "checkout", "amount": 50_000, "title": "Order A-1", "name": "Asha", "email": "asha@x.com",
        "phone": "+919876543210", "returnUrl": back, "expiresAt": "2099-01-01T00:00:00Z", "reference": "A-1" });
    request(portal, id, v)
}

fn link(status: &str, payments: Value) -> Value {
    json!({ "id": "plink_1", "status": status, "amount": 50_000, "currency": "INR", "short_url": "https://rzp.io/i/1",
        "expire_by": 4_070_908_800_i64, "payments": payments })
}

async fn the_claim(h: &Harness) -> Document {
    let all = h.records.db.collection::<Document>("_money_requests");
    let one = doc! { "kind": "checkout" };
    all.find_one(one).await.unwrap().unwrap()
}

#[tokio::test]
async fn a_page_is_opened_once_and_who_paid_is_told_with_its_request() {
    let (h, ext, seen, replies) = gateways(vec![
        ("/v1/payment_links", ok(link("created", json!([])))),
        ("/v1/payment_links/plink_1", ok(link("created", json!([])))),
        (
            "/v1/payments/pay_1",
            ok(json!({ "id": "pay_1", "status": "captured", "amount": 50_000, "currency": "INR", "method": "card" })),
        ),
        (
            "/v1/payments/pay_1/refund",
            ok(json!({ "id": "rfnd_1", "payment_id": "pay_1", "amount": 2000, "currency": "INR", "status": "processed" })),
        ),
    ])
    .await;
    let id = connected(&h, "razorpay").await;
    let path = address(&h, &id).await;
    let back = |id: &str, payment: &str, portal: &str| {
        let v = json!({ "kind": "refund", "paymentId": payment, "amount": 2000 });
        request(portal, id, v)
    };
    h.send(page("ecomm", "t1")).await;
    let first = until(&h, PAGES, 1).await;
    assert_eq!(
        (&first[0]["status"], &first[0]["url"]),
        (&json!("open"), &json!("https://rzp.io/i/1")),
        "{first:?}"
    );
    assert!(first[0]["expiresAt"].as_str().unwrap().starts_with("2099"));
    let made = asked(&seen, "POST", "/v1/payment_links");
    let body: Value = serde_json::from_str(&made[0].body).unwrap();
    assert_eq!(
        (
            &body["amount"],
            &body["notes"]["reference"],
            &body["accept_partial"]
        ),
        (&json!(50_000), &json!("A-1"), &json!(false))
    );
    let claim = the_claim(&h).await;
    assert_eq!(body["reference_id"], claim.get_str("_id").unwrap());
    assert!(
        claim.get_str("page").is_err(),
        "who pays is not kept: {claim:?}"
    );
    // Nothing was paid there yet, so a shop has nothing to give back.
    h.send(back("b0", "pay_1", "ecomm")).await;

    // Asked again the gateway is asked how it stands; there is one page.
    h.send(page("ecomm", "t1")).await;
    assert_eq!(until(&h, PAGES, 2).await[1]["status"], "open");
    assert_eq!(asked(&seen, "POST", "/v1/payment_links").len(), 1);

    // Paid, and no post came: the schedule finds out.
    let paid = link(
        "paid",
        json!([{ "payment_id": "pay_1", "status": "captured" }]),
    );
    answer(&replies, "/v1/payment_links/plink_1", ok(paid));
    due(&h, 1).await;
    payments::sweep(&ext, &h.records).await.unwrap();
    let news = sent(&h, PAID).await;
    assert_eq!(news.len(), 1);
    assert_eq!(news[0]["data"]["source"], "ecomm.payment-requests:t1");
    let v = &news[0]["data"]["values"];
    assert_eq!(
        (&v["status"], &v["reference"], &v["amount"]),
        (&json!("captured"), &json!("A-1"), &json!(50_000))
    );
    assert_eq!(the_claim(&h).await.get_str("status").unwrap(), "paid");
    // The post that comes late tells nothing new of it.
    due(&h, 1).await;
    payments::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(told(&h, PAID).await.len(), 1);
    let body = json!({ "event": "payment_link.paid", "created_at": seconds(60), "payload": {
        "payment_link": { "entity": link("paid", json!([])) },
        "payment": { "entity": { "id": "pay_1", "status": "captured", "amount": 50_000, "currency": "INR" } } } });
    assert_eq!(razorpay(&h, &path, "late", &body).await, StatusCode::OK);
    assert_eq!(told(&h, PAID).await.len(), 1);

    // Now the shop may give back, only what was paid on its own page; another portal may not.
    h.send(back("b1", "pay_2", "ecomm")).await;
    h.send(back("b2", "pay_1", "bookings")).await;
    h.send(back("b3", "pay_1", "ecomm")).await;
    let all = until(&h, REFUNDED, 1).await;
    assert_eq!((all.len(), &all[0]["status"]), (1, &json!("refunded")));
    assert_eq!(asked(&seen, "POST", "/v1/payments/pay_1/refund").len(), 1);
    assert_eq!(all[0]["reference"], "b3");
    h.drop().await;
}

#[tokio::test]
async fn a_page_is_closed_unless_it_was_paid() {
    let one = |id: &str, status: &str, paid: &str| {
        json!({ "id": id, "status": status, "payment_status": paid, "payment_intent": "pi_1", "amount_total": 50_000,
            "currency": "inr", "url": "https://checkout.stripe.com/1", "expires_at": 4_070_908_800_i64 })
    };
    let session = |status: &str, paid: &str| one("cs_1", status, paid);
    let (h, ext, seen, replies) = gateways(vec![
        ("/v1/checkout/sessions", ok(session("open", "unpaid"))),
        (
            "/v1/checkout/sessions/cs_2",
            ok(one("cs_2", "open", "unpaid")),
        ),
        ("/v1/checkout/sessions/cs_1", ok(session("open", "unpaid"))),
        (
            "/v1/checkout/sessions/cs_2/expire",
            ok(one("cs_2", "expired", "unpaid")),
        ),
        (
            "/v1/checkout/sessions/cs_1/expire",
            ok(session("expired", "unpaid")),
        ),
        (
            "/v1/payment_intents/pi_1",
            ok(json!({ "id": "pi_1", "status": "succeeded", "amount": 50_000, "amount_received": 50_000, "currency": "inr" })),
        ),
    ])
    .await;
    connected(&h, "stripe").await;
    let end = |id: &str| request("ecomm", id, json!({ "kind": "checkout-end" }));
    h.send(page("ecomm", "t1")).await;
    until(&h, PAGES, 1).await;
    let body = &asked(&seen, "POST", "/v1/checkout/sessions")[0].body;
    assert!(
        body.contains("unit_amount%5D=50000") && body.contains("mode=payment"),
        "{body}"
    );
    h.send(end("t1")).await;
    assert_eq!(until(&h, PAGES, 2).await[1]["status"], "expired");
    h.send(end("t1")).await;
    h.send(end("nobody")).await;

    // Paid in the moment it is closed: the payment is told, not the end.
    let next = ok(one("cs_2", "open", "unpaid"));
    answer(&replies, "/v1/checkout/sessions", next);
    h.send(page("ecomm", "t2")).await;
    until(&h, PAGES, 3).await;
    let no = (
        400,
        json!({ "error": { "message": "This session is complete." } }),
        vec![],
    );
    answer(&replies, "/v1/checkout/sessions/cs_2/expire", no);
    answer(
        &replies,
        "/v1/checkout/sessions/cs_2",
        ok(one("cs_2", "complete", "paid")),
    );
    h.send(end("t2")).await;
    let news = until(&h, PAID, 1).await;
    assert_eq!(news[0]["status"], "captured");
    assert_eq!(told(&h, PAGES).await.len(), 3);

    // A page is not opened for an address elsewhere, nor without a gateway.
    let mut away = page("ecomm", "t3");
    away.data["values"]["returnUrl"] = json!("https://evil.example/p");
    h.send(away).await;
    let v = until(&h, PAGES, 4).await;
    assert_eq!(
        (&v[3]["status"], &v[3]["sent"]),
        (&json!("failed"), &json!(false))
    );

    // Closed while the gateway is still opening it: the wish is kept, and the page closed once it is there.
    answer(
        &replies,
        "/v1/checkout/sessions/cs_2/expire",
        ok(one("cs_2", "expired", "unpaid")),
    );
    h.send(page("ecomm", "t4")).await;
    until(&h, PAGES, 5).await;
    let all = h.records.db.collection::<Document>("_money_requests");
    let by = doc! { "requestId": "t4" };
    let opening = doc! { "$unset": { "status": "", "providerId": "" } };
    all.update_one(by.clone(), opening).await.unwrap();
    let wish = end("t4");
    payments::on_request(&ext, &h.records, &wish).await.unwrap();
    assert_eq!(told(&h, PAGES).await.len(), 5);
    let there = doc! { "$set": { "status": "open", "providerId": "cs_2", "nextAt": DateTime::from_millis(0) } };
    all.update_one(by, there).await.unwrap();
    payments::sweep(&ext, &h.records).await.unwrap();
    let v = told(&h, PAGES).await;
    assert_eq!((v.len(), &v[5]["status"]), (6, &json!("expired")));

    // The same when the wish comes before the request went out.
    let keep = all.find_one(doc! { "requestId": "t1" }).await.unwrap();
    let mut new = keep.unwrap();
    let back = format!("{}/p/demo/pay", portal_engine::config::portal_url("ecomm"));
    new.extend(doc! { "_id": "t5", "requestId": "t5", "source": "t5", "state": "new", "closeAt": DateTime::from_millis(0),
        "createdAt": DateTime::now(), "nextAt": DateTime::from_millis(0),
        "page": json!({ "title": "Order", "name": "Asha", "email": "", "phone": "", "back": back, "until": 0 }).to_string() });
    for gone in ["status", "providerId", "url"] {
        new.remove(gone);
    }
    all.insert_one(new).await.unwrap();
    payments::sweep(&ext, &h.records).await.unwrap();
    let v = told(&h, PAGES).await;
    let last: Vec<_> = v[6..].iter().map(|v| v["status"].clone()).collect();
    assert_eq!(last, ["open", "expired"]);
    let closed = asked(&seen, "POST", "/v1/checkout/sessions/cs_1/expire");
    assert_eq!(closed.len(), 1, "two wishes close it once");

    // One that did not go out yet never does, and that is told.
    let mut new = all.find_one(doc! { "_id": "t5" }).await.unwrap().unwrap();
    let id = all
        .find_one(doc! { "requestId": "t4" })
        .await
        .unwrap()
        .unwrap();
    new.extend(doc! { "_id": id.get_str("_id").unwrap(), "requestId": "t4", "source": id.get_str("source").unwrap(), "state": "new" });
    for gone in ["status", "providerId", "url", "closeAt"] {
        new.remove(gone);
    }
    all.replace_one(doc! { "requestId": "t4" }, new)
        .await
        .unwrap();
    let before = asked(&seen, "POST", "/v1/checkout/sessions").len();
    h.send(end("t4")).await;
    assert_eq!(until(&h, PAGES, 9).await[8]["status"], "ended");
    assert_eq!(asked(&seen, "POST", "/v1/checkout/sessions").len(), before);
    h.drop().await;
}

#[tokio::test]
async fn paypal_is_captured_once_the_payer_agreed_and_refunded() {
    let order = |id: &str, status: &str, payments: Value| {
        ok(
            json!({ "id": id, "status": status, "links": [{ "rel": "payer-action", "href": "https://paypal.example/pay" }],
            "purchase_units": [{ "amount": { "currency_code": "INR", "value": "500.00" }, "payments": payments }] }),
        )
    };
    let capture = |status: &str| {
        json!({ "id": "cap_1", "status": status, "amount": { "currency_code": "INR", "value": "500.00" },
            "seller_receivable_breakdown": { "paypal_fee": { "currency_code": "INR", "value": "20.05" } },
            "supplementary_data": { "related_ids": { "order_id": "o1" } } })
    };
    let took = json!({ "captures": [capture("PENDING")] });
    let (h, ext, seen, replies) = gateways(vec![
        ("/v1/oauth2/token", ok(json!({ "access_token": "t" }))),
        (
            "/v2/checkout/orders",
            order("o1", "PAYER_ACTION_REQUIRED", Value::Null),
        ),
        (
            "/v2/checkout/orders/o1",
            order("o1", "PAYER_ACTION_REQUIRED", Value::Null),
        ),
        (
            "/v2/checkout/orders/o1/capture",
            (
                422,
                json!({ "message": "The instrument was declined." }),
                vec![],
            ),
        ),
        ("/v2/payments/captures/cap_1", ok(capture("PENDING"))),
        (
            "/v2/payments/captures/cap_1/refund",
            (500, json!({ "message": "Try later." }), vec![]),
        ),
        (
            "/v2/payments/refunds/r_1",
            ok(json!({ "id": "r_1", "status": "COMPLETED" })),
        ),
    ])
    .await;
    let id = connected(&h, "paypal").await;
    let (s, _) = h.post(&format!("{LIST}/{id}/inbound"), json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "it has nothing to post");

    h.send(page("ecomm", "t1")).await;
    let v = until(&h, PAGES, 1).await;
    assert_eq!(
        (&v[0]["status"], &v[0]["url"]),
        (&json!("open"), &json!("https://paypal.example/pay"))
    );
    let made = &asked(&seen, "POST", "/v2/checkout/orders")[0];
    assert!(made.body.contains("\"500.00\""), "{}", made.body);
    let again = async || {
        due(&h, 1).await;
        payments::sweep(&ext, &h.records).await.unwrap();
    };
    // Not agreed yet, then agreed with a card that is declined, then with one PayPal wants to look at.
    again().await;
    let captures = || asked(&seen, "POST", "/v2/checkout/orders/o1/capture").len();
    assert_eq!(captures(), 0);
    let agreed = order("o1", "APPROVED", Value::Null);
    answer(&replies, "/v2/checkout/orders/o1", agreed);
    again().await;
    assert_eq!((captures(), told(&h, PAGES).await.len()), (1, 1));
    let done = order("o1", "COMPLETED", took.clone());
    answer(&replies, "/v2/checkout/orders/o1/capture", done.clone());
    answer(&replies, "/v2/checkout/orders/o1", done);
    again().await;
    assert_eq!(
        told(&h, PAID).await.len(),
        0,
        "it is held for a review, so nothing is told"
    );
    let good = ok(capture("COMPLETED"));
    answer(&replies, "/v2/payments/captures/cap_1", good);
    again().await;
    let v = until(&h, PAID, 1).await;
    assert_eq!(
        (&v[0]["status"], &v[0]["amount"], &v[0]["fee"]),
        (&json!("captured"), &json!(50_000), &json!(2005))
    );
    assert_eq!(the_claim(&h).await.get_str("status").unwrap(), "paid");

    // The answer to a refund got lost: the order lists it by our number.
    let give = json!({ "kind": "refund", "paymentId": "cap_1", "amount": 50_000 });
    h.send(request("ecomm", "b1", give)).await;
    let v = until(&h, REFUNDED, 1).await;
    assert_eq!(v[0]["status"], "processing");
    let ask = asked(&seen, "POST", "/v2/payments/captures/cap_1/refund");
    let number: Value = serde_json::from_str(&ask[0].body).unwrap();
    let listed = json!({ "captures": [capture("REFUNDED")], "refunds": [{ "id": "r_1", "status": "PENDING", "custom_id": number["custom_id"] }] });
    answer(
        &replies,
        "/v2/checkout/orders/o1",
        order("o1", "COMPLETED", listed),
    );
    again().await;
    again().await;
    let v = told(&h, REFUNDED).await;
    assert_eq!(v.last().unwrap()["status"], "refunded");
    assert_eq!(
        asked(&seen, "POST", "/v2/payments/captures/cap_1/refund").len(),
        1
    );

    // Closed, it is never captured; forgotten by PayPal, it is over.
    let new = order("o2", "PAYER_ACTION_REQUIRED", Value::Null);
    answer(&replies, "/v2/checkout/orders", new);
    let agreed = order("o2", "APPROVED", Value::Null);
    answer(&replies, "/v2/checkout/orders/o2", agreed);
    h.send(page("ecomm", "t2")).await;
    until(&h, PAGES, 2).await;
    let end = request("ecomm", "t2", json!({ "kind": "checkout-end" }));
    h.send(end).await;
    assert_eq!(until(&h, PAGES, 3).await[2]["status"], "ended");
    assert!(asked(&seen, "POST", "/v2/checkout/orders/o2/capture").is_empty());
    let new = order("o3", "PAYER_ACTION_REQUIRED", Value::Null);
    answer(&replies, "/v2/checkout/orders", new);
    let gone = (404, json!({ "message": "No such order." }), vec![]);
    answer(&replies, "/v2/checkout/orders/o3", gone);
    h.send(page("ecomm", "t3")).await;
    until(&h, PAGES, 4).await;
    again().await;
    assert_eq!(until(&h, PAGES, 5).await[4]["status"], "expired");
    h.drop().await;
}
