//! The payee's wallet: releases that go into it, what the Client portal hears, and requests to take money out.

use crate::tests::{ORG, World, world_of};
use crate::{bank, wallets};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use portal_engine::seal::{DEV_KEY, Sealer};
use portal_engine::testing::{member_event, org_event, said, sso};
use serde_json::{Value, json};

const ASHA: &str = "asha@x.com";
const NUMBER: &str = "123456789012";

fn request(org: &str, source: &str, id: &str, values: Value) -> Envelope {
    let data = json!({ "id": id, "title": id, "values": values, "changed": [], "source": null });
    Envelope::new(wallets::REQUESTS, source, org, ASHA, 0, data)
}

impl World {
    /// A release of `amount` that Priya approved; answers its id.
    async fn approved(&self, amount: f64) -> String {
        let row = json!({ "payee": "Asha", "payeeEmail": "Asha@X.com", "amount": amount });
        let ask =
            json!({ "requestId": portal_engine::seal::token(8), "title": "Work", "rows": [row] });
        let page = self.post("/releases", ask).await;
        let id = page["rows"][0]["record"]["id"].as_str().unwrap().to_owned();
        self.post(
            &format!("/payouts/{id}/review"),
            json!({ "status": "approved", "approvalType": "full" }),
        )
        .await;
        id
    }

    async fn wallet_gets(&self, amount: f64) -> String {
        let id = self.approved(amount).await;
        self.post(
            &format!("/payouts/{id}/paid"),
            json!({ "outcome": "wallet" }),
        )
        .await;
        id
    }

    /// A withdrawal Finance entered for Asha's account: the account is known from then on.
    async fn account(&self, email: &str, more: Value) -> String {
        let mut v = json!({
            "payee": "Asha", "payeeEmail": email, "payeeType": "partner", "amountRequested": 100, "method": "neft",
            "accountHolder": "Asha Rao", "accountNumber": NUMBER, "ifsc": "HDFC0001234", "accountVerified": true,
        });
        for (k, value) in more.as_object().unwrap() {
            v[k] = value.clone();
        }
        let made = self.post("/new/withdrawals", json!({ "values": v })).await;
        made["id"].as_str().unwrap().to_owned()
    }

    async fn asks(&self, id: &str, amount: f64, account: &str) -> Value {
        let values = json!({ "email": "ASHA@x.com", "amount": amount, "accountId": account, "note": "Rent" });
        self.h.send(request(ORG, "client", id, values)).await;
        self.answered(id).await
    }

    /// The last answer to a request.
    async fn answered(&self, id: &str) -> Value {
        let mut all = self.h.told(wallets::ANSWER).await;
        all.retain(|a| a["requestId"] == id);
        all.pop().unwrap_or_default()
    }

    /// Finance hears its own event about a record, as from the broker; then the last wallet told of `email`.
    async fn wallet_told(&self, module: &str, id: &str, email: &str) -> Value {
        let r = self.h.records.get(ORG, module, id).await.unwrap().unwrap();
        let data = json!({ "id": id, "title": "x", "values": r.values, "changed": ["status"], "source": r.source });
        let kind = format!("finance.{module}.updated");
        let ev = Envelope::new(&kind, "finance", ORG, "priya@acme.com", 0, data);
        self.h.send(ev).await;
        self.last_wallet(email).await
    }

    async fn last_wallet(&self, email: &str) -> Value {
        let mut all = self.h.told(wallets::WALLET).await;
        all.retain(|v| v["email"] == email);
        all.pop().unwrap_or_default()
    }

    async fn wallet_withdrawals(&self) -> usize {
        let all = self.rows("withdrawals").await;
        let asked = |s: &Option<String>| s.as_deref().is_some_and(|s| s.starts_with("client."));
        all.iter().filter(|r| asked(&r.source)).count()
    }
}

#[tokio::test]
async fn money_goes_into_the_wallet_and_out_on_request() {
    let w = world_of(true).await;
    let account = w.account(ASHA, json!({})).await;
    let release = w.approved(5000.0).await;
    // Approved is not yet in the wallet.
    let told = w.wallet_told("payouts", &release, ASHA).await;
    assert_eq!(told["available"], 0.0);
    let pay = format!("/payouts/{release}/paid");
    w.post(&pay, json!({ "outcome": "wallet" })).await;
    assert_eq!(w.values("payouts", &release).await["status"], "in-wallet");
    // It is not paid a second time from there.
    w.no(&pay, json!({ "outcome": "paid", "reference": "UTR1" }))
        .await;
    w.no(&pay, json!({ "outcome": "wallet" })).await;
    let mail = w.messages("payee-wallet").await;
    assert!(
        mail.iter()
            .any(|m| m["subject"].as_str().unwrap().contains("in your wallet"))
    );

    let told = w.wallet_told("payouts", &release, ASHA).await;
    assert_eq!(
        (&told["available"], &told["currency"], &told["minimum"]),
        (&json!(5000.0), &json!("INR"), &json!(1000.0))
    );
    let a = &told["accounts"];
    assert_eq!(a.as_array().unwrap().len(), 1);
    assert_eq!(
        (&a[0]["id"], &a[0]["last4"], &a[0]["verified"]),
        (&json!(account), &json!("9012"), &json!(true))
    );
    assert!(!said(&told).contains(NUMBER));

    // Asked twice, it is one withdrawal with the account sealed and checked as before.
    let first = w.asks("q1", 2000.5, &account).await;
    assert_eq!(
        (&first["status"], &first["amount"]),
        (&json!("pending"), &json!(2000.5))
    );
    assert_eq!(
        w.asks("q1", 2000.5, &account).await["withdrawal"],
        first["withdrawal"]
    );
    assert_eq!(w.wallet_withdrawals().await, 1);
    let id = first["withdrawal"].as_str().unwrap();
    let v = w.values("withdrawals", id).await;
    assert_eq!(
        (&v["accountNumber"], &v["accountVerified"]),
        (&json!("•••• 9012"), &json!(true))
    );
    assert!(v["log"].as_str().unwrap().contains("Rent"));
    let sealer = Sealer::from_base64(DEV_KEY, bank::KEY_VAR).unwrap();
    let db = &w.h.records.db;
    let number = || portal_engine::vault::number(db, &sealer, ORG, "withdrawals", id);
    assert_eq!(number().await.unwrap().as_deref(), Some(NUMBER));
    // The server stopped before the number was sealed: the event comes again and it is.
    let vaults = db.list_collection_names().await.unwrap();
    for name in vaults.iter().filter(|n| n.contains("vault")) {
        let lost = doc! { "_id": { "$regex": id } };
        db.collection::<Document>(name)
            .delete_many(lost)
            .await
            .unwrap();
    }
    assert!(number().await.unwrap().is_none());
    w.asks("q1", 2000.5, &account).await;
    assert_eq!(number().await.unwrap().as_deref(), Some(NUMBER));

    let told = w.wallet_told("withdrawals", id, ASHA).await;
    assert_eq!(told["available"], 2999.5);
    assert_eq!(
        told["accounts"].as_array().unwrap().len(),
        1,
        "the same account"
    );
    let payees = w.read("/payees").await;
    let row = &payees["rows"][0];
    assert_eq!(
        (&row["wallet"], &payees["totals"]["wallet"]),
        (&json!(2999.5), &json!(2999.5))
    );

    // Approved, failed at the bank, rejected after all: the money is back, and the payee hears of each step.
    let path = format!("/withdrawals/{id}");
    let no = json!({ "decision": "reject", "reason": "The bank closed this account" });
    w.post(&format!("{path}/decide"), json!({ "decision": "approve" }))
        .await;
    w.no(&format!("{path}/decide"), no.clone()).await;
    w.post(
        &format!("{path}/settle"),
        json!({ "outcome": "failed", "note": "Account closed" }),
    )
    .await;
    assert_eq!(
        w.wallet_told("withdrawals", id, ASHA).await["available"],
        2999.5
    );
    let heard = w.answered("q1").await;
    assert_eq!(
        (&heard["status"], &heard["reason"]),
        (&json!("failed"), &json!("Account closed"))
    );
    w.post(&format!("{path}/decide"), no).await;
    assert_eq!(
        w.wallet_told("withdrawals", id, ASHA).await["available"],
        5000.0
    );
    let heard = w.answered("q1").await;
    assert_eq!(
        (&heard["status"], &heard["reason"]),
        (&json!("rejected"), &json!("The bank closed this account"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn two_requests_at_once_never_take_more_than_there_is() {
    let w = world_of(true).await;
    let account = w.account(ASHA, json!({})).await;
    w.wallet_gets(5000.0).await;
    let ask = |id: &str| {
        let values = json!({ "email": ASHA, "amount": 3000, "accountId": account });
        request(ORG, "client", id, values)
    };
    let (a, b, c) = (ask("a"), ask("b"), ask("a"));
    tokio::join!(w.h.send(a), w.h.send(b), w.h.send(c));
    assert_eq!(w.wallet_withdrawals().await, 1);
    let (a, b) = (w.answered("a").await, w.answered("b").await);
    let mut both = [a["status"].as_str().unwrap(), b["status"].as_str().unwrap()];
    both.sort_unstable();
    assert_eq!(both, ["pending", "rejected"]);
    let (lost, why) = if a["status"] == "rejected" {
        ("a", a)
    } else {
        ("b", b)
    };
    assert_eq!(why["reason"], "You can withdraw up to ₹2,000.");
    // More money later does not wake up a request that was refused.
    w.wallet_gets(9000.0).await;
    w.h.send(ask(lost)).await;
    assert_eq!(w.answered(lost).await["status"], "rejected");
    assert_eq!(w.wallet_withdrawals().await, 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_request_is_checked_before_it_makes_a_withdrawal() {
    let w = world_of(true).await;
    let account = w.account(ASHA, json!({})).await;
    let upi =
        json!({ "method": "upi", "upiId": "asha.rao@upi", "accountNumber": null, "ifsc": null });
    let upi = w.account(ASHA, upi).await;
    let others = w.account("ravi@x.com", json!({ "payee": "Ravi" })).await;
    w.wallet_gets(50_000.0).await;
    let why = |v: Value| v["reason"].as_str().unwrap_or_default().to_owned();
    let mut n = 0;
    for (amount, to, part) in [
        (0.0, &account, "above 0"),
        (-5.0, &account, "above 0"),
        (1000.001, &account, "two decimal"),
        (50_000.01, &account, "up to"),
        (999.0, &account, "minimum withdrawal"),
        (2000.0, &others, "one of your accounts"),
        (2000.0, &String::new(), "one of your accounts"),
    ] {
        n += 1;
        let got = why(w.asks(&format!("bad{n}"), amount, to).await);
        assert!(got.contains(part), "{amount} {part}: {got}");
    }
    assert_eq!(w.wallet_withdrawals().await, 0);
    // Only the Client portal asks, and only with everything it takes.
    let good = json!({ "email": ASHA, "amount": 2000, "accountId": account });
    w.h.send(request(ORG, "ecomm", "x1", good.clone())).await;
    w.h.send(request(ORG, "client", "", good.clone())).await;
    w.h.send(request(
        ORG,
        "client",
        "x2",
        json!({ "amount": 2000, "accountId": account }),
    ))
    .await;
    assert_eq!(w.wallet_withdrawals().await, 0);
    assert!(w.answered("x1").await.is_null());

    // An account whose check failed is offered no more; one that passed later is.
    let check = |outcome: &str| json!({ "outcome": outcome, "registeredName": "Asha Rao", "note": "Called the bank" });
    let path = format!("/withdrawals/{account}/check");
    w.post(&path, check("failed")).await;
    let told = w.wallet_told("withdrawals", &account, ASHA).await;
    assert_eq!(told["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(
        (&told["accounts"][0]["id"], &told["accounts"][0]["last4"]),
        (&json!(upi), &json!(".rao"))
    );
    assert!(why(w.asks("late", 2000.0, &account).await).contains("one of your accounts"));
    w.post(&path, check("verified")).await;
    assert_eq!(w.asks("now", 2000.0, &account).await["status"], "pending");
    // So many may wait, and no more.
    for i in 0..9 {
        assert_eq!(
            w.asks(&format!("m{i}"), 1000.0, &upi).await["status"],
            "pending"
        );
    }
    assert!(why(w.asks("one-more", 1000.0, &upi).await).contains("wait for a decision"));
    w.h.drop().await;
}

#[tokio::test]
async fn another_organization_has_its_own_wallets() {
    let w = world_of(true).await;
    let account = w.account(ASHA, json!({})).await;
    w.wallet_gets(5000.0).await;
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "eve@other.com",
        "admin",
        &["finance"],
        1,
    ))
    .await;
    // The same person, the same account id, another organization: nothing is there.
    let ask = |org: &str, id: &str| {
        let values = json!({ "email": ASHA, "amount": 2000, "accountId": account });
        request(org, "client", id, values)
    };
    w.h.send(ask("other", "same")).await;
    assert_eq!(
        w.answered("same").await["reason"],
        "You can withdraw up to ₹0."
    );
    assert_eq!(w.wallet_withdrawals().await, 0);
    // A refusal there says nothing about a request of the same id here.
    w.h.send(ask(ORG, "same")).await;
    assert_eq!(w.answered("same").await["status"], "pending");
    let (s, v) =
        w.h.call(
            Method::GET,
            "/api/o/other/finance/payees",
            None,
            Some(&sso("eve@other.com", false)),
        )
        .await;
    assert_eq!((s, &v["rows"]), (StatusCode::OK, &json!([])));

    // The Client portal starts: every payee of every organization is told again; no other portal is answered.
    let before = w.h.told(wallets::WALLET).await.len();
    let started = |from: &str| Envelope::new(wallets::SNAPSHOT, from, "", "x", 0, json!({}));
    w.h.send(started("crm")).await;
    assert_eq!(w.h.told(wallets::WALLET).await.len(), before);
    w.h.send(started("client")).await;
    let told = w.h.told(wallets::WALLET).await;
    assert_eq!(told.len(), before + 1);
    assert_eq!(told.last().unwrap()["available"], 3000.0);
    // A new minimum is told too.
    let minimum = json!({ "minWithdrawalPartner": 250 });
    w.event(
        "finance.settings.updated",
        "s1",
        minimum,
        &["minWithdrawalPartner"],
    )
    .await;
    w.event("finance.settings.updated", "s1", json!({}), &["gstPct"])
        .await;
    assert_eq!(w.h.told(wallets::WALLET).await.len(), before + 2);
    w.h.drop().await;
}

#[tokio::test]
async fn releases_say_what_was_earned_and_kept_back() {
    let w = world_of(true).await;
    let ask = |more: Value| {
        let mut row = json!({ "payee": "Asha", "payeeEmail": ASHA, "amount": 850 });
        for (k, v) in more.as_object().unwrap() {
            row[k] = v.clone();
        }
        json!({ "requestId": "r1", "title": "Work", "rows": [row] })
    };
    let wrong = json!({ "gross": 1000, "commission": 100 });
    let e = w.no("/releases", ask(wrong)).await;
    assert!(
        e["fields"]["rows.0.gross"]
            .as_str()
            .unwrap()
            .contains("is not the amount"),
        "{e}"
    );
    for (more, field) in [
        (json!({ "commission": 5 }), "gross"),
        (json!({ "gross": 850, "tax": -1 }), "tax"),
    ] {
        let e = w.no("/releases", ask(more)).await;
        assert!(e["fields"][format!("rows.0.{field}")].is_string(), "{e}");
    }
    // Approved money goes to the wallet by itself where the settings say so.
    let (s, e) = w.put("/settings", json!({ "payoutsTo": "moon" })).await;
    assert!(s == StatusCode::UNPROCESSABLE_ENTITY && e["fields"]["payoutsTo"].is_string());
    assert!(
        w.put("/settings", json!({ "payoutsTo": "wallet" }))
            .await
            .0
            .is_success()
    );
    let right = json!({ "gross": 1000, "commission": 100, "tax": 50 });
    let page = w.post("/releases", ask(right)).await;
    let id = page["rows"][0]["record"]["id"].as_str().unwrap().to_owned();
    let v = w.values("payouts", &id).await;
    assert_eq!(
        ["gross", "commission", "tax", "net"].map(|k| v[k].as_f64().unwrap()),
        [1000.0, 100.0, 50.0, 850.0]
    );
    let part = json!({ "status": "approved", "approvalType": "partial", "approvedAmount": 800, "approvalReason": "One day less" });
    w.post(&format!("/payouts/{id}/review"), part).await;
    let v = w.values("payouts", &id).await;
    assert_eq!(
        (&v["status"], v["net"].as_f64()),
        (&json!("in-wallet"), Some(800.0))
    );
    assert_eq!(w.read("/releases/r1").await["totals"]["inWallet"], 800.0);

    // Somebody without an address cannot ask for it, so it goes to the bank, also by hand.
    let body = json!({ "values": { "payee": "Bela", "kind": "supplier", "amountRequested": 100, "gross": 90 } });
    let e = w.no("/new/payouts", body).await;
    assert!(e["fields"]["gross"].is_string(), "{e}");
    let body = json!({ "values": { "payee": "Bela", "kind": "supplier", "amountRequested": 100 } });
    let id = w.post("/new/payouts", body).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.post(
        &format!("/payouts/{id}/review"),
        json!({ "status": "approved", "approvalType": "full" }),
    )
    .await;
    assert_eq!(w.values("payouts", &id).await["status"], "approved");
    w.no(
        &format!("/payouts/{id}/paid"),
        json!({ "outcome": "wallet" }),
    )
    .await;
    w.h.drop().await;
}
