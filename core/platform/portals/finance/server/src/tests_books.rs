//! Money owed both ways, cost centres and budgets, recurring invoices, the company page and GST on invoices.

use crate::recurring;
use crate::rules::today;
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use portal_engine::calendar::add_days;
use serde_json::{Value, json};

const GSTIN: &str = "27AAPFU0939F1ZV";

fn line(description: &str, price: f64, tax: &str) -> Value {
    json!({ "description": description, "quantity": 1, "unitPrice": price, "tax": tax, "hsn": "998391" })
}

impl World {
    async fn spent_on(&self, more: Value) -> (StatusCode, Value) {
        let mut v = json!({
            "description": "Things", "date": "2026-12-05", "category": "OFFICE", "amount": 100, "vendor": "Acme",
            "paymentMethod": "CARD",
        });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.ask(&self.dev, Method::POST, "/ledger", v).await
    }

    async fn issued(&self, customer: &str, price: f64, issue: &str, due: &str) -> String {
        let v = self
            .post(
                "/invoices",
                json!({ "customer": customer, "lines": [line("Work", price, "")], "issueDate": issue, "dueDate": due }),
            )
            .await;
        let id = v["record"]["id"].as_str().unwrap().to_owned();
        self.post(&format!("/invoices/{id}/issue"), json!({})).await;
        id
    }
}

#[tokio::test]
async fn what_customers_owe_is_shown_by_how_late_it_is() {
    let w = world().await;
    w.issued("Asha Stores", 100.10, "2026-09-01", "2026-09-30")
        .await;
    w.issued("asha stores ", 50.0, "2026-10-01", "2026-12-01")
        .await;
    w.issued("Bela", 25.0, "2026-10-01", "2026-12-31").await;
    let v = w.read("/receivables?today=2026-12-24").await;
    assert_eq!(
        (&v["total"], &v["late"], &v["count"]),
        (&json!(175.1), &json!(150.1), &json!(3))
    );
    let ages: Vec<f64> = v["buckets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["amount"].as_f64().unwrap())
        .collect();
    assert_eq!(ages, [25.0, 50.0, 0.0, 100.1]);
    assert_eq!(v["customers"].as_array().unwrap().len(), 2);
    assert_eq!(v["customers"][0]["owed"], 150.1);
    assert_eq!(v["customers"][0]["daysLate"], 85);
    assert_eq!(v["invoices"][0]["age"], "over-60");
    w.h.drop().await;
}

#[tokio::test]
async fn a_bill_is_booked_once_and_marked_paid_by_hand() {
    let w = world().await;
    let bill = json!({ "dueDate": "2026-12-20", "reference": "B-1", "costCentre": "north office" });
    let (s, v) = w.spent_on(bill.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let r = &v["record"];
    assert_eq!(r["values"]["billStatus"], "unpaid");
    assert_eq!(r["values"]["costCentre"], "NORTH_OFFICE");
    assert_eq!(r["values"]["pendingCompensation"], 0.0);
    // The same bill typed again, whatever the case of its letters.
    let (s, v) = w
        .spent_on(json!({ "dueDate": "2026-12-20", "reference": "b-1", "vendor": "ACME" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["fields"]["reference"].is_string(), "{v}");
    for (more, field) in [
        (json!({ "dueDate": "2026-12-01" }), "dueDate"),
        (json!({ "dueDate": "2026-12-30", "vendor": "" }), "vendor"),
    ] {
        let (_, v) = w.spent_on(more).await;
        assert!(v["fields"][field].is_string(), "{v}");
    }
    w.spent_on(json!({ "dueDate": "2026-12-28", "reference": "B-2", "amount": 40 }))
        .await;
    w.spent_on(json!({ "costCentre": "" })).await;
    let id = r["id"].as_str().unwrap();
    // The supplier gives a part back; what is owed is less.
    w.post(
        &format!("/ledger/{id}/refunds"),
        json!({ "date": "2026-12-06", "amount": 30 }),
    )
    .await;
    let v = w.read("/bills?today=2026-12-24").await;
    assert_eq!(v["owed"], json!({ "count": 2, "amount": 110.0 }));
    assert_eq!(v["late"], json!({ "count": 1, "amount": 70.0 }));
    assert_eq!(v["soon"], json!({ "count": 1, "amount": 40.0 }));
    assert_eq!(v["open"][0]["id"], json!(id));

    let path = format!("/bills/{id}/paid");
    let (s, _) = w
        .ask(
            &w.dev,
            Method::POST,
            &path,
            json!({ "paidOn": "2026-12-24" }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.no(&path, json!({})).await;
    w.no(&path, json!({ "undo": true })).await;
    w.post(&path, json!({ "paidOn": "2026-12-24" })).await;
    w.no(&path, json!({ "paidOn": "2026-12-24" })).await;
    let v = w.read("/bills?today=2026-12-24").await;
    assert_eq!(v["owed"]["count"], 1);
    assert_eq!(v["paid"][0]["values"]["billPaidOn"], "2026-12-24");
    // Changing the words of a paid bill does not make it unpaid.
    let now = w.h.records.get(ORG, "ledger", id).await.unwrap().unwrap();
    let mut change = json!({
        "version": now.version, "description": "Chairs", "date": "2026-12-05", "category": "OFFICE", "amount": 100,
        "vendor": "Acme", "paymentMethod": "CARD", "reference": "B-1", "dueDate": "2026-12-20",
    });
    let (s, v) = w
        .ask(
            &w.priya,
            Method::PUT,
            &format!("/ledger/{id}"),
            change.clone(),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["record"]["values"]["billStatus"], "paid");
    w.post(&path, json!({ "undo": true })).await;
    assert_eq!(w.values("ledger", id).await["billStatus"], "unpaid");
    // Without a due day it is a plain expense again.
    change["version"] = json!(now.version + 2);
    change["dueDate"] = json!("");
    let (s, v) = w
        .ask(&w.priya, Method::PUT, &format!("/ledger/{id}"), change)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    w.no(&path, json!({ "paidOn": "2026-12-24" })).await;
    w.h.drop().await;
}

#[tokio::test]
async fn a_budget_is_held_against_the_books() {
    let w = world().await;
    w.seed(
        "expense-options",
        json!({ "kind": "cost-centre", "key": "NORTH", "label": "North office", "active": true }),
    )
    .await;
    for b in [
        json!({ "name": "Q4", "costCentre": "NORTH", "period": "quarterly", "amount": 1000, "startDate": "2026-10-01", "endDate": "2026-12-31", "status": "active" }),
        json!({ "name": "All", "period": "monthly", "amount": 50, "status": "active" }),
        json!({ "name": "Year", "costCentre": "south", "period": "yearly", "amount": 1200, "status": "active" }),
        json!({ "name": "Old", "period": "monthly", "amount": 9, "status": "closed" }),
        json!({ "name": "Past", "period": "monthly", "amount": 9, "endDate": "2026-11-30", "status": "active" }),
    ] {
        w.seed("budgets", b).await;
    }
    w.spent_on(json!({ "costCentre": "north", "amount": 400 }))
        .await;
    w.spent_on(json!({ "amount": 20 })).await;
    w.spent_on(json!({ "amount": 7, "date": "2026-11-30" }))
        .await;
    w.seed("expenses", json!({ "description": "Taxi", "submittedBy": "dev@acme.in", "category": "travel", "amount": 90, "approvedAmount": 60, "date": "2026-12-02", "status": "approved" })).await;
    w.seed("payroll", json!({ "month": "2026-12", "payOn": "2026-12-20", "gross": 500, "employer": 25.5, "status": "released" })).await;
    let v = w.read("/budget-report?month=2026-12").await;
    assert_eq!(
        v["rows"],
        json!([
            { "key": "NORTH", "label": "North office", "budget": 333.34, "actual": 400.0, "left": -66.66, "usedPct": 120.0 },
            { "key": "SOUTH", "label": "SOUTH", "budget": 100.0, "actual": 0.0, "left": 100.0, "usedPct": 0.0 },
            { "key": "", "label": "", "budget": 50.0, "actual": 605.5, "left": -555.5, "usedPct": 1211.0 },
        ])
    );
    assert_eq!(v["total"]["budget"], 483.34);
    let (s, _) = w
        .ask(
            &w.dev,
            Method::GET,
            "/budget-report?month=soon",
            Value::Null,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(w.read("/budget-report").await["month"], today()[..7]);
    // A cost centre that is used stays.
    let options = w.read("/expense-options").await;
    assert_eq!(options["cost-centre"][0]["used"], 1);
    let list = w.read("/ledger?costCentre=NORTH").await;
    assert_eq!(list["total"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn the_company_page_adds_the_books_up() {
    let w = world().await;
    w.issued("Asha", 1000.0, "2026-12-01", "2026-12-31").await;
    let v = w
        .post(
            "/invoices",
            json!({ "customer": "Draft", "lines": [line("Work", 5.0, "")] }),
        )
        .await;
    assert_eq!(v["record"]["values"]["status"], "draft");
    w.seed("payments", json!({ "reference": "P1", "customer": "Asha", "total": 800, "status": "partially-refunded", "paidAt": "2026-12-03T10:00:00Z", "method": "upi" })).await;
    w.seed("payments", json!({ "reference": "P2", "customer": "Asha", "total": 9, "status": "failed", "paidAt": "2026-12-03T10:00:00Z", "method": "upi" })).await;
    w.seed("refunds", json!({ "reference": "R1", "customer": "Asha", "amount": 100, "status": "refunded", "refundedAt": "2026-12-04T10:00:00Z" })).await;
    w.spent_on(json!({ "amount": 200, "date": "2026-11-20" }))
        .await;
    w.spent_on(json!({ "amount": 150, "dueDate": "2026-12-28", "reference": "B9" }))
        .await;
    let v = w.read("/company?from=2026-11-01&to=2026-12-31").await;
    for (key, want) in [
        ("billed", 1000.0),
        ("received", 700.0),
        ("spent", 350.0),
        ("profit", 350.0),
        ("marginPct", 50.0),
        ("owedToUs", 1000.0),
        ("billsToPay", 150.0),
    ] {
        assert_eq!(v[key], want, "{key}");
    }
    assert_eq!(v["months"][0]["profit"], -200.0);
    assert_eq!(v["months"][1]["profit"], 550.0);
    assert_eq!(
        v["costs"][0],
        json!({ "key": "OFFICE", "label": "Office", "amount": 350.0, "sharePct": 100.0 })
    );
    let (s, _) = w
        .ask(
            &w.dev,
            Method::GET,
            "/company?from=2027-01-01&to=2026-01-01",
            Value::Null,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(w.read("/company").await["to"], today());
    w.h.drop().await;
}

#[tokio::test]
async fn a_recurring_invoice_makes_each_draft_once() {
    let w = world().await;
    let start = today();
    let plan = |every: &str, start: &str, end: &str| {
        json!({
            "every": every, "startDate": start, "endDate": end,
            "invoice": { "customer": "Asha", "lines": [line("Support for {month}", 100.0, "")], "issueDate": start },
        })
    };
    let v = w
        .post("/recurring", plan("weekly", &start, &add_days(&start, 60)))
        .await;
    let id = v["plan"]["id"].as_str().unwrap().to_owned();
    assert_eq!(v["plan"]["amount"], 100.0);
    let records = &w.h.records;
    for _ in 0..2 {
        recurring::sweep(records, ORG, &start).await.unwrap();
    }
    let rows = w.rows("invoices").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].values["status"], "draft");
    assert_eq!(rows[0].values["issueDate"], Value::Null);
    assert!(
        !rows[0].values["items"]
            .as_str()
            .unwrap()
            .contains("{month}")
    );

    // The next one by hand, before its day, once however often it is pressed.
    let next = add_days(&start, 7);
    let run = format!("/recurring/{id}/run");
    let v = w.post(&run, json!({ "next": next })).await;
    assert_eq!(v["plan"]["next"], json!(add_days(&start, 14)));
    w.no(&run, json!({ "next": next })).await;
    assert_eq!(w.rows("invoices").await.len(), 2);

    // The server was down for two weeks: both runs are made up for, dated apart.
    recurring::sweep(records, ORG, &add_days(&start, 21))
        .await
        .unwrap();
    assert_eq!(w.rows("invoices").await.len(), 4);
    // A draft somebody deleted does not come back when its step is done again.
    let last = w.read("/recurring").await["plans"][0]["lastDraft"]
        .as_str()
        .unwrap()
        .to_owned();
    let by = portal_engine::records::Actor::person("priya@acme.in");
    records
        .set_deleted(ORG, "invoices", &last, true, None, &by)
        .await
        .unwrap();
    let back = mongodb::bson::doc! { "$set": { "n": 3_i64, "next": add_days(&start, 21) } };
    records
        .db
        .collection::<mongodb::bson::Document>("_recurring_invoices")
        .update_one(mongodb::bson::doc! { "_id": &id }, back)
        .await
        .unwrap();
    recurring::sweep(records, ORG, &add_days(&start, 21))
        .await
        .unwrap();
    assert_eq!(w.rows("invoices").await.len(), 3);

    // Paused: nothing comes; what was missed is skipped.
    let state = format!("/recurring/{id}/state");
    w.post(&state, json!({ "status": "paused" })).await;
    w.no(&run, json!({ "next": add_days(&start, 28) })).await;
    recurring::sweep(records, ORG, &add_days(&start, 40))
        .await
        .unwrap();
    assert_eq!(w.rows("invoices").await.len(), 3);
    w.no(&state, json!({ "status": "later" })).await;
    w.post(&state, json!({ "status": "active" })).await;
    // After its last day the plan ends.
    recurring::sweep(records, ORG, &add_days(&start, 90))
        .await
        .unwrap();
    let v = w.read("/recurring").await;
    assert_eq!(v["plans"][0]["status"], "ended");
    assert_eq!(w.rows("invoices").await.len(), 8);
    w.no(&state, json!({ "status": "active" })).await;
    w.no(&format!("/recurring/{id}"), plan("weekly", &start, ""))
        .await;

    // What is wrong with a plan or its invoice is said field by field.
    let e = w.no("/recurring", json!({ "endDate": "x" })).await;
    for field in ["every", "startDate", "endDate", "customer", "items"] {
        assert!(e["fields"][field].is_string(), "{field}: {e}");
    }
    w.no("/recurring", plan("monthly", "2020-01-01", "")).await;
    let v = w.post("/recurring", plan("monthly", &start, "")).await;
    let id = v["plan"]["id"].as_str().unwrap();
    let later = add_days(&start, 3);
    let v = w
        .post(&format!("/recurring/{id}"), plan("monthly", &later, ""))
        .await;
    assert_eq!(v["plan"]["next"], json!(later));
    let (s, _) = w
        .ask(&w.priya, Method::POST, "/recurring/none/run", json!({}))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn a_plan_that_cannot_bill_says_why_and_waits() {
    let w = world().await;
    let settings =
        json!({ "gstRegistered": true, "gstin": GSTIN, "gstPct": 18, "taxKind": "gst-in" });
    w.put("/settings", settings).await;
    let start = today();
    w.post(
        "/recurring",
        json!({ "every": "yearly", "startDate": start, "invoice": { "customer": "Asha", "lines": [line("Rent", 10.0, "standard")] } }),
    )
    .await;
    // The tax the line used is gone since.
    w.put("/settings", json!({ "gstRegistered": false })).await;
    recurring::sweep(&w.h.records, ORG, &start).await.unwrap();
    let v = w.read("/recurring").await;
    assert_ne!(v["plans"][0]["error"], "");
    assert_eq!(v["plans"][0]["next"], json!(start));
    assert!(w.rows("invoices").await.is_empty());
    w.put("/settings", json!({ "gstRegistered": true })).await;
    w.h.run_schedules().await;
    assert_eq!(w.rows("invoices").await.len(), 1);
    assert_eq!(w.read("/recurring").await["plans"][0]["error"], "");
    w.h.drop().await;
}

#[tokio::test]
async fn gst_follows_the_place_of_supply() {
    let w = world().await;
    let (s, v) = w
        .put(
            "/settings",
            json!({ "gstRegistered": true, "gstin": GSTIN, "gstPct": 18, "taxKind": "gst-in" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let v = w.read("/doc-settings").await;
    assert_eq!(v["gstStates"].as_array().unwrap().len(), 38);
    let bill = |place: &str, number: &str| json!({ "customer": "Asha", "customerTaxId": number, "placeOfSupply": place, "lines": [line("Design", 100.0, "standard")] });
    let taxes = |v: &Value| -> Vec<(String, f64)> {
        let t = v["record"]["values"]["taxBreakdown"].as_str().unwrap();
        let t: Vec<Value> = serde_json::from_str(t).unwrap();
        t.iter()
            .map(|t| {
                (
                    t["name"].as_str().unwrap().to_owned(),
                    t["amount"].as_f64().unwrap(),
                )
            })
            .collect()
    };
    let same = w.post("/invoices", bill("", GSTIN)).await;
    assert_eq!(
        taxes(&same),
        [("CGST".to_owned(), 9.0), ("SGST".to_owned(), 9.0)]
    );
    let other = w.post("/invoices", bill("29", GSTIN)).await;
    assert_eq!(taxes(&other), [("IGST".to_owned(), 18.0)]);
    let id = other["record"]["id"].as_str().unwrap();
    let v = w.read(&format!("/invoices/{id}")).await;
    assert_eq!(v["paper"]["placeOfSupply"], "29 Karnataka");
    assert_eq!(v["paper"]["lines"][0]["hsn"], "998391");
    let e = w.no("/invoices", bill("55", "")).await;
    assert!(e["fields"]["placeOfSupply"].is_string());
    let mut odd = bill("29", "");
    odd["lines"][0]["hsn"] = json!("12");
    let e = w.no("/invoices", odd).await;
    assert!(e["fields"]["items.0.hsn"].is_string(), "{e}");
    w.h.drop().await;
}
