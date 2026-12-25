//! Money through the payment gateway end to end: what Finance asks Integrations for, what it makes of the answers, and
//! what the gateway says by itself. Integrations is played by the events it would send.

use crate::gateway::{self, KEY_VAR, Keys, ToSend};
use crate::intake::BY;
use crate::routes::obj;
use crate::rules::today;
use crate::tests::{ORG, World, world, world_of};
use axum::http::{Method, StatusCode};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::seal::{DEV_KEY, Sealer};
use portal_engine::testing::{member_event, said, sso};
use serde_json::{Map, Value, json};

const ACCOUNT: &str = "50100234567890";

fn keys() -> Keys {
    let key = || Sealer::from_base64(DEV_KEY, KEY_VAR).unwrap();
    Keys {
        sealer: key(),
        transit: Some(key()),
    }
}

/// An event of Integrations, as from the broker.
fn heard(kind: &str, source: Option<&str>, values: Value) -> Envelope {
    let data = json!({ "id": "n", "title": "n", "changed": ["status"], "source": source, "values": values });
    Envelope::new(
        &format!("integrations.{kind}"),
        "integrations",
        ORG,
        "integrations@events",
        0,
        data,
    )
}

fn pay(status: &str, more: Value) -> Value {
    let mut v = json!({
        "provider": "razorpay", "providerPaymentId": "pay_1", "providerOrderId": "order_1", "reference": null,
        "status": status, "amount": 100_000, "currency": "INR", "fee": 2360, "tax": 360, "method": "card",
        "error": null, "occurredAt": "2026-12-01T10:00:00Z",
    });
    for (k, value) in more.as_object().unwrap() {
        v[k] = value.clone();
    }
    v
}

impl World {
    async fn gateway(&self, refunds: &str, payouts: &str) {
        let rules = json!({ "refunds": refunds, "payouts": payouts, "payoutLimit": 5000, "dayLimit": 8000, "bookFees": true });
        let (s, v) = self.put("/gateway", rules).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }

    /// An approved withdrawal of `amount` to a full bank account.
    async fn withdrawal(&self, email: &str, amount: i64, checked: bool) -> String {
        let (s, v) = self
            .put("/settings", json!({ "minWithdrawalContractor": 1 }))
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let ask = json!({ "values": {
            "payee": "Asha Rao", "payeeEmail": email, "payeeType": "contractor", "amountRequested": amount,
            "method": "imps", "accountHolder": "Asha Rao", "accountNumber": ACCOUNT, "ifsc": "HDFC0000001",
        } });
        let id = self.post("/new/withdrawals", ask).await["id"].clone();
        let id = id.as_str().unwrap().to_owned();
        if checked {
            let seen = json!({ "outcome": "verified", "registeredName": "ASHA RAO" });
            self.post(&format!("/withdrawals/{id}/check"), seen).await;
        }
        let yes = json!({ "decision": "approve", "acknowledgeUnverifiedAccount": !checked });
        self.post(&format!("/withdrawals/{id}/decide"), yes).await;
        id
    }

    async fn send(&self, module: &str, id: &str) -> Value {
        let what = json!({ "module": module, "ids": [id] });
        self.post("/gateway/send", what).await
    }

    async fn not_sent(&self, module: &str, id: &str, why: &str) {
        let what = json!({ "module": module, "ids": [id] });
        let (_, e) = self
            .ask(&self.priya, Method::POST, "/gateway/send", what)
            .await;
        let said = e["error"].as_str().unwrap_or_default();
        assert!(said.contains(why), "{e}");
    }

    /// What Finance asked Integrations for, the oldest first.
    async fn asked(&self) -> Vec<Envelope> {
        let all = self.h.records.db.collection::<Document>(OUTBOX);
        let found = all.find(doc! {}).sort(doc! { "$natural": 1 });
        let found: Vec<Document> = found.await.unwrap().try_collect().await.unwrap();
        found
            .iter()
            .map(|d| serde_json::from_str(d.get_str("body").unwrap()).unwrap())
            .filter(|e: &Envelope| e.kind == "finance.payment-requests.created")
            .collect()
    }

    async fn last(&self) -> Map<String, Value> {
        let all = self.asked().await;
        let ids: Vec<&str> = all.iter().map(|e| e.data["id"].as_str().unwrap()).collect();
        let d = self.sends(doc! {}).await;
        let last = d.last().unwrap().get_str("_id").unwrap().to_owned();
        let at = ids.iter().position(|i| *i == last).unwrap();
        all[at].data["values"].as_object().unwrap().clone()
    }

    async fn sends(&self, more: Document) -> Vec<Document> {
        let all = self.h.records.db.collection::<Document>("_gateway_sends");
        let found = all.find(more).sort(doc! { "$natural": 1 }).await.unwrap();
        found.try_collect().await.unwrap()
    }

    async fn answer(&self, kind: &str, request: &Map<String, Value>, more: Value) {
        let id = request["requestId"].as_str().unwrap();
        let mut v = json!({
            "provider": "razorpay", "reference": id, "amount": 1, "currency": "INR", "error": null,
            "occurredAt": "2026-12-01T10:00:00Z",
        });
        for (k, value) in more.as_object().unwrap() {
            v[k] = value.clone();
        }
        let source = format!("finance.payment-requests:{id}");
        self.h.send(heard(kind, Some(&source), v)).await;
    }

    async fn payout(&self, request: &Map<String, Value>, status: &str, more: Value) {
        let mut v =
            json!({ "status": status, "providerPayoutId": "pout_1", "bankReference": null });
        for (k, value) in more.as_object().unwrap() {
            v[k] = value.clone();
        }
        self.answer("payouts.updated", request, v).await;
    }

    async fn says(&self, v: Value) {
        self.h.send(heard("payments.updated", None, v)).await;
    }

    async fn update(&self, coll: &str, which: Document, set: Document) {
        let all = self.h.records.db.collection::<Document>(coll);
        let done = all.update_many(which, doc! { "$set": set }).await.unwrap();
        assert!(done.matched_count > 0);
    }

    async fn status(&self, module: &str, id: &str) -> String {
        let v = self.values(module, id).await;
        v["status"].as_str().unwrap().to_owned()
    }

    async fn round_of_invoices(&self) {
        crate::pay_pages::sweep(&self.h.records, ORG).await.unwrap();
    }

    async fn round(&self) {
        gateway::round(&self.h.records, &keys()).await.unwrap();
    }

    /// As if all that waits for its next question had waited long enough.
    async fn sweep(&self) {
        let due = doc! { "askAt": DateTime::from_millis(1) };
        self.update("_gateway_sends", doc! { "open": true }, due)
            .await;
        gateway::sweep(&self.h.records).await.unwrap();
    }
}

#[tokio::test]
async fn money_goes_by_hand_until_an_admin_switches_the_gateway_on() {
    let w = world().await;
    let page = w.read("/gateway").await;
    assert_eq!(page["settings"]["payouts"], "off", "{page}");
    assert_eq!(
        (&page["today"], &page["keyed"]),
        (&Value::Null, &json!(true))
    );
    let on = json!({ "payouts": "ask", "refunds": "auto", "payoutLimit": 100, "dayLimit": 50 });
    let (s, _) = w.ask(&w.dev, Method::PUT, "/gateway", on.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, e) = w.put("/gateway", on).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["dayLimit"].is_string(), "{e}");

    let id = w.withdrawal("asha@x.com", 900, true).await;
    w.not_sent("withdrawals", &id, "switched off").await;
    let check = format!("/withdrawals/{id}/check-with-bank");
    w.no(&check, json!({})).await;
    // By hand, as ever.
    let paid = json!({ "outcome": "paid", "reference": "UTR1" });
    w.post(&format!("/withdrawals/{id}/settle"), paid).await;
    assert!(w.asked().await.is_empty());

    w.gateway("auto", "ask").await;
    let h = w.read("/history").await.to_string();
    assert!(
        h.contains("Payment gateway") && h.contains("One payout up to"),
        "{h}"
    );
    // Without the key the two portals share, accounts cannot travel.
    let bare = Keys {
        transit: None,
        ..keys()
    };
    let rules = gateway::Rules {
        payouts: "ask".into(),
        payout_limit: 1.0,
        day_limit: 1.0,
        ..gateway::Rules::default()
    };
    let e = gateway::set(&w.h.records, &bare, ORG, "priya@acme.com", &rules).await;
    assert!(e.is_err());
    let id = w.withdrawal("asha@x.com", 900, true).await;
    let s = ToSend {
        module: "withdrawals".into(),
        ids: vec![id.clone()],
    };
    let e = gateway::send_all(&w.h.records, &bare, ORG, "priya@acme.com", &s).await;
    assert!(e.unwrap_err().message.contains("no key"));
    assert_eq!(w.status("withdrawals", &id).await, "approved");
    w.h.drop().await;
}

#[tokio::test]
async fn a_withdrawal_is_paid_once_and_its_account_travels_sealed() {
    let w = world().await;
    w.gateway("off", "ask").await;
    let id = w.withdrawal("asha@x.com", 900, true).await;
    let what = json!({ "module": "withdrawals", "ids": [id] });
    let (s, _) = w
        .ask(&w.dev, Method::POST, "/gateway/send", what.clone())
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(w.send("withdrawals", &id).await["sent"], 1);
    w.not_sent("withdrawals", &id, "processing").await;

    let asked = w.asked().await;
    assert_eq!(asked.len(), 1);
    assert!(!said(&asked[0].data).contains(ACCOUNT));
    let v = w.last().await;
    assert_eq!(
        (
            &v["kind"],
            &v["amount"],
            &v["purpose"],
            &v["last4"],
            &v["secret"]
        ),
        (
            &json!("payout"),
            &json!(90_000),
            &json!("payout"),
            &json!("7890"),
            &json!(true)
        )
    );
    let place = format!("{ORG}|payout|{}", v["requestId"].as_str().unwrap());
    let transit = keys().transit.unwrap();
    let open = transit
        .open_text(v["account"].as_str().unwrap(), &place)
        .unwrap();
    let open: Value = serde_json::from_str(&open).unwrap();
    assert_eq!(
        (&open["number"], &open["code"], &open["email"]),
        (&json!(ACCOUNT), &json!("HDFC0000001"), &json!("asha@x.com"))
    );
    // A person does not pay it as well.
    let settle = format!("/withdrawals/{id}/settle");
    let paid = json!({ "outcome": "paid", "reference": "UTR1" });
    w.no(&settle, paid.clone()).await;

    w.payout(&v, "processing", json!({})).await;
    assert_eq!(w.status("withdrawals", &id).await, "processing");
    for _ in 0..2 {
        w.payout(&v, "paid", json!({ "bankReference": "UTR77" }))
            .await;
    }
    let done = w.values("withdrawals", &id).await;
    assert_eq!(
        (&done["status"], &done["utr"]),
        (&json!("paid"), &json!("UTR77"))
    );
    assert_eq!(w.messages("payee-paid").await.len(), 1);
    let page = w.put("/gateway", json!({})).await.1;
    assert_eq!(page["today"], json!({ "count": 1, "total": 900.0 }));
    assert_eq!(page["recent"][0]["status"], "paid");
    // Older news changes nothing; the bank may still send it back.
    w.payout(&v, "failed", json!({ "error": "late" })).await;
    assert_eq!(w.status("withdrawals", &id).await, "paid");
    w.payout(&v, "reversed", json!({})).await;
    let back = w.values("withdrawals", &id).await;
    assert_eq!(back["status"], "failed");
    assert!(
        back["failureReason"]
            .as_str()
            .unwrap()
            .contains("sent the money back")
    );
    // Going on by hand is open again, and late news then only warns.
    w.post(&settle, json!({ "outcome": "processing" })).await;
    w.post(&settle, paid).await;
    w.update("_gateway_sends", doc! {}, doc! { "status": "failed" })
        .await;
    w.payout(&v, "paid", json!({ "bankReference": "UTR78" }))
        .await;
    assert_eq!(w.values("withdrawals", &id).await["utr"], "UTR1");
    let page = w.read("/gateway").await;
    assert!(
        page["problem"].as_str().unwrap().contains("twice"),
        "{page}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn limits_and_your_own_money() {
    let w = world().await;
    let meera = member_event(ORG, "meera@acme.com", "admin", &["finance"], 1);
    w.h.send(meera).await;
    w.gateway("off", "ask").await;
    let big = w.withdrawal("asha@x.com", 5001, true).await;
    w.not_sent("withdrawals", &big, "One payout may be up to")
        .await;
    for amount in [5000, 3000] {
        let id = w.withdrawal("asha@x.com", amount, true).await;
        w.send("withdrawals", &id).await;
    }
    let more = w.withdrawal("asha@x.com", 1, true).await;
    w.not_sent("withdrawals", &more, "of one day").await;
    // One that failed does not count against the day.
    let v = w.last().await;
    w.payout(&v, "failed", json!({ "error": "Closed account" }))
        .await;
    let failed = w.sends(doc! { "status": "failed" }).await;
    let failed = failed[0].get_str("record").unwrap().to_owned();
    let v = w.values("withdrawals", &failed).await;
    assert_eq!(v["failureReason"], "Closed account");
    w.send("withdrawals", &more).await;
    let v = w.last().await;
    w.payout(&v, "failed", json!({})).await;
    w.send("withdrawals", &failed).await;
    assert_eq!(w.values("withdrawals", &failed).await["attempts"], 2);

    let (s, _) = w
        .call(&w.dev, Method::GET, "/finance/gateway/ready", None)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, all) = w
        .call(&w.priya, Method::GET, "/finance/gateway/ready", None)
        .await;
    let rows = all["rows"].as_array().unwrap();
    let row = rows.iter().find(|r| r["id"] == json!(big)).unwrap();
    assert_eq!((rows.len(), &row["amount"]), (2, &json!(5001.0)), "{all}");
    assert!(row["why"].as_str().unwrap().contains("One payout may be"));
    let lonely = json!({
        "payee": "Nobody", "kind": "other", "approvedAmount": 3, "amountRequested": 3, "status": "approved",
    });
    w.seed("payouts", lonely).await;
    let (_, all) = w
        .call(&w.priya, Method::GET, "/finance/gateway/ready", None)
        .await;
    let row = all["rows"].as_array().unwrap().last().unwrap();
    assert_eq!(
        (&row["who"], &row["amount"]),
        (&json!("Nobody"), &Value::Null)
    );

    let unchecked = w.withdrawal("bela@x.com", 5, false).await;
    let what = json!({ "module": "withdrawals", "ids": [unchecked, "nothing"] });
    let some = w.post("/gateway/send", what).await;
    assert_eq!(
        (&some["sent"], &some["skipped"][0]["id"]),
        (&json!(0), &json!(unchecked))
    );
    w.no(
        "/gateway/send",
        json!({ "module": "invoices", "ids": ["x"] }),
    )
    .await;
    w.no("/gateway/send", json!({ "module": "refunds", "ids": [] }))
        .await;

    // Priya's own withdrawal, approved by Meera.
    let own = json!({
        "payee": "Priya", "payeeEmail": "PRIYA@acme.com", "approvedAmount": 10, "amountRequested": 10,
        "status": "approved", "accountVerified": true, "method": "upi", "accountHolder": "Priya", "upiId": "priya@okbank",
    });
    let own = w.seed("withdrawals", own).await;
    w.not_sent("withdrawals", &own, "yourself").await;
    let what = json!({ "module": "withdrawals", "ids": [own] });
    let who = sso("meera@acme.com", false);
    let (_, e) = w.ask(&who, Method::POST, "/gateway/send", what).await;
    assert!(e["error"].as_str().unwrap().contains("of one day"), "{e}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_request_that_never_left_puts_the_record_back() {
    let w = world().await;
    w.gateway("off", "auto").await;
    let id = w.withdrawal("asha@x.com", 900, true).await;
    w.round().await;
    let v = w.last().await;
    let none = json!({ "error": "No payment gateway is connected.", "sent": false, "providerPayoutId": null });
    w.payout(&v, "failed", none).await;
    let back = w.values("withdrawals", &id).await;
    assert_eq!(
        (&back["status"], &back["attempts"]),
        (&json!("approved"), &json!(0))
    );
    assert!(w.messages("payee-failed").await.is_empty());
    let page = w.read("/gateway").await;
    assert_eq!(page["problem"], "No payment gateway is connected.");
    // Nothing is sent by itself for some hours; a person may try at once.
    w.round().await;
    assert_eq!(w.asked().await.len(), 1);
    w.send("withdrawals", &id).await;
    let v = w.last().await;
    w.payout(&v, "processing", json!({})).await;
    w.payout(&v, "paid", json!({ "bankReference": "UTR1" }))
        .await;
    assert_eq!(w.status("withdrawals", &id).await, "paid");
    assert_eq!(w.read("/gateway").await["problem"], Value::Null);
    w.h.drop().await;
}

#[tokio::test]
async fn no_answer_is_asked_about_and_never_sent_anew() {
    let w = world().await;
    w.gateway("off", "ask").await;
    let id = w.withdrawal("asha@x.com", 900, true).await;
    w.send("withdrawals", &id).await;
    w.sweep().await;
    let asked = w.asked().await;
    assert_eq!(asked.len(), 2);
    assert_ne!(asked[0].id, asked[1].id);
    assert_eq!(
        asked[0].data["values"], asked[1].data["values"],
        "the same request"
    );
    assert_eq!(w.status("withdrawals", &id).await, "processing");

    // A restart before the event was queued: the same request goes out then.
    let cut = doc! { "queued": false };
    w.update("_gateway_sends", doc! { "open": true }, cut.clone())
        .await;
    w.sweep().await;
    assert_eq!(w.asked().await.len(), 3);
    // A restart before the record knew of it: nothing had left, and nothing leaves.
    w.update("_gateway_sends", doc! { "open": true }, cut).await;
    w.update(
        "withdrawals",
        doc! { "_id": &id },
        doc! { "values.status": "approved" },
    )
    .await;
    w.sweep().await;
    assert_eq!(w.asked().await.len(), 3);
    assert!(w.sends(doc! {}).await.is_empty());

    // After a week without an end a person may settle it.
    w.send("withdrawals", &id).await;
    let v = w.last().await;
    let path = format!("/withdrawals/{id}/settle");
    let paid = json!({ "outcome": "paid", "reference": "UTR5" });
    w.no(&path, paid.clone()).await;
    let long = format!("{}T00:00:00Z", add_days(&today(), -8));
    w.update("_gateway_sends", doc! { "open": true }, doc! { "at": long })
        .await;
    w.post(&path, paid).await;
    w.payout(&v, "paid", json!({ "bankReference": "UTR6" }))
        .await;
    assert_eq!(w.values("withdrawals", &id).await["utr"], "UTR5");
    let page = w.read("/gateway").await;
    assert!(page["problem"].as_str().unwrap().contains("twice"));
    w.h.drop().await;
}

#[tokio::test]
async fn what_is_due_goes_out_by_itself() {
    let w = world().await;
    let due = w.withdrawal("asha@x.com", 900, true).await;
    let later = w.withdrawal("asha@x.com", 901, true).await;
    let soon = doc! { "values.dueOn": add_days(&today(), 3) };
    w.update("withdrawals", doc! { "_id": &later }, soon).await;
    let odd = w.withdrawal("bela@x.com", 902, false).await;
    let release = json!({
        "payee": "Asha Rao", "payeeEmail": "ASHA@x.com", "kind": "partner", "approvedAmount": 800, "status": "approved",
        "amountRequested": 800, "reviewedBy": "meera@acme.com",
    });
    let release = w.seed("payouts", release).await;
    w.round().await;
    assert!(w.asked().await.is_empty(), "off at first");
    w.gateway("off", "auto").await;
    for _ in 0..2 {
        w.round().await;
    }
    assert_eq!(w.asked().await.len(), 2);
    assert_eq!(w.status("withdrawals", &due).await, "processing");
    assert_eq!(w.status("withdrawals", &later).await, "approved");
    assert_eq!(w.status("payouts", &release).await, "processing");
    let page = w
        .put(
            "/gateway",
            json!({ "payouts": "auto", "payoutLimit": 1, "dayLimit": 1 }),
        )
        .await;
    assert_eq!(page.1["skipped"], json!([]));
    w.round().await;
    let (_, page) = w
        .call(&w.priya, Method::GET, "/finance/gateway", None)
        .await;
    assert_eq!(page["skipped"][0]["id"], json!(odd), "{page}");
    assert!(page["recent"][0]["by"] == BY);
    let request = w.sends(doc! { "record": &release }).await;
    let request = request[0].get_str("_id").unwrap().to_owned();
    let of = Map::from_iter([("requestId".to_owned(), json!(request))]);
    w.payout(&of, "paid", json!({ "bankReference": "N1" }))
        .await;
    assert_eq!(w.values("payouts", &release).await["payoutReference"], "N1");
    w.h.drop().await;
}

#[tokio::test]
async fn salaries_and_transfers_go_out_and_close_their_run() {
    let w = world().await;
    w.gateway("off", "auto").await;
    let run = w.run(&[("ravi", json!({})), ("sita", json!({}))]).await;
    let of = |rows: &[portal_engine::records::RecordView], name: &str| {
        let mine = |r: &&portal_engine::records::RecordView| r.values["employee"] == name;
        rows.iter().find(mine).unwrap().id.clone()
    };
    let all = w.rows("salaries").await;
    let (ravi, sita) = (of(&all, "ravi"), of(&all, "sita"));
    w.not_sent("salaries", &ravi, "Release the payroll run")
        .await;
    w.post(
        &format!("/payroll/{run}/release"),
        json!({ "payOn": today() }),
    )
    .await;
    w.not_sent("salaries", &ravi, "no checked bank account")
        .await;
    let known = w.withdrawal("ravi@acme.com", 1, true).await;
    w.round().await;
    let v = w
        .sends(doc! { "record": &ravi })
        .await
        .pop()
        .expect("Ravi's salary was sent");
    let values: Map<String, Value> = serde_json::from_str(v.get_str("values").unwrap()).unwrap();
    assert_eq!(
        (&values["amount"], &values["purpose"]),
        (&json!(90_005), &json!("salary"))
    );
    assert!(
        !json!(values).to_string().contains("ravi"),
        "no name in the open"
    );
    assert_eq!(w.status("withdrawals", &known).await, "processing");
    w.not_sent("salaries", &sita, "no checked bank account")
        .await;
    let step = |id: &str, outcome: &str| json!({ "ids": [id], "outcome": outcome, "reference": "B1", "note": "Bank said so" });
    let path = format!("/payroll/{run}/salaries");
    w.no(&path, step(&ravi, "paid")).await;
    w.post(&path, step(&sita, "paid")).await;
    assert_eq!(w.status("payroll", &run).await, "released");
    w.payout(&values, "paid", json!({ "bankReference": "S1" }))
        .await;
    assert_eq!(w.values("salaries", &ravi).await["reference"], "S1");
    assert_eq!(w.status("payroll", &run).await, "completed");
    w.payout(&values, "reversed", json!({ "error": "Account closed" }))
        .await;
    assert_eq!(w.values("salaries", &ravi).await["error"], "Account closed");
    assert_eq!(w.status("payroll", &run).await, "released");

    let transfer = |more: Value| {
        let mut v = json!({
            "recipient": "Asha", "category": "refund", "amount": 20, "method": "upi", "accountHolder": "Asha",
            "upiId": "asha@okbank", "status": "queued", "reason": "Deposit", "initiatedBy": "priya@acme.com",
        });
        for (k, value) in more.as_object().unwrap() {
            v[k] = value.clone();
        }
        v
    };
    let typed = transfer(json!({ "customAccount": true }));
    let typed = w.seed("transfers", typed).await;
    let mine = w.seed("transfers", transfer(json!({}))).await;
    w.round().await;
    assert_eq!(w.status("transfers", &typed).await, "queued");
    assert_eq!(w.status("transfers", &mine).await, "processing");
    let settle = json!({ "outcome": "paid", "reference": "X" });
    w.no(&format!("/transfers/{mine}/settle"), settle).await;
    w.send("transfers", &typed).await;
    let v = w.sends(doc! { "record": &typed }).await;
    let v: Map<String, Value> = serde_json::from_str(v[0].get_str("values").unwrap()).unwrap();
    assert_eq!(
        (&v["purpose"], &v["last4"]),
        (&json!("refund"), &json!("bank"))
    );
    w.payout(&v, "paid", json!({ "bankReference": "T1" })).await;
    w.payout(&v, "reversed", json!({})).await;
    assert_eq!(w.status("transfers", &typed).await, "reversed");
    w.h.drop().await;
}

#[tokio::test]
async fn a_refund_goes_through_the_gateway() {
    let w = world().await;
    w.gateway("ask", "off").await;
    w.says(pay("captured", json!({}))).await;
    let p = w.rows("payments").await[0].id.clone();
    let path = format!("/payments/{p}/refund");
    let ask = |id: &str, mode: &str| json!({ "requestId": id, "amount": 300, "note": "Wrong size", "mode": mode });
    let cash = w.post(&path, ask("r1", "cash")).await["refund"]["id"].clone();
    w.not_sent(
        "refunds",
        cash.as_str().unwrap(),
        "where the money came from",
    )
    .await;
    let id = w.post(&path, ask("r2", "to-source")).await["refund"]["id"].clone();
    let id = id.as_str().unwrap();
    w.send("refunds", id).await;
    let v = w.last().await;
    let reference = w.values("refunds", id).await["reference"].clone();
    assert_eq!(
        (&v["kind"], &v["paymentId"], &v["amount"], &v["reference"]),
        (
            &json!("refund"),
            &json!("pay_1"),
            &json!(30_000),
            &reference
        )
    );
    assert!(!v.contains_key("account") && !v.contains_key("secret"));
    let step = format!("/refunds/{id}/step");
    let by_hand = json!({ "outcome": "refunded", "reference": "R1" });
    w.no(&step, by_hand).await;
    let failed =
        json!({ "status": "failed", "providerRefundId": "rfnd_1", "error": "Balance too low" });
    w.answer("refunds.updated", &v, failed).await;
    assert_eq!(w.values("refunds", id).await["error"], "Balance too low");

    w.send("refunds", id).await;
    let v = w.last().await;
    let done =
        json!({ "status": "refunded", "providerRefundId": "rfnd_2", "bankReference": "ARN1" });
    for _ in 0..2 {
        w.answer("refunds.updated", &v, done.clone()).await;
    }
    let r = w.values("refunds", id).await;
    assert_eq!(
        (&r["status"], &r["gatewayRefundId"], &r["attempts"]),
        (&json!("refunded"), &json!("rfnd_2"), &json!(2))
    );
    assert_eq!(w.rows("refunds").await.len(), 2);
    let unknown = json!({
        "reference": "PAY-9", "customer": "Bela", "method": "cash", "total": 50, "refundedAmount": 0, "status": "success",
    });
    let unknown = w.seed("payments", unknown).await;
    let ask = json!({ "requestId": "r9", "amount": 5, "note": "Too much" });
    let made = w.post(&format!("/payments/{unknown}/refund"), ask).await;
    let made = made["refund"]["id"].as_str().unwrap().to_owned();
    w.not_sent("refunds", &made, "by hand").await;
    w.h.drop().await;
}

#[tokio::test]
async fn failed_steps_of_a_payment_are_tried_again() {
    let w = world().await;
    w.gateway("ask", "off").await;
    w.says(pay("captured", json!({}))).await;
    let p = w.rows("payments").await[0].id.clone();
    let known = doc! { "values.customerEmail": "asha@stores.com" };
    w.update("payments", doc! { "_id": &p }, known).await;
    let retry = format!("/payments/{p}/retry");
    let offered = || async {
        let d = w.read(&format!("/payments/{p}")).await;
        let steps = d["progress"]["steps"].as_array().unwrap().clone();
        let all = steps.iter().filter_map(|s| s["retry"].as_str());
        all.map(str::to_owned).collect::<Vec<_>>()
    };
    // What went well is not tried again.
    assert!(offered().await.is_empty());
    w.no(&retry, json!({})).await;

    let ask =
        json!({ "requestId": "r1", "amount": 300, "note": "Wrong size", "mode": "to-source" });
    let refund = w.post(&format!("/payments/{p}/refund"), ask).await["refund"]["id"].clone();
    let refund = refund.as_str().unwrap();
    w.send("refunds", refund).await;
    let failed = json!({ "status": "failed", "error": "Balance too low" });
    w.answer("refunds.updated", &w.last().await, failed).await;
    w.post(&format!("/payments/{p}/receipt"), json!({})).await;
    let key = serde_json::Map::from_iter([("event".to_owned(), json!("receipt"))]);
    let mails = || w.h.records.all(ORG, "alert-messages", &key);
    let mail = mails().await.unwrap()[0].id.clone();
    let bounced = doc! { "values.status": "failed", "values.error": "Mailbox full" };
    w.update("alert-messages", doc! { "_id": &mail }, bounced)
        .await;

    let refund_step = format!("refund:{refund}");
    assert_eq!(offered().await, ["receipt", &refund_step]);
    w.no(&retry, json!({ "steps": ["refund:other"] })).await;
    let (s, _) = w.ask(&w.dev, Method::POST, &retry, json!({})).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Two people at once: one receipt, and the refund leaves once.
    let before = w.asked().await.len();
    let all = || w.ask(&w.priya, Method::POST, &retry, json!({}));
    let (a, b) = tokio::join!(all(), all());
    assert!(a.0.is_success() || b.0.is_success(), "{a:?} {b:?}");
    assert_eq!(w.asked().await.len(), before + 1);
    assert_eq!(mails().await.unwrap().len(), 2);
    assert_eq!(w.status("refunds", refund).await, "processing");
    assert!(offered().await.is_empty());

    // The gateway is switched off: the receipt goes, the refund says why it does not.
    let failed = json!({ "status": "failed", "error": "Balance too low" });
    w.answer("refunds.updated", &w.last().await, failed).await;
    w.gateway("off", "off").await;
    let e = w.no(&retry, json!({ "steps": [refund_step] })).await;
    assert!(e["error"].as_str().unwrap().contains("switched off"), "{e}");
    let old = doc! { "values.status": "failed" };
    w.update("alert-messages", doc! { "values.event": "receipt" }, old)
        .await;
    let done = w.post(&retry, json!({})).await;
    assert_eq!(
        (&done["tried"], &done["failed"][0]["step"]),
        (&json!(1), &json!(refund_step))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_payment_without_an_end_is_asked_about_again() {
    let w = world().await;
    w.says(pay("failed", json!({ "error": "Timed out" }))).await;
    let p = w.rows("payments").await[0].id.clone();
    let d = w.read(&format!("/payments/{p}")).await;
    let last = d["progress"]["steps"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(
        (&last["step"], &last["retry"]),
        (&json!("failed"), &json!("ask"))
    );
    let retry = format!("/payments/{p}/retry");
    w.post(&retry, json!({ "steps": ["ask", "ask"] })).await;
    w.post(&retry, json!({})).await;
    assert_eq!(w.asked().await.len(), 1, "one question at a time");
    // One the gateway does not know cannot be asked about.
    let cash = json!({ "reference": "C-1", "customer": "Bela", "method": "cash", "total": 5, "refundedAmount": 0, "status": "pending" });
    let cash = w.seed("payments", cash).await;
    w.no(&format!("/payments/{cash}/retry"), json!({})).await;
    assert!(
        crate::steps::retry(
            &w.h.records,
            &keys(),
            "other",
            "eve@other.com",
            &p,
            &crate::steps::Retry::default()
        )
        .await
        .is_err()
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_gateway_tells_of_a_payment_and_never_takes_it_back() {
    let w = world().await;
    let held = pay("authorised", json!({ "fee": 0, "tax": 0 }));
    w.says(held.clone()).await;
    let p = w.rows("payments").await[0].clone();
    assert_eq!(
        (&p.values["status"], &p.values["total"]),
        (&json!("pending"), &json!(1000.0))
    );
    let later = json!({ "occurredAt": "2026-12-01T11:00:00Z", "bankReference": "ARN9" });
    for _ in 0..2 {
        w.says(pay("captured", later.clone())).await;
    }
    w.says(held).await;
    w.says(pay(
        "failed",
        json!({ "occurredAt": "2026-12-02T00:00:00Z" }),
    ))
    .await;
    let all = w.rows("payments").await;
    assert_eq!(all.len(), 1);
    let v = &all[0].values;
    assert_eq!(
        (
            &v["status"],
            &v["gatewayFee"],
            &v["gatewayTax"],
            &v["bankReference"]
        ),
        (&json!("success"), &json!(23.6), &json!(3.6), &json!("ARN9"))
    );
    assert!(
        v["paidAt"]
            .as_str()
            .unwrap()
            .starts_with("2026-12-01T11:00")
    );
    let d = w.read(&format!("/payments/{}", p.id)).await;
    let steps = d["progress"]["steps"].as_array().unwrap();
    assert!(steps.iter().any(|s| s["step"] == "authorised"), "{d}");

    // A failed try stands alone; one this log waits for is moved on by its order number and amount.
    w.says(pay(
        "failed",
        json!({ "providerPaymentId": "pay_2", "error": "Card declined" }),
    ))
    .await;
    let waiting = json!({
        "reference": "WEB-1", "customer": "Bela", "method": "card", "gatewayOrderId": "order_3", "total": 1000,
        "refundedAmount": 0, "status": "pending",
    });
    let waiting = w.seed("payments", waiting).await;
    let third = json!({ "providerPaymentId": "pay_3", "providerOrderId": "order_3" });
    w.says(pay("captured", third)).await;
    let v = w.values("payments", &waiting).await;
    assert_eq!(
        (&v["status"], &v["gatewayPaymentId"]),
        (&json!("success"), &json!("pay_3"))
    );
    // Another currency is not added up here: a person sees it.
    let dollars =
        json!({ "providerPaymentId": "pay_4", "providerOrderId": null, "currency": "USD" });
    w.says(pay("captured", dollars)).await;
    w.says(json!({ "status": "captured" })).await;
    assert_eq!(w.rows("payments").await.len(), 3);
    let l = w.read("/reconcile?from=2026-11-01").await;
    let odd: Vec<(&str, &str)> = l["open"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["kind"].as_str().unwrap(), r["number"].as_str().unwrap()))
        .collect();
    assert_eq!(odd, [("currency", "pay_4")], "{l}");
    w.h.drop().await;
}

#[tokio::test]
async fn one_payment_told_by_two_portals_is_one_payment() {
    let w = world().await;
    let gateway = |id: &str, order: &str| {
        pay(
            "captured",
            json!({ "providerPaymentId": id, "providerOrderId": null, "reference": order }),
        )
    };
    let shop = |order: &str, reference: Value| {
        json!({
            "kind": "payment", "order": order, "orderNumber": order, "amount": 1000, "method": "card",
            "customerName": "Asha", "reference": reference,
        })
    };
    // The gateway first, the shop after; by the payment's id, then by the order's number alone.
    w.says(gateway("pay_1", "SO-1")).await;
    w.event(
        "ecomm.payments.created",
        "ep1",
        shop("SO-1", json!("pay_1")),
        &[],
    )
    .await;
    w.says(gateway("pay_2", "SO-2")).await;
    for _ in 0..2 {
        w.event(
            "ecomm.payments.created",
            "ep2",
            shop("SO-2", Value::Null),
            &[],
        )
        .await;
    }
    // The shop first, the gateway after.
    w.event(
        "ecomm.payments.created",
        "ep3",
        shop("SO-3", json!("pay_3")),
        &[],
    )
    .await;
    w.says(gateway("pay_3", "SO-3")).await;
    let all = w.rows("payments").await;
    assert_eq!(all.len(), 3);
    for p in &all {
        assert_eq!(
            (&p.values["gateway"], &p.values["customer"]),
            (&json!("Shop"), &json!("Asha"))
        );
        assert!(p.values["gatewayPaymentId"].is_string());
    }
    // A second payment of the same order and amount is another one.
    w.event(
        "ecomm.payments.created",
        "ep4",
        shop("SO-2", Value::Null),
        &[],
    )
    .await;
    assert_eq!(w.rows("payments").await.len(), 4);

    // An order at a table and a bill at the counter, whoever tells first; cash has no gateway and is a payment of its own.
    let order = json!({ "label": "D-1", "amount": 1000, "method": "online", "status": "received", "gatewayPayment": "pay_5", "at": "2026-12-01T10:00:00Z" });
    let bill = json!({ "number": "B-1", "total": 1000, "paymentType": "upi", "status": "completed", "gatewayPayment": "pay_6", "soldAt": "2026-12-01T10:00:00Z" });
    w.says(gateway("pay_5", "D-1")).await;
    w.event("dine.payments.created", "dp1", order.clone(), &[])
        .await;
    w.event("pos.sales.created", "ps1", bill.clone(), &[]).await;
    w.says(gateway("pay_6", "B-1")).await;
    assert_eq!(w.rows("payments").await.len(), 6);
    let (mut cash_order, mut cash_bill) = (order, bill);
    for (v, method) in [(&mut cash_order, "method"), (&mut cash_bill, "paymentType")] {
        v[method] = json!("cash");
        v["gatewayPayment"] = Value::Null;
    }
    cash_bill["number"] = json!("B-2");
    w.event("dine.payments.created", "dp2", cash_order, &[])
        .await;
    w.event("pos.sales.created", "ps2", cash_bill, &[]).await;
    assert_eq!(w.rows("payments").await.len(), 8);
    // What the counter gave back itself is in the books; what goes back online the gateway tells.
    for (id, kind, method) in [
        ("r1", "refund", json!("cash")),
        ("r2", "refund", json!("card")),
        ("r3", "refund", json!("original")),
        ("r4", "void", Value::Null),
    ] {
        let back = json!({ "number": id, "sale": "ps2", "kind": kind, "amount": 100, "method": method, "reason": "Wrong item", "refundedAt": "2026-12-02T10:00:00Z" });
        w.event("pos.refunds.created", id, back, &[]).await;
    }
    let mut back: Vec<_> = w
        .rows("refunds")
        .await
        .iter()
        .filter(|r| r.values["amount"].as_f64() == Some(100.0))
        .map(|r| {
            format!(
                "{} {} {}",
                r.values["reference"], r.values["kind"], r.values["mode"]
            )
            .replace('"', "")
        })
        .collect();
    back.sort();
    assert_eq!(
        back,
        ["r1 order cash", "r2 order manual", "r4 cancellation manual"]
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_payment_that_names_an_invoice_pays_it() {
    let w = world().await;
    let bill = json!({ "customer": "Asha Stores", "customerEmail": "asha@stores.com", "lines": [
        { "description": "Work", "quantity": 1, "unitPrice": 1000 },
    ] });
    let made = w.post("/invoices", bill).await;
    let id = made["record"]["id"].as_str().unwrap().to_owned();
    w.post(&format!("/invoices/{id}/issue"), json!({})).await;
    let number = w.values("invoices", &id).await["number"].clone();
    w.says(pay("captured", json!({ "reference": number })))
        .await;
    assert_eq!(w.status("invoices", &id).await, "paid");
    let p = &w.rows("payments").await[0];
    assert_eq!(p.values["customer"], "Asha Stores");
    // Paid already: the money is kept and a person decides.
    let again = json!({ "reference": number, "providerPaymentId": "pay_2" });
    w.says(pay("captured", again)).await;
    assert_eq!(w.rows("payments").await.len(), 2);
    w.h.drop().await;
}

#[tokio::test]
async fn a_refund_made_at_the_gateway_is_written_down_once() {
    let w = world().await;
    let back = |id: &str, amount: i64| {
        json!({
            "provider": "razorpay", "providerRefundId": id, "providerPaymentId": "pay_1", "status": "refunded",
            "amount": amount, "currency": "INR", "occurredAt": "2026-12-03T10:00:00Z",
        })
    };
    w.says(pay("captured", json!({}))).await;
    for _ in 0..2 {
        w.h.send(heard("refunds.updated", None, back("rfnd_1", 25_000)))
            .await;
    }
    let refunds = w.rows("refunds").await;
    assert_eq!(
        (refunds.len(), &refunds[0].values["amount"]),
        (1, &json!(250.0))
    );
    let p = w.rows("payments").await[0].clone();
    assert_eq!(
        (&p.values["status"], &p.values["refundedAmount"]),
        (&json!("partially-refunded"), &json!(250.0))
    );
    // Asked for here, made there by a person: the one asked for is finished.
    let ask = json!({ "requestId": "r1", "amount": 100, "note": "Asked by phone" });
    let made = w.post(&format!("/payments/{}/refund", p.id), ask).await;
    w.h.send(heard("refunds.updated", None, back("rfnd_2", 10_000)))
        .await;
    let id = made["refund"]["id"].as_str().unwrap();
    assert_eq!(w.values("refunds", id).await["gatewayRefundId"], "rfnd_2");
    // Not done, not this currency, or no payment here.
    let mut other = back("rfnd_3", 5);
    other["status"] = json!("failed");
    w.h.send(heard("refunds.updated", None, other.clone()))
        .await;
    other["status"] = json!("refunded");
    other["currency"] = json!("USD");
    w.h.send(heard("refunds.updated", None, other.clone()))
        .await;
    assert_eq!(w.rows("refunds").await.len(), 2);
    other["currency"] = json!("INR");
    other["providerPaymentId"] = json!("pay_9");
    w.h.send(heard("refunds.updated", None, other)).await;
    let all = w.rows("refunds").await;
    assert_eq!(all[2].values["paymentReference"], "pay_9");
    w.h.drop().await;
}

#[tokio::test]
async fn the_shop_and_the_gateway_tell_of_one_refund() {
    let w = world().await;
    let paid = json!({
        "kind": "payment", "order": "o1", "orderNumber": "SO-1", "amount": 1000, "method": "card", "reference": "pay_1",
    });
    w.event("ecomm.payments.created", "ep1", paid, &[]).await;
    w.says(pay("captured", json!({}))).await;
    let shop = |amount: i64, reference: Value| {
        json!({
            "kind": "refund", "order": "o1", "orderNumber": "SO-1", "amount": amount, "method": "card",
            "reference": reference,
        })
    };
    let gateway = |id: &str, amount: i64| {
        let v = json!({
            "provider": "razorpay", "providerRefundId": id, "providerPaymentId": "pay_1", "status": "refunded",
            "amount": amount, "currency": "INR", "occurredAt": "2026-12-03T10:00:00Z",
        });
        heard("refunds.updated", None, v)
    };
    w.h.send(gateway("rfnd_1", 20_000)).await;
    for _ in 0..2 {
        w.event(
            "ecomm.payments.created",
            "er1",
            shop(200, json!("rfnd_1")),
            &[],
        )
        .await;
    }
    w.event("ecomm.payments.created", "er2", shop(300, Value::Null), &[])
        .await;
    w.h.send(gateway("rfnd_2", 30_000)).await;
    let refunds = w.rows("refunds").await;
    assert_eq!(refunds.len(), 2);
    for r in &refunds {
        assert!(r.values["shopRefund"].is_string() && r.values["gatewayRefundId"].is_string());
    }
    assert_eq!(w.rows("payments").await[0].values["refundedAmount"], 500.0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_settlement_books_its_fees_once_and_what_is_missing_shows() {
    let w = world().await;
    w.gateway("off", "off").await;
    w.says(pay("captured", json!({}))).await;
    let late = json!({ "providerPaymentId": "pay_2", "providerOrderId": null });
    w.says(pay("captured", late)).await;
    let item =
        |id: &str| json!({ "providerPaymentId": id, "amount": 100_000, "fee": 2360, "tax": 360 });
    let part = |n: i64, items: Value| {
        heard(
            "settlements.created",
            None,
            json!({
                "provider": "razorpay", "settlementId": "setl_1", "payments": items, "refunds": 10_000, "total": 185_280,
                "currency": "INR", "settledAt": "2026-12-03T10:00:00Z", "bankReference": "UTR1", "part": n, "parts": 2,
            }),
        )
    };
    w.h.send(part(1, json!([item("pay_1")]))).await;
    assert!(w.rows("ledger").await.is_empty(), "half of it is here");
    for _ in 0..2 {
        w.h.send(part(2, json!([item("pay_9")]))).await;
    }
    let books = w.rows("ledger").await;
    assert_eq!((books.len(), &books[0].values["amount"]), (1, &json!(47.2)));
    assert!(
        books[0].values["description"]
            .as_str()
            .unwrap()
            .contains("setl_1")
    );
    let p = &w.rows("payments").await[0].values;
    assert_eq!(p["settlementId"], "setl_1");
    let all = w.read("/settlements").await;
    let row = &all["rows"][0];
    assert_eq!(
        (&row["payments"], &row["fee"], &row["total"]),
        (&json!(2), &json!(47.2), &json!(1852.8)),
        "{all}"
    );
    // One was settled and never seen, one never came to the bank, and the sum is 0.00 off.
    let l = w.read("/reconcile?from=2026-11-01").await;
    let mut odd: Vec<(&str, &str)> = l["open"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["kind"].as_str().unwrap(), r["number"].as_str().unwrap()))
        .collect();
    odd.retain(|(k, _)| *k != "unsettled");
    assert_eq!(odd, [("payment", "pay_9")], "{l}");
    let wrong = json!({
        "provider": "razorpay", "settlementId": "setl_2", "payments": [], "refunds": 0, "total": 500, "currency": "INR",
        "settledAt": "2026-12-04T10:00:00Z",
    });
    w.h.send(heard("settlements.created", None, wrong)).await;
    let l = w.read("/reconcile?from=2026-11-01").await.to_string();
    assert!(l.contains("setl_2"), "{l}");
    w.h.drop().await;
}

#[tokio::test]
async fn the_gateway_is_asked_what_a_payment_is_now() {
    let w = world().await;
    let failed = json!({ "error": "Timed out" });
    w.says(pay("failed", failed)).await;
    let p = w.rows("payments").await[0].id.clone();
    let case = json!({ "customer": "Asha", "amount": 1000, "status": "open", "payment": p, "verification": "pending" });
    let case = w.seed("failed-payments", case).await;
    let ask = |module: &str, id: &str| json!({ "module": module, "id": id });
    let (s, _) = w
        .ask(&w.dev, Method::POST, "/gateway/ask", ask("payments", &p))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    for _ in 0..2 {
        w.post("/gateway/ask", ask("payments", &p)).await;
    }
    assert_eq!(w.asked().await.len(), 1, "one question at a time");
    let d = w.read(&format!("/payments/{p}")).await;
    assert_eq!(d["asked"][0]["said"], "no answer yet");
    let v = w.last().await;
    assert_eq!(
        (&v["kind"], &v["paymentId"]),
        (&json!("status"), &json!("pay_1"))
    );
    let pending = pay("pending", json!({}));
    let still = json!({ "kind": "status", "status": "completed", "payment": pending });
    w.answer("payment-answers.created", &v, still).await;
    assert_eq!(w.status("payments", &p).await, "failed");

    w.post("/gateway/ask", ask("failed-payments", &case)).await;
    let v = w.last().await;
    let now = pay("captured", json!({ "occurredAt": "2026-12-02T10:00:00Z" }));
    let yes = json!({ "kind": "status", "status": "completed", "payment": now });
    w.answer("payment-answers.created", &v, yes).await;
    assert_eq!(w.status("payments", &p).await, "success");
    let c = w.values("failed-payments", &case).await;
    assert_eq!(
        (&c["verification"], &c["mode"]),
        (&json!("captured"), &json!("refundable"))
    );

    w.post("/gateway/ask", ask("payments", &p)).await;
    let v = w.last().await;
    let no = json!({ "kind": "status", "status": "failed", "payment": null, "error": "No gateway is connected." });
    w.answer("payment-answers.created", &v, no).await;
    w.post("/gateway/ask", ask("failed-payments", &case)).await;
    let v = w.last().await;
    let none = json!({ "kind": "status", "status": "completed", "payment": null });
    w.answer("payment-answers.created", &v, none).await;
    let c = w.values("failed-payments", &case).await;
    assert_eq!(c["verification"], "not-captured");
    let d = w.read(&format!("/payments/{p}")).await.to_string();
    assert!(d.contains("no answer (No gateway"), "{d}");
    assert!(d.contains("still") || d.contains("pending"));

    let by_hand = json!({
        "reference": "CASH-1", "customer": "Bela", "method": "cash", "total": 5, "refundedAmount": 0, "status": "pending",
    });
    let by_hand = w.seed("payments", by_hand).await;
    w.no("/gateway/ask", ask("payments", &by_hand)).await;
    w.no("/gateway/ask", ask("invoices", &by_hand)).await;
    w.h.drop().await;
}

#[tokio::test]
async fn failed_and_waiting_payments_are_asked_about_once_a_day() {
    let w = world().await;
    w.says(pay("failed", json!({}))).await;
    let p = w.rows("payments").await[0].id.clone();
    let case = json!({ "customer": "Asha", "amount": 1000, "status": "open", "payment": p, "verification": "pending" });
    w.seed("failed-payments", case).await;
    let lost =
        json!({ "customer": "Bela", "amount": 5, "status": "open", "verification": "pending" });
    w.seed("failed-payments", lost).await;
    for _ in 0..2 {
        gateway::reverify(&w.h.records).await.unwrap();
    }
    assert_eq!(w.asked().await.len(), 2);
    // A question nobody answers for a day is dropped.
    w.sweep().await;
    assert_eq!(w.asked().await.len(), 4);
    let long = format!("{}T00:00:00Z", add_days(&today(), -2));
    w.update("_gateway_sends", doc! {}, doc! { "at": long })
        .await;
    w.sweep().await;
    assert_eq!(w.asked().await.len(), 4);
    assert!(w.sends(doc! { "open": true }).await.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn the_bank_says_whose_account_it_is() {
    let w = world().await;
    w.gateway("off", "ask").await;
    let id = w.withdrawal("asha@x.com", 900, false).await;
    let path = format!("/withdrawals/{id}/check-with-bank");
    let (s, _) = w.ask(&w.dev, Method::POST, &path, json!({})).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let mut seen = Vec::new();
    for (status, name, fine) in [
        ("failed", Value::Null, false),
        ("verified", json!("Ravi Kumar"), false),
        ("verified", json!("ASHA R RAO"), true),
    ] {
        for _ in 0..2 {
            w.post(&path, json!({})).await;
        }
        let v = w.last().await;
        assert_eq!(
            (&v["kind"], &v["last4"]),
            (&json!("account-check"), &json!("7890"))
        );
        let answer =
            json!({ "status": status, "registeredName": name, "providerCheckId": "fav_1" });
        w.answer("account-checks.updated", &v, answer).await;
        let now = w.values("withdrawals", &id).await;
        assert_eq!(now["accountVerified"], fine, "{status} {name}");
        seen.push(v["requestId"].clone());
    }
    assert_eq!(w.asked().await.len(), 3, "one check at a time");
    let checks = w.read("/bank-checks").await;
    assert_eq!(checks["byBank"], true);
    assert_eq!(checks["checks"].as_array().unwrap().len(), 3);
    // One that never left is no check.
    w.post(&path, json!({})).await;
    let v = w.last().await;
    let unsent = json!({ "status": "failed", "sent": false, "error": "Not offered here." });
    w.answer("account-checks.updated", &v, unsent).await;
    assert_eq!(w.values("withdrawals", &id).await["accountVerified"], true);
    assert_eq!(w.read("/gateway").await["problem"], "Not offered here.");
    w.h.drop().await;
}

#[tokio::test]
async fn an_assistant_needs_a_yes_for_money() {
    let w = world().await;
    let id = w.withdrawal("asha@x.com", 900, true).await;
    w.says(pay("failed", json!({}))).await;
    let p = w.rows("payments").await[0].id.clone();
    let mut mcp = w.h.mcp_as(ORG, "priya@acme.com", true).await;
    for tool in ["gateway_settings", "settlements", "ready_for_gateway"] {
        mcp.call(tool, json!({})).await.unwrap();
    }
    let rules = json!({ "payouts": "ask", "payoutLimit": 1000, "dayLimit": 1000 });
    for (tool, mut args) in [
        ("set_gateway_settings", rules),
        ("check_account_with_bank", json!({ "id": id })),
        (
            "send_to_gateway",
            json!({ "module": "withdrawals", "ids": [id] }),
        ),
    ] {
        args["reason"] = json!("Priya asked");
        assert!(mcp.call(tool, args.clone()).await.is_err(), "{tool}");
        args["confirm"] = json!(true);
        mcp.call(tool, args)
            .await
            .unwrap_or_else(|e| panic!("{tool}: {e:?}"));
    }
    let ask = json!({ "module": "payments", "id": p, "reason": "Priya asked" });
    mcp.call("ask_gateway", ask).await.unwrap();
    assert_eq!(w.asked().await.len(), 3);
    let again = json!({ "id": p, "steps": [], "reason": "Priya asked", "confirm": true });
    mcp.call("retry_payment_steps", again).await.unwrap();
    w.h.drop().await;
}

#[tokio::test]
async fn other_organizations_and_strangers_stay_out() {
    let w = world().await;
    let stranger = sso("eve@other.com", false);
    for (method, path) in [
        (Method::GET, "/gateway"),
        (Method::GET, "/settlements"),
        (Method::POST, "/gateway/send"),
    ] {
        let body = json!({ "module": "refunds", "ids": ["x"] });
        let (s, _) = w.ask(&stranger, method, path, body).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
    }
    // An answer for another organization's request changes nothing here.
    w.gateway("off", "ask").await;
    let id = w.withdrawal("asha@x.com", 900, true).await;
    w.send("withdrawals", &id).await;
    let v = w.last().await;
    let source = format!(
        "finance.payment-requests:{}",
        v["requestId"].as_str().unwrap()
    );
    let paid = json!({ "status": "paid", "providerPayoutId": "p", "bankReference": "U" });
    let mut ev = heard("payouts.updated", Some(&source), paid);
    ev.org_id = "other".into();
    gateway::take(&w.h.records, &ev).await.unwrap();
    assert_eq!(w.status("withdrawals", &id).await, "processing");
    w.h.drop().await;
}

#[tokio::test]
async fn reconciling_and_order_refunds_look_at_a_period() {
    let w = world().await;
    let order = |n: i64| json!({ "number": format!("SO-{n}"), "status": "paid", "total": 100, "paid": 100, "refunded": 0 });
    for n in 1..=3 {
        w.event("ecomm.orders.created", &format!("o{n}"), order(n), &[])
            .await;
    }
    let paid = json!({ "kind": "payment", "order": "o1", "orderNumber": "SO-1", "amount": 100, "method": "upi" });
    w.event("ecomm.payments.created", "ep1", paid, &[]).await;
    // Paid long ago, changed now: it is still found.
    let old = DateTime::parse_rfc3339_str("2020-01-01T00:00:00Z").unwrap();
    w.update(
        "payments",
        doc! {},
        doc! { "createdAt": Bson::DateTime(old) },
    )
    .await;
    let l = w.read("/reconcile").await;
    assert_eq!(l["open"].as_array().unwrap().len(), 2, "{l}");
    assert_eq!(
        (&l["checked"], &l["from"]),
        (&json!(0), &json!(add_days(&today(), -365)))
    );
    let first = l["open"][0]["key"].clone();
    let before = "from=2019-01-01&to=2020-12-31";
    let l = w.read(&format!("/reconcile?{before}")).await;
    assert_eq!((&l["checked"], &l["open"]), (&json!(1), &json!([])));
    let why = json!({ "key": first, "note": "Cash", "from": "2019-01-01", "to": "2020-12-31" });
    w.no("/reconcile/explain", why).await;
    w.post(
        "/reconcile/explain",
        json!({ "key": first, "note": "Cash" }),
    )
    .await;
    w.h.drop().await;
}

#[tokio::test]
async fn an_issued_invoice_gets_a_page_to_pay_on() {
    let w = world_of(true).await;
    let settings = w.read("/doc-settings").await;
    let mut on = settings["settings"].clone();
    on["payOnline"] = json!(true);
    let body = json!({ "settings": on, "version": settings["version"] });
    let (s, v) = w.put("/doc-settings", body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let bill = |url: &str| {
        json!({ "customer": "Asha Stores", "customerEmail": "asha@stores.com", "paymentUrl": url,
            "lines": [{ "description": "Work", "quantity": 1, "unitPrice": 1000 }] })
    };
    let issued = async |url: &str| {
        let v = w.post("/invoices", bill(url)).await;
        let id = v["record"]["id"].as_str().unwrap().to_owned();
        w.post(&format!("/invoices/{id}/issue"), json!({})).await;
        id
    };
    let moved = async |id: &str| {
        for _ in 0..2 {
            let v = Value::Object(w.values("invoices", id).await);
            w.event("finance.invoices.updated", id, v, &["status"])
                .await;
        }
    };
    // A link somebody typed stays.
    let own = issued("https://pay.example/1").await;
    moved(&own).await;
    assert!(w.asked().await.is_empty());

    let id = issued("").await;
    moved(&id).await;
    let asked = w.asked().await;
    assert_eq!(asked.len(), 1, "asked once");
    let first = obj(asked[0].data["values"].clone());
    assert_eq!(
        (&first["kind"], &first["amount"]),
        (&json!("checkout"), &json!(100_000))
    );
    assert_eq!(
        first["reference"],
        w.values("invoices", &id).await["number"]
    );
    let page = json!({ "status": "open", "url": "https://rzp.io/i/1" });
    w.answer("checkouts.updated", &first, page).await;
    assert_eq!(
        w.values("invoices", &id).await["paymentUrl"],
        "https://rzp.io/i/1"
    );
    w.round_of_invoices().await;
    assert_eq!(w.asked().await.len(), 1, "the page is right as it is");

    // A part is paid by bank: the page asks for the rest.
    let part =
        json!({ "requestId": "p1", "amount": 400, "method": "bank-transfer", "paidOn": today() });
    w.post(&format!("/invoices/{id}/payments"), part).await;
    moved(&id).await;
    let asked = w.asked().await;
    assert_eq!(asked.len(), 3);
    assert_eq!(asked[1].data["values"]["kind"], "checkout-end");
    let second = obj(asked[2].data["values"].clone());
    assert_eq!(second["amount"], 60_000);
    assert_eq!(w.values("invoices", &id).await["paymentUrl"], Value::Null);
    // The old page answers late: nothing comes back.
    let late = json!({ "status": "open", "url": "https://rzp.io/i/1" });
    w.answer("checkouts.updated", &first, late).await;
    assert_eq!(w.values("invoices", &id).await["paymentUrl"], Value::Null);
    let page = json!({ "status": "open", "url": "https://rzp.io/i/2" });
    w.answer("checkouts.updated", &second, page).await;

    // Paid on the page, told twice: one payment, and the page is over.
    for _ in 0..2 {
        w.says(pay(
            "captured",
            json!({ "reference": second["reference"], "amount": 60_000 }),
        ))
        .await;
    }
    assert_eq!(w.status("invoices", &id).await, "paid");
    assert_eq!(w.rows("payments").await.len(), 2);
    moved(&id).await;
    assert_eq!(w.values("invoices", &id).await["paymentUrl"], Value::Null);
    assert_eq!(w.asked().await.len(), 4);

    // A page that could not be opened is asked for again the next day, not at once.
    let id = issued("").await;
    moved(&id).await;
    let third = obj(w.asked().await[4].data["values"].clone());
    w.answer(
        "checkouts.updated",
        &third,
        json!({ "status": "failed", "error": "Not connected" }),
    )
    .await;
    w.round_of_invoices().await;
    assert_eq!(w.asked().await.len(), 5);
    w.update(
        "_invoice_pages",
        doc! { "status": "failed" },
        doc! { "restUntil": 1_i64 },
    )
    .await;
    w.round_of_invoices().await;
    let last = obj(w.asked().await[5].data["values"].clone());
    w.answer(
        "checkouts.updated",
        &last,
        json!({ "status": "open", "url": "https://rzp.io/i/3" }),
    )
    .await;
    w.answer("checkouts.updated", &last, json!({ "status": "expired" }))
        .await;
    assert_eq!(w.values("invoices", &id).await["paymentUrl"], Value::Null);
    w.h.drop().await;
}
