//! The MCP tools and the AI writer.

use super::*;
use portal_engine::events::Envelope;
use portal_engine::testing::McpClient;

/// Calls tools with the arguments every call needs.
pub(super) struct Tools(pub(super) McpClient);

impl Tools {
    pub(super) async fn tried(
        &mut self,
        name: &str,
        mut args: Value,
        extra: Value,
    ) -> Result<Value, String> {
        args["org"] = json!(ORG);
        let extra = extra.as_object().unwrap().clone();
        args.as_object_mut().unwrap().extend(extra);
        self.0.call(name, args).await
    }
    pub(super) async fn read(&mut self, name: &str, args: Value) -> Value {
        let a = self.tried(name, args, json!({})).await;
        a.unwrap_or_else(|e| panic!("{name}: {e}"))
    }
    pub(super) async fn write(&mut self, name: &str, args: Value) -> Value {
        let a = self.tried(name, args, json!({ "reason": "A test" })).await;
        a.unwrap_or_else(|e| panic!("{name}: {e}"))
    }
    pub(super) async fn confirmed(&mut self, name: &str, args: Value) -> Value {
        let extra = json!({ "reason": "A test", "confirm": true });
        let a = self.tried(name, args, extra).await;
        a.unwrap_or_else(|e| panic!("{name}: {e}"))
    }
}

#[tokio::test]
async fn tools_run_the_catalogue() {
    let w = shop().await;
    let mut t = Tools(w.h.mcp().await);
    let mug = json!({ "product": { "values": { "name": "Mug" }, "variants": [{ "sku": "MUG", "price": 100, "stock": 9 }] } });
    let id = id_of(&t.write("save_product", mug).await);
    let on = json!({ "ids": [id], "status": "active" });
    assert_eq!(
        t.write("set_product_status", on).await[0]["ok"],
        json!(true)
    );
    let copy = t.write("duplicate_product", json!({ "id": id })).await;
    let args = json!({ "id": id_of(&copy) });
    let e = t
        .tried(
            "delete_product",
            args.clone(),
            json!({ "reason": "A test" }),
        )
        .await
        .unwrap_err();
    assert!(e.contains("confirm"), "{e}");
    t.confirmed("delete_product", args).await;
    let came = json!({ "lines": [{ "variant": "MUG", "change": 1 }], "why": "new-delivery" });
    assert_eq!(t.write("adjust_stock", came).await[0]["stock"], 10);
    let found = t.read("list_stock", json!({ "q": "mug" })).await;
    assert_eq!(found["total"], 1);
    let p = t.read("get_product", json!({ "id": id })).await;
    assert_eq!(p["variants"][0]["stock"], 10);
    let s = t.read("get_shop_settings", json!({})).await;
    assert_eq!(s["open"], json!(true));
    let s = t
        .confirmed("save_shop_settings", json!({ "loyaltyOn": true }))
        .await;
    assert_eq!(s["loyaltyOn"], json!(true));
    w.h.drop().await;
}

#[tokio::test]
async fn tools_run_orders_and_people() {
    let w = shop().await;
    let product = w.product("Mug", "MUG", "100", 10).await;
    w.settings(json!({ "loyaltyOn": true, "spendPerPoint": 1, "pointValue": 1 }))
        .await;
    let mut t = Tools(w.h.mcp().await);
    let lines = |n: i64| json!([{ "variant": "MUG", "quantity": n }]);
    let q = t.read("quote_order", json!({ "lines": lines(2) })).await;
    assert_eq!(q["total"], 200);
    let asha = json!({ "name": "Asha", "email": "a@example.com", "lines": lines(2) });
    let o = t.write("place_order", asha).await;
    assert_eq!(o["record"]["createdBy"], "mcp@ecomm");
    let of = |k: &str, v: Value| json!({ "order": "ord-1001", k: v });
    let more = of("change", json!({ "name": "Asha", "lines": lines(3) }));
    t.write("change_order", more).await;
    let ring = of("change", json!({ "note": "Ring twice" }));
    t.write("change_order_contact", ring).await;
    t.write("add_order_note", of("note", json!("Gift"))).await;
    let cash = json!({ "method": "cash" });
    t.write("record_payment", of("payment", cash.clone())).await;
    let there = of("step", json!({ "status": "delivered" }));
    let o = t.write("set_order_status", there).await;
    assert_eq!(o["pointsEarned"], 300);
    let ten = of("refund", json!({ "method": "cash", "amount": 10 }));
    assert_eq!(t.confirmed("refund_order", ten).await["refundable"], 290);
    let r = t.write("open_return", of("lines", lines(1))).await;
    let id = id_of(&r);
    let got = json!({ "id": id, "step": { "status": "received" } });
    t.write("set_return_status", got).await;
    let back = json!({ "id": id, "refund": cash });
    t.confirmed("refund_return", back).await;
    let r = t.read("get_return", json!({ "id": id })).await;
    assert_eq!(r["record"]["values"]["status"], "refunded");
    let o = t.read("get_order", json!({ "order": "ORD-1001" })).await;
    assert_eq!(o["record"]["values"]["refunded"], 110.0);
    t.write("place_order", json!({ "lines": lines(1) })).await;
    let no = json!({ "order": "ORD-1002", "cancel": { "why": "other" } });
    t.confirmed("cancel_order", no).await;
    let missing = json!({ "order": "ORD-9" });
    let e = t.tried("get_order", missing, json!({})).await.unwrap_err();
    assert!(e.contains("No such order"), "{e}");

    let ravi = json!({ "customer": { "values": { "name": "Ravi" } } });
    let id = t.write("save_customer", ravi).await["id"].clone();
    let gift = json!({ "customer": id, "points": 5, "note": "Hi" });
    t.confirmed("adjust_points", gift).await;
    let c = t.read("get_customer", json!({ "id": id })).await;
    assert_eq!(c["pointsWorth"], 5);
    let l = t.read("get_loyalty_overview", json!({})).await;
    assert_eq!(l["members"], 2);
    t.confirmed("delete_customer", json!({ "id": id })).await;
    let five = json!({ "product": product, "reviewer": "Asha", "rating": 5 });
    let id = t.write("add_review", five).await["id"].clone();
    let show = json!({ "id": id, "change": { "status": "published" } });
    t.write("moderate_review", show).await;
    t.confirmed("delete_review", json!({ "id": id })).await;
    let d = t.read("get_shop_dashboard", json!({ "days": 7 })).await;
    assert_eq!(d["orders"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn the_ai_suggests_texts() {
    let w = shop().await;
    let id = w.product("Mug", "MUG", "100", 10).await;
    let path = format!("/products/{id}/describe");
    let ask = w.post(&path, json!({ "notes": "Blue, holds 300 ml" }));
    let answer = json!({
        "shortDescription": "A blue mug.", "description": "Holds 300 ml.", "highlights": ["Blue"],
        "specifications": [{ "name": "Holds", "value": "300 ml" }], "questions": [], "howToUse": "", "care": "",
        "seoTitle": "Blue mug", "seoDescription": "",
    })
    .to_string();
    let ((s, v), _) = tokio::join!(ask, w.h.ai_reply(ORG, Ok(&answer), 20));
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["seoTitle"], "Blue mug");
    assert_eq!(v["specifications"][0]["value"], "300 ml");
    let saved = w.values("products", &id).await;
    assert_eq!(saved["description"], Value::Null, "nothing is saved");
    let mut t = Tools(w.h.mcp().await);
    let ask = t.tried("suggest_product_texts", json!({ "id": id }), json!({}));
    let (e, _) = tokio::join!(ask, w.h.ai_reply(ORG, Ok(r#"{ "description": "" }"#), 20));
    assert!(e.unwrap_err().contains("usable texts"));
    let long = json!({ "notes": "x".repeat(2001) });
    w.refused(&path, long, INVALID, "notes").await;
    w.h.drop().await;
}

#[tokio::test]
async fn staff_have_their_own_tools() {
    let w = shop().await;
    w.product("Mug", "MUG", "100", 10).await;
    let o = w.delivered(&[("MUG", 2)]).await;
    let number = o["record"]["values"]["number"].clone();
    // The organization lets everyone use AI apps.
    let access = json!({ "keys": [], "connections": [],
        "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
    let kind = "mcp.access.snapshot";
    w.h.send(Envelope::new(kind, "mcp", "platform", "system", 0, access))
        .await;
    let mut t = Tools(w.h.mcp_as(ORG, "mina@acme.com", true).await);
    let one = json!([{ "variant": "MUG", "quantity": 1 }]);
    let o = t.write("place_order", json!({ "lines": one })).await;
    assert_eq!(o["record"]["createdBy"], "mina@acme.com");
    let cash = json!({ "method": "cash" });
    let sure = json!({ "reason": "A test", "confirm": true });
    let next = o["record"]["values"]["number"].clone();
    let paid = json!({ "order": next, "payment": cash });
    t.write("record_payment", paid).await;
    // Money back, settings and deleting stay with owners and admins, as in the portal.
    let back = json!({ "order": next, "cancel": { "why": "other", "refund": cash } });
    for (tool, args) in [
        ("cancel_order", back),
        ("refund_order", json!({ "order": next, "refund": cash })),
        ("save_shop_settings", json!({ "open": false })),
        ("delete_product", json!({ "id": "x" })),
    ] {
        let e = t.tried(tool, args, sure.clone()).await.unwrap_err();
        assert!(e.to_lowercase().contains("owners and admins"), "{e}");
    }
    let no = json!({ "order": next, "cancel": { "why": "other" } });
    t.confirmed("cancel_order", no).await;
    let late = json!({ "order": number, "lines": one, "late": true });
    let why = json!({ "reason": "A test" });
    let e = t.tried("open_return", late.clone(), why).await.unwrap_err();
    assert!(e.contains("owners and admins"), "{e}");
    let mut boss = Tools(w.h.mcp_as(ORG, "olga@acme.com", true).await);
    boss.write("open_return", late).await;
    w.h.drop().await;
}

#[tokio::test]
async fn the_ai_writes_a_page_that_stays_off() {
    let w = shop().await;
    let ask = json!({ "title": "Delivery", "notes": "We send on weekdays." });
    let answer = r##"{ "content": "# When\nOn weekdays, from [city].", "seoDescription": "How we deliver" }"##;
    let write = w.post("/pages/write", ask.clone());
    let ((s, v), _) = tokio::join!(write, w.h.ai_reply(ORG, Ok(answer), 20));
    assert_eq!(s, OK, "{v}");
    let page = &v["values"];
    assert_eq!(
        (&page["slug"], &page["active"]),
        (&json!("delivery"), &json!(false))
    );
    assert!(page["content"].as_str().unwrap().contains("[city]"));
    w.refused("/pages/write", json!({}), INVALID, "title").await;
    let mut t = Tools(w.h.mcp().await);
    let again = t.tried("write_shop_page", ask, json!({ "reason": "A test" }));
    let (e, _) = tokio::join!(again, w.h.ai_reply(ORG, Ok("{}"), 20));
    assert!(e.unwrap_err().contains("usable page"));
    assert_eq!(w.list("pages").await.len(), 1);
    let path = "/api/o/other/pages";
    let (_, v) = w.h.call(Method::GET, path, None, Some(&w.other)).await;
    assert!(!v.to_string().contains("Delivery"));
    w.h.drop().await;
}
