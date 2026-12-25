//! Table service as the staff and the guests use it, against a real MongoDB: the menu, the floor, orders to the kitchen
//! and the bill, the table QR, the kitchen screen, the opening checks and an offer answered from its link.

use crate::tests::{ORG, Said, Till, World, ok};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

pub(crate) fn id(v: &Value) -> String {
    v["id"].as_str().unwrap_or_default().to_owned()
}

pub(crate) fn token(url: &str) -> String {
    url.rsplit("/s/").next().unwrap_or_default().to_owned()
}

impl World {
    /// Turns table service on, with a pizza on the menu and a table.
    pub(crate) async fn service(&self, t: &Till) -> (String, String) {
        let s = self.get("pos/settings").await;
        let on = json!({
            "shopName": "Corner Cafe", "discountLimit": 10, "requireShift": true, "tableService": true, "qrOrdering": true,
            "payOnline": true, "tellGuests": true, "utcOffset": "+00:00", "version": s["version"],
        });
        ok(self.boss(Method::PUT, "pos/settings", on).await);
        for (k, v) in [("tea", &t.tea), ("cake", &t.cake)] {
            let item = self.get(&format!("m/items/{v}")).await;
            let mut values = item["values"].clone();
            values["onMenu"] = json!(true);
            values["station"] = json!(if k == "tea" { "drinks" } else { "kitchen" });
            if k == "tea" {
                values["variants"] = json!("Small\nLarge | 20");
                values["modifiers"] = json!("Honey | 5");
            }
            ok(self
                .boss(
                    Method::PUT,
                    &format!("m/items/{v}"),
                    json!({ "values": values, "version": item["version"] }),
                )
                .await);
        }
        let table = self
            .add(
                "tables",
                json!({ "name": "T1", "area": "inside", "seats": 4 }),
            )
            .await;
        let pizza = self
            .add("items", json!({ "name": "Pizza", "price": 300, "tax": "gst-5", "onMenu": true, "station": "kitchen", "availableFrom": "00:00" }))
            .await;
        (table, pizza)
    }

    pub(crate) async fn page(&self, token: &str, body: Option<Value>) -> Said {
        let method = if body.is_some() {
            Method::POST
        } else {
            Method::GET
        };
        self.h
            .call(method, &format!("/api/t/{token}"), body, None)
            .await
    }
}

fn status(said: &Said) -> StatusCode {
    said.0
}

#[tokio::test(flavor = "multi_thread")]
async fn a_table_orders_the_kitchen_makes_it_and_the_bill_is_split() {
    let w = World::new().await;
    let t = w.till().await;
    let off = w
        .boss(
            Method::POST,
            "pos/orders",
            json!({ "table": "x", "lines": [] }),
        )
        .await;
    assert_eq!(status(&off), StatusCode::CONFLICT, "{}", off.1);
    let bad = w
        .boss(
            Method::POST,
            "m/items",
            json!({ "values": { "name": "Odd", "price": 1, "variants": "Big | lots" } }),
        )
        .await;
    assert_eq!(status(&bad), StatusCode::UNPROCESSABLE_ENTITY);
    let (table, pizza) = w.service(&t).await;
    let menu = w.get("pos/menu").await;
    assert_eq!(menu["items"].as_array().unwrap().len(), 3, "{menu}");
    for wrong in [
        json!({ "kind": "boat" }),
        json!({ "kind": "dine-in", "table": "none" }),
        json!({ "kind": "delivery", "lines": [] }),
        json!({ "kind": "takeaway", "lines": [] }),
    ] {
        let said = w.boss(Method::POST, "pos/orders", wrong.clone()).await;
        assert_eq!(
            status(&said),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{wrong} {}",
            said.1
        );
    }
    let first = json!({
        "kind": "dine-in", "table": table, "guestName": "Ida", "guestPhone": "+911234567890", "guests": 2,
        "lines": [{ "item": t.tea, "qty": 2, "variant": "Large", "modifiers": ["Honey"], "note": "no sugar" }, { "item": pizza, "qty": 1 }],
    });
    let o = ok(w.hand(Method::POST, "pos/orders", first).await);
    let oid = id(&o);
    assert_eq!(
        (
            o["values"]["status"].as_str(),
            o["lines"][0]["name"].as_str()
        ),
        (Some("open"), Some("Tea (Large) + Honey"))
    );
    let floor = w.get("pos/floor").await;
    assert_eq!(floor["tables"][0]["status"], "busy", "{floor}");
    let o = w
        .post(
            &format!("pos/orders/{oid}/lines"),
            json!({ "lines": [{ "item": t.cake, "qty": 1 }] }),
        )
        .await;
    let cake_line = o["lines"][2]["id"].as_str().unwrap().to_owned();
    w.post(
        &format!("pos/orders/{oid}/lines/{cake_line}"),
        json!({ "qty": 2, "note": "warm" }),
    )
    .await;
    w.post(
        &format!("pos/orders/{oid}/note"),
        json!({ "note": "Birthday" }),
    )
    .await;
    let sent = w.post(&format!("pos/orders/{oid}/send"), json!({})).await;
    assert_eq!(sent["values"]["status"], "preparing");
    let again = w
        .boss(Method::POST, &format!("pos/orders/{oid}/send"), json!({}))
        .await;
    assert_eq!(status(&again), StatusCode::CONFLICT);
    let locked = w
        .boss(
            Method::POST,
            &format!("pos/orders/{oid}/lines/{cake_line}"),
            json!({ "qty": 0 }),
        )
        .await;
    assert_eq!(status(&locked), StatusCode::CONFLICT);
    let board = w.get("pos/kitchen?station=kitchen").await;
    assert_eq!(board["tickets"].as_array().unwrap().len(), 1, "{board}");
    assert!(
        board["tickets"][0]["items"].to_string().contains("warm")
            && board["tickets"][0]["note"] == "Birthday"
    );
    let all = w.get("pos/kitchen").await;
    let tickets: Vec<String> = all["tickets"].as_array().unwrap().iter().map(id).collect();
    assert_eq!(tickets.len(), 2);
    for tk in &tickets {
        w.post(&format!("pos/tickets/{tk}/bump"), json!({})).await;
        w.post(&format!("pos/tickets/{tk}/bump"), json!({})).await;
    }
    let ready = w.get(&format!("pos/orders/{oid}")).await;
    assert_eq!(ready["values"]["status"], "ready", "{ready}");
    assert_eq!(
        w.h.told("pos.notices.created").await.last().unwrap()["kind"],
        "ready"
    );
    let back = w
        .post(&format!("pos/tickets/{}/recall", tickets[0]), json!({}))
        .await;
    assert_eq!(
        (
            back["values"]["status"].as_str(),
            back["values"]["recalled"].as_bool()
        ),
        (Some("preparing"), Some(true))
    );
    assert_eq!(
        w.get(&format!("pos/orders/{oid}")).await["values"]["status"],
        "preparing"
    );
    let not_yet = w
        .boss(
            Method::POST,
            &format!("pos/tickets/{}/recall", tickets[0]),
            json!({}),
        )
        .await;
    assert_eq!(status(&not_yet), StatusCode::CONFLICT);
    for _ in 0..2 {
        w.post(&format!("pos/tickets/{}/bump", tickets[0]), json!({}))
            .await;
    }
    let over = w
        .boss(
            Method::POST,
            &format!("pos/tickets/{}/bump", tickets[0]),
            json!({}),
        )
        .await;
    assert_eq!(status(&over), StatusCode::CONFLICT);
    w.post(
        &format!("pos/orders/{oid}/status"),
        json!({ "status": "served" }),
    )
    .await;
    let odd = w
        .boss(
            Method::POST,
            &format!("pos/orders/{oid}/status"),
            json!({ "status": "lost" }),
        )
        .await;
    assert_eq!(status(&odd), StatusCode::UNPROCESSABLE_ENTITY);

    let pizza_line = w.get(&format!("pos/orders/{oid}")).await["lines"][1]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for parts in [
        json!([]),
        json!([{ "line": pizza_line, "qty": 5 }]),
        json!([{ "line": "none", "qty": 1 }]),
    ] {
        let said = w
            .boss(
                Method::POST,
                &format!("pos/orders/{oid}/split"),
                json!({ "parts": parts }),
            )
            .await;
        assert_eq!(
            status(&said),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            said.1
        );
    }
    let split = w
        .post(
            &format!("pos/orders/{oid}/split"),
            json!({ "parts": [{ "line": pizza_line, "qty": 1 }] }),
        )
        .await;
    let other = id(&split["other"]);
    assert_eq!(
        (
            split["order"]["lines"].as_array().unwrap().len(),
            split["other"]["lines"].as_array().unwrap().len()
        ),
        (2, 1)
    );
    let shift = w.open(&t, 0.0).await;
    assert!(
        shift["values"]["checks"]
            .as_str()
            .unwrap()
            .contains("not OK"),
        "{shift}"
    );
    let quote = w
        .post(
            &format!("pos/orders/{other}/quote"),
            json!({ "register": t.register }),
        )
        .await;
    let pay = |total: &Value, cid: &str| json!({ "clientId": cid, "register": t.register, "payments": [{ "type": "card", "amount": total }] });
    let billed = w
        .post(
            &format!("pos/orders/{other}/bill"),
            pay(&quote["total"], "b1"),
        )
        .await;
    assert_eq!(billed["order"]["values"]["status"], "billed", "{billed}");
    assert_eq!(billed["sale"]["values"]["customerName"], "Ida");
    for path in ["quote", "bill"] {
        let said = w
            .boss(
                Method::POST,
                &format!("pos/orders/{other}/{path}"),
                pay(&quote["total"], "b2"),
            )
            .await;
        assert_eq!(status(&said), StatusCode::CONFLICT, "{path}");
    }
    let third = ok(w
        .hand(
            Method::POST,
            "pos/orders",
            json!({ "kind": "dine-in", "table": table, "lines": [{ "item": t.cake, "qty": 1 }] }),
        )
        .await);
    for (from, code) in [
        (oid.clone(), StatusCode::UNPROCESSABLE_ENTITY),
        (other.clone(), StatusCode::CONFLICT),
    ] {
        let said = w
            .boss(
                Method::POST,
                &format!("pos/orders/{oid}/merge"),
                json!({ "from": from }),
            )
            .await;
        assert_eq!(status(&said), code, "{}", said.1);
    }
    let merged = w
        .post(
            &format!("pos/orders/{oid}/merge"),
            json!({ "from": id(&third) }),
        )
        .await;
    assert_eq!(merged["lines"].as_array().unwrap().len(), 3);
    assert_eq!(
        w.get(&format!("pos/orders/{}", id(&third))).await["values"]["status"],
        "cancelled"
    );
    let quote = w
        .post(
            &format!("pos/orders/{oid}/quote"),
            json!({ "register": t.register }),
        )
        .await;
    w.post(
        &format!("pos/orders/{oid}/bill"),
        pay(&quote["total"], "b3"),
    )
    .await;
    let tasks = w.get("m/requests").await;
    let clear = tasks["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["values"]["kind"] == "clear")
        .cloned()
        .unwrap();
    assert_eq!(
        w.get("pos/floor").await["tables"][0]["calls"][0]["kind"],
        "clear"
    );
    w.post(&format!("pos/requests/{}/done", id(&clear)), json!({}))
        .await;
    let twice = w
        .boss(
            Method::POST,
            &format!("pos/requests/{}/done", id(&clear)),
            json!({}),
        )
        .await;
    assert_eq!(status(&twice), StatusCode::CONFLICT);
    let visits = w.get("m/sessions").await;
    assert_eq!(
        (
            visits["items"][0]["values"]["status"].as_str(),
            visits["items"][0]["values"]["orders"].as_f64()
        ),
        (Some("closed"), Some(2.0))
    );
    assert_eq!(
        w.get(&format!("m/tables/{table}")).await["values"]["status"],
        "free"
    );
    let today = w.get("pos/today").await;
    assert_eq!(
        (
            today["orders"].as_u64(),
            today["byStatus"]["billed"].as_u64()
        ),
        (Some(3), Some(2)),
        "{today}"
    );
    let live = w.get("pos/live").await;
    assert_eq!(live["sales"]["bills"], 2, "{live}");
    let gone = w
        .boss(
            Method::POST,
            &format!("pos/orders/{oid}/lines"),
            json!({ "lines": [{ "item": t.tea, "qty": 1 }] }),
        )
        .await;
    assert_eq!(status(&gone), StatusCode::CONFLICT);
}

#[tokio::test(flavor = "multi_thread")]
async fn tables_move_take_calls_and_cancel() {
    let w = World::new().await;
    let t = w.till().await;
    let (table, _) = w.service(&t).await;
    let moved = w
        .post(
            &format!("pos/tables/{table}/place"),
            json!({ "x": 120, "y": 33.33 }),
        )
        .await;
    assert_eq!(
        (moved["values"]["x"].as_f64(), moved["values"]["y"].as_f64()),
        (Some(100.0), Some(33.3))
    );
    let seats = w
        .boss(
            Method::POST,
            "m/tables",
            json!({ "values": { "name": "Big", "seats": 900 } }),
        )
        .await;
    assert_eq!(status(&seats), StatusCode::UNPROCESSABLE_ENTITY);
    w.post(
        &format!("pos/tables/{table}/status"),
        json!({ "status": "reserved" }),
    )
    .await;
    let wrong = w
        .boss(
            Method::POST,
            &format!("pos/tables/{table}/status"),
            json!({ "status": "gone" }),
        )
        .await;
    assert_eq!(status(&wrong), StatusCode::UNPROCESSABLE_ENTITY);
    let call = w
        .post(
            "pos/requests",
            json!({ "table": table, "kind": "water", "note": "Two glasses" }),
        )
        .await;
    let same = w
        .post(
            "pos/requests",
            json!({ "table": table, "kind": "water", "note": "Two glasses" }),
        )
        .await;
    assert_eq!(id(&call), id(&same));
    for body in [
        json!({ "table": "none", "kind": "water" }),
        json!({ "table": table, "kind": "dance" }),
    ] {
        assert_eq!(
            status(&w.boss(Method::POST, "pos/requests", body).await),
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let o = ok(w
        .hand(
            Method::POST,
            "pos/orders",
            json!({ "table": table, "lines": [{ "item": t.cake, "qty": 1 }] }),
        )
        .await);
    let busy = w
        .boss(
            Method::POST,
            &format!("pos/tables/{table}/status"),
            json!({ "status": "free" }),
        )
        .await;
    assert_eq!(status(&busy), StatusCode::CONFLICT);
    let none = w
        .boss(
            Method::POST,
            &format!("pos/orders/{}/lines/none", id(&o)),
            json!({ "qty": 1 }),
        )
        .await;
    assert_eq!(status(&none), StatusCode::NOT_FOUND);
    let line = o["lines"][0]["id"].as_str().unwrap().to_owned();
    let many = w
        .boss(
            Method::POST,
            &format!("pos/orders/{}/lines/{line}", id(&o)),
            json!({ "qty": 5000 }),
        )
        .await;
    assert_eq!(status(&many), StatusCode::UNPROCESSABLE_ENTITY);
    let emptied = w
        .post(
            &format!("pos/orders/{}/lines/{line}", id(&o)),
            json!({ "qty": 0 }),
        )
        .await;
    assert_eq!(
        (
            emptied["lines"].as_array().unwrap().len(),
            emptied["values"]["total"].as_f64()
        ),
        (0, Some(0.0))
    );
    let nothing = w
        .boss(
            Method::POST,
            &format!("pos/orders/{}/send", id(&o)),
            json!({}),
        )
        .await;
    assert_eq!(status(&nothing), StatusCode::CONFLICT);
    w.post(
        &format!("pos/orders/{}/status", id(&o)),
        json!({ "status": "cancelled" }),
    )
    .await;
    assert_eq!(
        w.get(&format!("m/tables/{table}")).await["values"]["status"],
        "free"
    );
    let to_go = ok(w.hand(Method::POST, "pos/orders", json!({ "kind": "delivery", "address": "Main street 1", "lines": [{ "item": t.cake, "qty": 1 }] })).await);
    let ready = w
        .post(
            &format!("pos/orders/{}/status", id(&to_go)),
            json!({ "status": "ready" }),
        )
        .await;
    assert_eq!(ready["values"]["status"], "ready");
    w.post(
        &format!("pos/tables/{table}/status"),
        json!({ "status": "free" }),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn guests_order_call_pay_and_rate_from_the_table_qr() {
    let w = World::new().await;
    let t = w.till().await;
    let (table, pizza) = w.service(&t).await;
    let not_boss = w
        .hand(
            Method::POST,
            &format!("pos/tables/{table}/qr"),
            json!({ "renew": true }),
        )
        .await;
    assert_eq!(status(&not_boss), StatusCode::FORBIDDEN);
    let old = w.post(&format!("pos/tables/{table}/qr"), json!({})).await;
    let made = w
        .post(&format!("pos/tables/{table}/qr"), json!({ "renew": true }))
        .await;
    assert_eq!(
        w.post(&format!("pos/tables/{table}/qr"), json!({})).await["url"],
        made["url"]
    );
    assert_eq!(
        status(&w.page(&token(old["url"].as_str().unwrap()), None).await),
        StatusCode::GONE
    );
    let tok = token(made["url"].as_str().unwrap());
    let page = ok(w.page(&tok, None).await);
    assert_eq!(
        (
            page["page"]["ordering"].as_bool(),
            page["page"]["table"]["name"].as_str()
        ),
        (Some(true), Some("T1")),
        "{page}"
    );
    assert!(
        page["page"]["calls"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["value"] != "clear")
    );
    let order = |lines: Value| json!({ "action": "order", "name": "Ravi", "phone": "+919000000000", "lines": lines });
    let hidden = w
        .add("items", json!({ "name": "Secret", "price": 10 }))
        .await;
    let refused = w
        .page(&tok, Some(order(json!([{ "item": hidden, "qty": 1 }]))))
        .await;
    assert_eq!(
        status(&refused),
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.1
    );
    let placed = ok(w
        .page(&tok, Some(order(json!([{ "item": pizza, "qty": 1 }]))))
        .await);
    let oid = placed["order"].as_str().unwrap().to_owned();
    for path in ["send", "bill"] {
        let said = w
            .boss(Method::POST, &format!("pos/orders/{oid}/{path}"), json!({}))
            .await;
        assert_eq!(status(&said), StatusCode::CONFLICT, "{path}");
    }
    let early = w
        .page(
            &tok,
            Some(json!({ "action": "rate", "order": oid, "rating": 5 })),
        )
        .await;
    assert_eq!(status(&early), StatusCode::CONFLICT);
    let accepted = w.post(&format!("pos/orders/{oid}/accept"), json!({})).await;
    assert_eq!(accepted["values"]["status"], "preparing");
    let twice = w
        .boss(Method::POST, &format!("pos/orders/{oid}/accept"), json!({}))
        .await;
    assert_eq!(status(&twice), StatusCode::CONFLICT);
    assert_eq!(w.h.told("pos.notices.created").await[0]["kind"], "accepted");
    let other = ok(w
        .page(&tok, Some(order(json!([{ "item": pizza, "qty": 2 }]))))
        .await);
    let declined = w
        .post(
            &format!("pos/orders/{}/decline", other["order"].as_str().unwrap()),
            json!({}),
        )
        .await;
    assert_eq!(declined["values"]["status"], "cancelled");
    let no_more = w
        .boss(
            Method::POST,
            &format!("pos/orders/{}/decline", other["order"].as_str().unwrap()),
            json!({}),
        )
        .await;
    assert_eq!(status(&no_more), StatusCode::CONFLICT);
    let call = ok(w
        .page(
            &tok,
            Some(json!({ "action": "call", "kind": "bill", "note": "Card please" })),
        )
        .await);
    assert!(call["call"].is_string());
    for body in [
        json!({ "action": "call", "kind": "clear" }),
        json!({ "action": "dance" }),
        json!({ "action": 3 }),
    ] {
        let said = w.page(&tok, Some(body.clone())).await;
        assert_eq!(status(&said), StatusCode::BAD_REQUEST, "{body}");
    }
    let stranger = w
        .page(&tok, Some(json!({ "action": "pay", "order": "elsewhere" })))
        .await;
    assert_eq!(status(&stranger), StatusCode::NOT_FOUND);
    let asked = ok(w
        .page(&tok, Some(json!({ "action": "pay", "order": oid })))
        .await);
    assert_eq!(asked["status"], "waiting");
    let again = ok(w
        .page(&tok, Some(json!({ "action": "pay", "order": oid })))
        .await);
    assert_eq!(again["status"], "waiting");
    let request = w.h.told("pos.payment-requests.created").await[0].clone();
    assert_eq!(
        (request["kind"].as_str(), request["returnUrl"].as_str()),
        (Some("checkout"), made["url"].as_str()),
        "{request}"
    );
    let req = request["requestId"].as_str().unwrap().to_owned();
    let tell = |kind: &str, values: Value| {
        let data =
            json!({ "id": "x", "source": format!("pos.payment-requests:{req}"), "values": values });
        Envelope::new(kind, "integrations", ORG, "integrations", 1, data)
    };
    w.h.send(tell(
        crate::pay::PAGES,
        json!({ "status": "open", "url": "https://pay.example/p1" }),
    ))
    .await;
    let view = ok(w.page(&tok, None).await);
    let mine = view["page"]["orders"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == oid.as_str())
        .cloned()
        .unwrap();
    assert_eq!(mine["pay"]["url"], "https://pay.example/p1", "{mine}");
    let open = ok(w
        .page(&tok, Some(json!({ "action": "pay", "order": oid })))
        .await);
    assert_eq!(open["url"], "https://pay.example/p1");
    let total = w.get(&format!("pos/orders/{oid}")).await["values"]["total"]
        .as_f64()
        .unwrap();
    #[allow(clippy::cast_possible_truncation)]
    let cents = (total * 100.0).round() as i64;
    w.h.send(tell(
        crate::pay::PAYMENTS,
        json!({ "status": "captured", "amount": cents, "currency": "INR" }),
    ))
    .await;
    w.h.send(Envelope::new(
        crate::pay::PAYMENTS,
        "integrations",
        ORG,
        "integrations",
        1,
        json!({ "source": "pos.payment-requests:none", "values": {} }),
    ))
    .await;
    w.h.send(Envelope::new(
        crate::pay::PAYMENTS,
        "ecomm",
        ORG,
        "ecomm",
        1,
        json!({}),
    ))
    .await;
    let paid = w.get(&format!("pos/orders/{oid}")).await;
    assert_eq!(
        (
            paid["values"]["payment"].as_str(),
            paid["pay"]["status"].as_str()
        ),
        (Some("online"), Some("paid")),
        "{paid}"
    );
    let done = w
        .page(&tok, Some(json!({ "action": "pay", "order": oid })))
        .await;
    assert_eq!(status(&done), StatusCode::CONFLICT);
    w.post(
        &format!("pos/orders/{oid}/status"),
        json!({ "status": "served" }),
    )
    .await;
    for (rating, code) in [
        (7, StatusCode::UNPROCESSABLE_ENTITY),
        (5, StatusCode::OK),
        (4, StatusCode::CONFLICT),
    ] {
        let said = w
            .page(
                &tok,
                Some(json!({ "action": "rate", "order": oid, "rating": rating, "note": "Lovely" })),
            )
            .await;
        assert_eq!(status(&said), code, "{rating} {}", said.1);
    }
    assert_eq!(w.get("pos/today").await["rating"], 5.0);
    let s = w.get("pos/settings").await;
    let quiet = json!({ "shopName": "Corner Cafe", "discountLimit": 10, "tableService": true, "qrOrdering": false, "version": s["version"] });
    ok(w.boss(Method::PUT, "pos/settings", quiet).await);
    let closed = w
        .page(&tok, Some(order(json!([{ "item": pizza, "qty": 1 }]))))
        .await;
    assert_eq!(status(&closed), StatusCode::CONFLICT);
    let no_pay = w
        .page(&tok, Some(json!({ "action": "pay", "order": oid })))
        .await;
    assert_eq!(status(&no_pay), StatusCode::CONFLICT);
    assert_eq!(ok(w.page(&tok, None).await)["page"]["menu"], Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kitchen_screen_pairs_and_bumps_its_station() {
    let w = World::new().await;
    let t = w.till().await;
    let (table, pizza) = w.service(&t).await;
    let code = w
        .post(
            "pos/devices",
            json!({ "name": "Kitchen screen", "kind": "kitchen", "station": "kitchen" }),
        )
        .await;
    let paired = ok(w.pair(code["code"].as_str().unwrap()).await);
    let tok = paired["token"].as_str().unwrap().to_owned();
    let o = ok(w.hand(Method::POST, "pos/orders", json!({ "table": table, "lines": [{ "item": pizza, "qty": 1 }, { "item": t.tea, "qty": 1 }] })).await);
    w.post(&format!("pos/orders/{}/send", id(&o)), json!({}))
        .await;
    let board = ok(w
        .device(
            &tok,
            Method::GET,
            "device/kitchen?station=drinks",
            Value::Null,
        )
        .await);
    assert_eq!(
        (
            board["tickets"].as_array().unwrap().len(),
            board["device"]["name"].as_str()
        ),
        (1, Some("Kitchen screen")),
        "{board}"
    );
    let ticket = id(&board["tickets"][0]);
    let bumped = ok(w
        .device(
            &tok,
            Method::POST,
            &format!("device/tickets/{ticket}/bump"),
            json!({}),
        )
        .await);
    assert_eq!(bumped["values"]["status"], "preparing");
    w.device(
        &tok,
        Method::POST,
        &format!("device/tickets/{ticket}/bump"),
        json!({}),
    )
    .await;
    let back = ok(w
        .device(
            &tok,
            Method::POST,
            &format!("device/tickets/{ticket}/recall"),
            json!({}),
        )
        .await);
    assert_eq!(back["values"]["recalled"], true);
    let nobody = w
        .device("wrong", Method::GET, "device/kitchen", Value::Null)
        .await;
    assert_eq!(status(&nobody), StatusCode::UNAUTHORIZED);
    let other = w
        .post("pos/devices", json!({ "name": "Bar", "kind": "kitchen" }))
        .await;
    let bar = ok(w.pair(other["code"].as_str().unwrap()).await);
    let all = ok(w
        .device(
            bar["token"].as_str().unwrap(),
            Method::GET,
            "device/kitchen",
            Value::Null,
        )
        .await);
    assert_eq!(all["tickets"].as_array().unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn opening_checks_say_what_is_wrong() {
    let w = World::new().await;
    let t = w.till().await;
    let found = w
        .get(&format!(
            "pos/shifts/checks?register={}&cash=50",
            t.register
        ))
        .await;
    let wrong: Vec<&str> = found["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["ok"] == false)
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(wrong, ["device", "printer", "settings"], "{found}");
    let s = w.get("pos/settings").await;
    let set = json!({ "shopName": "Corner Cafe", "discountLimit": 10, "defaultTax": "gst-5", "printer": "Front", "cashFloat": 100, "version": s["version"] });
    ok(w.boss(Method::PUT, "pos/settings", set).await);
    for (zone, code) in [
        ("+5", StatusCode::UNPROCESSABLE_ENTITY),
        ("x05:30", StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let s = w.get("pos/settings").await;
        let said = w.boss(Method::PUT, "pos/settings", json!({ "shopName": "Cafe", "discountLimit": 10, "utcOffset": zone, "version": s["version"] })).await;
        assert_eq!(status(&said), code, "{zone}");
    }
    let s = w.get("pos/settings").await;
    let float = w.boss(Method::PUT, "pos/settings", json!({ "shopName": "Cafe", "discountLimit": 10, "cashFloat": -1, "version": s["version"] })).await;
    assert_eq!(status(&float), StatusCode::UNPROCESSABLE_ENTITY);
    let code = w
        .post(
            "pos/devices",
            json!({ "name": "Till tablet", "kind": "counter", "register": t.register }),
        )
        .await;
    ok(w.pair(code["code"].as_str().unwrap()).await);
    let found = w
        .get(&format!(
            "pos/shifts/checks?register={}&cash=50",
            t.register
        ))
        .await;
    assert_eq!(
        found["summary"], "1 of 5 not OK: Cash in the drawer",
        "{found}"
    );
    let shift = w.open(&t, 100.0).await;
    assert_eq!(shift["values"]["checks"], "All 5 checks OK");
    let busy = w
        .get(&format!(
            "pos/shifts/checks?register={}&cash=100",
            t.register
        ))
        .await;
    assert_eq!(busy["checks"][0]["ok"], false);
    let none = w.get("pos/shifts/checks?register=none").await;
    assert_eq!(
        none["checks"][0]["problem"],
        "Choose a register that is in use."
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_offer_is_answered_once_from_its_link() {
    let w = World::new().await;
    w.till().await;
    let offer = |email: &str| json!({ "title": "Wedding lunch", "kind": "package", "party": "Asha", "partyEmail": email, "amount": 5000, "terms": "40 guests" });
    let no_mail = w.post("pos/offers", offer("")).await;
    let said = w
        .boss(
            Method::POST,
            &format!("pos/offers/{}/send", id(&no_mail)),
            json!({}),
        )
        .await;
    assert_eq!(status(&said), StatusCode::UNPROCESSABLE_ENTITY);
    let o = w.post("pos/offers", offer("asha@example.com")).await;
    w.post(
        &format!("pos/offers/{}/counter", id(&o)),
        json!({ "amount": 4500 }),
    )
    .await;
    let sent = w
        .post(&format!("pos/offers/{}/send", id(&o)), json!({}))
        .await;
    let mail = w.h.told("pos.notices.created").await[0].clone();
    assert_eq!(
        (mail["channel"].as_str(), mail["email"].as_str()),
        (Some("email"), Some("asha@example.com"))
    );
    let tok = token(sent["url"].as_str().unwrap());
    let page = ok(w.page(&tok, None).await);
    assert_eq!(
        (
            page["page"]["title"].as_str(),
            page["page"]["counterAmount"].as_f64()
        ),
        (Some("Wedding lunch"), Some(4500.0)),
        "{page}"
    );
    let odd = w.page(&tok, Some(json!({ "answer": "maybe" }))).await;
    assert_eq!(status(&odd), StatusCode::UNPROCESSABLE_ENTITY);
    let yes = ok(w.page(&tok, Some(json!({ "answer": "accept" }))).await);
    assert_eq!(yes["status"], "accepted");
    assert_eq!(
        status(&w.page(&tok, Some(json!({ "answer": "decline" }))).await),
        StatusCode::GONE
    );
    let two = w.post("pos/offers", offer("ben@example.com")).await;
    let link = w
        .post(&format!("pos/offers/{}/send", id(&two)), json!({}))
        .await;
    let no = ok(w
        .page(
            &token(link["url"].as_str().unwrap()),
            Some(json!({ "answer": "decline" })),
        )
        .await);
    assert_eq!(no["status"], "declined");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ai_app_serves_tables() {
    let w = World::new().await;
    let t = w.till().await;
    let (table, pizza) = w.service(&t).await;
    let mut mcp = w.h.mcp().await;
    let read = |extra: Value| {
        let mut v = json!({ "org": ORG });
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().cloned().unwrap_or_default());
        v
    };
    let write = |extra: Value| {
        let mut v = json!({ "org": ORG, "reason": "Asked to" });
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().cloned().unwrap_or_default());
        v
    };
    let sure = |extra: Value| {
        let mut v = json!({ "org": ORG, "reason": "Asked to", "confirm": true });
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().cloned().unwrap_or_default());
        v
    };
    assert_eq!(
        mcp.call("pos_menu", read(json!({}))).await.unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let o = mcp.call("pos_open_order", write(json!({ "table": table, "lines": [{ "item": pizza, "qty": 1 }, { "item": t.cake, "qty": 2 }] }))).await.unwrap();
    let oid = id(&o);
    mcp.call(
        "pos_add_to_order",
        write(json!({ "id": oid, "lines": [{ "item": t.tea, "qty": 1 }] })),
    )
    .await
    .unwrap();
    mcp.call("pos_send_to_kitchen", write(json!({ "id": oid })))
        .await
        .unwrap();
    let board = mcp
        .call("pos_kitchen", read(json!({ "station": "kitchen" })))
        .await
        .unwrap();
    let ticket = id(&board["tickets"][0]);
    mcp.call("pos_bump_ticket", write(json!({ "id": ticket })))
        .await
        .unwrap();
    mcp.call("pos_recall_ticket", write(json!({ "id": ticket })))
        .await
        .unwrap_err();
    mcp.call("pos_bump_ticket", write(json!({ "id": ticket })))
        .await
        .unwrap();
    mcp.call("pos_recall_ticket", write(json!({ "id": ticket })))
        .await
        .unwrap();
    mcp.call(
        "pos_order_status",
        write(json!({ "id": oid, "status": "served" })),
    )
    .await
    .unwrap();
    let full = mcp
        .call("pos_get_order", read(json!({ "id": oid })))
        .await
        .unwrap();
    let cake = full["lines"][1]["id"].as_str().unwrap().to_owned();
    let split = mcp
        .call(
            "pos_split_order",
            write(json!({ "id": oid, "parts": [{ "line": cake, "qty": 1 }] })),
        )
        .await
        .unwrap();
    mcp.call(
        "pos_merge_orders",
        write(json!({ "id": oid, "from": id(&split["other"]) })),
    )
    .await
    .unwrap();
    w.open(&t, 0.0).await;
    let quote = w
        .post(
            &format!("pos/orders/{oid}/quote"),
            json!({ "register": t.register }),
        )
        .await;
    let bill = json!({ "id": oid, "register": t.register, "payments": [{ "type": "upi", "amount": quote["total"] }] });
    let billed = mcp.call("pos_bill_order", sure(bill)).await.unwrap();
    assert_eq!(billed["order"]["values"]["status"], "billed");
    let floor = mcp.call("pos_floor", read(json!({}))).await.unwrap();
    let task = floor["tables"][0]["calls"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    mcp.call("pos_call_done", write(json!({ "id": task })))
        .await
        .unwrap();
    mcp.call(
        "pos_table_call",
        write(json!({ "table": table, "kind": "waiter" })),
    )
    .await
    .unwrap();
    let qr = mcp
        .call(
            "pos_set_table",
            write(json!({ "id": table, "status": "reserved" })),
        )
        .await
        .unwrap();
    assert!(qr["url"].as_str().unwrap().contains("/s/"));
    let live = mcp.call("pos_live_desk", read(json!({}))).await.unwrap();
    assert_eq!(live["calls"][0]["table"], "T1", "{live}");
    let checks = mcp
        .call(
            "pos_opening_checks",
            read(json!({ "register": t.register })),
        )
        .await
        .unwrap();
    assert_eq!(checks["checks"].as_array().unwrap().len(), 5);
    let qr_order = mcp
        .call(
            "pos_open_order",
            write(json!({ "table": table, "lines": [{ "item": pizza, "qty": 1 }] })),
        )
        .await
        .unwrap();
    mcp.call(
        "pos_answer_qr_order",
        write(json!({ "id": id(&qr_order), "status": "accept" })),
    )
    .await
    .unwrap_err();
    mcp.call(
        "pos_answer_qr_order",
        write(json!({ "id": id(&qr_order), "status": "decline" })),
    )
    .await
    .unwrap_err();
    let offer = w.post("pos/offers", json!({ "title": "Party", "kind": "package", "party": "Ida", "partyEmail": "ida@example.com", "amount": 100 })).await;
    let sent = mcp
        .call("pos_send_offer", sure(json!({ "id": id(&offer) })))
        .await
        .unwrap();
    assert!(sent["url"].is_string());
}
