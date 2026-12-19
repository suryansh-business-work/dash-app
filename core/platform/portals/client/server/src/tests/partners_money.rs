//! The wallet of a partner's person: only their own, only while they are a partner, one request for one click. And the
//! unfinished application, which only the holder of a key gets back.

use super::partners::{PNG, Site, admin_says, application, record};
use crate::partners::{now, withdraw};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::testing::said;
use serde_json::{Value, json};

const GITA: &str = "gita@rao.test";

fn wallet(org: &str, email: &str, available: f64) -> Envelope {
    let v = json!({ "email": email, "available": available, "currency": "INR", "minimum": 100, "accounts": [
        { "id": "a1", "label": "Gita Rao (bank account)", "last4": "001234569012", "verified": true },
        { "id": "a2", "label": "Gita Rao (UPI)", "last4": "gita", "verified": false },
    ] });
    let data = json!({ "id": email, "org": org, "values": v, "changed": [] });
    Envelope::new(
        "finance.payee-wallets.snapshot",
        "finance",
        org,
        "",
        0,
        data,
    )
}

fn answer(org: &str, request: &Value, email: &str, status: &str, amount: f64) -> Envelope {
    let v = json!({ "requestId": request, "email": email, "status": status, "reason": "Too early", "amount": amount, "withdrawal": "w1" });
    record("finance.withdrawal-requests.updated", org, "r", v)
}

impl Site {
    async fn with_wallet() -> Self {
        let w = Self::new().await;
        w.partner("acme", "rao", true, &[GITA, "ravi@rao.test"])
            .await;
        w.partner("globex", "gil", true, &["gil@globex.test"]).await;
        w.h.send(wallet("acme", "Gita@rao.test", 1000.5)).await;
        w
    }

    async fn money(&self, who: &str) -> Value {
        let (s, v) = self.mine(who, Method::GET, "/acme/rao/money", None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    async fn ask(&self, who: &str, change: Value) -> (StatusCode, Value) {
        let mut body =
            json!({ "key": "key-00001", "amount": 400.5, "accountId": "a1", "note": " For rent " });
        body.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        self.mine(who, Method::POST, "/acme/rao/withdrawals", Some(body))
            .await
    }

    async fn asked(&self) -> Vec<Value> {
        self.h.told(withdraw::REQUEST).await
    }
}

#[tokio::test]
async fn a_withdrawal_is_asked_for_once_and_follows_what_finance_says() {
    let w = Site::with_wallet().await;
    let v = w.money(GITA).await;
    assert_eq!(v["wallet"]["available"], 1000.5);
    assert_eq!(
        v["wallet"]["accounts"][0],
        json!({ "id": "a1", "label": "Gita Rao (bank account)", "last4": "9012", "verified": true })
    );
    assert!(!said(&v).contains("00123456"), "only the end of a number");

    for (change, field) in [
        (json!({ "amount": 1000.51 }), "amount"),
        (json!({ "amount": 99.99 }), "amount"),
        (json!({ "amount": 100.001 }), "amount"),
        (json!({ "accountId": "a9" }), "accountId"),
        (json!({ "accountId": "a2" }), "accountId"),
        (json!({ "note": "x".repeat(501) }), "note"),
    ] {
        let (s, v) = w.ask(GITA, change).await;
        assert_eq!(
            (s, v["fields"][field].is_string()),
            (StatusCode::UNPROCESSABLE_ENTITY, true),
            "{field}: {v}"
        );
    }
    assert_eq!(
        w.ask(GITA, json!({ "key": "x" })).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    // The address is never taken from the request.
    assert!(
        !w.ask(GITA, json!({ "email": "ravi@rao.test" }))
            .await
            .0
            .is_success()
    );
    assert!(w.asked().await.is_empty());

    // Two clicks at once are one request; the same key for something else is none.
    let (a, b) = tokio::join!(w.ask(GITA, json!({})), w.ask(GITA, json!({})));
    assert_eq!((a.0, b.0), (StatusCode::OK, StatusCode::OK), "{a:?} {b:?}");
    assert_eq!(a.1["id"], b.1["id"]);
    assert_eq!(
        w.ask(GITA, json!({ "amount": 200 })).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        w.asked().await,
        [json!({ "email": GITA, "amount": 400.5, "accountId": "a1", "note": "For rent" })]
    );
    let v = w.money(GITA).await;
    assert_eq!(v["wallet"]["available"], 600.0, "asked for already");
    assert_eq!(
        (&v["requests"][0]["status"], &v["requests"][0]["last4"]),
        (&json!("sent"), &json!("9012"))
    );
    let (s, v) = w
        .ask(GITA, json!({ "key": "key-00002", "amount": 600.01 }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");

    // An answer for another organization or address changes nothing.
    let id = &a.1["id"];
    for other in [
        answer("globex", id, GITA, "rejected", 400.5),
        answer("acme", id, "ravi@rao.test", "rejected", 400.5),
    ] {
        w.h.send(other).await;
    }
    assert_eq!(w.money(GITA).await["requests"][0]["status"], "sent");
    w.h.send(answer("acme", id, GITA, "pending", 400.5)).await;
    assert_eq!(w.money(GITA).await["wallet"]["available"], 600.0);
    w.h.send(wallet("acme", GITA, 700.5)).await;
    let mut late = answer("acme", id, GITA, "pending", 400.5);
    w.h.send(answer("acme", id, GITA, "partially-approved", 300.0))
        .await;
    late.occurred_at = "2020-01-01T00:00:00Z".into();
    w.h.send(late).await;
    w.h.send(wallet("acme", GITA, 700.5)).await;
    let v = w.money(GITA).await;
    assert_eq!(v["wallet"]["available"], 700.5, "Finance counts it now");
    let one = &v["requests"][0];
    assert_eq!(
        (
            &one["status"],
            &one["asked"],
            &one["amount"],
            &one["reason"]
        ),
        (
            &json!("partially-approved"),
            &json!(400.5),
            &json!(300.0),
            &json!("Too early")
        )
    );
    w.h.drop().await;
}

#[tokio::test]
async fn nobody_asks_for_money_that_is_not_theirs() {
    let w = Site::with_wallet().await;
    assert_eq!(w.ask(GITA, json!({})).await.0, StatusCode::OK);

    // A colleague has no wallet, sees neither the balance nor the requests, and cannot use the same key.
    let v = w.money("ravi@rao.test").await;
    assert_eq!((&v["wallet"], &v["requests"]), (&Value::Null, &json!([])));
    assert_eq!(
        w.ask("ravi@rao.test", json!({})).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    // Another organization's partner, a member and an owner of this one: there is no such page.
    for who in ["gil@globex.test", "max@acme.com", "olga@acme.com"] {
        assert_eq!(
            w.ask(who, json!({})).await.0,
            StatusCode::NOT_FOUND,
            "{who}"
        );
    }
    let body = json!({ "key": "key-00003", "amount": 400, "accountId": "a1" });
    let there = |path: &'static str| w.mine(GITA, Method::POST, path, Some(body.clone()));
    assert_eq!(
        there("/globex/gil/withdrawals").await.0,
        StatusCode::NOT_FOUND
    );
    // The same person at another organization has no wallet there.
    w.partner("globex", "rao", true, &[GITA]).await;
    assert_eq!(
        there("/globex/rao/withdrawals").await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let v = w.mine(GITA, Method::GET, "/globex/rao/money", None).await.1;
    assert_eq!((&v["wallet"], &v["requests"]), (&Value::Null, &json!([])));
    let (s, _) =
        w.h.call(
            Method::POST,
            "/api/partner/acme/rao/withdrawals",
            Some(body.clone()),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // A partner that was paused is out at once.
    w.partner("acme", "rao", false, &[GITA]).await;
    let (s, _) = w
        .ask(GITA, json!({ "key": "key-00004", "amount": 100 }))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(w.asked().await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn only_so_many_withdrawals_wait_and_come_in_a_minute() {
    let w = Site::with_wallet().await;
    w.h.send(wallet("acme", GITA, 10_000.0)).await;
    for n in 0..21 {
        let last = w
            .ask(
                GITA,
                json!({ "key": format!("many-{n:04}"), "amount": 100 }),
            )
            .await;
        let want = match n {
            0..10 => StatusCode::OK,
            10..20 => StatusCode::UNPROCESSABLE_ENTITY,
            _ => StatusCode::TOO_MANY_REQUESTS,
        };
        assert_eq!(last.0, want, "{n}: {}", last.1);
    }
    assert_eq!(w.asked().await.len(), 10);
    w.h.drop().await;
}

#[tokio::test]
async fn a_payment_shows_its_parts_and_money_in_the_wallet_is_not_stopped() {
    let w = Site::with_wallet().await;
    let at = portal_engine::values::stamp(mongodb::bson::DateTime::from_millis(now()));
    let pay = |status: &str| {
        json!({ "payeeEmail": GITA, "description": "March", "amountRequested": 80, "approvedAmount": 80, "status": status,
            "gross": 100, "commission": 12, "tax": 8, "net": 80, "statusAt": at, "dueOn": "2026-01-05" })
    };
    w.h.send(record(
        "finance.payouts.updated",
        "acme",
        "p1",
        pay("in-wallet"),
    ))
    .await;
    let plain =
        json!({ "payeeEmail": GITA, "amountRequested": 20, "status": "paid", "paidAt": at });
    w.h.send(record("finance.withdrawals.updated", "acme", "w1", plain))
        .await;
    let v = w.money(GITA).await;
    let one = |kind: &str| {
        let all = v["items"].as_array().unwrap();
        all.iter().find(|i| i["kind"] == kind).unwrap().clone()
    };
    let p = one("payouts");
    assert_eq!(
        (&p["state"], &p["gross"], &p["commission"], &p["tax"]),
        (&json!("wallet"), &json!(100.0), &json!(12.0), &json!(8.0))
    );
    assert_eq!((&p["net"], &p["day"]), (&json!(80.0), &json!(at[..10])));
    let plain = one("withdrawals");
    assert_eq!(
        (&plain["gross"], &plain["net"]),
        (&Value::Null, &Value::Null)
    );
    let (_, home) = w.mine(GITA, Method::GET, "/acme/rao", None).await;
    let t = &home["trend"];
    assert_eq!(t["months"].as_array().unwrap().len(), 12);
    assert_eq!(
        (&t["months"][11], &t["earned"][11], &t["paid"][11]),
        (
            &json!(format!("{}-01", &at[..7])),
            &json!(80.0),
            &json!(20.0)
        )
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_unfinished_application_waits_for_its_own_address_alone() {
    let site = Site::new().await;
    let w = &site;
    let save = |key: String, body: Value| async move {
        w.apply(Method::PUT, "acme/mine/draft", &key, Some(body))
            .await
    };
    assert_eq!(
        save(String::new(), application()).await.0,
        StatusCode::FORBIDDEN,
        "never before the code"
    );
    let key = w.key("acme", "gita@rao.test").await;
    let at = "/api/apply/acme/files?name=a.png&size=24";
    let (_, file) = w.bytes(at, &key, "", PNG.to_vec()).await;
    let draft = json!({ "name": "Gita", "answers": { "years": "many", "gone": "x" }, "files": [file["id"], "nothing"] });
    let (s, v) = save(key.clone(), draft).await;
    assert_eq!((s, &v["days"]), (StatusCode::OK, &json!(30)), "{v}");
    let long = json!({ "name": "x".repeat(121) });
    let (s, v) = save(key.clone(), long).await;
    assert_eq!(
        (s, v["fields"]["name"].is_string()),
        (StatusCode::UNPROCESSABLE_ENTITY, true)
    );

    // With a new code another day it is there again; nobody else gets it, also not at another organization.
    let again = w.key("acme", "gita@rao.test").await;
    let (_, v) = w.apply(Method::GET, "acme/mine", &again, None).await;
    let d = &v["draft"];
    assert_eq!(
        (
            &d["name"],
            &d["answers"],
            d["files"].as_array().map(Vec::len)
        ),
        (&json!("Gita"), &json!({ "years": "many" }), Some(1))
    );
    for (org, who) in [("acme", "eve@x.test"), ("globex", "gita@rao.test")] {
        let key = w.key(org, who).await;
        let (_, v) = w
            .apply(Method::GET, &format!("{org}/mine"), &key, None)
            .await;
        assert_eq!(v["draft"], Value::Null, "{org} {who}");
    }
    assert!(w.h.told("client.partner-cases.created").await.is_empty());

    // Sent: the draft is gone, and there is none while the application waits.
    let (s, made) = w.post("acme/mine", &again, application()).await;
    assert_eq!(s, StatusCode::OK, "{made}");
    assert_eq!(
        save(again.clone(), application()).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    w.post("acme/mine/withdraw", &again, json!({})).await;
    let (_, v) = w.apply(Method::GET, "acme/mine", &again, None).await;
    assert_eq!(v["draft"], Value::Null);
    save(again.clone(), application()).await;
    let (s, _) = w
        .apply(Method::DELETE, "acme/mine/draft", &again, None)
        .await;
    let (_, v) = w.apply(Method::GET, "acme/mine", &again, None).await;
    assert_eq!((s, &v["draft"]), (StatusCode::OK, &Value::Null));

    // The letter of a yes says where to make an account.
    let (_, made) = w.post("acme/mine", &again, application()).await;
    w.partner("acme", "rao", true, &["gita@rao.test"]).await;
    let yes = json!({ "case": made["id"], "status": "approved", "partner": "rao" });
    w.h.send(admin_says("admin.partner-answers.created", "acme", yes))
        .await;
    let mails = w.h.told(crate::partners::letters::MAILS).await;
    let last = said(mails.last().unwrap());
    assert!(last.contains("Create an account") && last.contains("/partner"));
    site.h.drop().await;
}
