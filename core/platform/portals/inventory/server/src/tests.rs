//! The portal as its team, the kitchen of Dine and AI apps use it, against a real MongoDB.

use crate::kit::{Get, vals};
use crate::{DEFINITION, Inventory, buying, morning};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::records::RecordView;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

mod suppliers;

const ORG: &str = "acme";
const BOSS: &str = "owner@acme.test";
const HAND: &str = "store@acme.test";

type Said = (StatusCode, Value);

fn ok(said: Said) -> Value {
    assert!(said.0.is_success(), "{} {}", said.0, said.1);
    said.1
}

fn id(v: &Value) -> String {
    let id = v["id"].as_str();
    id.unwrap_or_else(|| panic!("no id in {v}")).to_owned()
}

/// The problem with one field of a 422.
fn field(said: &Said, name: &str) -> String {
    assert_eq!(said.0, 422, "{}", said.1);
    let why = said.1["fields"][name].as_str();
    why.unwrap_or_else(|| panic!("no {name} in {}", said.1))
        .to_owned()
}

/// A shop and a warehouse, a supplier, and rice that runs low below five kilograms.
struct World {
    h: Harness,
    shop: String,
    shed: String,
    farm: String,
    rice: String,
}

impl World {
    async fn new() -> Self {
        let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Inventory))).await;
        for org in [ORG, "other"] {
            h.send(org_event(org, 1, org)).await;
        }
        h.send(member_event(ORG, BOSS, "owner", &["inventory"], 1))
            .await;
        h.send(member_event(ORG, HAND, "member", &["inventory"], 1))
            .await;
        let mut w = Self {
            h,
            shop: String::new(),
            shed: String::new(),
            farm: String::new(),
            rice: String::new(),
        };
        w.shed = w
            .make(
                "stores",
                json!({ "name": "Shed", "kind": "warehouse", "active": true }),
            )
            .await;
        w.shop = w
            .make(
                "stores",
                json!({ "name": "Shop", "address": "1 Hill Road", "main": true, "active": true }),
            )
            .await;
        w.farm = w.make("suppliers", json!({ "name": "Farm", "email": "farm@example.test", "phone": "+919876543210", "days": 3, "active": true })).await;
        w.rice = w.make("items", json!({ "name": "Rice", "sku": "R1", "category": "ingredients", "unit": "kg", "cost": 40, "reorderAt": 5, "reorderTo": 20, "supplier": w.farm, "active": true })).await;
        w
    }

    async fn call(&self, who: &str, method: Method, path: &str, body: Value) -> Said {
        let body = (method != Method::GET).then_some(body);
        let path = format!("/api/o/{ORG}/{path}");
        self.h
            .call(method, &path, body, Some(&sso(who, false)))
            .await
    }

    async fn post(&self, who: &str, path: &str, body: Value) -> Said {
        self.call(who, Method::POST, &format!("inventory/{path}"), body)
            .await
    }

    async fn get(&self, path: &str) -> Value {
        ok(self
            .call(HAND, Method::GET, &format!("inventory/{path}"), json!({}))
            .await)
    }

    async fn save(&self, module: &str, v: Value) -> Said {
        self.call(
            BOSS,
            Method::POST,
            &format!("m/{module}"),
            json!({ "values": v }),
        )
        .await
    }

    async fn make(&self, module: &str, v: Value) -> String {
        id(&ok(self.save(module, v).await))
    }

    async fn rules(&self, more: Value) {
        let mut rules = self.get("settings").await;
        rules.as_object_mut().unwrap().extend(vals(more));
        ok(self
            .call(BOSS, Method::PUT, "inventory/settings", rules)
            .await);
    }

    async fn all(&self, module: &str) -> Vec<RecordView> {
        self.h
            .records
            .all(ORG, module, &serde_json::Map::new())
            .await
            .unwrap()
    }

    async fn one(&self, module: &str, id: &str) -> RecordView {
        self.h.records.get(ORG, module, id).await.unwrap().unwrap()
    }

    async fn moved(&self, kind: &str, quantity: f64, more: Value) -> Said {
        let mut m = json!({ "item": self.rice, "kind": kind, "quantity": quantity });
        m.as_object_mut().unwrap().extend(vals(more));
        self.post(HAND, "moves", m).await
    }

    /// Stock, average cost, worth and whether rice runs low.
    async fn rice(&self) -> (f64, f64, f64, bool) {
        let i = self.one("items", &self.rice).await;
        (i.f("onHand"), i.f("cost"), i.f("worth"), i.yes("low"))
    }

    async fn used(&self, record: &str, item: &str, quantity: f64) {
        let v = json!({ "name": "Rice", "item": item, "quantity": quantity, "ticket": "K1" });
        let data =
            json!({ "id": record, "title": "Rice", "values": v, "changed": [], "source": null });
        self.h
            .send(Envelope::new(
                "dine.usage.created",
                "dine",
                ORG,
                "system",
                0,
                data,
            ))
            .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stock_moves_and_adds_up() {
    let w = World::new().await;
    ok(w.moved("received", 10.0, json!({ "cost": 50 })).await);
    assert_eq!(w.rice().await, (10.0, 50.0, 500.0, false));
    ok(w.moved("received", 10.0, json!({ "cost": 60 })).await);
    assert_eq!(w.rice().await, (20.0, 55.0, 1100.0, false));
    ok(w.moved("used", 2.5, json!({})).await);
    field(&w.moved("wasted", 1.0, json!({})).await, "note");
    ok(w.moved("wasted", 1.0, json!({ "note": "Wet" })).await);
    let last = w.all("moves").await.pop().unwrap();
    assert_eq!((last.f("quantity"), last.f("worth")), (-1.0, 55.0));

    // To the shed and back into the books: the total stays.
    let there = json!({ "item": w.rice, "from": w.shop, "to": w.shed, "quantity": 12 });
    ok(w.post(HAND, "transfers", there.clone()).await);
    assert_eq!(w.rice().await.0, 16.5);
    let short = w.post(HAND, "transfers", there).await;
    assert_eq!(short.0, 409);
    assert_eq!(short.1["error"], "Only 4.5 kg of Rice are here.");
    let page = w.get(&format!("stock/{}", w.rice)).await;
    let mut there: Vec<f64> = page["levels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["values"]["quantity"].as_f64().unwrap())
        .collect();
    there.sort_by(f64::total_cmp);
    assert_eq!(there, [4.5, 12.0]);
    assert_eq!(page["moves"][0]["values"]["kind"], "moved-in");
    let shed = w.get(&format!("stock?store={}", w.shed)).await;
    assert_eq!(
        (&shed["items"][0]["quantity"], &shed["items"][0]["worth"]),
        (&json!(12.0), &json!(660.0))
    );
    assert_eq!(w.get("stock").await["items"][0]["quantity"], 16.5);

    // No more than there is, unless the rules allow it.
    assert_eq!(w.moved("sold", 5.0, json!({})).await.0, 409);
    w.rules(json!({ "belowZero": true })).await;
    ok(w.moved("sold", 5.0, json!({})).await);
    ok(w.moved("returned", 8.0, json!({ "store": w.shed })).await);
    assert_eq!(w.rice().await, (3.5, 55.0, 192.5, true));

    for (kind, quantity, more, name) in [
        ("eaten", 1.0, json!({}), "kind"),
        ("used", 0.0, json!({}), "quantity"),
        ("received", 1.0, json!({ "cost": -1 }), "cost"),
        ("used", 1.0, json!({ "note": "x".repeat(501) }), "note"),
    ] {
        field(&w.moved(kind, quantity, more).await, name);
    }
    assert_eq!(
        w.moved("used", 1.0, json!({ "store": "nowhere" })).await.0,
        404
    );
    let same = json!({ "item": w.rice, "from": w.shop, "to": w.shop, "quantity": 1 });
    field(&w.post(HAND, "transfers", same).await, "to");
    let stranger =
        w.h.call(
            Method::GET,
            "/api/o/other/inventory/stock",
            None,
            Some(&sso(HAND, false)),
        )
        .await;
    assert!(stranger.0.is_client_error());

    // The totals are the portal's own, also on the generic screens.
    let now = w.one("items", &w.rice).await;
    let mut v = json!({ "values": now.values, "version": now.version });
    v["values"]["onHand"] = json!(999);
    v["values"]["reorderAt"] = json!(2);
    ok(w.call(BOSS, Method::PUT, &format!("m/items/{}", w.rice), v)
        .await);
    assert_eq!(w.rice().await, (3.5, 55.0, 192.5, false));
    field(
        &w.save(
            "items",
            json!({ "name": "Odd", "unit": "kg", "reorderAt": 5, "reorderTo": 4 }),
        )
        .await,
        "reorderTo",
    );
    field(
        &w.save("items", json!({ "name": "Odd", "unit": "kg", "cost": -4 }))
            .await,
        "cost",
    );
    field(
        &w.save("suppliers", json!({ "name": "Odd", "days": 999 }))
            .await,
        "days",
    );
    let mut rules = w.get("settings").await;
    rules["lowEmail"] = json!("me");
    field(
        &w.call(BOSS, Method::PUT, "inventory/settings", rules).await,
        "lowEmail",
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn goods_are_ordered_and_come_in_parts() {
    let w = World::new().await;
    let salt = w
        .make(
            "items",
            json!({ "name": "Salt", "unit": "kg", "cost": 10, "active": true }),
        )
        .await;
    let ask = json!({ "supplier": w.farm, "note": "Ring twice", "lines": [{ "item": w.rice, "quantity": 10, "price": 45 }, { "item": salt, "quantity": 2 }] });
    let page = ok(w.post(HAND, "orders", ask).await);
    let order = id(&page["order"]);
    let v = &page["order"]["values"];
    assert_eq!(
        (
            v["number"].as_str(),
            v["status"].as_str(),
            v["total"].as_f64(),
            v["store"].as_str()
        ),
        (
            Some("PO1001"),
            Some("draft"),
            Some(470.0),
            Some(w.shop.as_str())
        )
    );
    let at = |what: &str| format!("orders/{order}/{what}");
    let line = |n: usize| id(&page["lines"][n]);
    let some = |n: usize, quantity: f64| json!({ "line": line(n), "quantity": quantity });
    assert_eq!(
        w.post(HAND, &at("receive"), json!({ "lines": [some(0, 1.0)] }))
            .await
            .0,
        409,
        "a draft takes nothing"
    );

    // An owner sends it, once; the supplier gets the list by email.
    assert_eq!(w.post(HAND, &at("send"), json!({})).await.0, 403);
    ok(w.post(BOSS, &at("send"), json!({})).await);
    assert_eq!(w.post(BOSS, &at("send"), json!({})).await.0, 409);
    let note = w.all("notices").await.pop().unwrap();
    assert_eq!(
        (note.s("channel"), note.s("email")),
        ("email", "farm@example.test")
    );
    assert!(
        note.s("body")
            .contains("Shop, 1 Hill Road:\n10 kg Rice\n2 kg Salt\n\nRing twice"),
        "{}",
        note.s("body")
    );

    // Half of it comes, a bit dearer; then the rest.
    let half = json!({ "lines": [{ "line": line(0), "quantity": 4, "price": 50 }, some(1, 0.0)], "bill": "B-7" });
    let now = ok(w.post(HAND, &at("receive"), half).await);
    assert_eq!(
        (
            &now["order"]["values"]["status"],
            &now["order"]["values"]["received"],
            &now["order"]["values"]["bill"]
        ),
        (&json!("partly"), &json!(200.0), &json!("B-7"))
    );
    assert_eq!(w.rice().await, (4.0, 50.0, 200.0, true));
    field(
        &w.post(HAND, &at("receive"), json!({ "lines": [] })).await,
        "lines",
    );
    field(
        &w.post(
            HAND,
            &at("receive"),
            json!({ "lines": [{ "line": "x", "quantity": 1 }] }),
        )
        .await,
        "lines",
    );
    field(
        &w.post(HAND, &at("receive"), json!({ "lines": [some(0, -1.0)] }))
            .await,
        "lines",
    );
    field(
        &w.post(
            HAND,
            &at("receive"),
            json!({ "lines": [], "bill": "x".repeat(101) }),
        )
        .await,
        "bill",
    );
    assert_eq!(w.post(BOSS, &at("cancel"), json!({})).await.0, 409);
    let now = ok(w
        .post(
            HAND,
            &at("receive"),
            json!({ "lines": [some(0, 6.0), some(1, 2.0)] }),
        )
        .await);
    assert_eq!(
        (
            &now["order"]["values"]["status"],
            &now["order"]["values"]["received"]
        ),
        (&json!("received"), &json!(490.0))
    );
    assert_eq!(w.rice().await, (10.0, 47.0, 470.0, false));
    assert_eq!(
        w.post(HAND, &at("receive"), json!({ "last": true }))
            .await
            .0,
        409
    );

    // Another one is closed with something missing, and one is called off.
    let ask = json!({ "supplier": w.farm, "store": w.shed, "expectedOn": "2030-01-01", "lines": [{ "item": salt, "quantity": 5 }] });
    let next = id(&ok(w.post(HAND, "orders", ask.clone()).await)["order"]);
    ok(w.post(BOSS, &format!("orders/{next}/send"), json!({}))
        .await);
    let now = ok(w
        .post(
            HAND,
            &format!("orders/{next}/receive"),
            json!({ "last": true }),
        )
        .await);
    assert_eq!(
        (
            &now["order"]["values"]["status"],
            &now["order"]["values"]["expectedOn"]
        ),
        (&json!("received"), &json!("2030-01-01"))
    );
    let gone = id(&ok(w.post(HAND, "orders", ask).await)["order"]);
    let page = ok(w
        .post(BOSS, &format!("orders/{gone}/cancel"), json!({}))
        .await);
    assert_eq!(page["order"]["values"]["status"], "cancelled");
    assert_eq!(
        w.get(&format!("orders/{gone}")).await["lines"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    for (ask, name) in [
        (json!({ "supplier": w.farm, "lines": [] }), "lines"),
        (
            json!({ "supplier": w.farm, "lines": [{ "item": salt, "quantity": 0 }] }),
            "lines",
        ),
        (
            json!({ "supplier": w.farm, "lines": [{ "item": salt, "quantity": 1 }, { "item": salt, "quantity": 1 }] }),
            "lines",
        ),
        (
            json!({ "supplier": w.farm, "expectedOn": "soon", "lines": [{ "item": salt, "quantity": 1 }] }),
            "expectedOn",
        ),
        (
            json!({ "supplier": w.farm, "note": "x".repeat(2001), "lines": [{ "item": salt, "quantity": 1 }] }),
            "note",
        ),
    ] {
        field(&w.post(HAND, "orders", ask).await, name);
    }
    assert_eq!(
        w.post(
            HAND,
            "orders",
            json!({ "supplier": "x", "lines": [{ "item": salt, "quantity": 1 }] })
        )
        .await
        .0,
        404
    );
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_runs_low_is_ordered_again() {
    let w = World::new().await;
    ok(w.moved("received", 6.0, json!({})).await);
    ok(w.moved("used", 2.0, json!({})).await);
    // Oil has no target and no phone-less supplier either: it goes to twice its limit. Tea has no supplier.
    let shop = w
        .make("suppliers", json!({ "name": "Mill", "active": true }))
        .await;
    let oil = w
        .make(
            "items",
            json!({ "name": "Oil", "unit": "l", "reorderAt": 3, "supplier": shop, "active": true }),
        )
        .await;
    let tea = w
        .make(
            "items",
            json!({ "name": "Tea", "unit": "kg", "reorderAt": 3, "active": true }),
        )
        .await;
    assert!(w.one("items", &oil).await.yes("low") && w.one("items", &tea).await.yes("low"));
    let made = ok(w.post(HAND, "orders/refill", json!({})).await);
    assert_eq!(made["orders"].as_array().unwrap().len(), 2);
    let mut lines: Vec<(String, f64)> = w
        .all("purchase-lines")
        .await
        .iter()
        .map(|l| (l.s("label").to_owned(), l.f("quantity")))
        .collect();
    lines.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(lines, [("Oil".to_owned(), 6.0), ("Rice".to_owned(), 16.0)]);
    assert_eq!(
        w.post(HAND, "orders/refill", json!({})).await.0,
        409,
        "it is on its way"
    );

    // Every morning, as the rules say.
    morning(w.h.records.clone()).await.unwrap();
    assert!(w.all("notices").await.is_empty());
    w.rules(json!({ "autoOrder": true, "lowEmail": "ida@acme.test" }))
        .await;
    for o in w.all("purchase-orders").await {
        ok(w.post(BOSS, &format!("orders/{}/cancel", o.id), json!({}))
            .await);
    }
    buying::morning(&w.h.records, ORG).await.unwrap();
    let drafts = w.all("purchase-orders").await;
    assert_eq!(
        drafts.iter().filter(|o| o.s("status") == "draft").count(),
        2
    );
    let note = w.all("notices").await.pop().unwrap();
    assert_eq!(
        (note.s("subject"), note.s("email")),
        ("3 items run low", "ida@acme.test")
    );
    assert!(note.s("body").contains("Rice: 4 kg"), "{}", note.s("body"));

    // A supplier nobody can write to: the order is sent all the same.
    let mill = drafts.iter().rfind(|o| o.s("supplier") == shop).unwrap();
    ok(w.post(BOSS, &format!("orders/{}/send", mill.id), json!({}))
        .await);
    assert_eq!(w.all("notices").await.len(), 1);
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_store_is_counted() {
    let w = World::new().await;
    ok(w.moved("received", 10.0, json!({ "cost": 50 })).await);
    let salt = w
        .make(
            "items",
            json!({ "name": "Salt", "unit": "kg", "category": "supplies", "active": true }),
        )
        .await;
    assert_eq!(
        w.post(HAND, "counts", json!({ "category": "spares" }))
            .await
            .0,
        409
    );
    let page = ok(w.post(HAND, "counts", json!({})).await);
    let count = id(&page["count"]);
    assert_eq!(page["lines"].as_array().unwrap().len(), 2);
    assert_eq!(
        w.post(HAND, "counts", json!({ "store": w.shop })).await.0,
        409,
        "one at a time"
    );
    let rice = id(&page["lines"][0]);
    let at = |what: &str| format!("counts/{count}/{what}");
    let line = at(&format!("lines/{rice}"));
    assert_eq!(
        w.post(BOSS, &at("close"), json!({})).await.0,
        409,
        "nothing is counted"
    );
    field(
        &w.post(HAND, &line, json!({ "counted": -1 })).await,
        "counted",
    );
    ok(w.post(HAND, &line, json!({ "counted": 10 })).await);
    ok(w.post(HAND, &line, json!({ "counted": null })).await);

    // Two kilograms are sold while they count: the difference is against what is there then.
    ok(w.moved("sold", 2.0, json!({})).await);
    let l = ok(w.post(HAND, &line, json!({ "counted": 7.5 })).await);
    assert_eq!(
        (l["values"]["expected"].as_f64(), &l["values"]["difference"]),
        (Some(8.0), &json!(-0.5))
    );
    assert_eq!(w.post(HAND, &at("close"), json!({})).await.0, 403);
    let page = ok(w.post(BOSS, &at("close"), json!({})).await);
    let v = &page["count"]["values"];
    assert_eq!(
        (&v["status"], &v["different"], &v["lost"], &v["closedBy"]),
        (&json!("closed"), &json!(1), &json!(25.0), &json!(BOSS))
    );
    assert_eq!(w.rice().await.0, 7.5);
    assert_eq!(w.one("items", &salt).await.f("onHand"), 0.0);
    let level = w.all("stock-levels").await.pop().unwrap();
    assert!(!level.s("countedAt").is_empty());
    assert_eq!(w.post(HAND, &line, json!({ "counted": 1 })).await.0, 409);
    assert_eq!(
        w.get(&format!("counts/{count}")).await["count"]["values"]["items"],
        2
    );

    let page = ok(w
        .post(HAND, "counts", json!({ "category": "supplies" }))
        .await);
    let other = id(&page["count"]);
    assert_eq!(
        w.post(
            HAND,
            &format!("counts/{other}/lines/{rice}"),
            json!({ "counted": 1 })
        )
        .await
        .0,
        404
    );
    let page = ok(w
        .post(BOSS, &format!("counts/{other}/cancel"), json!({}))
        .await);
    assert_eq!(page["count"]["values"]["status"], "cancelled");
    w.h.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_kitchen_uses_and_ai_apps_ask() {
    let w = World::new().await;
    ok(w.moved("received", 1.0, json!({})).await);
    for record in ["u1", "u1", "u2"] {
        w.used(record, &w.rice, 0.6).await;
    }
    w.used("u3", "", 1.0).await;
    w.used("u4", "gone", 1.0).await;
    w.used("u5", &w.rice, 0.0).await;
    // Once for each use, and below zero: it is eaten already.
    assert_eq!(w.rice().await.0, -0.2);
    assert_eq!(w.all("moves").await.len(), 3);
    let last = w.all("moves").await.pop().unwrap();
    assert_eq!(
        (last.s("portal"), last.s("record"), last.s("store")),
        ("dine", "u2", w.shop.as_str())
    );

    let mut mcp = w.h.mcp().await;
    let ask = |mut v: Value| {
        v["org"] = json!(ORG);
        v
    };
    let with = |v: Value| {
        let mut v = ask(v);
        v["reason"] = json!("Asked by the owner");
        v
    };
    mcp.call(
        "inventory_move",
        with(json!({ "item": w.rice, "kind": "received", "quantity": 3 })),
    )
    .await
    .unwrap();
    mcp.call(
        "inventory_transfer",
        with(json!({ "item": w.rice, "from": w.shop, "to": w.shed, "quantity": 1 })),
    )
    .await
    .unwrap();
    let stock = mcp.call("inventory_stock", ask(json!({}))).await.unwrap();
    assert_eq!(
        (&stock["items"][0]["quantity"], &stock["items"][0]["low"]),
        (&json!(2.8), &json!(true))
    );
    let made = mcp.call("inventory_refill", with(json!({}))).await.unwrap();
    let first = id(&made["orders"][0]);
    let own = json!({ "supplier": w.farm, "lines": [{ "item": w.rice, "quantity": 1 }] });
    mcp.call("inventory_order_goods", with(own)).await.unwrap();
    mcp.call(
        "inventory_send_order",
        with(json!({ "id": first, "confirm": true })),
    )
    .await
    .unwrap();
    let page = mcp
        .call("inventory_order", ask(json!({ "id": first })))
        .await
        .unwrap();
    let goods = json!({ "id": first, "goods": { "lines": [{ "line": page["lines"][0]["id"], "quantity": 17.2 }] } });
    let done = mcp.call("inventory_receive", with(goods)).await.unwrap();
    assert_eq!(done["values"]["status"], "received");
    let page = mcp
        .call("inventory_item", ask(json!({ "id": w.rice })))
        .await
        .unwrap();
    assert_eq!(page["item"]["values"]["onHand"], 20.0);
    w.h.drop().await;
}
