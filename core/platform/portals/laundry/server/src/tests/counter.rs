use super::*;

#[tokio::test]
async fn the_counter_prices_by_piece_kg_fabric_and_express() {
    let w = World::new().await;
    let s = w.setup().await;
    assert_eq!(
        w.rec("branches", &s.a).await.s("code"),
        "AND",
        "codes are kept in capitals"
    );
    let glass = json!({ "values": { "name": "Glass", "multiplier": 20 } });
    let bad = w.boss(Method::POST, "m/fabrics", glass).await;
    assert_eq!(field(&bad, "multiplier"), "Use 0.1 to 10.");

    let quote = |body: Value| w.hand(Method::POST, "laundry/quote", body);
    let q = ok(quote(
        json!({ "branch": s.a, "items": [line(&s.shirt, &s.iron, 3), line(&s.saree, &s.iron, 1)] }),
    )
    .await);
    assert_eq!(
        q["subtotal"], 70.0,
        "3 shirts at 10 and the saree's rate 40: {q}"
    );
    assert_eq!(q["pieces"].as_array().unwrap().len(), 4);
    assert_eq!(q["pieces"][0]["garmentName"], "Shirt");
    assert_eq!(q["pieces"][3]["serviceName"], "Iron");
    assert!(q["package"].is_null());
    let q = ok(quote(json!({ "branch": s.b, "items": [line(&s.saree, &s.iron, 1)] })).await);
    assert_eq!(q["total"], 35.0, "Bandra's own rate");
    let q = ok(quote(
        json!({ "branch": s.a, "items": [line(&s.saree, &s.dc, 1)], "express": true }),
    )
    .await);
    assert_eq!(q["total"], 300.0, "silk doubles 100 and express adds half");
    assert_eq!(q["hours"], 24.0);
    assert_eq!(q["pieces"][0]["fabricName"], "Silk");
    let mut cotton_saree = line(&s.saree, &s.dc, 1);
    cotton_saree["fabric"] = json!(s.cotton);
    let q = ok(quote(json!({ "branch": s.a, "items": [cotton_saree] })).await);
    assert_eq!(q["total"], 100.0, "a fabric named at the counter wins");
    let mut kg = line(&s.towel, &s.wf, 8);
    kg["weightKg"] = json!(2);
    let q = ok(quote(json!({ "branch": s.a, "items": [kg] })).await);
    assert_eq!(q["subtotal"], 180.0, "at least 3 kg are billed");
    assert_eq!(q["weightKg"], 2.0);
    let unweighed = quote(json!({ "branch": s.a, "items": [line(&s.towel, &s.wf, 2)] })).await;
    assert!(field(&unweighed, "items.0").contains("per kg"));
    let none = quote(json!({ "branch": s.a, "items": [] })).await;
    assert_eq!(field(&none, "items"), "Add at least one garment.");
    let outsider = w
        .call(
            "x@other.test",
            Method::POST,
            "laundry/quote",
            json!({ "branch": s.a, "items": [] }),
        )
        .await;
    assert!(matches!(outsider.0.as_u16(), 403 | 404), "{}", outsider.1);
    w.h.drop().await;
}

#[tokio::test]
async fn orders_are_numbered_tagged_and_told_to_the_customer() {
    let w = World::new().await;
    let s = w.setup().await;
    let phone = "+919800000101";
    let first = json!({ "branch": s.a, "newCustomer": { "name": "Asha Rao", "phone": phone, "lat": 19.13, "lng": 72.86 },
        "items": [line(&s.shirt, &s.iron, 2)], "paid": 5, "method": "upi", "notes": "Light starch" });
    let made = ok(w.take_in(HAND, first).await);
    let o = &made["order"]["values"];
    assert_eq!(o["number"], "AND-1001");
    assert_eq!(
        (o["total"].clone(), o["paid"].clone(), o["due"].clone()),
        (json!(20.0), json!(5.0), json!(15.0))
    );
    assert_eq!(o["payment"], "partly");
    assert_eq!(o["status"], "received");
    assert_eq!(o["lat"], 19.13);
    let code = o["trackCode"].as_str().unwrap();
    assert_eq!(code.len(), 10);
    let mut tags: Vec<&str> = made["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["values"]["tag"].as_str().unwrap())
        .collect();
    tags.sort_unstable();
    assert_eq!(tags, ["AND1001-01", "AND1001-02"]);
    let asha = o["customer"].as_str().unwrap().to_owned();

    // The same phone is the same customer.
    let again = json!({ "branch": s.a, "newCustomer": { "name": "Asha", "phone": phone },
        "items": [line(&s.saree, &s.iron, 1)], "express": true });
    let made = ok(w.take_in(HAND, again).await);
    let o = &made["order"]["values"];
    assert_eq!(o["number"], "AND-1002");
    assert_eq!(o["customer"], asha.as_str());
    assert_eq!(
        o["total"], 60.0,
        "the saree's 40 and half again for express"
    );
    assert_eq!(o["payment"], "unpaid");
    assert_eq!(made["items"][0]["values"]["express"], true);
    let c = w.rec("customers", &asha).await;
    assert_eq!((c.f("orders"), c.f("spent")), (2.0, 80.0));
    assert_eq!(c.s("branch"), s.a);
    let same: Vec<RecordView> = w
        .all("customers")
        .await
        .into_iter()
        .filter(|c| c.s("phone") == phone)
        .collect();
    assert_eq!(same.len(), 1);

    // Each branch counts its own orders.
    let at_b = json!({ "branch": s.b, "customer": asha, "items": [line(&s.shirt, &s.iron, 1)] });
    let made = ok(w.take_in(HAND, at_b).await);
    assert_eq!(made["order"]["values"]["number"], "BAN-1001");
    assert_eq!(made["items"][0]["values"]["tag"], "BAN1001-01");

    // Discounts are for owners and admins; nobody pays more than the total.
    let off = json!({ "branch": s.a, "customer": asha, "items": [line(&s.shirt, &s.iron, 2)], "discount": 5 });
    assert_eq!(w.take_in(HAND, off.clone()).await.0, 403);
    let made = ok(w.take_in(BOSS, off).await);
    assert_eq!(made["order"]["values"]["total"], 15.0);
    assert_eq!(made["order"]["values"]["discount"], 5.0);
    let much = json!({ "branch": s.a, "customer": asha, "items": [line(&s.shirt, &s.iron, 1)], "paid": 11 });
    assert_eq!(
        field(&w.take_in(HAND, much).await, "paid"),
        "More than the order's total."
    );
    let wild = json!({ "branch": s.a, "customer": asha, "items": [line(&s.shirt, &s.iron, 1)], "discount": 50 });
    assert!(!field(&w.take_in(BOSS, wild).await, "discount").is_empty());
    let nobody = json!({ "branch": s.a, "items": [line(&s.shirt, &s.iron, 1)] });
    assert!(!field(&w.take_in(HAND, nobody).await, "customer").is_empty());

    // The customer hears on WhatsApp, with the link to follow the order.
    let received = w.notices("received").await;
    assert_eq!(received.len(), 4, "{received:?}");
    assert!(
        received
            .iter()
            .all(|n| n.s("channel") == "whatsapp" && n.s("phone") == phone)
    );
    assert!(received[0].s("body").contains("AND-1001"));
    assert!(
        received[0]
            .s("body")
            .contains(&format!("/track/{ORG}/{code}"))
    );
    let told = w.h.told("laundry.notices.created").await;
    assert!(
        told.iter()
            .any(|n| n["kind"] == "received" && n["phone"] == phone)
    );
    let orders = w.h.told("laundry.orders.created").await;
    assert_eq!(orders.len(), 4);
    let customers = w.h.told("laundry.customers.created").await;
    assert_eq!(customers.len(), 1);

    // The counter edits only what is its own; the order page has the payments.
    let first = id(&ok(w
        .hand(Method::GET, "laundry/tag/AND1001-01", Value::Null)
        .await)["item"]);
    let item = w.rec("items", &first).await;
    let order = item.s("order").to_owned();
    let path = format!("laundry/orders/{order}");
    let edited = ok(w
        .hand(Method::PUT, &path, json!({ "notes": "No starch" }))
        .await);
    assert_eq!(edited["values"]["notes"], "No starch");
    assert_eq!(
        field(
            &w.hand(Method::PUT, &path, json!({ "total": 0 })).await,
            "total"
        ),
        "This is changed by the order's own actions."
    );
    let page = ok(w.hand(Method::GET, &path, Value::Null).await);
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    assert_eq!(page["payments"][0]["amount"], 5.0);
    assert_eq!(page["payments"][0]["method"], "upi");
    assert_eq!(page["order"]["refs"]["branch"]["title"], "Andheri");
    w.h.drop().await;
}

#[tokio::test]
async fn a_package_pays_and_gets_its_pieces_back_on_cancel() {
    let w = World::new().await;
    let s = w.setup().await;
    let plan = w
        .add(
            "plans",
            json!({ "name": "Ten shirts", "price": 500, "pieces": 10, "services": ["i"], "extraPiece": 8,
                "carryOver": true, "active": true }),
        )
        .await;
    let c = w.customer("Chitra", "+919800000202", None).await;
    let sub = ok(w
        .hand(
            Method::POST,
            "laundry/subscriptions",
            json!({ "customer": c, "plan": plan }),
        )
        .await);
    let sub = id(&sub);
    let q = ok(w
        .hand(
            Method::POST,
            "laundry/quote",
            json!({ "branch": s.a, "customer": c, "items": [line(&s.shirt, &s.iron, 12), line(&s.saree, &s.dc, 1)] }),
        )
        .await);
    assert_eq!(q["package"]["piecesLeft"], 10.0);
    assert_eq!(q["quotaValue"], 100.0, "ten shirts paid by the package");
    assert_eq!(
        q["total"], 216.0,
        "two over the quota at 8 and the dry cleaning: {q}"
    );
    let made = ok(w
        .take_in(
            HAND,
            json!({ "branch": s.a, "customer": c, "items": [line(&s.shirt, &s.iron, 4)] }),
        )
        .await);
    let o = &made["order"]["values"];
    assert_eq!(
        (o["total"].clone(), o["payment"].clone()),
        (json!(0.0), json!("package"))
    );
    assert_eq!(o["subscription"], sub.as_str());
    let order = id(&made["order"]);
    let k = w.rec("subscriptions", &sub).await;
    assert_eq!((k.f("piecesUsed"), k.f("piecesLeft")), (4.0, 6.0));
    let gone = ok(w
        .hand(
            Method::POST,
            &format!("laundry/orders/{order}/cancel"),
            json!({ "reason": "Changed mind" }),
        )
        .await);
    assert_eq!(gone["values"]["status"], "cancelled");
    assert!(
        gone["values"]["notes"]
            .as_str()
            .unwrap()
            .contains("Changed mind")
    );
    let k = w.rec("subscriptions", &sub).await;
    assert_eq!(
        (k.f("piecesUsed"), k.f("piecesLeft")),
        (0.0, 10.0),
        "the pieces come back"
    );
    assert!(w.all("items").await.is_empty(), "the tags are gone");
    let again = w
        .hand(
            Method::POST,
            &format!("laundry/orders/{order}/cancel"),
            json!({}),
        )
        .await;
    assert_eq!(again.0, 409);
    // Without the package, the shirts are paid.
    let made = ok(w
        .take_in(HAND, json!({ "branch": s.a, "customer": c, "items": [line(&s.shirt, &s.iron, 1)], "usePackage": false }))
        .await);
    assert_eq!(made["order"]["values"]["total"], 10.0);
    w.h.drop().await;
}

#[tokio::test]
async fn an_order_is_edited_and_its_delivery_time_cleared() {
    let w = World::new().await;
    let s = w.setup().await;
    let c = w.customer("Esha", "+919800000304", None).await;
    let (order, _) = w
        .order(json!({ "branch": s.a, "customer": c, "items": [line(&s.shirt, &s.iron, 1)] }))
        .await;
    let path = format!("laundry/orders/{order}");
    let at = format!("{}T18:00:00Z", day(2));
    ok(w.hand(
        Method::PUT,
        &path,
        json!({ "deliveryAt": at, "notes": "Gate 2" }),
    )
    .await);
    assert!(!w.rec("orders", &order).await.s("deliveryAt").is_empty());
    ok(w.hand(Method::PUT, &path, json!({ "deliveryAt": null }))
        .await);
    assert_eq!(w.rec("orders", &order).await.s("deliveryAt"), "", "cleared");
    let total = w.hand(Method::PUT, &path, json!({ "total": 0 })).await;
    assert_eq!(
        field(&total, "total"),
        "This is changed by the order's own actions."
    );
    w.h.drop().await;
}
