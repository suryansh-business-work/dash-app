//! What the counter does around a bill, against a real MongoDB: payment by QR, bills on hold, refunds of items, later and
//! to the online payment, orders that move or lose an item, coupons and sold-out items at a table, and the activity log.
//! Integrations is played by its events.

use crate::pay::{PAGES, PAYMENTS, REFUNDS};
use crate::tests::{ORG, Till, World, ok};
use crate::tests_food::{id, token};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const ASKED: &str = "pos.payment-requests.created";

impl World {
    /// Changes some of the settings.
    async fn rules(&self, set: Value) {
        let mut all = self.get("pos/settings").await;
        let now = all.as_object_mut().unwrap();
        now.extend(set.as_object().unwrap().clone());
        ok(self.boss(Method::PUT, "pos/settings", all).await);
    }

    /// The last request Integrations got.
    async fn asked(&self) -> Value {
        self.h.told(ASKED).await.last().cloned().unwrap()
    }

    /// Integrations says how a request went.
    async fn answers(&self, kind: &str, request: &Value, values: Value) {
        let source = format!(
            "pos.payment-requests:{}",
            request["requestId"].as_str().unwrap()
        );
        let data = json!({ "id": "x", "source": source, "values": values });
        self.h
            .send(Envelope::new(
                kind,
                "integrations",
                ORG,
                "integrations",
                1,
                data,
            ))
            .await;
    }

    async fn captured(&self, request: &Value, amount: i64) {
        let paid = json!({ "status": "captured", "amount": amount, "currency": "INR", "providerPaymentId": "pay_1", "method": "upi" });
        self.answers(PAYMENTS, request, paid).await;
    }

    async fn no(&self, path: &str, body: Value, want: StatusCode) -> Value {
        let said = self.hand(Method::POST, path, body).await;
        assert_eq!(said.0, want, "{path} {}", said.1);
        said.1
    }

    async fn log(&self, query: &str) -> Vec<String> {
        let log = self.get(&format!("pos/activity{query}")).await;
        let lines = log["lines"].as_array().unwrap().iter();
        lines
            .map(|l| l["text"].as_str().unwrap().to_owned())
            .collect()
    }
}

fn cart(t: &Till) -> Value {
    json!({ "register": t.register, "lines": [{ "item": t.tea, "qty": 2 }, { "item": t.cake, "qty": 1 }] })
}

fn yes(t: &Till) -> Value {
    json!({ "staff": t.manager, "pin": "2468" })
}

/// A bill of 472.50 paid through a QR at the counter.
async fn paid_by_qr(w: &World, t: &Till) -> Value {
    let qr = w.post("pos/qr", cart(t)).await;
    let request = w.asked().await;
    w.captured(&request, 47_250).await;
    w.get(&format!("pos/qr/{}", id(&qr))).await["sale"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_qr_at_the_counter_closes_the_bill_once_it_is_paid() {
    let w = World::new().await;
    let t = w.till().await;
    w.open(&t, 0.0).await;
    w.no("pos/qr", cart(&t), StatusCode::CONFLICT).await;
    w.rules(json!({ "counterQr": true })).await;
    let qr = ok(w.hand(Method::POST, "pos/qr", cart(&t)).await);
    assert_eq!(
        (qr["status"].as_str(), qr["amount"].as_f64()),
        (Some("waiting"), Some(472.5)),
        "{qr}"
    );
    let request = w.asked().await;
    assert_eq!(
        (request["kind"].as_str(), request["amount"].as_i64()),
        (Some("checkout"), Some(47_250)),
        "{request}"
    );
    let at = format!("pos/qr/{}", id(&qr));
    let page = json!({ "status": "open", "url": "https://pay.example/c1" });
    w.answers(PAGES, &request, page).await;
    assert_eq!(w.get(&at).await["url"], "https://pay.example/c1");
    // The money comes, and is told twice: there is one bill.
    w.captured(&request, 47_250).await;
    w.captured(&request, 47_250).await;
    let paid = w.get(&at).await;
    let sale = &paid["sale"]["values"];
    assert_eq!(
        (
            paid["status"].as_str(),
            sale["paymentType"].as_str(),
            sale["total"].as_f64()
        ),
        (Some("paid"), Some("upi"), Some(472.5)),
        "{paid}"
    );
    assert_eq!(paid["sale"]["detail"]["lines"][0]["total"], 210.0);
    assert_eq!(paid["sale"]["onlineLeft"], 472.5);
    assert_eq!(w.get("m/sales").await["total"], 1);
    // A code taken back closes its page; one that is paid the wrong amount makes no bill.
    let gone = w.post("pos/qr", cart(&t)).await;
    let ended = w
        .post(&format!("pos/qr/{}/end", id(&gone)), json!({}))
        .await;
    assert_eq!(ended["status"], "ended");
    assert_eq!(w.asked().await["kind"], "checkout-end");
    let short = w.post("pos/qr", cart(&t)).await;
    w.captured(&w.asked().await, 100).await;
    let short = w.get(&format!("pos/qr/{}", id(&short))).await;
    assert_eq!(short["status"], "review");
    let failed = w.post("pos/qr", cart(&t)).await;
    let request = w.asked().await;
    w.answers(PAGES, &request, json!({ "status": "failed" }))
        .await;
    let failed = w.get(&format!("pos/qr/{}", id(&failed))).await;
    assert_eq!(failed["status"], "failed");
    assert_eq!(w.get("m/sales").await["total"], 1);
    let none = w.boss(Method::GET, "pos/qr/none", Value::Null).await;
    assert_eq!(none.0, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bill_is_held_and_taken_up_once() {
    let w = World::new().await;
    let t = w.till().await;
    let mut b = cart(&t);
    b["customer"] = json!({ "name": "Ravi", "phone": "9000000000" });
    b["discount"] = json!({ "kind": "percent", "value": 5 });
    let held = ok(w.hand(Method::POST, "pos/holds", b).await);
    assert_eq!(
        (
            held["values"]["label"].as_str(),
            held["values"]["items"].as_str()
        ),
        (Some("Ravi"), Some("2 × Tea, 1 × Cake")),
        "{held}"
    );
    let mut plain = cart(&t);
    plain["label"] = json!("Blue shirt");
    let other = w.post("pos/holds", plain).await;
    let list = w.get("pos/holds").await["holds"].clone();
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert_eq!(list[0]["id"], held["id"]);
    let resume = format!("pos/holds/{}/resume", id(&held));
    let back = w.post(&resume, json!({})).await;
    assert_eq!(
        (
            back["lines"][0]["qty"].as_f64(),
            back["customer"]["name"].as_str(),
            back["discount"]["value"].as_f64()
        ),
        (Some(2.0), Some("Ravi"), Some(5.0)),
        "{back}"
    );
    w.no(&resume, json!({}), StatusCode::CONFLICT).await;
    w.post(&format!("pos/holds/{}/discard", id(&other)), json!({}))
        .await;
    let none = w.get("pos/holds").await;
    assert_eq!(none["holds"], json!([]));
    let empty = json!({ "register": t.register, "lines": [] });
    w.no("pos/holds", empty, StatusCode::UNPROCESSABLE_ENTITY)
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn money_goes_back_to_the_online_payment() {
    let w = World::new().await;
    let t = w.till().await;
    w.open(&t, 0.0).await;
    w.rules(json!({ "counterQr": true })).await;
    let sale = paid_by_qr(&w, &t).await;
    let at = format!("pos/sales/{}", id(&sale));
    let void = json!({ "reason": "wrong-bill", "approval": yes(&t) });
    w.no(&format!("{at}/void"), void, StatusCode::CONFLICT)
        .await;
    let refund = format!("{at}/refund");
    let one = json!({ "items": [{ "line": 0, "qty": 1 }], "method": "original", "reason": "defective", "approval": yes(&t) });
    let sent = ok(w.hand(Method::POST, &refund, one.clone()).await);
    let v = &sent["values"];
    assert_eq!(
        (
            v["refunding"].as_f64(),
            v["refunded"].as_f64(),
            v["status"].as_str()
        ),
        (Some(105.0), Some(0.0), Some("completed")),
        "{sent}"
    );
    let request = w.asked().await;
    assert_eq!(
        (
            request["kind"].as_str(),
            request["paymentId"].as_str(),
            request["amount"].as_i64()
        ),
        (Some("refund"), Some("pay_1"), Some(10_500)),
        "{request}"
    );
    // What is on its way cannot be given back again.
    let rest =
        json!({ "amount": 400, "method": "original", "reason": "defective", "approval": yes(&t) });
    w.no(&refund, rest, StatusCode::UNPROCESSABLE_ENTITY).await;
    let refused = json!({ "status": "failed", "error": "The bank said no." });
    w.answers(REFUNDS, &request, refused).await;
    let back = w.get(&at).await;
    assert_eq!(
        (
            back["values"]["refunding"].as_f64(),
            back["onlineLeft"].as_f64()
        ),
        (Some(0.0), Some(472.5)),
        "{back}"
    );
    assert_eq!(back["detail"]["lines"][0]["returned"], 0.0);
    ok(w.hand(Method::POST, &refund, one).await);
    let request = w.asked().await;
    let arrived = json!({ "status": "refunded", "providerRefundId": "rf_1" });
    w.answers(REFUNDS, &request, arrived.clone()).await;
    w.answers(REFUNDS, &request, arrived).await;
    let back = w.get(&at).await;
    let v = &back["values"];
    assert_eq!(
        (
            v["refunding"].as_f64(),
            v["refunded"].as_f64(),
            v["status"].as_str()
        ),
        (Some(0.0), Some(105.0), Some("partly-refunded")),
        "{back}"
    );
    assert_eq!(back["refunds"].as_array().unwrap().len(), 1);
    assert_eq!(back["refunds"][0]["values"]["items"], "1 × Tea");
    assert_eq!(back["refunds"][0]["values"]["method"], "original");
    let asks = w.get("m/refund-requests").await;
    assert_eq!(asks["total"], 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refund_of_items_waits_for_a_manager() {
    let w = World::new().await;
    let t = w.till().await;
    w.open(&t, 500.0).await;
    let mut b = cart(&t);
    b["clientId"] = json!("r1");
    b["payments"] = json!([{ "type": "cash", "amount": 472.5 }]);
    let sale = ok(w.hand(Method::POST, "pos/sales", b).await);
    let at = format!("pos/sales/{}", id(&sale));
    let ask = format!("{at}/refund/ask");
    let give = |items: Value, method: &str| json!({ "items": items, "method": method, "reason": "changed-mind" });
    for (items, method) in [
        (json!([{ "line": 0, "qty": 3 }]), "cash"),
        (json!([{ "line": 7, "qty": 1 }]), "cash"),
        (
            json!([{ "line": 0, "qty": 1 }, { "line": 0, "qty": 1 }]),
            "cash",
        ),
        (json!([{ "line": 0, "qty": 1 }]), "original"),
        (json!([{ "line": 0, "qty": 1 }]), "shells"),
    ] {
        w.no(&ask, give(items, method), StatusCode::UNPROCESSABLE_ENTITY)
            .await;
    }
    let tea = give(json!([{ "line": 0, "qty": 1 }]), "cash");
    let asked = ok(w.hand(Method::POST, &ask, tea.clone()).await);
    assert_eq!(asked["values"]["amount"], 105.0);
    w.no(&ask, tea.clone(), StatusCode::CONFLICT).await;
    assert_eq!(w.get(&at).await["values"]["refunded"], 0.0);
    let answer = |to: &str, r: &Value| format!("pos/refund-requests/{}/{to}", id(r));
    let approve = answer("approve", &asked);
    w.no(&approve, json!({}), StatusCode::PRECONDITION_REQUIRED)
        .await;
    let done = ok(w
        .hand(Method::POST, &approve, json!({ "approval": yes(&t) }))
        .await);
    assert_eq!(
        (
            done["values"]["status"].as_str(),
            done["values"]["answeredBy"].as_str()
        ),
        (Some("done"), Some("Mina")),
        "{done}"
    );
    let after = w.get(&at).await;
    assert_eq!(after["values"]["refunded"], 105.0);
    assert_eq!(after["refunds"][0]["values"]["cash"], 105.0);
    let again = ok(w.hand(Method::POST, &ask, tea).await);
    let no = json!({ "approval": yes(&t), "note": "Half of it was drunk." });
    let said = ok(w.hand(Method::POST, &answer("decline", &again), no).await);
    assert_eq!(said["values"]["status"], "declined");
    let twice = json!({ "approval": yes(&t) });
    w.no(&answer("approve", &again), twice, StatusCode::CONFLICT)
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_order_moves_loses_an_item_and_is_paid_by_qr() {
    let w = World::new().await;
    let t = w.till().await;
    let (table, pizza) = w.service(&t).await;
    w.open(&t, 0.0).await;
    w.rules(json!({ "counterQr": true })).await;
    let terrace = w
        .add("tables", json!({ "name": "T2", "area": "outside" }))
        .await;
    let o = w
        .post("pos/orders", json!({ "table": table, "lines": [{ "item": pizza, "qty": 2 }, { "item": t.cake, "qty": 1 }] }))
        .await;
    let at = format!("pos/orders/{}", id(&o));
    let line = o["lines"][0]["id"].as_str().unwrap().to_owned();
    let void = format!("{at}/lines/{line}/void");
    let off = json!({ "qty": 1, "cause": "changed-mind", "approval": yes(&t) });
    w.no(&void, off.clone(), StatusCode::CONFLICT).await;
    w.post(&format!("{at}/send"), json!({})).await;
    let go = format!("{at}/move");
    for (to, want) in [
        (table.as_str(), StatusCode::UNPROCESSABLE_ENTITY),
        ("none", StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        w.no(&go, json!({ "table": to }), want).await;
    }
    let moved = ok(w.hand(Method::POST, &go, json!({ "table": terrace })).await);
    assert_eq!(moved["values"]["table"], terrace.as_str());
    let floor = w.get("pos/floor").await;
    let busy = |name: &str| {
        let all = floor["tables"].as_array().unwrap();
        all.iter().find(|x| x["name"] == name).unwrap()["status"].clone()
    };
    assert_eq!(busy("T2"), "busy", "{floor}");
    assert_ne!(busy("T1"), "busy", "{floor}");
    let tickets = w.get("pos/kitchen").await["tickets"].clone();
    assert_eq!(tickets[0]["table"], "T2", "{tickets}");
    let bare = json!({ "qty": 1, "cause": "changed-mind" });
    w.no(&void, bare, StatusCode::PRECONDITION_REQUIRED).await;
    let less = ok(w.hand(Method::POST, &void, off).await);
    // One pizza (300) and a cake (250) with 5 % tax are left.
    assert_eq!(less["values"]["total"], 577.5, "{less}");
    let gone = less["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["voided"].is_object());
    let gone = &gone.unwrap()["voided"];
    assert_eq!(
        (gone["approvedBy"].as_str(), gone["reason"].as_str()),
        (Some("Mina"), Some("changed-mind"))
    );
    let tickets = w.get("pos/kitchen").await["tickets"].to_string();
    assert!(tickets.contains("NOT WANTED: 1"), "{tickets}");
    // What is left is paid from a QR, and closes the order.
    let qr = w
        .post(&format!("{at}/qr"), json!({ "register": t.register }))
        .await;
    assert_eq!(qr["amount"], 577.5);
    w.captured(&w.asked().await, 57_750).await;
    let paid = w.get(&at).await;
    assert_eq!(paid["values"]["status"], "billed", "{paid}");
    let sale = w.get(&format!("pos/qr/{}", id(&qr))).await["sale"].clone();
    assert_eq!(sale["values"]["items"], "1 × Pizza, 1 × Cake");
    let cookie = portal_engine::testing::sso("owner@cafe.test", false);
    let path = format!("/api/o/{ORG}/pos/sales/{}/bill.pdf", id(&sale));
    let nothing = axum::body::Body::empty();
    let pdf =
        w.h.raw(Method::GET, &path, nothing, None, Some(&cookie))
            .await;
    assert_eq!(pdf.status(), StatusCode::OK);
    assert_eq!(pdf.headers()["content-type"], "application/pdf");
    let stickers = w.get("pos/tables/qr").await;
    assert_eq!(stickers["tables"].as_array().unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guest_uses_a_coupon_saves_the_bill_and_sees_what_is_sold_out() {
    let w = World::new().await;
    let t = w.till().await;
    let (table, pizza) = w.service(&t).await;
    w.open(&t, 0.0).await;
    for c in [
        json!({ "code": "TEN", "discountPct": 10, "onQr": true, "perGuest": 1, "active": true }),
        json!({ "code": "HIDDEN", "discountPct": 50, "active": true }),
    ] {
        w.add("coupons", c).await;
    }
    let made = w.post(&format!("pos/tables/{table}/qr"), json!({})).await;
    let tok = token(made["url"].as_str().unwrap());
    let act = async |body: Value| w.page(&tok, Some(body)).await;
    let page = ok(w.page(&tok, None).await)["page"].clone();
    assert_eq!(
        (page["coupons"][0]["code"].as_str(), &page["coupons"][1]),
        (Some("TEN"), &Value::Null)
    );
    let phone = "+91 90000 00000";
    let try_it = |phone: &str| json!({ "action": "coupon", "coupon": "ten", "phone": phone });
    let no_phone = act(try_it("")).await;
    assert_eq!(no_phone.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(ok(act(try_it(phone)).await)["percent"], 10.0);
    let order = |phone: &str, coupon: &str| json!({ "action": "order", "phone": phone, "coupon": coupon, "lines": [{ "item": pizza, "qty": 1 }] });
    let placed = ok(act(order(phone, "TEN")).await);
    let oid = placed["order"].as_str().unwrap().to_owned();
    let at = format!("pos/orders/{oid}");
    // 300 less 10 %, with 5 % tax.
    let o = w.get(&at).await;
    assert_eq!(o["values"]["total"], 283.5, "{o}");
    let again = act(order("9000000000", "TEN")).await;
    assert_eq!(again.0, StatusCode::UNPROCESSABLE_ENTITY, "{}", again.1);
    let invoice = json!({ "action": "invoice", "order": oid });
    assert_eq!(act(invoice.clone()).await.0, StatusCode::CONFLICT);
    w.post(&format!("{at}/accept"), json!({})).await;
    let pay = json!({ "clientId": "g1", "register": t.register, "payments": [{ "type": "cash", "amount": 283.5 }] });
    w.post(&format!("{at}/bill"), pay).await;
    let bill = ok(act(invoice).await);
    assert!(bill["pdf"].as_str().unwrap().starts_with("JVBER"));
    ok(act(json!({ "action": "rate", "order": oid, "rating": 4 })).await);
    let sold = format!("pos/items/{pizza}/sold-out");
    ok(w.hand(Method::POST, &sold, json!({ "soldOut": true }))
        .await);
    let menu = ok(w.page(&tok, None).await)["page"]["menu"].clone();
    let items = menu["items"].as_array().unwrap();
    let shown = items.iter().find(|i| i["id"] == pizza.as_str()).unwrap();
    assert_eq!(shown["soldOut"], true);
    assert_eq!(shown["rating"], json!({ "average": 4.0, "count": 1 }));
    assert_eq!(menu["rating"]["count"], 1);
    let late = act(order("9111111111", "")).await;
    assert_eq!(late.0, StatusCode::UNPROCESSABLE_ENTITY, "{}", late.1);
    // A coupon that applies by itself needs no code.
    let auto = json!({ "code": "QR5", "discountPct": 5, "auto": true, "active": true });
    w.add("coupons", auto).await;
    let cake = json!({ "action": "order", "lines": [{ "item": t.cake, "qty": 1 }] });
    let placed = ok(act(cake).await);
    let o = w
        .get(&format!("pos/orders/{}", placed["order"].as_str().unwrap()))
        .await;
    assert_eq!(o["values"]["coupon"], "QR5", "{o}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_log_keeps_who_did_what() {
    let w = World::new().await;
    let t = w.till().await;
    let shift = w.open(&t, 0.0).await;
    let mut b = cart(&t);
    b["clientId"] = json!("l1");
    b["payments"] = json!([{ "type": "cash", "amount": 472.5 }]);
    let sale = ok(w.hand(Method::POST, "pos/sales", b).await);
    let void = json!({ "reason": "wrong-bill", "approval": yes(&t) });
    w.post(&format!("pos/sales/{}/void", id(&sale)), void).await;
    let close = json!({ "closingCash": 0 });
    w.post(&format!("pos/shifts/{}/close", id(&shift)), close)
        .await;
    let all = w.log("").await;
    assert!(all.len() >= 6, "{all:?}");
    assert!(all[0].starts_with("Closed Till 1"), "{all:?}");
    let refunds = w.log("?about=refunds").await;
    assert_eq!(refunds.len(), 1);
    assert!(refunds[0].contains("approved by Mina"), "{refunds:?}");
    let mine = w.log("?who=till@cafe.test").await;
    assert_eq!(mine.len(), 1, "{mine:?}");
    let not_boss = w.hand(Method::GET, "pos/activity", Value::Null).await;
    assert_eq!(not_boss.0, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ai_app_works_the_counter() {
    let w = World::new().await;
    let t = w.till().await;
    let (table, pizza) = w.service(&t).await;
    w.open(&t, 0.0).await;
    w.rules(json!({ "counterQr": true })).await;
    let mut mcp = w.h.mcp().await;
    let said = |extra: Value, more: Value| {
        let mut v = json!({ "org": ORG, "reason": "Asked to" });
        for part in [extra, more] {
            v.as_object_mut()
                .unwrap()
                .extend(part.as_object().unwrap().clone());
        }
        v
    };
    let with = |extra: Value| said(extra, json!({}));
    let sure = |extra: Value| said(extra, json!({ "confirm": true }));
    let held = mcp.call("pos_hold_bill", with(cart(&t))).await.unwrap();
    let held_one = json!({ "id": held["id"], "discard": true });
    mcp.call("pos_resume_bill", with(held_one)).await.unwrap();
    let left = mcp.call("pos_held_bills", json!({ "org": ORG })).await;
    assert_eq!(left.unwrap()["holds"], json!([]));
    let qr = mcp.call("pos_show_qr", sure(cart(&t))).await.unwrap();
    w.captured(&w.asked().await, 47_250).await;
    let state = json!({ "id": qr["id"] });
    let paid = mcp.call("pos_qr_status", with(state)).await.unwrap();
    let sale = id(&paid["sale"]);
    let tea = json!({ "id": sale, "items": [{ "line": 0, "qty": 1 }], "method": "cash", "cause": "other" });
    let asked = mcp.call("pos_ask_refund", with(tea)).await.unwrap();
    let reply = json!({ "id": asked["id"], "approve": true, "approval": yes(&t) });
    let done = mcp.call("pos_answer_refund", sure(reply)).await.unwrap();
    assert_eq!(done["values"]["status"], "done");
    let rest = json!({ "id": sale, "amount": 10, "method": "original", "cause": "other", "approval": yes(&t) });
    let sent = mcp.call("pos_refund_sale", sure(rest)).await.unwrap();
    assert_eq!(sent["values"]["refunding"], 10.0);
    let new = json!({ "table": table, "lines": [{ "item": pizza, "qty": 1 }] });
    let o = mcp.call("pos_open_order", with(new)).await.unwrap();
    let to = w.add("tables", json!({ "name": "T9" })).await;
    let go = json!({ "id": o["id"], "table": to });
    mcp.call("pos_move_order", with(go)).await.unwrap();
    let one = json!({ "id": o["id"] });
    mcp.call("pos_send_to_kitchen", with(one)).await.unwrap();
    let off = json!({ "id": o["id"], "line": o["lines"][0]["id"], "cause": "other", "approval": yes(&t) });
    let off = mcp.call("pos_void_item", sure(off)).await.unwrap();
    assert_eq!(off["values"]["total"], 0.0);
    let new = json!({ "table": table, "lines": [{ "item": pizza, "qty": 1 }] });
    let o = mcp.call("pos_open_order", with(new)).await.unwrap();
    let code = json!({ "order": o["id"], "register": t.register });
    let code = mcp.call("pos_show_qr", sure(code)).await.unwrap();
    assert_eq!(code["amount"], 315.0);
    let end = json!({ "id": code["id"], "end": true });
    let ended = mcp.call("pos_qr_status", with(end)).await.unwrap();
    assert_eq!(ended["status"], "ended");
    let out = json!({ "id": pizza, "soldOut": true });
    mcp.call("pos_sold_out", with(out)).await.unwrap();
    let log = json!({ "org": ORG, "about": "items" });
    let log = mcp.call("pos_activity", log).await.unwrap();
    assert_eq!(log["lines"][0]["text"], "Marked Pizza sold out");
}
