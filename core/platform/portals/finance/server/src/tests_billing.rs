//! Invoices, payments, refunds, notices, the public pages, the change history and the MCP tools end to end.

use crate::rules::today;
use crate::tests::{ORG, World, world};
use axum::body::{Body, to_bytes};
use axum::http::{Method, StatusCode};
use portal_engine::calendar::add_days;
use portal_engine::events::Envelope;
use portal_engine::testing::said;
use serde_json::{Map, Value, json};

const OK: StatusCode = StatusCode::OK;
const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

impl World {
    pub(crate) async fn ask(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let body = (method != Method::GET).then_some(body);
        self.call(who, method, &format!("/finance{path}"), body)
            .await
    }

    pub(crate) async fn post(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.ask(&self.priya, Method::POST, path, body).await;
        assert!(s.is_success(), "{path}: {s} {v}");
        v
    }

    pub(crate) async fn no(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.ask(&self.priya, Method::POST, path, body).await;
        assert_eq!(s, BAD, "{path}: {v}");
        v
    }

    pub(crate) async fn put(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.ask(&self.priya, Method::PUT, path, body).await
    }

    pub(crate) async fn read(&self, path: &str) -> Value {
        let (s, v) = self.ask(&self.dev, Method::GET, path, Value::Null).await;
        assert_eq!(s, OK, "{path}: {v}");
        v
    }

    /// A draft of two lines: 2 x 500 with 10% off and 250.50, taxed at 18%: 1150.50 + 207.09 = 1357.59.
    async fn draft(&self) -> String {
        let v = self.post("/invoices", bill("Asha Stores")).await;
        assert_eq!(v["record"]["values"]["amount"], 1357.59);
        v["record"]["id"].as_str().unwrap().to_owned()
    }

    async fn tax_on(&self) {
        let (s, v) = self
            .put(
                "/settings",
                json!({ "taxName": "VAT", "gstRegistered": true, "gstin": "gb123456789", "gstPct": 18 }),
            )
            .await;
        assert_eq!(s, OK, "{v}");
    }

    pub(crate) async fn messages(&self, event: &str) -> Vec<Map<String, Value>> {
        let key = Map::from_iter([("event".to_owned(), json!(event))]);
        let all = self.h.records.all(ORG, "alert-messages", &key).await;
        all.unwrap().into_iter().map(|r| r.values).collect()
    }

    async fn file(&self, path: &str) -> (StatusCode, Vec<u8>) {
        let path = format!("/api/o/{ORG}/finance{path}");
        let who = Some(self.dev.as_str());
        let r = self
            .h
            .raw(Method::GET, &path, Body::empty(), None, who)
            .await;
        let status = r.status();
        let bytes = to_bytes(r.into_body(), 10_000_000).await.unwrap();
        (status, bytes.to_vec())
    }

    /// Opens the link in an email's text.
    async fn page(&self, body: &str) -> (StatusCode, Value) {
        let token = body.split("/s/").nth(1).unwrap();
        let token = token.split_whitespace().next().unwrap();
        self.h.get(&format!("/api/t/{token}")).await
    }
}

fn bill(customer: &str) -> Value {
    json!({ "customer": customer, "customerEmail": "asha@stores.com", "lines": [
        { "description": "Work", "unit": "hour", "quantity": 2, "unitPrice": 500, "discountPct": 10, "tax": "standard" },
        { "description": "Report", "quantity": 1, "unitPrice": 250.5, "tax": "standard" },
    ] })
}

#[tokio::test]
async fn an_invoice_goes_from_draft_to_paid() {
    let w = world().await;
    w.tax_on().await;
    let bad = w
        .no(
            "/invoices",
            json!({ "customerEmail": "x", "dueDate": "2026-01-01", "issueDate": "2026-02-01", "paymentUrl": "ftp://x", "lines": [] }),
        )
        .await;
    for key in [
        "customer",
        "customerEmail",
        "dueDate",
        "paymentUrl",
        "items",
    ] {
        assert!(bad["fields"][key].is_string(), "{key}: {bad}");
    }
    let id = w.draft().await;
    let path = format!("/invoices/{id}");
    let edit = |version: i64| json!({ "version": version, "invoice": bill("Asha Stores Ltd") });
    let (s, v) = w.ask(&w.dev, Method::PUT, &path, edit(1)).await;
    assert_eq!((s, &v["record"]["version"]), (OK, &json!(2)));
    assert_eq!(w.put(&path, edit(1)).await.0, StatusCode::CONFLICT);
    // A member prepares; only an admin issues.
    let issue = format!("{path}/issue");
    let (s, _) = w.ask(&w.dev, Method::POST, &issue, json!({})).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.no(&format!("{path}/send"), json!({})).await;
    let cancel = format!("{path}/cancel");
    w.no(&cancel, json!({ "reason": "A draft" })).await;
    w.no(&issue, json!({ "issueDate": "soon" })).await;
    let v = w.post(&issue, json!({ "issueDate": "2026-12-19" })).await;
    let i = &v["record"]["values"];
    assert_eq!(i["number"], "INV/2627/0001");
    assert_eq!(
        (&i["status"], &i["dueDate"]),
        (&json!("sent"), &json!("2027-01-03"))
    );
    // Issued: frozen on every way in.
    w.no(&issue, json!({})).await;
    assert_eq!(w.put(&path, edit(3)).await.0, BAD);
    let generic = format!("/m/invoices/{id}");
    let mut values = w.values("invoices", &id).await;
    values.insert("status".into(), json!("paid"));
    let body = Some(json!({ "version": 3, "values": values }));
    assert_eq!(w.call(&w.priya, Method::PUT, &generic, body).await.0, BAD);
    let gone = format!("{generic}?version=3");
    assert_eq!(w.call(&w.priya, Method::DELETE, &gone, None).await.0, BAD);
    // What the business was called that day stays on it.
    let body = json!({ "settings": { "businessName": "New Name" }, "version": 0 });
    assert_eq!(w.put("/doc-settings", body).await.0, OK);
    let d = w.read(&path).await;
    assert_eq!(d["paper"]["from"]["name"], "Acme");
    assert_eq!(d["paper"]["from"]["taxNumber"], "GB123456789");
    // Money: part of it, the same request again, too much, the rest.
    let pays = format!("{path}/payments");
    let part = json!({ "requestId": "r1", "amount": 357.59, "method": "upi", "paidOn": today(), "reference": "UTR9", "receipt": true });
    let v = w.post(&pays, part.clone()).await;
    assert_eq!(v["record"]["values"]["status"], "partially-paid");
    assert_eq!(v["record"]["values"]["balanceDue"], 1000.0);
    assert_eq!(v["payment"]["values"]["reference"], "PAY-0001");
    let again = w.post(&pays, part).await;
    assert_eq!(again["payment"]["id"], v["payment"]["id"]);
    assert_eq!(again["record"]["values"]["amountPaid"], 357.59);
    assert_eq!(w.messages("receipt").await.len(), 1);
    let e = w
        .no(
            &pays,
            json!({ "requestId": "r2", "amount": 1000.01, "paidOn": "2099-01-01" }),
        )
        .await;
    assert!(e["fields"]["amount"].is_string() && e["fields"]["paidOn"].is_string());
    w.no(
        &pays,
        json!({ "requestId": "r2", "amount": 0, "paidOn": today() }),
    )
    .await;
    w.no(&pays, json!({ "amount": 1 })).await;
    w.no(&cancel, json!({ "reason": "Changed my mind" })).await;
    let v = w
        .post(
            &pays,
            json!({ "requestId": "r3", "amount": 1000, "paidOn": today() }),
        )
        .await;
    assert_eq!(v["record"]["values"]["status"], "paid");
    assert_eq!(v["record"]["values"]["paidOn"], json!(today()));
    w.no(
        &pays,
        json!({ "requestId": "r4", "amount": 1, "paidOn": today() }),
    )
    .await;
    w.no(&format!("{path}/remind"), json!({})).await;
    // Taking a payment off opens it again, and the payment is offered for it, the same customer's first.
    let payment = v["payment"]["id"].as_str().unwrap();
    let off = format!("{path}/matches/{payment}");
    let (s, v) = w.ask(&w.priya, Method::DELETE, &off, json!({})).await;
    assert_eq!(
        (s, &v["record"]["values"]["status"]),
        (OK, &json!("partially-paid"))
    );
    let (s, _) = w.ask(&w.priya, Method::DELETE, &off, json!({})).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.seed(
        "payments",
        json!({ "reference": "P9", "customer": "Someone", "total": 5, "status": "success" }),
    )
    .await;
    let list = w.read(&pays).await;
    assert_eq!(list["payments"][0]["id"], payment);
    assert_eq!(list["payments"][0]["free"], 1000.0);
    assert_eq!(list["payments"][1]["sameCustomer"], false);
    let matches = format!("{path}/matches");
    w.no(&matches, json!({ "payment": payment, "amount": 1000.5 }))
        .await;
    let v = w.post(&matches, json!({ "payment": payment })).await;
    assert_eq!(v["record"]["values"]["status"], "paid");
    let copy = w.post(&format!("{path}/copy"), json!({})).await;
    let c = &copy["record"]["values"];
    assert_eq!(
        (&c["status"], &c["number"]),
        (&json!("draft"), &Value::Null)
    );
    // Another one: nothing is left of that payment for it, and it can be cancelled once.
    let other = format!("/invoices/{}", w.draft().await);
    w.post(&format!("{other}/issue"), json!({})).await;
    let e = w
        .no(&format!("{other}/matches"), json!({ "payment": payment }))
        .await;
    assert!(e["fields"]["payment"].is_string());
    let why = json!({ "reason": "Sent twice" });
    let v = w.post(&format!("{other}/cancel"), why.clone()).await;
    assert_eq!(v["record"]["values"]["status"], "cancelled");
    w.no(&format!("{other}/cancel"), why).await;
    w.h.drop().await;
}

#[tokio::test]
async fn numbers_have_no_gaps_when_many_issue_at_once() {
    let w = world().await;
    w.tax_on().await;
    let mut ids = Vec::new();
    for _ in 0..8 {
        ids.push(w.draft().await);
    }
    // Every draft is issued twice at the same moment.
    let done = futures::future::join_all(ids.iter().chain(&ids).map(|id| {
        let (w, path) = (&w, format!("/invoices/{id}/issue"));
        async move {
            let day = json!({ "issueDate": "2026-12-01" });
            w.ask(&w.priya, Method::POST, &path, day).await.0
        }
    }))
    .await;
    assert_eq!(done.iter().filter(|s| **s == OK).count(), 8, "{done:?}");
    let mut numbers = Vec::new();
    for id in &ids {
        let v = w.values("invoices", id).await;
        numbers.push(v["number"].as_str().unwrap().to_owned());
    }
    numbers.sort();
    let want: Vec<String> = (1..=8).map(|n| format!("INV/2627/{n:04}")).collect();
    assert_eq!(numbers, want);
    // The same payment sent many times at once is recorded once.
    let path = format!("/invoices/{}/payments", ids[0]);
    let body = json!({ "requestId": "same", "amount": 100, "paidOn": today() });
    let all = futures::future::join_all((0..5).map(|_| w.post(&path, body.clone()))).await;
    assert!(
        all.iter()
            .all(|v| v["payment"]["id"] == all[0]["payment"]["id"])
    );
    assert_eq!(w.values("invoices", &ids[0]).await["amountPaid"], 100.0);
    w.h.drop().await;
}

#[tokio::test]
async fn outside_writes_make_drafts_only() {
    let w = world().await;
    let make = |v: Value| {
        w.call(
            &w.dev,
            Method::POST,
            "/m/invoices",
            Some(json!({ "values": v })),
        )
    };
    let (s, v) = make(json!({ "customer": "Ravi", "amount": 1180, "gstRate": 18, "number": "X1", "amountPaid": 5 })).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["values"]["number"], Value::Null);
    assert_eq!(
        (&v["values"]["tax"], &v["values"]["subtotal"]),
        (&json!(180.0), &json!(1000.0))
    );
    let (s, _) = make(json!({ "customer": "Ravi", "amount": 10, "status": "paid" })).await;
    assert_eq!(s, BAD);
    let (s, v) = make(json!({ "customer": "Ravi", "amount": 10.005 })).await;
    assert_eq!((s, v["fields"]["amount"].is_string()), (BAD, true));
    // A won deal makes the draft; told again later, it leaves what people wrote alone.
    for amount in [5000, 9000] {
        let data = json!({ "id": "d1", "title": "Big deal", "changed": ["stage"], "source": null,
            "values": { "stage": "won", "value": amount, "company": "Acme Buyer" } });
        let ev = Envelope::new("crm.deals.updated", "crm", ORG, "asha@acme.com", 0, data);
        w.h.send(ev).await;
    }
    let key = Map::from_iter([("customer".to_owned(), json!("Acme Buyer"))]);
    let made = w.h.records.all(ORG, "invoices", &key).await.unwrap();
    assert_eq!((made.len(), &made[0].values["amount"]), (1, &json!(5000.0)));
    // Older invoices get their lines and balance, once.
    let old = w
        .seed(
            "invoices",
            json!({ "customer": "Old", "amount": 100, "status": "sent" }),
        )
        .await;
    assert_eq!(crate::invoices::migrate(&w.h.records).await.unwrap(), 1);
    assert_eq!(crate::invoices::migrate(&w.h.records).await.unwrap(), 0);
    let v = w.values("invoices", &old).await;
    assert_eq!(
        (&v["balanceDue"], v["items"].is_string()),
        (&json!(100.0), true)
    );
    w.h.drop().await;
}

#[tokio::test]
async fn invoices_are_emailed_opened_and_reminded() {
    let w = world().await;
    w.tax_on().await;
    let path = format!("/invoices/{}", w.draft().await);
    let go = json!({ "send": true, "message": "Thank you for your order." });
    w.post(&format!("{path}/issue"), go).await;
    let sent = w.messages("invoice-sent").await;
    assert_eq!(sent.len(), 1);
    let body = sent[0]["body"].as_str().unwrap();
    assert!(
        body.contains("Thank you for your order.") && body.contains("₹1,357.59"),
        "{body}"
    );
    // Pressed again at once, it does not go out twice.
    let send = format!("{path}/send");
    w.post(&send, json!({})).await;
    assert_eq!(w.messages("invoice-sent").await.len(), 1);
    w.no(&send, json!({ "to": "nobody" })).await;
    w.no(&send, json!({ "message": "x".repeat(2001) })).await;
    let (s, page) = w.page(body).await;
    assert_eq!(s, OK, "{page}");
    assert!(
        page.to_string().contains("JVBERi0xLjQ"),
        "a PDF comes with it"
    );
    let (s, pdf) = w.file(&format!("{path}/pdf")).await;
    assert!(s == OK && pdf.starts_with(b"%PDF-1.4"));
    // A link made by hand works until it is stopped.
    let made = w.post(&format!("{path}/links"), json!({})).await;
    let url = made["link"]["url"].as_str().unwrap().to_owned();
    assert_eq!(w.page(&url).await.0, OK);
    for (link, want) in [
        (made["link"]["id"].as_str().unwrap(), OK),
        ("none", StatusCode::NOT_FOUND),
    ] {
        let stop = format!("{path}/links/{link}");
        assert_eq!(
            w.ask(&w.priya, Method::DELETE, &stop, json!({})).await.0,
            want
        );
    }
    assert!(!w.page(&url).await.0.is_success());
    // Reminders by hand, not twice in a row.
    w.post(&format!("{path}/remind"), json!({})).await;
    w.no(&format!("{path}/remind"), json!({})).await;
    // On their days, once: this one fell due yesterday.
    let late = w.draft().await;
    let mut edit = bill("Late Payer");
    edit["issueDate"] = json!(add_days(&today(), -20));
    edit["dueDate"] = json!(add_days(&today(), -1));
    let body = json!({ "version": 1, "invoice": edit });
    assert_eq!(w.put(&format!("/invoices/{late}"), body).await.0, OK);
    w.post(&format!("/invoices/{late}/issue"), json!({})).await;
    let set = json!({ "settings": { "remindersOn": true, "reminderDays": [1, 7] }, "version": 0 });
    assert_eq!(w.put("/doc-settings", set).await.0, OK);
    for _ in 0..2 {
        crate::invoices::sweep(&w.h.records, ORG).await.unwrap();
    }
    w.h.run_schedules().await;
    assert_eq!(w.values("invoices", &late).await["status"], "overdue");
    let all = w.messages("invoice-reminder").await;
    let overdue = all
        .iter()
        .filter(|m| m["subject"].as_str().unwrap().contains("overdue"));
    assert_eq!(overdue.count(), 1);
    let d = w.read(&path).await;
    assert_eq!(d["messages"].as_array().unwrap().len(), 2);
    let links = d["links"].as_array().unwrap();
    let active = links.iter().filter(|l| l["status"] == "active");
    assert_eq!(active.count(), 2, "the email's and the reminder's");
    w.h.drop().await;
}

#[tokio::test]
async fn document_settings_are_checked_versioned_and_previewed() {
    let w = world().await;
    let got = w.read("/doc-settings").await;
    assert_eq!(
        (&got["version"], &got["business"]),
        (&json!(0), &json!("Acme"))
    );
    let body = |settings: Value| json!({ "settings": settings, "version": 0 });
    let path = "/doc-settings";
    let (s, _) = w.ask(&w.dev, Method::PUT, path, body(json!({}))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w.put(path, body(json!({ "supportEmail": "x" }))).await;
    assert_eq!((s, v["fields"]["supportEmail"].is_string()), (BAD, true));
    let good = json!({ "businessName": "Acme Ltd", "invoicePrefix": "AC", "yearStartMonth": 0,
        "taxRates": [{ "name": "State and city", "pct": 8, "parts": [{ "name": "State", "pct": 5 }, { "name": "City", "pct": 3 }] }] });
    let (s, v) = w.put(path, body(good.clone())).await;
    assert_eq!((s, &v["nextNumber"]), (OK, &json!("AC-0001")));
    assert!(!v["rates"][0]["id"].as_str().unwrap().is_empty());
    assert_eq!(
        w.put(path, body(good.clone())).await.0,
        StatusCode::CONFLICT
    );
    for kind in ["invoice", "receipt", "payout-partner"] {
        let p = json!({ "kind": kind, "settings": good });
        let v = w.post("/doc-settings/preview", p).await;
        assert_eq!(v["paper"]["from"]["name"], "Acme Ltd", "{kind}");
    }
    let poster = json!({ "kind": "poster", "settings": {} });
    let (s, _) = w
        .ask(&w.dev, Method::POST, "/doc-settings/preview", poster)
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let typed = json!({ "lines": [{ "description": "A", "quantity": 1, "unitPrice": 10 }] });
    assert_eq!(w.post("/invoices/preview", typed).await["total"], 10.0);
    let h = w.read("/history?area=settings").await;
    assert_eq!(h["items"][0]["moduleName"], "Invoice settings");
    w.h.drop().await;
}

#[tokio::test]
async fn refunds_move_step_by_step_and_tell_the_customer() {
    let w = world().await;
    let p = w
        .seed(
            "payments",
            json!({ "reference": "PAY-X", "customer": "Asha", "customerEmail": "asha@x.co", "total": 100, "status": "success",
                "paidAt": "2026-12-01T10:00:00Z", "bankReference": "UTR77", "method": "upi" }),
        )
        .await;
    let ask = format!("/payments/{p}/refund");
    let body = |id: &str, amount: f64| json!({ "requestId": id, "amount": amount, "note": "Item was broken" });
    let first = w.post(&ask, body("a", 30.0)).await;
    let again = w.post(&ask, body("a", 30.0)).await;
    assert_eq!(first["refund"]["id"], again["refund"]["id"]);
    assert_eq!(again["payment"]["values"]["refundedAmount"], 30.0);
    let e = w
        .no(
            &ask,
            json!({ "amount": 70.01, "note": "Item was broken", "mode": "x", "kind": "y" }),
        )
        .await;
    for key in ["amount", "mode", "kind"] {
        assert!(e["fields"][key].is_string(), "{key}");
    }
    let step = format!("/refunds/{}/step", first["refund"]["id"].as_str().unwrap());
    let sent = json!({ "outcome": "processing", "reference": "GW1" });
    let (s, _) = w.ask(&w.dev, Method::POST, &step, sent.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.post(&step, sent).await;
    w.no(&step, json!({ "outcome": "failed" })).await;
    w.post(
        &step,
        json!({ "outcome": "failed", "note": "Bank said no" }),
    )
    .await;
    let v = w
        .post(
            &step,
            json!({ "outcome": "processing", "reference": "GW2" }),
        )
        .await;
    assert_eq!(v["record"]["values"]["attempts"], 2.0);
    w.post(&step, json!({ "outcome": "refunded" })).await;
    w.no(&step, json!({ "outcome": "refunded" })).await;
    assert_eq!(w.messages("refund-done").await.len(), 1);
    // A dropped refund gives its amount back.
    let second = w.post(&ask, body("b", 70.0)).await;
    assert_eq!(second["payment"]["values"]["status"], "refunded");
    let step = format!("/refunds/{}/step", second["refund"]["id"].as_str().unwrap());
    w.post(
        &step,
        json!({ "outcome": "dropped", "note": "Customer kept it" }),
    )
    .await;
    let v = w.values("payments", &p).await;
    assert_eq!(
        (&v["refundedAmount"], &v["status"]),
        (&json!(30.0), &json!("partially-refunded"))
    );
    // Its page and the search.
    let d = w.read(&format!("/payments/{p}")).await;
    assert_eq!(
        (&d["free"], d["refunds"].as_array().unwrap().len()),
        (&json!(70.0), 2)
    );
    assert!(d["story"].as_array().unwrap().len() >= 7, "{d}");
    for q in ["utr77", "GW2", "ASHA@x.co"] {
        let t = w.read(&format!("/trace?q={q}")).await;
        assert_eq!(t["payments"][0]["record"]["id"], json!(p), "{q}");
    }
    assert_eq!(w.read("/trace?q=UTR7").await["payments"], json!([]));
    let (s, _) = w.ask(&w.dev, Method::GET, "/trace?q=a", Value::Null).await;
    assert_eq!(s, BAD);
    // Its receipt.
    let receipt = format!("/payments/{p}/receipt");
    w.post(&receipt, json!({})).await;
    w.no(&receipt, json!({})).await;
    let m = &w.messages("receipt").await[0];
    assert_eq!(w.page(m["body"].as_str().unwrap()).await.0, OK);
    let (s, pdf) = w.file(&receipt).await;
    assert!(s == OK && pdf.starts_with(b"%PDF"));
    // The totals and their PDF.
    let failed = json!({ "reference": "F1", "total": 9, "status": "failed", "error": "No funds", "attempts": 3 });
    let failed = w.seed("payments", failed).await;
    let d = w.read(&format!("/payments/{failed}")).await;
    assert_eq!(
        d["story"][0]["what"],
        "The payment failed: No funds (3 tries)"
    );
    let waiting = json!({ "reference": "W1", "total": 4, "status": "pending" });
    let waiting = w.seed("payments", waiting).await;
    assert_eq!(w.file(&format!("/payments/{waiting}/receipt")).await.0, BAD);
    let t = w.read("/payments/summary").await;
    assert_eq!(
        (&t["received"]["total"], &t["net"]),
        (&json!(100.0), &json!(70.0))
    );
    assert_eq!(
        (&t["failed"]["count"], &t["pending"]["total"]),
        (&json!(1), &json!(4.0))
    );
    let t = w
        .read("/payments/summary?status=success&from=2026-12-01&to=2026-12-02")
        .await;
    assert_eq!(t["received"]["count"], 0);
    let (s, pdf) = w.file("/payments/pdf?from=2026-12-01&to=2099-12-31").await;
    assert!(s == OK && pdf.windows(5).any(|b| b == b"PAY-X"));
    // The generic API may not touch money that is spoken for.
    let path = format!("/m/payments/{p}");
    let now = w.h.records.get(ORG, "payments", &p).await.unwrap().unwrap();
    for (key, value) in [("total", 500), ("refundedAmount", 0)] {
        let mut values = now.values.clone();
        values.insert(key.into(), json!(value));
        let body = Some(json!({ "version": now.version, "values": values }));
        assert_eq!(
            w.call(&w.priya, Method::PUT, &path, body).await.0,
            BAD,
            "{key}"
        );
    }
    let gone = format!("{path}?version={}", now.version);
    assert_eq!(w.call(&w.priya, Method::DELETE, &gone, None).await.0, BAD);
    w.h.drop().await;
}

#[tokio::test]
async fn payees_hear_what_was_decided() {
    let w = world().await;
    let ask = json!({ "payee": "Ravi", "payeeEmail": "ravi@x.co", "payeeType": "partner", "amountRequested": 2000,
        "method": "upi", "upiId": "ravi@upi", "accountVerified": true, "status": "pending" });
    let id = w.seed("withdrawals", ask.clone()).await;
    let path = format!("/withdrawals/{id}");
    let yes = json!({ "decision": "approve", "approvedAmount": "2000" });
    w.post(&format!("{path}/decide"), yes).await;
    let settle = format!("{path}/settle");
    w.post(&settle, json!({ "outcome": "processing" })).await;
    let statement = format!("/statements/withdrawals/{id}");
    assert_eq!(w.file(&statement).await.0, StatusCode::NOT_FOUND);
    w.post(&settle, json!({ "outcome": "paid", "reference": "UTR5" }))
        .await;
    assert_eq!(w.messages("payee-approved").await.len(), 1);
    let paid = w.messages("payee-paid").await;
    let body = paid[0]["body"].as_str().unwrap();
    assert!(body.contains("UTR5"), "{body}");
    let (s, page) = w.page(body).await;
    assert!(
        s == OK && page.to_string().contains("PAYMENT STATEMENT"),
        "{page}"
    );
    let (s, pdf) = w.file(&statement).await;
    assert!(s == OK && pdf.starts_with(b"%PDF"));
    assert_eq!(
        w.file("/statements/ledger/x").await.0,
        StatusCode::NOT_FOUND
    );
    let money = json!({ "recipient": "Ravi", "recipientEmail": "ravi@x.co", "category": "other", "amount": 5, "method": "upi",
        "reason": "Travel", "status": "queued" });
    let t = w.seed("transfers", money).await;
    let no = json!({ "outcome": "failed", "note": "Wrong account" });
    w.post(&format!("/transfers/{t}/settle"), no).await;
    let told = w.messages("payee-failed").await;
    assert!(!told[0]["body"].as_str().unwrap().contains("Wrong account"));
    // Turned off, nobody is written to.
    let off = json!({ "settings": { "notifyPayees": false }, "version": 0 });
    assert_eq!(w.put("/doc-settings", off).await.0, OK);
    let id = w.seed("withdrawals", ask).await;
    let no = json!({ "decision": "reject", "reason": "Wrong account given" });
    w.post(&format!("/withdrawals/{id}/decide"), no).await;
    assert!(w.messages("payee-rejected").await.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn every_change_is_kept_once_with_before_and_after() {
    let w = world().await;
    let event = |action: &str, values: Value, changed: &[&str]| {
        let data = json!({ "id": "t1", "title": "Ravi", "values": values, "changed": changed, "source": null });
        let kind = format!("finance.transfers.{action}");
        Envelope::new(&kind, "finance", ORG, "priya@acme.com", 0, data)
    };
    let values = json!({ "status": "queued", "amount": 50, "accountNumber": "•••• 9012" });
    let made = event("created", values, &["status", "amount", "accountNumber"]);
    w.h.send(made.clone()).await;
    w.h.send(made).await;
    let values = json!({ "status": "paid", "amount": 50, "utr": "U1" });
    w.h.send(event("updated", values, &["status", "utr"])).await;
    let h = w
        .read("/history?area=out&module=transfers&record=t1&q=priya")
        .await;
    assert_eq!(h["total"], 2, "{h}");
    let status = &h["items"][0]["changes"][0];
    assert_eq!(
        (&status["from"], &status["to"]),
        (&json!("Queued"), &json!("Paid"))
    );
    assert!(!said(&h).contains(" 9012"));
    let none = format!("/history?from={}", add_days(&today(), 2));
    assert_eq!(w.read(&none).await["total"], 0);
    let second = format!("/history?to={}&page=2&pageSize=1", today());
    assert_eq!(w.read(&second).await["items"].as_array().unwrap().len(), 1);
    let (s, _) = w
        .ask(&w.dev, Method::GET, "/history?area=x", Value::Null)
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.h.drop().await;
}

#[tokio::test]
async fn another_organization_sees_nothing() {
    use portal_engine::testing::{member_event, org_event, sso};
    let w = world().await;
    w.tax_on().await;
    let id = w.draft().await;
    let eve = sso("eve@other.com", false);
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "eve@other.com",
        "admin",
        &["finance"],
        1,
    ))
    .await;
    let invoice = format!("invoices/{id}");
    for path in [invoice.as_str(), "doc-settings", "history", "trace?q=INV"] {
        let url = format!("/api/o/{ORG}/finance/{path}");
        let (s, _) = w.h.call(Method::GET, &url, None, Some(&eve)).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
    }
    for path in ["", "/pdf", "/payments"] {
        let url = format!("/api/o/other/finance/{invoice}{path}");
        let (s, _) = w.h.call(Method::GET, &url, None, Some(&eve)).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}");
    }
    w.h.drop().await;
}

/// Arguments of a tool call: for a read, for a write, and for a write the user said yes to.
fn args(extra: Value, writes: bool, yes: bool) -> Value {
    let mut v = extra;
    let o = v.as_object_mut().unwrap();
    o.insert("org".into(), json!(ORG));
    if writes {
        o.insert("reason".into(), json!("Asked by Priya"));
    }
    if yes {
        o.insert("confirm".into(), json!(true));
    }
    v
}

#[tokio::test]
async fn an_assistant_does_the_same_steps_under_the_same_rules() {
    let w = world().await;
    w.tax_on().await;
    let mut mcp = w.h.mcp_as(ORG, "priya@acme.com", true).await;
    let read = |v: Value| args(v, false, false);
    let write = |v: Value| args(v, true, false);
    let go = |v: Value| args(v, true, true);
    let made = mcp
        .call("draft_invoice", write(bill("Asha")))
        .await
        .unwrap();
    let id = made["id"].as_str().unwrap().to_owned();
    let one = json!({ "id": id });
    let edit = json!({ "id": id, "version": 1, "invoice": bill("Asha Two") });
    mcp.call("edit_invoice", write(edit)).await.unwrap();
    let asked = mcp.call("issue_invoice", write(one.clone())).await;
    assert!(asked.is_err(), "it must ask the user first");
    let v = mcp.call("issue_invoice", go(one.clone())).await.unwrap();
    assert_eq!(v["values"]["status"], "sent");
    mcp.call("send_invoice", go(one.clone())).await.unwrap();
    mcp.call("remind_invoice", go(one.clone())).await.unwrap();
    let pay = json!({ "id": id, "requestId": "m1", "amount": 57.59, "paidOn": today() });
    let v = mcp.call("record_invoice_payment", go(pay)).await.unwrap();
    let payment = v["payment"]["id"].as_str().unwrap().to_owned();
    let paid = json!({ "id": payment });
    mcp.call("send_receipt", go(paid.clone())).await.unwrap();
    let pair = json!({ "id": id, "payment": payment });
    mcp.call("unmatch_payment", write(pair.clone()))
        .await
        .unwrap();
    mcp.call("match_payment", write(pair)).await.unwrap();
    let copy = mcp.call("copy_invoice", write(one.clone())).await.unwrap();
    let cancel = json!({ "id": copy["id"], "because": "Not needed" });
    assert!(
        mcp.call("cancel_invoice", go(cancel)).await.is_err(),
        "a draft"
    );
    let back = json!({ "id": payment, "amount": 7.59, "note": "Paid too much" });
    let r = mcp.call("refund_payment", go(back)).await.unwrap();
    let done = json!({ "id": r["refund"]["id"], "outcome": "refunded", "reference": "GW7" });
    mcp.call("update_refund", go(done)).await.unwrap();
    for (tool, what) in [
        ("exchange_rates", json!({})),
        ("receivables", json!({})),
        ("bills_to_pay", json!({})),
        ("recurring_invoices", json!({})),
        ("payee_accounts", json!({})),
        ("company_money", json!({})),
        ("budget_report", json!({})),
        ("invoice_detail", one.clone()),
        ("payments_for_invoice", one.clone()),
        ("payment_detail", paid),
        ("payment_totals", json!({ "status": "partially-refunded" })),
        ("find_payment", json!({ "q": "GW7" })),
        ("finance_history", json!({ "area": "in" })),
        ("invoice_settings", json!({})),
    ] {
        mcp.call(tool, read(what))
            .await
            .unwrap_or_else(|e| panic!("{tool}: {e}"));
    }
    // Money out: approve, pay, and send to a verified account only.
    let payout =
        json!({ "payee": "Ravi", "kind": "partner", "amountRequested": 10, "status": "pending" });
    let payout = w.seed("payouts", payout).await;
    let yes = json!({ "id": payout, "status": "approved", "approvalType": "full" });
    mcp.call("review_payout", go(yes)).await.unwrap();
    let done = json!({ "id": payout, "outcome": "paid", "reference": "U9" });
    mcp.call("settle_payout", go(done)).await.unwrap();
    let send = |account: &Value| json!({ "requestId": "s1", "accountId": account, "recipient": "Ravi", "amount": "10", "category": "other", "purpose": "Travel money" });
    assert!(mcp.call("send_money", go(send(&json!("")))).await.is_err());
    w.seed(
        "withdrawals",
        json!({ "payee": "Ravi", "payeeType": "partner", "amountRequested": 2000, "method": "upi", "upiId": "ravi@upi",
            "accountHolder": "Ravi", "accountVerified": true, "status": "pending" }),
    )
    .await;
    let found = mcp.call("payout_accounts", read(json!({}))).await.unwrap();
    let sent = send(&found["accounts"][0]["id"]);
    let t = mcp.call("send_money", go(sent)).await.unwrap();
    let done = json!({ "id": t["record"]["id"], "outcome": "paid", "reference": "U10" });
    mcp.call("settle_transfer", go(done)).await.unwrap();
    w.h.drop().await;
}
