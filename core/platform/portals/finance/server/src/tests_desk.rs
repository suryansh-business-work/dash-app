//! What Finance looks after between its records, end to end: order refunds, cancellations, reconciliation, the steps of
//! a payment, release requests, payees and their accounts, own figures, the profit report and who may only read.

use crate::rules::today;
use crate::tests::{ORG, World, world};
use axum::body::{Body, to_bytes};
use axum::http::{Method, StatusCode};
use portal_engine::calendar::add_days;
use portal_engine::events::Envelope;
use portal_engine::testing::{said, sso};
use serde_json::{Map, Value, json};

const FORBIDDEN: StatusCode = StatusCode::FORBIDDEN;

impl World {
    async fn payment(&self, more: Value) -> String {
        let mut v = json!({
            "reference": "PAY-1", "customer": "Asha", "customerEmail": "asha@x.com", "method": "upi",
            "subtotal": 800, "fee": 50, "tax": 150, "total": 1000, "refundedAmount": 0, "status": "success",
        });
        for (k, value) in more.as_object().unwrap() {
            v[k] = value.clone();
        }
        self.seed("payments", v).await
    }

    /// The shop says an order was paid 900, and cancelled.
    async fn cancelled_order(&self) {
        let paid = json!({
            "kind": "payment", "order": "o1", "orderNumber": "SO-1", "amount": 900, "method": "card", "customerName": "Asha",
        });
        self.event("ecomm.payments.created", "ep1", paid, &[]).await;
        let order = json!({
            "number": "SO-1", "status": "cancelled", "customerName": "Asha", "email": "asha@x.com",
            "items": "2 x Mug", "total": 900, "paid": 900, "refunded": 0, "cancelReason": "changed-mind",
            "cancelledAt": format!("{}T10:00:00Z", add_days(&today(), -5)),
        });
        self.event("ecomm.orders.updated", "o1", order, &["status"])
            .await;
    }

    async fn forbidden(&self, method: Method, path: &str, body: Value) {
        let (s, v) = self.ask(&self.dev, method, path, body).await;
        assert_eq!(s, FORBIDDEN, "{path}: {v}");
    }
}

fn field<'a>(answer: &'a Value, name: &str) -> &'a str {
    answer["fields"][name].as_str().unwrap_or_default()
}

#[tokio::test]
async fn the_shop_owes_a_cancelled_order_until_it_is_refunded() {
    let w = world().await;
    let rule = json!({ "name": "Orders", "event": "order-failed", "channel": "email", "destination": "ops@acme.com", "enabled": true });
    w.seed("alert-rules", rule).await;
    w.cancelled_order().await;
    assert_eq!(w.messages("order-failed").await.len(), 1);

    let q = w.read("/order-refunds").await;
    assert_eq!(
        (&q["count"], &q["owed"], &q["stuck"]),
        (&json!(1), &json!(900.0), &json!(1)),
        "{q}"
    );
    let row = &q["rows"][0];
    assert_eq!(
        (&row["items"], &row["days"]),
        (&json!("2 x Mug"), &json!(5))
    );
    assert_eq!(row["reason"], "Changed mind");

    let path = "/order-refunds/o1/refund";
    let ask = |id: &str, amount: f64| json!({ "requestId": id, "amount": amount, "note": "Customer cancelled" });
    w.forbidden(Method::POST, path, ask("r1", 0.0)).await;
    assert!(!field(&w.no(path, ask("", 0.0)).await, "requestId").is_empty());
    assert!(!field(&w.no(path, ask("r1", 901.0)).await, "amount").is_empty());
    w.no("/order-refunds/o9/refund", ask("r1", 1.0)).await;

    let made = w.post(path, ask("r1", 400.0)).await;
    assert_eq!(made["refunds"][0]["values"]["kind"], "cancellation");
    let again = w.post(path, ask("r1", 400.0)).await;
    assert_eq!(again["repeated"], true);
    assert_eq!(w.rows("refunds").await.len(), 1);
    // Only what is not asked for yet can be asked for.
    assert!(field(&w.no(path, ask("r2", 600.0)).await, "amount").contains("500"));

    // The shop pays it back: its refund closes the one asked for here and adds the rest.
    let back = json!({ "kind": "refund", "order": "o1", "orderNumber": "SO-1", "amount": 900, "method": "card", "reference": "RF-9" });
    for _ in 0..2 {
        w.event("ecomm.payments.created", "ep2", back.clone(), &[])
            .await;
    }
    let refunds = w.rows("refunds").await;
    let paid: f64 = refunds
        .iter()
        .map(|r| r.values["amount"].as_f64().unwrap())
        .sum();
    assert_eq!(refunds.len(), 2);
    assert!(refunds.iter().all(|r| r.values["status"] == "refunded"));
    assert!((paid - 900.0).abs() < f64::EPSILON);
    let p = &w.rows("payments").await[0];
    assert_eq!(p.values["refundedAmount"], 900.0);

    let id = made["refunds"][0]["id"].as_str().unwrap();
    let page = w.read(&format!("/refunds/{id}")).await;
    assert_eq!(page["order"]["number"], "SO-1");
    assert_eq!(page["others"].as_array().unwrap().len(), 1);
    assert_eq!(page["breakdown"]["back"], 400.0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_return_waits_for_its_money_and_gets_stuck() {
    let w = world().await;
    let rule = json!({ "name": "Stuck", "event": "refund-stuck", "channel": "email", "destination": "ops@acme.com", "enabled": true });
    let rule = w.seed("alert-rules", rule).await;
    let back = json!({
        "number": "R-1", "status": "received", "order": "o2", "orderNumber": "SO-2", "refundAmount": 250,
        "reason": "damaged", "customerName": "Bela", "receivedAt": add_days(&today(), -10),
    });
    w.event("ecomm.returns.updated", "ret1", back.clone(), &["status"])
        .await;
    let q = w.read("/order-refunds").await;
    assert_eq!(
        (&q["rows"][0]["kind"], &q["rows"][0]["owed"]),
        (&json!("return"), &json!(250.0))
    );
    // Finance has no payment of this order to give back from.
    let ask = json!({ "requestId": "x", "amount": 0, "note": "Broken on arrival" });
    let e = w.no("/order-refunds/ret1/refund", ask).await;
    assert!(e["error"].as_str().unwrap().contains("Reconcile"));

    for _ in 0..2 {
        crate::orders::stuck(&w.h.records, ORG).await.unwrap();
    }
    assert_eq!(w.messages("refund-stuck").await.len(), 1, "told once");

    let test = format!("/alert-rules/{rule}/test");
    w.forbidden(Method::POST, &test, json!({})).await;
    let sent = w.post(&test, json!({})).await;
    assert_eq!(sent["to"], "ops@acme.com");
    w.no(&test, json!({})).await;

    let mut done = back;
    done["status"] = json!("refunded");
    w.event("ecomm.returns.updated", "ret1", done, &["status"])
        .await;
    assert_eq!(w.read("/order-refunds").await["count"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_cancellation_keeps_what_the_rule_says() {
    let w = world().await;
    let (s, _) = w
        .put("/settings", json!({ "cancellationDeductionPct": 10 }))
        .await;
    assert_eq!(s, StatusCode::OK);
    let pay = w.payment(json!({})).await;
    let plan = w
        .read(&format!("/payments/{pay}/cancellation-plan?cancelled=500"))
        .await;
    assert_eq!(
        (&plan["breakdown"]["kept"], &plan["breakdown"]["back"]),
        (&json!(50.0), &json!(450.0)),
        "{plan}"
    );
    let path = format!("/payments/{pay}/refund");
    let ask = |cancelled: f64| json!({ "requestId": "c1", "amount": 450, "cancelled": cancelled, "kind": "cancellation", "note": "Cannot come" });
    assert!(!field(&w.no(&path, ask(400.0)).await, "cancelled").is_empty());
    let made = w.post(&path, ask(500.0)).await;
    let id = made["refund"]["id"].as_str().unwrap().to_owned();
    let page = w.read(&format!("/refunds/{id}")).await;
    let b = &page["breakdown"];
    assert_eq!(
        (&b["price"], &b["fee"], &b["tax"], &b["kept"]),
        (&json!(360.0), &json!(22.5), &json!(67.5), &json!(50.0))
    );
    assert_eq!(page["stuckSince"], Value::Null);

    w.cancelled_order().await;
    let d = w.read("/cancellations").await;
    assert_eq!(d["rows"].as_array().unwrap().len(), 2, "{d}");
    assert_eq!(d["kept"], 50.0, "{d}");
    let none = w.read("/cancellations?from=2020-01-01&to=2020-12-31").await;
    assert!(none["rows"].as_array().unwrap().is_empty());
    let (s, _) = w
        .call(&w.dev, Method::GET, "/finance/refunds/nothing", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn what_the_shop_reported_is_held_against_the_books() {
    let w = world().await;
    let order =
        json!({ "number": "SO-7", "status": "paid", "total": 500, "paid": 500, "refunded": 0 });
    w.event("ecomm.orders.created", "o7", order, &[]).await;
    let bill = json!({ "number": "INV-3", "status": "paid", "amount": 300 });
    w.event("client.invoices.updated", "i3", bill, &["status"])
        .await;
    for n in ["A", "B"] {
        w.payment(json!({ "reference": n, "gatewayPaymentId": "pay_1" }))
            .await;
    }
    let l = w.read("/reconcile").await;
    let kinds: Vec<&str> = l["open"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["twice", "payment", "payment"], "{l}");
    assert_eq!(l["gap"], 800.0);

    let key = l["open"][1]["key"].clone();
    let explain = json!({ "key": key, "note": "Paid in cash at the fair" });
    w.forbidden(Method::POST, "/reconcile/explain", explain.clone())
        .await;
    w.no("/reconcile/explain", json!({ "key": key, "note": "" }))
        .await;
    w.no(
        "/reconcile/explain",
        json!({ "key": "gone", "note": "Why not" }),
    )
    .await;
    let l = w.post("/reconcile/explain", explain).await;
    assert_eq!(l["explained"][0]["note"]["by"], "priya@acme.com");
    assert_eq!(l["open"].as_array().unwrap().len(), 2);

    // The payment arrives after all: the difference is gone.
    let paid = json!({ "kind": "payment", "order": "o7", "orderNumber": "SO-7", "amount": 500, "method": "upi" });
    w.event("ecomm.payments.created", "ep7", paid, &[]).await;
    let l = w.read("/reconcile").await;
    assert!(l["explained"].as_array().unwrap().is_empty(), "{l}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_payment_keeps_its_steps_and_a_person_ends_its_wait() {
    let w = world().await;
    let pay = w.payment(json!({ "status": "pending" })).await;
    let mut values = json!({ "status": "pending", "total": 1000 });
    w.event("finance.payments.created", &pay, values.clone(), &[])
        .await;
    let path = format!("/payments/{pay}/settle");
    let body = |outcome: &str, reference: &str, note: &str| json!({ "outcome": outcome, "reference": reference, "note": note });
    w.forbidden(Method::POST, &path, body("failed", "", "Never came"))
        .await;
    assert!(
        !field(
            &w.no(&path, body("received", "", "Saw it")).await,
            "reference"
        )
        .is_empty()
    );
    assert!(!field(&w.no(&path, body("lost", "", "Hm")).await, "outcome").is_empty());
    assert!(!field(&w.no(&path, body("received", "UTR1", "")).await, "note").is_empty());
    let done = w
        .post(&path, body("received", "UTR1", "On the statement"))
        .await;
    assert_eq!(done["record"]["values"]["bankReference"], "UTR1");
    w.no(&path, body("received", "UTR1", "Again")).await;
    values["status"] = json!("success");
    w.event("finance.payments.updated", &pay, values, &["status"])
        .await;
    let d = w.read(&format!("/payments/{pay}")).await;
    let steps: Vec<(&str, &str)> = d["progress"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["step"].as_str().unwrap(), s["state"].as_str().unwrap()))
        .collect();
    assert_eq!(steps[2..], [("matched", "waiting"), ("receipt", "waiting")]);
    assert!(steps[..2].contains(&("made", "done")) && steps[..2].contains(&("received", "done")));
    w.h.drop().await;
}

#[tokio::test]
async fn a_failed_payment_is_checked_against_the_books() {
    let w = world().await;
    w.payment(json!({ "total": 640 })).await;
    let case = json!({
        "customer": "Asha", "customerEmail": "ASHA@x.com", "amount": 640, "status": "open", "error": "Money left my account",
    });
    let case = w.seed("failed-payments", case).await;
    let e = w.read(&format!("/failed-payments/{case}/evidence")).await;
    assert_eq!(
        (&e["suggested"], &e["same"][0]["total"]),
        (&json!("captured"), &json!(640.0)),
        "{e}"
    );
    let path = format!("/failed-payments/{case}/verify");
    let body = |v: &str, note: &str| json!({ "verification": v, "note": note });
    w.forbidden(Method::POST, &path, body("captured", "In the log"))
        .await;
    w.no(&path, body("maybe", "Hm")).await;
    w.no(&path, body("captured", "")).await;
    let v = w
        .post(&path, body("not-captured", "Not on the statement"))
        .await;
    assert_eq!(v["record"]["values"]["mode"], "not-refundable");
    let v = w.post(&path, body("captured", "Found it")).await;
    assert_eq!(v["record"]["values"]["mode"], "refundable");
    w.h.drop().await;
}

#[tokio::test]
async fn a_partners_own_commission_is_taken_from_what_it_earned() {
    let w = world().await;
    for (id, name, email, percent) in [
        ("p1", "Asha", "asha@x.com", json!(20)),
        ("p2", "Bela", "bela@x.com", Value::Null),
    ] {
        let data = json!({ "id": id, "title": name, "changed": [], "source": null, "values": { "email": email, "commissionPercent": percent } });
        w.h.send(Envelope::new(
            "admin.partners.created",
            "admin",
            ORG,
            "meera@acme.com",
            0,
            data,
        ))
        .await;
    }
    let again = json!({ "id": "p1", "title": "Asha", "changed": ["commissionPercent"], "source": null, "values": { "email": "asha@x.com", "commissionPercent": 25 } });
    w.h.send(Envelope::new(
        "admin.partners.updated",
        "admin",
        ORG,
        "meera@acme.com",
        0,
        again,
    ))
    .await;
    assert_eq!(
        w.rows("partner-rates").await.len(),
        2,
        "a change is not a second record"
    );
    let ask = json!({ "requestId": "rate", "title": "Partners", "rows": [
        { "payee": "Asha", "payeeEmail": "ASHA@x.com", "amount": 1, "gross": 1000, "tax": 50 },
        { "payee": "Bela", "payeeEmail": "bela@x.com", "amount": 900, "gross": 1000, "commission": 100 },
        { "payee": "Cy", "payeeEmail": "cy@x.com", "amount": 1000, "gross": 1000 },
        { "payee": "Asha again", "payeeEmail": "asha@x.com", "amount": 700, "gross": 1000, "commission": 250, "tax": 50 },
    ] });
    let (s, v) = w.ask(&w.dev, Method::POST, "/releases", ask).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let rows = w.rows("payouts").await;
    let of = |who: &str| {
        rows.iter()
            .find(|r| r.values["payee"] == who)
            .unwrap()
            .values
            .clone()
    };
    assert_eq!(
        (&of("Asha")["commission"], &of("Asha")["amountRequested"]),
        (&json!(250.0), &json!(700.0)),
        "25% of 1000, less 50 tax"
    );
    assert_eq!(
        of("Bela")["amountRequested"],
        json!(900.0),
        "no commission of its own: as asked"
    );
    assert_eq!(
        of("Cy")["amountRequested"],
        json!(1000.0),
        "no such partner: as asked"
    );
    assert_eq!(
        of("Asha again")["commission"],
        json!(250.0),
        "what the row says stays"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn several_payees_are_asked_for_and_approved_together() {
    let w = world().await;
    let ask = json!({
        "requestId": "dec", "title": "December partners", "terms": "Half of the sales",
        "periodStart": "2026-12-01", "periodEnd": "2026-12-31", "rows": [
            { "payee": "Asha", "payeeEmail": "asha@x.com", "amount": 500, "collected": 1000,
              "breakdown": [{ "label": "Sales", "amount": 600 }, { "label": "Advance", "amount": -100 }] },
            { "payee": "Priya", "payeeEmail": "priya@acme.com", "kind": "supplier", "amount": 200 },
            { "payee": "Bela", "amount": 300, "collected": 100 },
        ],
    });
    let mut bad = ask.clone();
    bad["rows"][0]["amount"] = json!(400);
    bad["rows"][1]["payeeEmail"] = json!("nobody");
    let e = w.no("/releases", bad.clone()).await;
    assert!(!field(&e, "rows.0.breakdown").is_empty());
    bad["rows"][0]["amount"] = json!(500);
    let e = w.no("/releases", bad).await;
    assert!(!field(&e, "rows.1.payeeEmail").is_empty(), "{e}");

    // A member may ask; sent again it saves nothing new.
    for _ in 0..2 {
        let (s, v) = w.ask(&w.dev, Method::POST, "/releases", ask.clone()).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(
            (&v["waiting"], &v["totals"]["asked"]),
            (&json!(3), &json!(1000.0))
        );
    }
    assert_eq!(w.rows("payouts").await.len(), 3);
    let page = w.read("/releases/dec").await;
    assert_eq!(page["rows"][0]["breakdown"][1]["amount"], -100.0);
    let row = page["rows"][0]["record"].clone();
    let one = w
        .read(&format!("/releases/{}", row["id"].as_str().unwrap()))
        .await;
    assert_eq!(one["request"], "dec");

    let yes = json!({ "note": "Agreed" });
    w.forbidden(Method::POST, "/releases/dec/approve", yes.clone())
        .await;
    w.no("/releases/dec/approve", json!({})).await;
    let v = w.post("/releases/dec/approve", yes.clone()).await;
    assert_eq!(
        v["approved"], 2,
        "Priya's own waits for somebody else unless nobody is there: {v}"
    );
    assert_eq!(
        v["left"][0]["payee"], "Bela",
        "nobody funds the shortfall: {v}"
    );
    let funded =
        json!({ "note": "Agreed", "fundingNote": "Paid from the reserve of the business" });
    let v = w.post("/releases/dec/approve", funded.clone()).await;
    assert_eq!(
        (&v["approved"], &v["request"]["waiting"]),
        (&json!(1), &json!(0))
    );
    assert_eq!(v["request"]["totals"]["toPay"], 1000.0);
    w.no("/releases/dec/approve", funded).await;

    let id = row["id"].as_str().unwrap();
    let proof = format!("/payouts/{id}/evidence");
    let (s, _) = w
        .ask(
            &w.dev,
            Method::POST,
            &proof,
            json!({ "version": row["version"], "evidence": [] }),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let now = w.h.records.get(ORG, "payouts", id).await.unwrap().unwrap();
    w.post(&proof, json!({ "version": now.version, "evidence": [] }))
        .await;
    w.h.drop().await;
}

#[tokio::test]
async fn payees_have_their_own_day_and_a_checked_account() {
    let w = world().await;
    let ask = |amount: f64| {
        json!({ "values": {
        "payee": "Asha Rao", "payeeEmail": "asha@x.com", "payeeType": "partner", "amountRequested": amount,
        "method": "iban", "accountHolder": "Asha Rao", "accountNumber": "DE89 3704 0044 0532 0130 00", "ifsc": "COBADEFFXXX",
    } })
    };
    let first = w.post("/new/withdrawals", ask(2000.0)).await;
    w.post("/new/withdrawals", ask(3000.0)).await;
    let id = first["id"].as_str().unwrap();
    assert_eq!(first["values"]["accountNumber"], "•••• 3000");
    let mut wrong = ask(1000.0);
    wrong["values"]["accountNumber"] = json!("DE89 3704 0044 0532 0130 01");
    assert!(!field(&w.no("/new/withdrawals", wrong).await, "accountNumber").is_empty());

    let path = format!("/withdrawals/{id}/check");
    let check = |outcome: &str, name: &str, note: &str| json!({ "outcome": outcome, "registeredName": name, "note": note });
    w.forbidden(Method::POST, &path, check("verified", "Asha Rao", ""))
        .await;
    assert!(
        !field(
            &w.no(&path, check("verified", "Someone Else", "")).await,
            "note"
        )
        .is_empty()
    );
    assert_eq!(
        w.read("/bank-checks").await["waiting"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let v = w.post(&path, check("verified", "RAO ASHA", "")).await;
    assert_eq!(
        (&v["match"], &v["record"]["values"]["accountVerified"]),
        (&json!(100), &json!(true))
    );
    let b = w.read("/bank-checks").await;
    assert_eq!(b["checks"][0]["account"], "•••• 3000");
    assert!(
        !said(&b).contains("0532"),
        "never more than four characters"
    );

    let cycle = |payee: &str, cycle: &str, note: &str| json!({ "payee": payee, "cycle": cycle, "note": note });
    w.ask(
        &w.dev,
        Method::PUT,
        "/payees/cycle",
        cycle("asha@x.com", "month-end", "x"),
    )
    .await;
    for (body, name) in [
        (cycle("asha@x.com", "month-end", ""), "note"),
        (cycle("asha@x.com", "daily", "Why"), "cycle"),
        (cycle("asha@x.com", "weekly", "Why"), "day"),
        (cycle("nobody", "month-end", "Why"), "payee"),
    ] {
        let (_, e) = w.put("/payees/cycle", body).await;
        assert!(!field(&e, name).is_empty(), "{name}: {e}");
    }
    let (s, l) = w
        .put(
            "/payees/cycle",
            cycle("asha@x.com", "month-end", "She asked"),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{l}");
    let end = portal_engine::calendar::last_day_of(&today()[..7]);
    assert_eq!(
        (&l["rows"][0]["next"], &l["rows"][0]["balance"]),
        (&json!(end), &json!(5000.0))
    );
    let yes = json!({ "decision": "approve" });
    let v = w.post(&format!("/withdrawals/{id}/decide"), yes).await;
    assert_eq!(v["record"]["values"]["dueOn"], end);
    let l = w.read("/payees").await;
    assert_eq!(
        (&l["totals"]["toPay"], &l["totals"]["asked"]),
        (&json!(2000.0), &json!(3000.0))
    );
    let (_, l) = w
        .put(
            "/payees/cycle",
            cycle("asha@x.com", "default", "Back to the rule"),
        )
        .await;
    assert_eq!(l["rows"][0]["cycle"], "default");
    let h = w.read("/history").await;
    assert!(h.to_string().contains("She asked"));
    w.h.drop().await;
}

#[tokio::test]
async fn own_figures_stand_next_to_the_computed_ones() {
    let w = world().await;
    let nps = |key: &str, month: &str, value: Value| {
        json!({
            "key": key, "label": "Customer score", "unit": "number", "group": "Product", "meaning": "From the survey",
            "month": month, "value": value,
        })
    };
    let this = today()[..7].to_owned();
    let last = portal_engine::calendar::shift_month(&this, -1);
    let (s, _) = w
        .ask(&w.dev, Method::PUT, "/metrics", nps("", &this, json!(50)))
        .await;
    assert_eq!(s, FORBIDDEN);
    let (s, l) = w.put("/metrics", nps("", &last, json!(40))).await;
    assert_eq!(s, StatusCode::OK, "{l}");
    let (s, e) = w.put("/metrics", nps("", &this, json!(50))).await;
    assert_eq!(
        (s, field(&e, "label").is_empty()),
        (StatusCode::UNPROCESSABLE_ENTITY, false)
    );
    let (s, _) = w
        .put("/metrics", nps("customer_score", &this, json!(50)))
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = w.put("/metrics", nps("gone", &this, json!(50))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w
        .put("/metrics", nps("customer_score", "soon", json!(1)))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let d = w.read("/startup").await;
    assert_eq!(
        (
            &d["own"][0]["metric"]["value"],
            &d["own"][0]["metric"]["deltaPct"]
        ),
        (&json!(50.0), &json!(25.0))
    );
    let (_, l) = w
        .put("/metrics", nps("customer_score", &this, Value::Null))
        .await;
    assert_eq!(l["own"][0]["values"].as_array().unwrap().len(), 1);
    assert!(
        l["computed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["key"] == "runway_months" && m["setting"] == "cashInBank")
    );
    for expected in [StatusCode::OK, StatusCode::NOT_FOUND] {
        let (s, _) = w
            .ask(
                &w.priya,
                Method::DELETE,
                "/metrics/customer_score",
                Value::Null,
            )
            .await;
        assert_eq!(s, expected);
    }

    // Figures older settings kept as text move over once.
    let id = w
        .seed("settings", json!({ "name": "Finance settings" }))
        .await;
    let raw = mongodb::bson::doc! { "$set": { "values.manualMetrics": "{\"nps\": 42}" } };
    let mine = mongodb::bson::doc! { "_id": &id };
    w.h.records
        .coll("settings")
        .update_one(mine, raw)
        .await
        .unwrap();
    assert_eq!(crate::metrics::migrate(&w.h.records).await.unwrap(), 1);
    assert_eq!(crate::metrics::migrate(&w.h.records).await.unwrap(), 0);
    assert_eq!(w.read("/metrics").await["own"][0]["label"], "nps");
    w.h.drop().await;
}

#[tokio::test]
async fn this_month_stands_against_the_same_days_of_the_last() {
    let w = world().await;
    for (n, day, total) in [
        ("A", "2026-12-05", 300),
        ("B", "2026-11-04", 200),
        ("C", "2026-11-25", 900),
    ] {
        w.payment(json!({ "reference": n, "paidAt": format!("{day}T08:00:00Z"), "total": total }))
            .await;
    }
    w.seed(
        "ledger",
        json!({ "description": "Rent", "date": "2026-12-02", "category": "RENT", "paymentMethod": "UPI", "amount": 100 }),
    )
    .await;
    let m = w.read("/month?today=2026-12-19").await;
    let of = |key: &str| {
        m["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["key"] == key)
            .unwrap()
            .clone()
    };
    let received = of("received");
    assert_eq!(
        (
            &received["value"],
            &received["before"],
            &received["deltaPct"]
        ),
        (&json!(300.0), &json!(200.0), &json!(50.0)),
        "{m}"
    );
    assert_eq!(of("left")["value"], 200.0);
    assert_eq!(m["beforeTo"], "2026-11-19");
    w.read("/month?today=soon").await;
    w.h.drop().await;
}

#[tokio::test]
async fn a_profit_report_prints_and_goes_to_colleagues_only() {
    let w = world().await;
    let plan = json!({ "name": "Plan", "notes": "Draft", "entries": [{ "label": "Workshop", "unitPrice": 100, "priceIncludes": "none" }, {}] });
    let body = Body::from(plan.to_string());
    let path = format!("/api/o/{ORG}/finance/profit/pdf");
    let r =
        w.h.raw(
            Method::POST,
            &path,
            body,
            Some("application/json"),
            Some(&w.dev),
        )
        .await;
    assert_eq!(r.status(), StatusCode::OK);
    let bytes = to_bytes(r.into_body(), 1_000_000).await.unwrap();
    assert!(bytes.starts_with(b"%PDF"));

    let saved = w.post("/profit-scenarios", plan).await;
    let entries = saved["record"]["values"]["entries"].as_str().unwrap();
    assert!(entries.contains("Workshop") && entries.contains("none"));
    let path = format!(
        "/profit-scenarios/{}/email",
        saved["record"]["id"].as_str().unwrap()
    );
    let to = |to: &str| json!({ "to": to, "note": "Please look" });
    w.forbidden(Method::POST, &path, to("dev@acme.com")).await;
    assert!(!field(&w.no(&path, to("someone@else.com")).await, "to").is_empty());
    let long = json!({ "to": "dev@acme.com", "note": "x".repeat(1001) });
    assert!(!field(&w.no(&path, long).await, "note").is_empty());
    w.post(&path, to("dev@acme.com")).await;
    w.no(&path, to("dev@acme.com")).await;
    let sent = w.messages("profit-report").await;
    let text = sent[0]["body"].as_str().unwrap();
    assert!(text.contains("Workshop: collected") && text.contains("Offering 2"));
    w.h.drop().await;
}

#[tokio::test]
async fn an_analyst_reads_everything_and_changes_nothing() {
    let w = world().await;
    let set = |email: &str, only: bool, note: &str| json!({ "email": email, "readOnly": only, "note": note });
    let (s, _) = w
        .ask(
            &w.dev,
            Method::PUT,
            "/access",
            set("dev@acme.com", false, "Me"),
        )
        .await;
    assert_eq!(s, FORBIDDEN);
    for (email, note, name) in [
        ("dev@acme.com", "", "note"),
        ("nobody@acme.com", "Why", "email"),
        ("priya@acme.com", "Why", "email"),
    ] {
        let (_, e) = w.put("/access", set(email, true, note)).await;
        assert!(!field(&e, name).is_empty(), "{email}: {e}");
    }
    assert_eq!(w.read("/access").await["readOnly"], false);
    let (s, l) = w
        .put("/access", set("Dev@acme.com", true, "Only reports"))
        .await;
    assert_eq!(s, StatusCode::OK);
    let dev = l["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["email"] == "dev@acme.com");
    assert_eq!(dev.unwrap()["readOnly"], true);
    assert_eq!(w.read("/access").await["readOnly"], true);
    for (who, reads) in [(&w.dev, true), (&w.priya, false)] {
        let (s, v) = w.ask(who, Method::GET, "/access/me", Value::Null).await;
        assert_eq!((s, v), (StatusCode::OK, json!({ "readOnly": reads })));
    }

    // Every way a member writes is closed, and every page stays open.
    let spend = json!({ "description": "Cab", "date": "2026-12-01", "category": "TRAVEL", "paymentMethod": "UPI", "amount": 5 });
    for (method, path) in [
        (Method::POST, "/ledger"),
        (Method::PUT, "/ledger/x"),
        (Method::DELETE, "/ledger/x?version=1"),
        (Method::POST, "/ledger/x/refunds"),
        (Method::DELETE, "/ledger/x/refunds/y"),
        (Method::POST, "/new/payouts"),
        (Method::POST, "/releases"),
        (Method::POST, "/profit-scenarios"),
        (Method::PUT, "/profit-scenarios/x"),
        (Method::POST, "/invoices"),
        (Method::PUT, "/invoices/x"),
        (Method::POST, "/invoices/x/copy"),
        (Method::POST, "/payouts/x/evidence"),
    ] {
        let mut body = spend.clone();
        body["values"] = json!({});
        body["invoice"] = json!({});
        body["version"] = json!(1);
        body["evidence"] = json!([]);
        let body = match path {
            "/releases" => json!({}),
            "/ledger/x/refunds" => json!({ "date": "2026-12-01", "amount": 1 }),
            "/invoices" => json!({}),
            _ => body,
        };
        w.forbidden(method, path, body).await;
    }
    let (s, v) = w
        .call(
            &w.dev,
            Method::POST,
            "/m/budgets",
            Some(json!({ "values": { "name": "x" } })),
        )
        .await;
    assert_eq!(s, FORBIDDEN, "the module's own write: {v}");
    for path in [
        "/startup",
        "/payments/summary",
        "/payees",
        "/reconcile",
        "/ledger",
    ] {
        w.read(path).await;
    }
    w.put("/access", set("dev@acme.com", false, "Back to work"))
        .await;
    let (s, v) = w.ask(&w.dev, Method::POST, "/ledger", spend).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn other_organizations_see_nothing() {
    let w = world().await;
    w.cancelled_order().await;
    let pay = w.payment(json!({})).await;
    let stranger = sso("eve@other.com", false);
    for path in [
        "/order-refunds",
        "/cancellations",
        "/reconcile",
        "/payees",
        "/bank-checks",
        "/month",
        "/metrics",
        "/access",
        "/access/me",
        "/releases/x",
        "/refunds/x",
        "/failed-payments/x/evidence",
        "/ledger/records",
    ] {
        let (s, _) = w.ask(&stranger, Method::GET, path, Value::Null).await;
        assert_eq!(s, FORBIDDEN, "{path}");
    }
    let (s, _) = w
        .ask(
            &stranger,
            Method::POST,
            &format!("/payments/{pay}/settle"),
            json!({}),
        )
        .await;
    assert_eq!(s, FORBIDDEN);
    w.h.drop().await;
}

#[tokio::test]
async fn an_assistant_does_the_same_with_a_reason() {
    let w = world().await;
    w.cancelled_order().await;
    let ask = json!({ "values": {
        "payee": "Asha", "payeeEmail": "asha@x.com", "payeeType": "partner", "amountRequested": 2000,
        "method": "upi", "accountHolder": "Asha", "upiId": "asha@okbank",
    } });
    let w1 = w.post("/new/withdrawals", ask).await["id"].clone();
    let case = json!({ "customer": "Asha", "amount": 5, "status": "open" });
    let case = w.seed("failed-payments", case).await;
    let waits = w.payment(json!({ "status": "pending" })).await;
    let rule = json!({ "name": "R", "event": "refund-stuck", "channel": "email", "destination": "a@acme.com", "enabled": true });
    let rule = w.seed("alert-rules", rule).await;
    let mut mcp = w.h.mcp_as(ORG, "priya@acme.com", true).await;
    for (tool, args) in [
        ("order_refunds", json!({})),
        ("cancellations", json!({})),
        ("cancellation_plan", json!({ "id": waits })),
        ("reconcile_payments", json!({})),
        ("failed_payment_evidence", json!({ "id": case })),
        ("payees", json!({})),
        ("bank_account_checks", json!({})),
        ("month_comparison", json!({ "today": "2026-12-19" })),
        ("finance_metrics", json!({})),
        ("ledger_records", json!({ "relatedType": "DEAL" })),
        ("finance_access", json!({})),
    ] {
        let args: Map<String, Value> = args.as_object().unwrap().clone();
        let args = if tool == "order_refunds" {
            Map::from_iter([("today".to_owned(), json!(""))])
        } else {
            args
        };
        mcp.call(tool, Value::Object(args))
            .await
            .unwrap_or_else(|e| panic!("{tool}: {e:?}"));
    }
    let month = today()[..7].to_owned();
    let confirmed = [
        (
            "refund_order",
            json!({ "id": "o1", "requestId": "m1", "amount": 100, "note": "Asked by phone" }),
        ),
        (
            "settle_payment",
            json!({ "id": waits, "outcome": "failed", "note": "Never came" }),
        ),
        (
            "verify_failed_payment",
            json!({ "id": case, "verification": "captured", "note": "In the log" }),
        ),
        (
            "check_bank_account",
            json!({ "id": w1, "outcome": "verified", "registeredName": "Asha" }),
        ),
        (
            "set_payout_cycle",
            json!({ "payee": "asha@x.com", "cycle": "weekly", "day": "fri", "note": "She asked" }),
        ),
        ("test_alert", json!({ "id": rule })),
        (
            "set_finance_access",
            json!({ "email": "dev@acme.com", "readOnly": true, "note": "Reports" }),
        ),
    ];
    for (tool, mut args) in confirmed {
        args["reason"] = json!("Priya asked");
        assert!(
            mcp.call(tool, args.clone()).await.is_err(),
            "{tool} needs a yes"
        );
        args["confirm"] = json!(true);
        mcp.call(tool, args)
            .await
            .unwrap_or_else(|e| panic!("{tool}: {e:?}"));
    }
    let key = w.read("/reconcile").await["open"][0]["key"].clone();
    for (tool, mut args) in [
        (
            "request_releases",
            json!({ "requestId": "q", "title": "Q", "rows": [{ "payee": "Bela", "amount": 5 }] }),
        ),
        (
            "save_finance_metric",
            json!({ "label": "Score", "month": month, "value": 4 }),
        ),
    ] {
        args["reason"] = json!("Priya asked");
        mcp.call(tool, args)
            .await
            .unwrap_or_else(|e| panic!("{tool}: {e:?}"));
    }
    if !key.is_null() {
        let args = json!({ "key": key, "note": "Right", "reason": "Priya asked" });
        mcp.call("explain_difference", args).await.unwrap();
    }
    mcp.call("release_request", json!({ "id": "q" }))
        .await
        .unwrap();
    let all = json!({ "id": "q", "note": "Right", "reason": "Priya asked", "confirm": true });
    assert_eq!(
        mcp.call("approve_releases", all).await.unwrap()["approved"],
        1
    );
    let refund = w.rows("refunds").await[0].id.clone();
    mcp.call("refund_detail", json!({ "id": refund }))
        .await
        .unwrap();
    let plan = w
        .post("/profit-scenarios", json!({ "name": "P", "entries": [{}] }))
        .await;
    let mail = json!({ "id": plan["record"]["id"], "to": "dev@acme.com", "reason": "Priya asked", "confirm": true });
    mcp.call("email_profit_report", mail).await.unwrap();
    w.h.drop().await;
}
