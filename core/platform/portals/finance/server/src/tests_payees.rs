//! What payees and customers do themselves in the Client portal: their payout account and cycle, and a claim about a
//! payment that went wrong.

use crate::payee_accounts::{ADDED, ANSWER, CYCLE, KEY_VAR, transit_place};
use crate::rules::today;
use crate::tests::{ORG, World, world_of};
use crate::wallets::WALLET;
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::seal::{DEV_KEY, Sealer};
use serde_json::{Value, json};

const ASHA: &str = "asha@supply.in";

impl World {
    async fn added(&self, id: &str, more: Value) {
        let sealer = Sealer::from_base64(DEV_KEY, KEY_VAR).unwrap();
        let sealed = sealer
            .seal_text("123456789012", &transit_place(ORG, id))
            .unwrap();
        let mut v = json!({
            "email": "Asha@supply.in", "holder": "Asha Rao", "method": "imps", "code": "hdfc0001234",
            "accountSealed": sealed,
        });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.event(ADDED, id, v, &[]).await;
    }

    async fn last_told(&self, kind: &str) -> Value {
        self.h.told(kind).await.last().unwrap().clone()
    }

    /// Asks for a withdrawal to a UPI ID, and Finance hears of its own record twice.
    async fn withdraws(&self, upi: &str) {
        let v = self
            .post(
                "/new/withdrawals",
                json!({ "values": { "payee": "Asha", "payeeEmail": ASHA, "payeeType": "partner", "amountRequested": 500, "method": "upi", "accountHolder": "Asha", "upiId": upi } }),
            )
            .await;
        let id = v["id"].as_str().unwrap().to_owned();
        let values = Value::Object(self.values("withdrawals", &id).await);
        for _ in 0..2 {
            self.event("finance.withdrawals.created", &id, values.clone(), &[])
                .await;
        }
    }

    async fn release(&self, email: &str) {
        self.seed("payouts", json!({ "payee": "Asha", "payeeEmail": email, "kind": "supplier", "amountRequested": 5000, "approvedAmount": 5000, "status": "in-wallet" })).await;
    }
}

#[tokio::test]
async fn a_payee_adds_an_account_and_staff_check_it_before_use() {
    let w = world_of(true).await;
    w.release(ASHA).await;
    for _ in 0..2 {
        w.added("req-1", json!({})).await;
    }
    let told = w.last_told(ANSWER).await;
    assert_eq!(told["status"], "waiting");
    assert_eq!(told["account"], "•••• 9012");
    let list = w.read("/payee-accounts").await;
    assert_eq!(
        (&list["waiting"], list["accounts"].as_array().unwrap().len()),
        (&json!(1), 1)
    );
    let id = list["accounts"][0]["id"].as_str().unwrap().to_owned();
    // The whole number is in the vault only.
    let all = format!("{list}{told}{:?}", w.messages("payee-account").await);
    assert!(!all.contains("123456789012"), "{all}");
    assert_eq!(w.messages("payee-account").await.len(), 1);

    let number = format!("/payee-accounts/{id}/number");
    let (s, _) = w.ask(&w.dev, Method::POST, &number, json!({})).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(
        w.post(&number, json!({})).await["accountNumber"],
        "123456789012"
    );

    let path = format!("/payee-accounts/{id}/check");
    let yes = json!({ "outcome": "verified", "registeredName": "ASHA RAO" });
    let (s, _) = w.ask(&w.dev, Method::POST, &path, yes.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.no(&path, json!({ "outcome": "verified" })).await;
    let v = w.post(&path, yes.clone()).await;
    assert_eq!(v["account"]["status"], "verified");
    w.no(&path, yes).await;
    assert_eq!(w.last_told(ANSWER).await["status"], "verified");
    let wallet = w.last_told(WALLET).await;
    assert_eq!(wallet["accounts"][0]["id"], json!(id));
    assert_eq!(wallet["accounts"][0]["verified"], true);

    // Money is asked for to that account; the withdrawal still waits for a decision.
    w.event(
        "client.withdrawal-requests.created",
        "wd-1",
        json!({ "email": ASHA, "amount": 1500, "accountId": id }),
        &[],
    )
    .await;
    let rows = w.rows("withdrawals").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].values["status"], "pending");
    assert_eq!(rows[0].values["payeeType"], "supplier");
    assert_eq!(rows[0].values["accountVerified"], true);

    // Found wrong later: it is not offered any more.
    let no = json!({ "outcome": "failed", "note": "The bank closed it" });
    w.post(&path, no).await;
    assert!(w.last_told(ANSWER).await["reason"].is_string());
    let (s, _) = w
        .ask(
            &w.priya,
            Method::POST,
            "/payee-accounts/none/number",
            json!({}),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn an_account_that_cannot_be_right_is_refused_with_a_reason() {
    let w = world_of(true).await;
    for (id, more) in [
        ("a", json!({ "accountSealed": "nonsense" })),
        ("b", json!({ "holder": "" })),
        ("c", json!({ "code": "X" })),
        ("d", json!({ "method": "upi", "upi": "asha" })),
    ] {
        w.added(id, more).await;
        let told = w.last_told(ANSWER).await;
        assert_eq!(told["status"], "refused", "{id}");
        assert!(told["reason"].is_string());
    }
    // Sealed for another request: it does not open for this one.
    let sealer = Sealer::from_base64(DEV_KEY, KEY_VAR).unwrap();
    let other = sealer
        .seal_text("123456789012", &transit_place(ORG, "x"))
        .unwrap();
    w.added("e", json!({ "accountSealed": other })).await;
    assert_eq!(w.last_told(ANSWER).await["status"], "refused");
    assert!(
        w.read("/payee-accounts").await["accounts"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    for (n, upi) in ["asha.rao@okbank", "a2@okbank", "a3@okbank", "a4@okbank"]
        .iter()
        .enumerate()
    {
        w.added(&format!("u{n}"), json!({ "method": "upi", "upi": upi }))
            .await;
    }
    assert_eq!(
        w.last_told(ANSWER).await["status"],
        "refused",
        "too many wait"
    );
    assert_eq!(w.read("/payee-accounts").await["waiting"], 3);
    let mail = w.messages("payee-account").await;
    assert!(
        mail[0]["body"]
            .as_str()
            .unwrap()
            .contains("•••• .rao@okbank")
    );
    // Nobody but the Client portal may say this.
    let mut ev = Envelope::new(
        ADDED,
        "crm",
        ORG,
        "x@x.in",
        0,
        json!({ "id": "z", "values": { "email": ASHA } }),
    );
    ev.id = "strange".into();
    w.h.send(ev).await;
    w.added("", json!({})).await;
    assert_eq!(w.read("/payee-accounts").await["waiting"], 3);
    w.h.drop().await;
}

#[tokio::test]
async fn a_payee_is_warned_when_their_money_goes_somewhere_new() {
    let w = world_of(true).await;
    w.withdraws("asha@okbank").await;
    w.withdraws("asha@okbank").await;
    let mail = w.messages("payee-account").await;
    assert!(mail.is_empty(), "the first one is no change");
    w.withdraws("thief@okbank").await;
    let mail = w.messages("payee-account").await;
    assert_eq!(mail.len(), 1);
    assert_eq!(mail[0]["to"], ASHA);
    assert!(
        mail[0]["body"]
            .as_str()
            .unwrap()
            .contains("•••• hief@okbank")
    );
    assert!(
        mail[0]["subject"]
            .as_str()
            .unwrap()
            .starts_with("Your payout account changed")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_payee_chooses_when_they_are_paid() {
    let w = world_of(true).await;
    w.release(ASHA).await;
    let choose = json!({ "email": ASHA, "cycle": "weekly", "day": "fri" });
    w.event(CYCLE, "c1", choose.clone(), &[]).await;
    let row = w.read("/payees").await["rows"][0].clone();
    assert_eq!(
        (&row["cycle"], &row["day"]),
        (&json!("weekly"), &json!("fri"))
    );
    let wallet = w.last_told(WALLET).await;
    assert_eq!(wallet["cycle"], "weekly");
    assert!(wallet["nextPayout"].as_str().unwrap() >= today().as_str());
    // Staff choose another; the payee's old event does not come back over it.
    let staff = json!({ "payee": ASHA, "cycle": "month-end", "note": "Agreed by phone" });
    w.put("/payees/cycle", staff).await;
    w.event(CYCLE, "c1", choose, &[]).await;
    assert_eq!(w.read("/payees").await["rows"][0]["cycle"], "month-end");
    // What is no cycle changes nothing.
    w.event(
        CYCLE,
        "c2",
        json!({ "email": ASHA, "cycle": "hourly" }),
        &[],
    )
    .await;
    w.event(CYCLE, "c3", json!({ "cycle": "weekly" }), &[])
        .await;
    assert_eq!(w.read("/payees").await["rows"][0]["cycle"], "month-end");
    w.event(
        CYCLE,
        "c4",
        json!({ "email": ASHA, "cycle": "default" }),
        &[],
    )
    .await;
    assert_eq!(w.last_told(WALLET).await["cycle"], "default");
    w.h.drop().await;
}

#[tokio::test]
async fn a_customers_claim_opens_one_case() {
    let w = world_of(true).await;
    let kind = crate::claims::EVENT;
    let pay = w.seed("payments", json!({ "reference": "P1", "bankReference": "UTR9", "customer": "Meera", "customerEmail": "meera@mail.in", "total": 250.5, "status": "failed", "method": "upi" })).await;
    let claim = |reference: &str| json!({ "email": "Meera@mail.in", "name": "Meera", "reference": reference, "amount": 99, "message": "Money left my bank", "ticket": "T-7" });
    for _ in 0..2 {
        w.event(kind, "k1", claim("UTR9"), &[]).await;
    }
    w.event(kind, "k2", claim("P1"), &[]).await;
    let rows = w.rows("failed-payments").await;
    assert_eq!(rows.len(), 1);
    let v = &rows[0].values;
    assert_eq!(v["payment"], json!(pay));
    assert_eq!(
        v["amount"], 250.5,
        "what the payment says, not the customer"
    );
    assert_eq!(
        (&v["status"], &v["verification"]),
        (&json!("open"), &json!("pending"))
    );
    assert_eq!(v["ticketNo"], "T-7");
    assert!(
        v["log"]
            .as_str()
            .unwrap()
            .contains("the customer wrote again")
    );
    assert_eq!(rows[0].source.as_deref(), Some("client.payment-claims:k1"));
    // A payment of somebody else is not tied to the claim.
    let mut other = claim("P1");
    other["email"] = json!("eve@mail.in");
    w.event(kind, "k3", other, &[]).await;
    let rows = w.rows("failed-payments").await;
    assert_eq!(rows[1].values["payment"], Value::Null);
    assert!(rows[1].values["error"].as_str().unwrap().contains("P1"));
    let mut bare = claim("");
    bare["name"] = json!("");
    w.event(kind, "k4", bare, &[]).await;
    assert_eq!(
        w.rows("failed-payments").await[2].values["customer"],
        "meera@mail.in"
    );
    w.event(kind, "k5", json!({ "email": "no" }), &[]).await;
    assert_eq!(w.rows("failed-payments").await.len(), 3);
    w.h.drop().await;
}
