//! Payroll salaries, money other portals took, payout days and second tries, failed-payment claims and the ledger's
//! own pages end to end.

use crate::rules::today;
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use portal_engine::calendar::{add_days, last_day_of};
use portal_engine::events::Envelope;
use portal_engine::records::RecordView;
use portal_engine::testing::{member_event, sso};
use serde_json::{Map, Value, json};

impl World {
    pub(crate) async fn event(&self, kind: &str, id: &str, values: Value, changed: &[&str]) {
        let portal = kind.split('.').next().unwrap();
        let data =
            json!({ "id": id, "title": "x", "values": values, "changed": changed, "source": null });
        self.h
            .send(Envelope::new(kind, portal, ORG, "ravi@acme.com", 0, data))
            .await;
    }

    pub(crate) async fn rows(&self, module: &str) -> Vec<RecordView> {
        self.h.records.all(ORG, module, &Map::new()).await.unwrap()
    }

    /// HR drafts a run of `lines` and Ravi approves it; answers Finance's run.
    pub(crate) async fn run(&self, lines: &[(&str, Value)]) -> String {
        for (id, more) in lines {
            self.line(id, more).await;
        }
        let run = json!({
            "month": "2026-12", "status": "approved", "payOn": "2026-12-31", "employees": 3, "held": 1,
            "gross": 300_000, "deductions": 30_000, "net": 270_000, "employer": 9_000, "approvedBy": "ravi@acme.com",
        });
        self.event("hr.payroll-runs.updated", "run1", run, &["status"])
            .await;
        let saved = self.rows("payroll").await.pop().unwrap();
        // Finance hears its own event, as from the broker.
        let values = Value::Object(saved.values.clone());
        self.event("finance.payroll.created", &saved.id, values, &["status"])
            .await;
        saved.id
    }

    async fn line(&self, id: &str, more: &Value) {
        let mut v = json!({
            "run": "run1", "employeeName": id, "employeeEmail": format!("{id}@acme.com"), "employeeCode": "E1",
            "department": "Sales", "month": "2026-12", "gross": 1000.1, "deductions": 100.05, "net": 900.05,
            "employer": 30, "held": false, "issues": [],
        });
        for (k, value) in more.as_object().unwrap() {
            v[k] = value.clone();
        }
        self.event("hr.payroll-lines.updated", id, v, &["net"])
            .await;
    }
}

fn ids(page: &Value, names: &[&str]) -> Vec<String> {
    page["salaries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| names.contains(&s["values"]["employee"].as_str().unwrap()))
        .map(|s| s["id"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn a_payroll_run_is_paid_salary_by_salary() {
    let w = world().await;
    let run = w
        .run(&[
            ("asha", json!({})),
            ("bela", json!({ "net": 500 })),
            (
                "chand",
                json!({ "held": true, "holdReason": "Notice period" }),
            ),
            ("dilip", json!({ "net": 0 })),
        ])
        .await;
    let path = format!("/payroll/{run}");
    let page = w.read(&path).await;
    assert_eq!(page["run"]["values"]["approvedBy"], "ravi@acme.com");
    assert_eq!(page["totals"]["waiting"]["count"], 2, "{page}");
    assert_eq!(page["totals"]["held"]["count"], 2);
    // A member sees who, not how much.
    assert_eq!(page["money"], false);
    assert!(page["salaries"][0].get("pay").is_none());
    assert_eq!(page["totals"]["waiting"]["net"], Value::Null);
    let (_, full) = w.ask(&w.priya, Method::GET, &path, Value::Null).await;
    assert_eq!(full["salaries"][0]["pay"]["net"], 900.05);
    assert_eq!(full["totals"]["waiting"]["net"], 1400.05);
    assert!(
        full["salaries"][0]["values"].get("net").is_none(),
        "amounts are not on the record"
    );

    // HR changes a line while the run waits, and takes one away.
    w.line("bela", &json!({ "net": 600, "department": "Design" }))
        .await;
    let gone = json!({ "run": "run1" });
    w.event("hr.payroll-lines.deleted", "dilip", gone, &[])
        .await;
    let (_, full) = w.ask(&w.priya, Method::GET, &path, Value::Null).await;
    assert_eq!(full["totals"]["waiting"]["net"], 1500.05);
    assert_eq!(full["salaries"].as_array().unwrap().len(), 3);
    assert_eq!(full["salaries"][1]["values"]["department"], "Design");

    let steps = format!("{path}/salaries");
    let two = ids(&full, &["asha", "bela"]);
    let pay =
        |ids: &[String]| json!({ "ids": ids, "outcome": "paid", "reference": "UTR-SALARY-12" });
    let e = w.no(&steps, pay(&two)).await;
    assert_eq!(
        e["error"],
        "Release the payroll run before paying its salaries."
    );
    w.post(&format!("{path}/release"), json!({ "payOn": today() }))
        .await;
    for (bad, field) in [
        (json!({ "ids": [], "outcome": "paid" }), "ids"),
        (json!({ "ids": two, "outcome": "paid" }), "reference"),
        (json!({ "ids": two, "outcome": "failed" }), "note"),
        (json!({ "ids": two, "outcome": "hold" }), "note"),
        (json!({ "ids": two, "outcome": "lost" }), "outcome"),
    ] {
        let e = w.no(&steps, bad).await;
        assert!(e["fields"][field].is_string(), "{field}: {e}");
    }
    let (s, _) = w.ask(&w.dev, Method::POST, &steps, pay(&two)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    w.post(&steps, json!({ "ids": two, "outcome": "processing" }))
        .await;
    let failed = json!({ "ids": [&two[1]], "outcome": "failed", "note": "Account closed" });
    w.post(&steps, failed).await;
    // One of the two is not part of this run: it is left out and named.
    let v = w
        .post(&steps, pay(&[two[0].clone(), "nobody".into()]))
        .await;
    assert_eq!(v["done"], 1);
    assert_eq!(
        v["skipped"][0]["why"],
        "This salary is not part of the run."
    );
    assert_eq!(v["completed"], false);
    let asha = w.values("salaries", &two[0]).await;
    assert_eq!(asha["status"], "paid");
    assert_eq!(asha["reference"], "UTR-SALARY-12");
    assert!(asha["paidAt"].is_string() && asha["statusAt"].is_string());
    let e = w.no(&steps, pay(&two[..1])).await;
    assert_eq!(e["error"], "A salary that is paid cannot be marked paid.");

    // The failed one goes again; then only the held salary is left, which does not stop the run from being done.
    let again = json!({ "ids": [&two[1]], "outcome": "processing" });
    w.post(&steps, again).await;
    let bela = w.values("salaries", &two[1]).await;
    assert_eq!(bela["attempts"].as_f64(), Some(2.0));
    let v = w.post(&steps, pay(&two[1..])).await;
    assert_eq!(v["completed"], true);
    let done = w.values("payroll", &run).await;
    assert_eq!(done["status"], "completed");
    assert_eq!(done["completedBy"], "priya@acme.com");
    // Paying the held one opens the run again until it is settled too.
    let held = ids(&full, &["chand"]);
    let go = json!({ "ids": held, "outcome": "release" });
    w.post(&steps, go).await;
    assert_eq!(w.values("payroll", &run).await["status"], "released");
    let hold = json!({ "ids": held, "outcome": "hold", "note": "Wait for the laptop" });
    w.post(&steps, hold).await;
    let chand = w.values("salaries", &held[0]).await;
    assert_eq!(chand["holdReason"], "Wait for the laptop");
    assert_eq!(w.values("payroll", &run).await["status"], "completed");
    let e = w
        .no(&format!("{path}/paid"), json!({ "reference": "UTR-ALL" }))
        .await;
    assert_eq!(e["error"], "Only a released run can be marked paid.");
    w.h.drop().await;
}

#[tokio::test]
async fn the_newer_of_two_close_changes_wins() {
    let w = world().await;
    let run = w.run(&[("bela", json!({ "net": 500 }))]).await;
    // Written a millisecond apart, the first without its last zero, as portals did before.
    for (at, net) in [
        ("2099-01-01T00:00:05.12Z", 550),
        ("2099-01-01T00:00:05.121Z", 600),
    ] {
        let values = json!({ "run": "run1", "employeeName": "bela", "net": net, "issues": [] });
        let data = json!({ "id": "bela", "values": values, "changed": ["net"] });
        let mut ev = Envelope::new(
            "hr.payroll-lines.updated",
            "hr",
            ORG,
            "ravi@acme.com",
            0,
            data,
        );
        ev.occurred_at = at.into();
        w.h.send(ev).await;
    }
    let path = format!("/payroll/{run}");
    let (_, full) = w.ask(&w.priya, Method::GET, &path, Value::Null).await;
    assert_eq!(full["totals"]["waiting"]["net"], 600.0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_salary_with_nothing_to_pay_stays_held_and_lines_come_in_any_order() {
    let w = world().await;
    let run = w.run(&[]).await;
    let nothing = json!({ "issues": ["no-compensation"], "net": 0 });
    w.line("asha", &nothing).await;
    // Late: HR sent this before its last change.
    let mut old = Envelope::new(
        "hr.payroll-lines.updated",
        "hr",
        ORG,
        "ravi@acme.com",
        0,
        json!({ "id": "asha", "title": "x", "changed": [], "source": null, "values": { "run": "run1", "employeeName": "old" } }),
    );
    old.occurred_at = "2026-01-01T00:00:00Z".into();
    w.h.send(old).await;
    let path = format!("/payroll/{run}");
    let page = w.read(&path).await;
    let first = &page["salaries"][0]["values"];
    assert_eq!(first["employee"], "asha", "{page}");
    assert_eq!(first["holdReason"], "No salary set");
    w.post(&format!("{path}/release"), json!({ "payOn": today() }))
        .await;
    let go = json!({ "ids": ids(&page, &["asha"]), "outcome": "release" });
    let e = w.no(&format!("{path}/salaries"), go).await;
    assert_eq!(e["error"], "There is nothing to pay on this salary.");
    let e = w
        .no(&format!("{path}/paid"), json!({ "reference": "U1" }))
        .await;
    assert_eq!(e["error"], "Mark the salaries of this run paid instead.");
    w.h.drop().await;
}

#[tokio::test]
async fn a_run_without_lines_is_paid_whole_and_never_released_by_its_approver() {
    let w = world().await;
    let ravi = member_event(ORG, "ravi@acme.com", "admin", &["finance"], 1);
    w.h.send(ravi).await;
    let run = w.run(&[]).await;
    let ravi = sso("ravi@acme.com", false);
    let path = format!("/payroll/{run}");
    let release = format!("{path}/release");
    let go = json!({ "payOn": today() });
    let (s, e) = w.ask(&ravi, Method::POST, &release, go.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{e}");
    let paid = format!("{path}/paid");
    w.no(&paid, json!({ "reference": "U1" })).await;
    w.post(&release, go).await;
    let e = w.no(&paid, json!({})).await;
    assert!(e["fields"]["reference"].is_string());
    let v = w.post(&paid, json!({ "reference": "UTR-ALL" })).await;
    assert_eq!(v["record"]["values"]["status"], "completed");
    assert_eq!(v["record"]["values"]["paymentReference"], "UTR-ALL");
    w.h.drop().await;
}

#[tokio::test]
async fn a_run_hr_takes_back_waits_for_its_next_approval() {
    let w = world().await;
    let id = w.run(&[("asha", json!({}))]).await;
    let hr =
        |status: &str| json!({ "month": "2026-12", "status": status, "returnNote": "Wrong bonus" });
    let says = |status: &str, changed: &'static str| {
        let values = hr(status);
        let w = &w;
        async move {
            w.event("hr.payroll-runs.updated", "run1", values, &[changed])
                .await;
        }
    };
    // A change that is not of its status leaves it, and so does a run Finance never got.
    says("draft", "net").await;
    assert_eq!(w.values("payroll", &id).await["status"], "awaiting-release");
    w.event("hr.payroll-runs.updated", "run2", hr("draft"), &["status"])
        .await;

    says("draft", "status").await;
    let back = w.values("payroll", &id).await;
    assert_eq!(back["status"], "withdrawn");
    assert_eq!(back["returnNote"], "Wrong bonus");
    let path = format!("/payroll/{id}/release");
    let e = w.no(&path, json!({ "payOn": today() })).await;
    assert_eq!(
        e["error"],
        "Only a run waiting for release can be released."
    );

    // Approved again it waits again, and a released run is never taken back.
    assert_eq!(w.run(&[]).await, id);
    w.post(&path, json!({ "payOn": today() })).await;
    says("draft", "status").await;
    assert_eq!(w.values("payroll", &id).await["status"], "released");
    w.h.drop().await;
}

#[tokio::test]
async fn a_failed_salary_raises_its_alert_and_nobody_marks_their_own() {
    let w = world().await;
    w.h.send(member_event(ORG, "omar@acme.com", "owner", &[], 1))
        .await;
    let rule = json!({ "name": "Salaries", "event": "payroll-payout-failed", "channel": "slack", "destination": "#pay" });
    w.seed("alert-rules", rule).await;
    let run = w.run(&[("priya", json!({})), ("asha", json!({}))]).await;
    let path = format!("/payroll/{run}");
    w.post(&format!("{path}/release"), json!({ "payOn": today() }))
        .await;
    let all = ids(&w.read(&path).await, &["asha", "priya"]);
    let failed = json!({ "ids": all, "outcome": "failed", "note": "Wrong IFSC" });
    let v = w.post(&format!("{path}/salaries"), failed).await;
    assert_eq!(v["done"], 1);
    assert_eq!(v["skipped"][0]["employee"], "priya");
    let values = Value::Object(w.values("salaries", &all[0]).await);
    w.event("finance.salaries.updated", &all[0], values, &["status"])
        .await;
    let m = w.messages("payroll-payout-failed").await;
    assert_eq!(m.len(), 1);
    let body = m[0]["body"].as_str().unwrap();
    assert!(
        body.ends_with("Wrong IFSC") && !body.contains("Amount"),
        "{body}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn client_payments_reach_the_payment_log() {
    let w = world().await;
    let invoice = json!({ "number": "C-7", "title": "Website", "amount": 500.5 });
    w.event("client.invoices.created", "i1", invoice, &[]).await;
    let pay = |status: &str, method: &str| {
        json!({
            "reference": "BANK-REF-77", "invoice": "i1", "amount": 500.5, "method": method, "paidOn": "2026-12-02",
            "status": status, "submittedBy": "kiran@mail.in",
        })
    };
    let (made, moved) = ("client.payments.created", "client.payments.updated");
    let waiting = pay("submitted", "bank-transfer");
    w.event(made, "p-1", waiting.clone(), &[]).await;
    let p = w.rows("payments").await.pop().unwrap();
    assert_eq!(p.values["status"], "pending");
    assert_eq!(p.values["description"], "Invoice C-7: Website");
    assert_eq!(p.values["customerEmail"], "kiran@mail.in");
    let confirmed = pay("confirmed", "bank-transfer");
    w.event(moved, "p-1", confirmed, &["status"]).await;
    let p = w.rows("payments").await;
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].values["status"], "success");
    assert_eq!(p[0].values["total"], 500.5);
    let paid_at = p[0].values["paidAt"].as_str().unwrap();
    assert!(paid_at.starts_with("2026-12-02"), "{paid_at}");
    assert_eq!(p[0].source.as_deref(), Some("client.payments:p-1"));
    // The first event again moves nothing back.
    w.event(made, "p-1", waiting, &[]).await;
    assert_eq!(w.rows("payments").await[0].version, p[0].version);

    w.event(made, "p-2", pay("confirmed", "razorpay"), &[])
        .await;
    let mut no = pay("rejected", "cheque");
    no["decisionNote"] = json!("The cheque bounced");
    no["invoice"] = json!("gone");
    w.event(made, "p-3", no, &[]).await;
    w.event(made, "p-4", json!({ "status": "odd" }), &[]).await;
    let all = w.rows("payments").await;
    assert_eq!(all.len(), 3);
    assert_eq!(all[1].values["gateway"], "Razorpay");
    assert_eq!(all[1].values["gatewayPaymentId"], "BANK-REF-77");
    assert_eq!(all[1].values["customer"], "Client");
    assert_eq!(all[2].values["status"], "failed");
    assert_eq!(all[2].values["error"], "The cheque bounced");
    assert_eq!(all[2].values["description"], "Client invoice");

    // Money Finance gave back is not touched by a later event.
    let back = json!({ "requestId": "r1", "amount": 100, "note": "Paid too much" });
    w.post(&format!("/payments/{}/refund", p[0].id), back).await;
    w.event(moved, "p-1", pay("rejected", "upi"), &["status"])
        .await;
    let now = w.values("payments", &p[0].id).await;
    assert_eq!(now["status"], "partially-refunded");
    let refunds = w.rows("refunds").await;
    assert_eq!(
        refunds[0].values["paymentReference"],
        p[0].values["reference"]
    );
    assert!(refunds[0].values["statusAt"].is_string());
    w.h.drop().await;
}

#[tokio::test]
async fn shop_payments_and_refunds_reach_finance_once() {
    let w = world().await;
    let made = "ecomm.payments.created";
    let row = |kind: &str, amount: f64| {
        json!({
            "number": "PAY-1", "kind": kind, "order": "o1", "orderNumber": "SO-9", "customerName": "Meera",
            "method": "card", "amount": amount, "reference": "CARD-REF", "note": "",
        })
    };
    w.event(made, "a", row("payment", 300.1), &[]).await;
    w.event(made, "b", row("payment", 200.2), &[]).await;
    // The order's email comes later and is put on its payments.
    let order = json!({ "number": "SO-9", "email": "meera@mail.in", "discountCode": "DIWALI", "phone": "+919800000000", "status": "paid" });
    w.event("ecomm.orders.updated", "o1", order, &[]).await;
    let one = &w.rows("payments").await[0].id;
    let (_, d) = w
        .call(
            &w.priya,
            Method::GET,
            &format!("/finance/payments/{one}"),
            None,
        )
        .await;
    assert_eq!(d["order"]["number"], "SO-9");
    assert_eq!(d["order"]["coupon"], "DIWALI");
    assert_eq!(d["order"]["phone"], "+919800000000");
    for p in w.rows("payments").await {
        assert_eq!(p.values["customerEmail"], "meera@mail.in");
        assert_eq!(p.values["gatewayOrderId"], "SO-9");
    }
    for _ in 0..2 {
        w.event(made, "r", row("refund", 250.2), &[]).await;
    }
    let refunds = w.rows("refunds").await;
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0].values["status"], "refunded");
    assert_eq!(refunds[0].values["amount"], 250.2);
    assert_eq!(refunds[0].values["customerEmail"], "meera@mail.in");
    let paid = w.rows("payments").await;
    let back: Vec<f64> = paid
        .iter()
        .map(|p| p.values["refundedAmount"].as_f64().unwrap_or(0.0))
        .collect();
    assert_eq!(back, vec![50.0, 200.2], "the latest payment first");
    assert_eq!(paid[1].values["status"], "refunded");
    // A refund of an order Finance never saw is still kept.
    let mut lone = row("refund", 10.0);
    lone["orderNumber"] = json!("SO-1");
    lone["method"] = json!("cash");
    w.event(made, "z", lone, &[]).await;
    let refunds = w.rows("refunds").await;
    assert_eq!(refunds[1].values["mode"], "cash");
    assert_eq!(refunds[1].values["payment"], Value::Null);
    w.h.drop().await;
}

#[tokio::test]
async fn approved_payees_get_their_day_and_a_failed_payout_goes_again() {
    let w = world().await;
    let (s, _) = w
        .put("/settings", json!({ "supplierPayoutMode": "month-end" }))
        .await;
    assert_eq!(s, StatusCode::OK);
    let release = w.seed("payouts", json!({ "payee": "Asha", "kind": "supplier", "amountRequested": 100.5, "status": "pending" })).await;
    let withdrawal = w.seed("withdrawals", json!({ "payee": "Bela", "payeeType": "contractor", "amountRequested": 3000, "method": "upi", "upiId": "bela@upi", "accountVerified": true, "status": "pending" })).await;
    let yes = json!({ "status": "approved", "approvalType": "full" });
    w.post(&format!("/payouts/{release}/review"), yes).await;
    let decide = json!({ "decision": "approve" });
    w.post(&format!("/withdrawals/{withdrawal}/decide"), decide)
        .await;
    let end = last_day_of(&today()[..7]);
    assert_eq!(w.values("payouts", &release).await["dueOn"], json!(end));
    let due = w.read("/due").await;
    assert_eq!(due["rows"].as_array().unwrap().len(), 2);
    let late = w.read(&format!("/due?today={}", add_days(&end, 1))).await;
    assert_eq!(late["today"], json!({ "count": 2, "total": 3100.5 }));
    assert_eq!(late["rows"][0]["payee"], "Bela");
    assert_eq!(late["rows"][0]["late"], true);

    let path = format!("/payouts/{release}/paid");
    let retry = json!({ "outcome": "retry" });
    let e = w.no(&path, retry.clone()).await;
    assert_eq!(e["error"], "Only a failed release can be paid again.");
    w.post(&path, json!({ "outcome": "failed", "note": "Bank down" }))
        .await;
    let v = w.post(&path, retry).await;
    assert_eq!(v["record"]["values"]["status"], "approved");
    assert_eq!(v["record"]["values"]["attempts"].as_f64(), Some(2.0));
    let v = w.post(&path, json!({ "reference": "UTR-REL" })).await;
    let log: Value = serde_json::from_str(v["record"]["values"]["log"].as_str().unwrap()).unwrap();
    let did: Vec<&str> = log
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["action"].as_str().unwrap())
        .collect();
    assert_eq!(did, ["approved", "failed", "to pay again", "paid"]);

    let path = format!("/withdrawals/{withdrawal}/settle");
    w.post(&path, json!({ "outcome": "failed", "note": "Wrong UPI" }))
        .await;
    let v = w.post(&path, json!({ "outcome": "processing" })).await;
    assert_eq!(v["record"]["values"]["attempts"].as_f64(), Some(2.0));
    assert_eq!(v["record"]["values"]["failureReason"], Value::Null);
    let paid = json!({ "outcome": "paid", "reference": "UTR-W" });
    let v = w.post(&path, paid).await;
    assert!(v["record"]["values"]["paidAt"].is_string());
    w.no(&path, json!({ "outcome": "processing" })).await;

    let transfer = w.seed("transfers", json!({ "recipient": "Chand", "category": "other", "amount": 10, "method": "upi", "upiId": "c@upi", "reason": "Parts", "status": "queued" })).await;
    let path = format!("/transfers/{transfer}/settle");
    for (body, tries) in [
        (json!({ "outcome": "processing" }), 1.0),
        (json!({ "outcome": "failed", "note": "Limit reached" }), 1.0),
        (json!({ "outcome": "processing" }), 2.0),
        (json!({ "outcome": "paid", "reference": "UTR-T" }), 2.0),
    ] {
        let v = w.post(&path, body).await;
        assert_eq!(v["record"]["values"]["attempts"].as_f64(), Some(tries));
    }
    let t = w.values("transfers", &transfer).await;
    assert!(t["paidAt"].is_string() && t["log"].as_str().unwrap().contains("sent again"));
    w.h.drop().await;
}

#[tokio::test]
async fn a_claim_is_answered_by_email_and_its_refund_starts_by_itself() {
    let w = world().await;
    let payment =
        json!({ "reference": "PAY-77", "customer": "Kiran", "total": 499, "status": "failed" });
    let payment = w.seed("payments", payment).await;
    let case = json!({ "customer": "Kiran", "customerEmail": "kiran@mail.in", "payment": payment, "amount": 499, "verification": "captured", "mode": "refundable", "status": "open" });
    let yes = w.seed("failed-payments", case.clone()).await;
    let no = w.seed("failed-payments", case.clone()).await;
    let dropped = w.seed("failed-payments", case).await;
    let approve = json!({ "decision": "approved" });
    let review = |id: &str| format!("/failed-payments/{id}/review");
    let v = w.post(&review(&yes), approve.clone()).await;
    let refund = w.rows("refunds").await.pop().unwrap();
    assert_eq!(refund.values["status"], "requested");
    assert_eq!(refund.values["paymentReference"], "PAY-77");
    assert_eq!(
        v["record"]["values"]["refundReference"],
        refund.values["reference"]
    );
    // Finished on the Refunds page, the case is finished too.
    let step = format!("/refunds/{}/step", refund.id);
    let done = json!({ "outcome": "refunded", "reference": "RF-1" });
    w.post(&step, done).await;
    let case = w.values("failed-payments", &yes).await;
    assert_eq!(case["status"], "refunded");
    let refuse = json!({ "decision": "rejected", "note": "The bank never took it" });
    w.post(&review(&no), refuse).await;
    w.post(&review(&dropped), approve).await;
    let refund = w.rows("refunds").await.pop().unwrap();
    let step = format!("/refunds/{}/step", refund.id);
    let drop = json!({ "outcome": "dropped", "note": "Paid back in cash" });
    w.post(&step, drop).await;
    let case = w.values("failed-payments", &dropped).await;
    assert_eq!(case["status"], "closed");
    let told = w.messages("claim-decided").await;
    assert_eq!(told.len(), 3);
    let record = json!(format!("failed-payments:{no}"));
    let letter = told.iter().find(|m| m["record"] == record).unwrap();
    let body = letter["body"].as_str().unwrap();
    assert!(body.contains("Note: The bank never took it"), "{body}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_refund_that_does_not_move_raises_an_alert_once() {
    let w = world().await;
    let rule = json!({ "name": "Stuck", "event": "refund-stuck", "channel": "email", "destination": "cfo@acme.com" });
    w.seed("alert-rules", rule).await;
    let old = json!({ "reference": "R-1", "kind": "order", "amount": 5, "status": "processing", "statusAt": "2026-01-01T00:00:00Z" });
    w.seed("refunds", old).await;
    let new = json!({ "reference": "R-2", "kind": "order", "amount": 5, "status": "requested" });
    w.seed("refunds", new).await;
    for queued in [1, 0] {
        let n = crate::alerts::stuck_refunds(&w.h.records, ORG).await;
        assert_eq!(n.unwrap(), queued);
    }
    let m = w.messages("refund-stuck").await;
    let body = m[0]["body"].as_str().unwrap();
    assert!(body.contains("R-1 to the customer"), "{body}");
    w.h.drop().await;
}

fn spend(what: &str, day: &str, amount: f64) -> Value {
    json!({ "description": what, "date": day, "category": "TRANSPORT", "paymentMethod": "CASH", "amount": amount })
}

#[tokio::test]
async fn the_ledger_is_searched_filtered_and_paged() {
    let w = world().await;
    let mut cab = spend("Cab to the client", "2026-12-01", 100.1);
    cab["relatedType"] = json!("CLIENT");
    cab["relatedTo"] = json!("Globex");
    cab["paidBy"] = json!("Dev");
    cab["vendor"] = json!("City cabs");
    let mut van = spend("Van", "2026-12-05", 200.2);
    van["relatedType"] = json!("CLIENT");
    van["relatedTo"] = json!("Globex");
    van["paymentMethod"] = json!("UPI");
    van["compensatedAmount"] = json!(200.2);
    let mut rent = spend("Office rent", "2026-11-05", 900.0);
    rent["category"] = json!("RENT");
    for row in [&cab, &van, &rent] {
        w.post("/ledger", row.clone()).await;
    }
    let of = async |query: &str| {
        let v = w.read(&format!("/ledger?{query}")).await;
        let names: Vec<String> = v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["values"]["description"].as_str().unwrap().to_owned())
            .collect();
        (names, v)
    };
    let (names, v) = of("").await;
    assert_eq!(names, ["Van", "Cab to the client", "Office rent"]);
    assert_eq!(v["total"], 3);
    assert_eq!(v["sums"]["amount"], 1200.3);
    assert_eq!(v["sums"]["pending"], 1000.1);
    for (query, found) in [
        ("q=city", "Cab to the client"),
        ("category=RENT", "Office rent"),
        ("paymentMethod=UPI&status=full", "Van"),
        (
            "relatedType=CLIENT&relatedTo=Globex&paidBy=Dev",
            "Cab to the client",
        ),
        ("from=2026-12-01&to=2026-12-03", "Cab to the client"),
    ] {
        assert_eq!(of(query).await.0, [found], "{query}");
    }
    assert_eq!(of("missingBill=yes").await.0.len(), 3);
    let (names, v) = of("sort=amount&dir=asc&page=2&pageSize=2").await;
    assert_eq!(names, ["Office rent"]);
    assert_eq!(v["page"], 2);
    let (_, none) = of("q=zzz").await;
    assert_eq!(none["sums"]["net"], 0.0);

    let names = w.read("/ledger/names").await;
    assert_eq!(
        names["related"][0],
        json!({ "type": "CLIENT", "name": "Globex", "count": 2, "net": 300.3 })
    );
    assert_eq!(names["vendors"], json!(["City cabs"]));
    assert_eq!(names["people"], json!(["Dev"]));

    let d = w
        .read("/ledger/dashboard?category=TRANSPORT&today=2026-12-19")
        .await;
    assert_eq!(d["dashboard"]["count"], 2);
    assert_eq!(d["dashboard"]["byRelatedTo"][0]["key"], "Globex");
    assert_eq!(d["dashboard"]["byPerson"][0]["key"], "Dev");
    let d = w.read("/ledger/dashboard?from=2026-12-01").await;
    assert_eq!(d["dashboard"]["count"], 2);

    let options = w.read("/expense-options").await;
    let methods = options["payment-method"].as_array().unwrap();
    let cash = methods.iter().find(|o| o["key"] == "CASH").unwrap();
    assert_eq!(cash["used"], 2);
    w.h.drop().await;
}

#[tokio::test]
async fn expenses_and_options_are_deleted_only_when_they_may_be() {
    let w = world().await;
    let add = async |who: &str, row: Value| {
        let (s, v) = w.ask(who, Method::POST, "/ledger", row).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["record"]["id"].as_str().unwrap().to_owned()
    };
    let theirs = add(&w.priya, spend("Hers", "2026-12-01", 5.0)).await;
    let own = add(&w.dev, spend("His", "2026-12-01", 5.0)).await;
    let mut back = spend("Paid back", "2026-12-01", 5.0);
    back["compensatedAmount"] = json!(5);
    let back = add(&w.dev, back).await;
    let gone = async |who: &str, id: &str, version: i64| {
        let path = format!("/ledger/{id}?version={version}");
        w.ask(who, Method::DELETE, &path, json!({})).await.0
    };
    assert_eq!(gone(&w.dev, &theirs, 1).await, StatusCode::FORBIDDEN);
    let s = gone(&w.dev, &back, 1).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(gone(&w.dev, &own, 9).await, StatusCode::CONFLICT);
    assert_eq!(gone(&w.dev, &own, 1).await, StatusCode::OK);
    assert_eq!(gone(&w.dev, &own, 1).await, StatusCode::NOT_FOUND);
    assert_eq!(gone(&w.priya, &back, 1).await, StatusCode::OK);

    let used = json!({ "label": "Transport", "kind": "category", "key": "TRANSPORT" });
    let used = w.seed("expense-options", used).await;
    let free = json!({ "label": "Cloud", "kind": "category", "key": "CLOUD" });
    let free = w.seed("expense-options", free).await;
    let remove = async |id: &str| {
        let path = format!("/m/expense-options/{id}");
        w.call(&w.priya, Method::DELETE, &path, Some(json!({})))
            .await
    };
    let (s, e) = remove(&used).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let why = e["error"].as_str().unwrap();
    assert!(why.starts_with("Used by 1 expense"), "{why}");
    assert!(remove(&free).await.0.is_success());
    w.h.drop().await;
}

#[tokio::test]
async fn claims_add_up_round_offs_are_filtered_and_scenarios_updated() {
    let w = world().await;
    for (status, amount, on) in [
        ("submitted", 10.1, Value::Null),
        ("submitted", 10.2, Value::Null),
        ("approved", 5.0, Value::Null),
        ("paid", 7.0, json!("2026-12-04")),
        ("paid", 8.0, json!("2026-11-04")),
        ("rejected", 9.0, Value::Null),
    ] {
        w.seed("expenses", json!({ "description": "x", "amount": amount, "category": "travel", "date": "2026-12-01", "status": status, "paidOn": on })).await;
    }
    let v = w.read("/expenses/summary?today=2026-12-19").await;
    assert_eq!(v["submitted"], json!({ "count": 2, "total": 20.3 }));
    assert_eq!(v["paidThisMonth"]["total"], 7.0);
    assert_eq!(v["rejected"]["count"], 1);

    for (id, method, status) in [("A-1", "upi", "success"), ("B-1", "card", "refunded")] {
        w.seed("payments", json!({ "reference": id, "customer": id, "method": method, "status": status, "total": 100, "roundOff": 0.4, "paidAt": "2026-12-01T10:00:00Z" })).await;
    }
    for (query, n) in [
        ("", 2),
        ("method=upi", 1),
        ("status=refunded", 1),
        ("q=b-1", 1),
        ("q=zzz", 0),
    ] {
        let v = w.read(&format!("/round-offs?{query}")).await;
        assert_eq!(v["count"], n, "{query}");
    }

    let row = json!({ "name": "Plan", "entries": [{ "unitPrice": 100 }] });
    let v = w.post("/profit-scenarios", row).await;
    let id = v["record"]["id"].as_str().unwrap();
    let path = format!("/profit-scenarios/{id}");
    let next = json!({ "name": "Plan B", "entries": [{ "unitPrice": 100 }, { "unitPrice": 50 }], "version": 1 });
    let (s, v) = w.put(&path, next.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["record"]["values"]["name"], "Plan B");
    assert_eq!(v["record"]["values"]["kind"], "multi");
    assert_eq!(w.put(&path, next).await.0, StatusCode::CONFLICT);
    let bad = json!({ "name": "", "entries": [], "version": 2 });
    let (s, _) = w.put(&path, bad).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.h.drop().await;
}

#[tokio::test]
async fn an_assistant_reads_and_moves_payroll_and_spend() {
    let w = world().await;
    let run = w.run(&[("asha", json!({}))]).await;
    let asha = ids(&w.read(&format!("/payroll/{run}")).await, &["asha"]);
    let mut mcp = w.h.mcp_as(ORG, "priya@acme.com", true).await;
    let with = |more: Value, args: Value| {
        let mut all = args.as_object().unwrap().clone();
        all.insert("org".into(), json!(ORG));
        all.extend(more.as_object().unwrap().clone());
        Value::Object(all)
    };
    let read = |args: Value| with(json!({}), args);
    let write = |args: Value| with(json!({ "reason": "Priya asked" }), args);
    let go = |args: Value| with(json!({ "reason": "Priya asked", "confirm": true }), args);
    let page = mcp
        .call("payroll_run_detail", read(json!({ "id": run })))
        .await
        .unwrap();
    assert_eq!(page["salaries"][0]["pay"]["net"], 900.05, "{page}");
    let release = json!({ "id": run, "payOn": today() });
    mcp.call("release_payroll", go(release)).await.unwrap();
    let pay = json!({ "id": run, "ids": asha, "outcome": "paid", "reference": "UTR-M" });
    let asked = mcp.call("update_salaries", write(pay.clone())).await;
    assert!(asked.is_err(), "needs a yes");
    let v = mcp.call("update_salaries", go(pay)).await.unwrap();
    assert_eq!(v["completed"], true);
    let whole = json!({ "id": run, "reference": "UTR-M" });
    assert!(mcp.call("mark_payroll_paid", go(whole)).await.is_err());

    let cab = spend("Cab", "2026-12-01", 12.5);
    let v = mcp.call("add_expense", write(cab)).await.unwrap();
    let id = v["record"]["id"].as_str().unwrap().to_owned();
    let page = mcp
        .call("ledger_expenses", read(json!({ "q": "cab" })))
        .await
        .unwrap();
    assert_eq!(page["sums"]["amount"], 12.5);
    let d = mcp
        .call("expense_dashboard", read(json!({})))
        .await
        .unwrap();
    assert_eq!(d["dashboard"]["count"], 1);
    let gone = json!({ "id": id, "version": 1 });
    mcp.call("delete_expense", go(gone)).await.unwrap();
    mcp.call("payments_due", read(json!({}))).await.unwrap();
    let day = json!({ "today": "2026-12-01" });
    mcp.call("expense_claim_totals", read(day)).await.unwrap();
    let plan = json!({ "name": "Plan", "entries": [{ "unitPrice": 100 }], "notes": "" });
    let v = mcp.call("save_profit_scenario", write(plan)).await;
    assert_eq!(v.unwrap()["record"]["values"]["name"], "Plan");
    w.h.drop().await;
}

#[tokio::test]
async fn booking_payments_and_refunds_reach_finance_once() {
    let w = world().await;
    let made = "bookings.payments.created";
    let row = |kind: &str, amount: f64, reference: &str| {
        json!({
            "kind": kind, "order": "o1", "bookingNumber": "BK-9", "customerName": "Meera", "email": "meera@mail.in",
            "method": "upi", "amount": amount, "reference": reference, "note": "",
        })
    };
    for _ in 0..2 {
        w.event(made, "a", row("payment", 300.1, "pay_1"), &[])
            .await;
    }
    let paid = w.rows("payments").await;
    assert_eq!(paid.len(), 1);
    assert_eq!(paid[0].values["gateway"], "Bookings");
    assert_eq!(paid[0].values["description"], "Booking BK-9");
    assert_eq!(paid[0].values["customerEmail"], "meera@mail.in");
    assert_eq!(paid[0].values["total"], 300.1);
    for _ in 0..2 {
        w.event(made, "r", row("refund", 100.1, "rfnd_1"), &[])
            .await;
    }
    let refunds = w.rows("refunds").await;
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0].values["kind"], "cancellation");
    assert_eq!(refunds[0].values["amount"], 100.1);
    let paid = w.rows("payments").await;
    assert_eq!(paid[0].values["refundedAmount"], 100.1);
    assert_eq!(paid[0].values["status"], "partially-refunded");
    w.h.drop().await;
}
