//! What Finance takes over from other portals, end to end: records an expense is linked to, the figures counted for the
//! Startup dashboard, the default commission of partners, and the AI that reads a customer's proof of payment.

use crate::tests::{ORG, World, world, world_of};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";

impl World {
    /// An event of another portal on a day.
    async fn on(&self, day: &str, kind: &str, id: &str, values: Value, changed: &[&str]) {
        let portal = kind.split('.').next().unwrap();
        let data = json!({ "id": id, "title": values["name"], "values": values, "changed": changed, "source": null });
        let mut ev = Envelope::new(kind, portal, ORG, "ravi@acme.com", 0, data);
        ev.occurred_at = format!("{day}T09:00:00Z");
        self.h.send(ev).await;
    }

    async fn spent(&self, more: Value) -> (StatusCode, Value) {
        let mut body = json!({
            "description": "Travel", "date": "2026-12-01", "category": "TRAVEL", "amount": 500, "paymentMethod": "UPI",
        });
        for (k, v) in more.as_object().unwrap() {
            body[k] = v.clone();
        }
        self.ask(&self.dev, Method::POST, "/ledger", body).await
    }
}

#[tokio::test]
async fn an_expense_is_linked_to_a_record_of_another_portal() {
    let w = world().await;
    let deal = |name: &str| json!({ "name": name, "company": "Asha Stores", "stage": "proposal" });
    w.on(
        "2026-12-01",
        "crm.deals.updated",
        "d1",
        deal("New shop"),
        &[],
    )
    .await;
    w.on(
        "2026-12-01",
        "client.projects.created",
        "p1",
        json!({ "name": "Shop site", "budget": 5 }),
        &[],
    )
    .await;
    w.on(
        "2026-12-01",
        "crm.contacts.created",
        "c1",
        json!({ "name": "Asha", "company": "Asha Stores", "email": "asha@x.com", "phone": "1" }),
        &[],
    )
    .await;

    let list = w.read("/ledger/records?relatedType=DEAL&q=asha%20st").await;
    assert_eq!(
        list["records"][0],
        json!({ "record": "deal:d1", "name": "New shop", "detail": "Asha Stores", "count": 0, "net": 0.0 })
    );
    let people = w.read("/ledger/records?relatedType=client").await;
    assert_eq!(people["records"].as_array().unwrap().len(), 1);
    assert!(
        !people.to_string().contains("asha@x.com"),
        "only names are kept"
    );
    let none = w.read("/ledger/records?relatedType=EVENT").await;
    assert_eq!(none["records"], json!([]));

    let link =
        json!({ "relatedType": "DEAL", "relatedTo": "whatever", "relatedRecord": "deal:d1" });
    let (s, made) = w.spent(link.clone()).await;
    assert_eq!(s, StatusCode::OK, "{made}");
    assert_eq!(made["record"]["values"]["relatedTo"], "New shop");
    let wrong = json!({ "relatedType": "PROJECT", "relatedTo": "x", "relatedRecord": "deal:d1" });
    let (s, no) = w.spent(wrong).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(no["fields"]["relatedTo"].is_string());
    let (_, typed) = w
        .spent(json!({ "relatedType": "TEAM", "relatedTo": "Sales", "relatedRecord": "deal:d1" }))
        .await;
    assert_eq!(
        typed["record"]["values"]["relatedRecord"],
        Value::Null,
        "a team is a name only"
    );

    // The deal gets another name, and later goes; its expenses stay with it.
    w.on(
        "2026-12-02",
        "crm.deals.updated",
        "d1",
        deal("Second shop"),
        &["name"],
    )
    .await;
    w.on(
        "2026-12-01",
        "crm.deals.updated",
        "d1",
        deal("Too late"),
        &["name"],
    )
    .await;
    let one = w.read("/ledger/records?record=deal:d1").await;
    assert_eq!(
        (&one["records"][0]["name"], &one["records"][0]["net"]),
        (&json!("Second shop"), &json!(500.0))
    );
    let id = made["record"]["id"].as_str().unwrap();
    let now = w.h.records.get(ORG, "ledger", id).await.unwrap().unwrap();
    assert_eq!(now.values["relatedTo"], "Second shop");
    w.on("2026-12-03", "crm.deals.deleted", "d1", deal("x"), &[])
        .await;
    assert_eq!(
        w.read("/ledger/records?relatedType=DEAL").await["records"],
        json!([])
    );
    let mut edit = json!({ "description": "Trip", "date": "2026-12-01", "category": "TRAVEL", "amount": 600, "paymentMethod": "UPI", "version": now.version });
    for (k, v) in link.as_object().unwrap() {
        edit[k] = v.clone();
    }
    let (s, kept) = w.put(&format!("/ledger/{id}"), edit).await;
    assert_eq!(s, StatusCode::OK, "{kept}");
    assert_eq!(kept["record"]["values"]["relatedRecord"], "deal:d1");
    assert_eq!(w.spent(link).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    w.h.drop().await;
}

#[tokio::test]
async fn the_startup_dashboard_counts_what_other_portals_tell() {
    let w = world().await;
    let page = "/startup?from=2026-12-01&to=2026-12-31&today=2026-12-31";
    assert_eq!(w.read(page).await["told"], json!([]), "nothing told yet");
    let lead = |stage: &str| json!({ "name": "Bela", "email": "bela@x.com", "stage": stage });
    for (day, id) in [
        ("2026-10-01", "l1"),
        ("2026-11-20", "l2"),
        ("2026-12-02", "l3"),
        ("2026-12-03", "l4"),
    ] {
        w.on(day, "crm.leads.created", id, lead("new"), &[]).await;
    }
    w.on("2026-12-05", "crm.leads.deleted", "l4", lead("new"), &[])
        .await;
    // Won once, whatever changes on it later; an old lead nobody told of counts when it is won, not as new.
    for (day, id, changed) in [
        ("2026-12-06", "l1", "stage"),
        ("2026-12-20", "l1", "notes"),
        ("2026-12-07", "old", "stage"),
        ("2026-12-07", "older", "notes"),
    ] {
        w.on(day, "crm.leads.updated", id, lead("converted"), &[changed])
            .await;
    }
    w.on(
        "2026-12-08",
        "crm.leads.updated",
        "l3",
        lead("converted"),
        &["stage"],
    )
    .await;
    w.on(
        "2026-12-09",
        "crm.leads.updated",
        "l3",
        lead("qualified"),
        &["stage"],
    )
    .await;
    let order = |more: Value| {
        let mut v = json!({ "number": "1", "status": "new", "email": "bela@x.com" });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    for (kind, id, v) in [
        ("ecomm.orders.created", "o1", order(json!({}))),
        ("ecomm.orders.created", "o2", order(json!({ "test": true }))),
        ("dine.orders.created", "o3", order(json!({}))),
        (
            "dine.orders.created",
            "o4",
            order(json!({ "status": "cancelled" })),
        ),
    ] {
        w.on("2026-12-10", kind, id, v, &[]).await;
    }
    for (kind, id) in [
        ("ecomm.customers.created", "s1"),
        ("customers.customers.created", "h1"),
        ("customers.customers.created", "h2"),
    ] {
        w.on("2026-12-11", kind, id, json!({ "name": "Bela" }), &[])
            .await;
    }
    let told = w.read(page).await["told"].clone();
    let of = |told: &Value, key: &str| {
        let all = told.as_array().unwrap().iter();
        all.clone().find(|t| t["key"] == key).cloned()
    };
    let leads = of(&told, "new_leads").unwrap();
    assert_eq!(
        (&leads["metric"]["value"], &leads["metric"]["deltaPct"]),
        (&json!(1.0), &json!(0.0)),
        "{told}"
    );
    assert_eq!(leads["metric"]["series"][0]["label"], "Dec 26");
    assert_eq!(leads["since"], "2026-10-01");
    assert_eq!(of(&told, "leads_won").unwrap()["metric"]["value"], 2.0);
    let orders = of(&told, "orders").unwrap();
    assert_eq!(orders["metric"]["value"], 2.0);
    assert_eq!(
        orders["metric"]["deltaPct"],
        Value::Null,
        "nothing was counted before"
    );
    assert_eq!(
        of(&told, "new_sign_ups").unwrap()["metric"]["value"],
        2.0,
        "one portal's people, not both"
    );
    let kept: Vec<mongodb::bson::Document> = {
        use futures::TryStreamExt;
        let coll = w.h.records.db.collection("_told");
        let all = coll.find(mongodb::bson::doc! {}).await.unwrap();
        all.try_collect().await.unwrap()
    };
    assert!(
        kept.iter()
            .all(|d| !d.to_string().contains("Bela") && !d.to_string().contains("bela"))
    );

    // A number entered by hand wins in the months it has, and gives way elsewhere.
    let mine = json!({ "label": "Orders", "month": "2026-12", "value": 40 });
    assert_eq!(w.put("/metrics", mine).await.0, StatusCode::OK);
    let d = w.read(page).await;
    assert!(of(&d["told"], "orders").is_none());
    assert_eq!(d["own"][0]["metric"]["value"], 40.0);
    let d = w
        .read("/startup?from=2027-01-01&to=2027-01-31&today=2027-01-31")
        .await;
    assert_eq!(of(&d["told"], "orders").unwrap()["metric"]["value"], 0.0);
    assert_eq!(d["own"], json!([]));
    let meanings = w.read("/metrics").await;
    let known = meanings["computed"].as_array().unwrap().iter();
    assert!(known.clone().any(|m| m["key"] == "new_leads"));
    w.h.drop().await;
}

#[tokio::test]
async fn partners_without_their_own_commission_get_the_default_when_it_is_on() {
    let w = world().await;
    let own = json!({ "email": "asha@x.com", "commissionPercent": 20, "name": "Asha" });
    w.event("admin.partners.created", "p1", own, &[]).await;
    let ask = |id: &str| {
        let row = |who: &str, more: Value| {
            let mut r = json!({ "payee": who, "payeeEmail": format!("{}@x.com", who.to_lowercase()), "amount": 1000, "gross": 1000 });
            for (k, v) in more.as_object().unwrap() {
                r[k] = v.clone();
            }
            r
        };
        json!({ "requestId": id, "title": "Partners", "rows": [
            row("Asha", json!({})), row("Bela", json!({})), row("Cy", json!({ "commission": 0 })), row("Dee", json!({ "kind": "supplier" })),
        ] })
    };
    let amounts = |v: &Value| -> Vec<f64> {
        let rows = v["rows"].as_array().unwrap().iter();
        let asked = |r: &Value| r["record"]["values"]["amountRequested"].as_f64().unwrap();
        rows.map(asked).collect()
    };
    let set = json!({ "partnerCommissionPct": 15 });
    assert_eq!(w.put("/settings", set).await.0, StatusCode::OK);
    let off = w.post("/releases", ask("r1")).await;
    assert_eq!(amounts(&off), [800.0, 1000.0, 1000.0, 1000.0], "{off}");
    let wrong = json!({ "partnerCommissionDefault": "yes" });
    assert_ne!(w.put("/settings", wrong).await.0, StatusCode::OK);
    let set = json!({ "partnerCommissionDefault": true });
    let (s, now) = w.put("/settings", set).await;
    assert_eq!(
        (s, &now["settings"]["partnerCommissionDefault"]),
        (StatusCode::OK, &json!(true))
    );
    assert_eq!(now["settings"]["partnerCommissionPct"], 15);
    let on = w.post("/releases", ask("r2")).await;
    assert_eq!(amounts(&on), [800.0, 850.0, 1000.0, 1000.0]);
    w.h.drop().await;
}

#[tokio::test]
async fn the_ai_reads_a_proof_and_only_advises() {
    let w = world_of(true).await;
    let (s, file) =
        w.h.upload(
            &format!("/api/o/{ORG}/files"),
            "proof.png",
            PNG,
            Some(&w.priya),
        )
        .await;
    assert!(s.is_success(), "{file}");
    let paid = json!({
        "reference": "PAY-1", "customer": "Asha", "method": "upi", "total": 640, "status": "failed", "bankReference": "UTR 998877",
        "paidAt": "2026-12-08T10:00:00Z",
    });
    let payment = w.seed("payments", paid).await;
    let case = json!({ "customer": "Asha", "amount": 640, "status": "open", "payment": payment, "evidence": [file] });
    let case = w.seed("failed-payments", case).await;
    let path = format!("/failed-payments/{case}/proof");
    let (s, _) = w.ask(&w.dev, Method::POST, &path, json!({})).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let answer = r#"{"amount": 640, "currency": "INR", "date": "2026-12-09", "references": ["UTR 998877"], "outcome": "paid"}"#;
    let (v, _) = tokio::join!(w.post(&path, json!({})), w.h.ai_reply(ORG, Ok(answer), 200));
    let fits = ["amount", "date", "reference"].map(|k| v[k]["match"].clone());
    assert_eq!(fits, ["yes", "yes", "yes"], "{v}");
    assert_eq!(
        (&v["found"]["reference"], &v["pictures"]),
        (&json!("PAY-1"), &json!(1))
    );
    let after = w.values("failed-payments", &case).await;
    assert_eq!(after["status"], "open", "it decides nothing");
    assert_eq!(w.values("payments", &payment).await["status"], "failed");

    let (no, _) = tokio::join!(
        w.ask(&w.priya, Method::POST, &path, json!({})),
        w.h.ai_reply(ORG, Err("No AI connection."), 0)
    );
    assert_ne!(no.0, StatusCode::OK);
    let bare = json!({ "customer": "Bela", "amount": 5, "status": "open" });
    let bare = w.seed("failed-payments", bare).await;
    let e = w
        .no(&format!("/failed-payments/{bare}/proof"), json!({}))
        .await;
    assert!(e["error"].as_str().unwrap().contains("no file"));
    w.h.drop().await;
}

#[tokio::test]
async fn goods_and_the_invoice_for_them_are_booked_once() {
    let w = world().await;
    let day = "2026-12-01";
    let told = async |kind: &str, id: &str, values: Value, changed: &[&str]| {
        w.on(
            day,
            &format!("inventory.{kind}.updated"),
            id,
            values,
            changed,
        )
        .await;
    };
    let booked = async || {
        let all =
            w.h.records
                .all(ORG, "expenses", &serde_json::Map::new())
                .await
                .unwrap();
        let row = |e: &portal_engine::records::RecordView| {
            let text = |k: &str| e.values[k].as_str().unwrap_or_default().to_owned();
            (
                text("description"),
                e.values["amount"].as_f64().unwrap(),
                text("notes"),
                text("receipt"),
            )
        };
        all.iter().map(row).collect::<Vec<_>>()
    };
    let came = |name: &str, more: Value| {
        let mut v = json!({ "name": name, "status": "received", "received": 490, "receivedOn": day, "supplierName": "Farm" });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    // Goods without an invoice; the invoice that comes later says what is to be paid for them.
    let goods = came("PO1001", json!({ "booked": "order", "bill": "B-1" }));
    told("purchase-orders", "o1", goods, &["status"]).await;
    let first = ("PO1001".to_owned(), 490.0, "B-1".to_owned(), String::new());
    assert_eq!(booked().await, std::slice::from_ref(&first));
    let billed = came(
        "PO1001",
        json!({ "booked": "order", "billed": 500, "bill": "F-1" }),
    );
    told("purchase-orders", "o1", billed, &["billed"]).await;
    let invoice = |status: &str, by: &str| json!({ "name": "Invoice F-2 for PO1002", "number": "F-2", "status": status, "booked": by, "worth": 700, "date": day, "supplierName": "Farm", "file": { "id": "0123456789abcdef0123456789abcdef" } });
    told(
        "supplier-invoices",
        "i1",
        invoice("approved", "order"),
        &["status"],
    )
    .await;
    let now = booked().await;
    assert_eq!((now.len(), now[0].1, now[0].2.as_str()), (1, 500.0, "F-1"));
    // One that Finance paid keeps its amount.
    let paid = came(
        "PO1001",
        json!({ "booked": "order", "billed": 900, "paidOn": day }),
    );
    told("purchase-orders", "o1", paid, &["billed"]).await;
    assert_eq!(booked().await[0].1, 500.0);
    // The other way round: the invoice first, and then the goods, which are not booked again.
    told(
        "supplier-invoices",
        "i2",
        invoice("approved", "invoice"),
        &["status"],
    )
    .await;
    told(
        "purchase-orders",
        "o2",
        came("PO1002", json!({ "booked": "invoices" })),
        &["status"],
    )
    .await;
    let now = booked().await;
    assert_eq!(now.len(), 2, "{now:?}");
    let last = now.iter().find(|e| e.1 == 700.0).unwrap();
    assert_eq!(
        (last.0.as_str(), last.2.as_str()),
        ("Invoice F-2 for PO1002", "F-2")
    );
    assert!(
        last.3
            .ends_with("/api/o/acme/files/0123456789abcdef0123456789abcdef"),
        "{}",
        last.3
    );
    w.h.drop().await;
}
