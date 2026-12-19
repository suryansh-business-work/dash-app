//! Goods that come back.

use super::*;

#[tokio::test]
async fn a_return_brings_back_goods_and_money() {
    let w = shop().await;
    let mug = w.product("Mug", "MUG", "33.33", 10).await;
    let o = w.order(&[("MUG", 3)], true).await;
    let id = id_of(&o);
    let of = |lines: Value| json!({ "order": id, "lines": lines });
    let ask = |n: i64| of(json!([{ "variant": "mug", "quantity": n }]));
    w.refused("/returns", ask(1), CONFLICT, "").await;
    let delivered = json!({ "status": "delivered" });
    w.done(&format!("/orders/{id}/status"), delivered).await;
    let mut odd = ask(1);
    odd["why"] = json!("moon");
    let one = json!({ "variant": "MUG", "quantity": 1 });
    for (body, field) in [
        (of(json!([])), "lines"),
        (ask(0), "lines.0"),
        (ask(4), "lines.0"),
        (of(json!([{ "variant": "CUP", "quantity": 1 }])), "lines.0"),
        (of(json!([one, one])), "lines.1"),
        (odd, "reason"),
    ] {
        w.refused("/returns", body, INVALID, field).await;
    }
    let (s, _) = w
        .post("/returns", json!({ "order": "none", "lines": [one] }))
        .await;
    assert_eq!(s, NOT_FOUND);
    let mut two = ask(2);
    two["why"] = json!("damaged");
    let r = w.done("/returns", two).await;
    let ret = id_of(&r);
    assert_eq!(r["record"]["values"]["status"], "requested");
    assert_eq!(r["worth"], 66.66);
    let left = w.refused("/returns", ask(2), INVALID, "lines.0").await;
    assert_eq!(left, "Return 1 to 1 of Mug.");
    let o = w.get(&format!("/orders/{id}")).await;
    assert_eq!(o["returns"][0]["values"]["number"], "RET-1002");

    let step = format!("/returns/{ret}/status");
    let refund = format!("/returns/{ret}/refund");
    let money = || json!({ "method": "card" });
    let tried = async || {
        w.call(&w.owner, Method::POST, &refund, Some(money()))
            .await
            .0
    };
    assert_eq!(tried().await, CONFLICT, "not received yet");
    w.done(&step, json!({ "status": "approved", "version": 1 }))
        .await;
    w.refused(&step, json!({ "status": "approved" }), CONFLICT, "")
        .await;
    w.refused(&step, json!({ "status": "lost" }), INVALID, "status")
        .await;
    let got =
        |n: i64| json!({ "status": "received", "restock": [{ "variant": "MUG", "quantity": n }] });
    w.refused(&step, got(3), INVALID, "restock.0").await;
    let r = w.done(&step, got(1)).await;
    assert_eq!(r["lines"][0]["restocked"], 1);
    assert_eq!(r["record"]["values"]["restocked"], json!(true));
    let p = w.values("products", &mug).await;
    assert_eq!((&p["stock"], &p["sold"]), (&json!(8), &json!(1)));
    assert_eq!(w.post(&refund, money()).await.0, FORBIDDEN);
    let r = w.managed(&refund, money()).await;
    assert_eq!(r["record"]["values"]["status"], "refunded");
    assert_eq!(r["record"]["values"]["refundAmount"], 66.66);
    assert_eq!(tried().await, CONFLICT, "only once");
    let o = w.get(&format!("/orders/{id}")).await;
    assert_eq!(o["record"]["values"]["refunded"], 66.66);
    assert_eq!(o["refundable"], 33.33);
    // The last piece is worth what is left, to the paisa.
    let r = w.done("/returns", ask(1)).await;
    assert_eq!(r["worth"], 33.33);
    let none = w.refused("/returns", ask(1), INVALID, "lines.0").await;
    assert_eq!(none, "All of Mug already came back.");
    let step = format!("/returns/{}/status", id_of(&r));
    w.done(&step, json!({ "status": "received" })).await;
    let r = w.done(&step, json!({ "status": "closed" })).await;
    assert_eq!(r["record"]["values"]["status"], "closed");
    assert_eq!(w.events("ecomm.returns.created").await, 2);
    w.h.drop().await;
}

#[tokio::test]
async fn a_rejected_return_frees_its_pieces_and_late_ones_need_an_owner() {
    let w = shop().await;
    w.product("Mug", "MUG", "100", 10).await;
    let cake = json!({ "values": { "name": "Cake", "status": "active", "returnable": false },
        "variants": [{ "sku": "CAKE", "price": 5, "stock": 5 }] });
    w.done("/products", cake).await;
    let o = w.delivered(&[("MUG", 1), ("CAKE", 1)]).await;
    let id = id_of(&o);
    let ask = |sku: &str| json!({ "order": id, "lines": [{ "variant": sku, "quantity": 1 }] });
    let why = w.refused("/returns", ask("CAKE"), INVALID, "lines.0").await;
    assert!(why.contains("cannot be returned"));
    for _ in 0..2 {
        let r = w.done("/returns", ask("MUG")).await;
        let step = format!("/returns/{}/status", id_of(&r));
        let no = json!({ "status": "rejected", "note": "Used" });
        w.done(&step, no).await;
    }

    // Twenty days later.
    let now = mongodb::bson::DateTime::now().timestamp_millis();
    let long_ago = mongodb::bson::DateTime::from_millis(now - 20 * 86_400_000);
    let at = long_ago.try_to_rfc3339_string().unwrap();
    w.h.records
        .coll("orders")
        .update_one(
            doc! { "_id": &id },
            doc! { "$set": { "values.deliveredAt": at } },
        )
        .await
        .unwrap();
    let o = w.get(&format!("/orders/{id}")).await;
    assert_eq!(o["actions"]["return"], json!(false));
    assert_eq!(o["actions"]["lateReturn"], json!(true));
    let why = w.refused("/returns", ask("MUG"), CONFLICT, "").await;
    assert!(why.contains("14 days"), "{why}");
    let mut late = ask("MUG");
    late["late"] = json!(true);
    assert_eq!(w.post("/returns", late.clone()).await.0, FORBIDDEN);
    w.managed("/returns", late.clone()).await;
    w.settings(json!({ "returnsOn": false })).await;
    let (s, _) = w.call(&w.owner, Method::POST, "/returns", Some(late)).await;
    assert_eq!(s, CONFLICT);
    let (s, _) = w.call(&w.member, Method::GET, "/returns/none", None).await;
    assert_eq!(s, NOT_FOUND);
    w.h.drop().await;
}

/// A return of one mug from a delivered order that was paid, ready for a courier: its id, and the path of its parcel.
async fn to_fetch(w: &World) -> (String, String) {
    let (order, _) = w.to_send(false).await;
    let there = json!({ "status": "delivered" });
    w.done(&format!("/orders/{order}/status"), there).await;
    let one = json!({ "order": order, "lines": [{ "variant": "MUG", "quantity": 1 }] });
    let id = id_of(&w.done("/returns", one).await);
    (id.clone(), format!("/returns/{id}/parcel"))
}

#[tokio::test]
async fn a_courier_fetches_a_return() {
    let w = parcels::sending().await;
    w.settings(json!({ "customerEmails": true, "teamEmail": "team@acme.com" }))
        .await;
    let (id, path) = to_fetch(&w).await;
    let at = |what: &str| format!("{path}/{what}");
    let why = w.refused(&at("rates"), json!({}), CONFLICT, "").await;
    assert!(why.contains("after it was approved"), "{why}");
    let step = format!("/returns/{id}/status");
    let r = w.done(&step, json!({ "status": "approved" })).await;
    assert_eq!(r["parcel"]["can"]["rates"], true);
    assert_eq!(r["parcel"]["from"]["city"], "Pune");
    assert_eq!(r["parcel"]["size"]["weight"], 400, "only what comes back");

    let body = json!({ "parcel": { "height": 0 } });
    w.refused(&at("rates"), body, INVALID, "height").await;
    let body = json!({ "address": { "name": "Asha" } });
    let why = w.refused(&at("rates"), body, CONFLICT, "").await;
    assert!(why.contains("the postal code"), "{why}");
    let mut office = r["parcel"]["from"].clone();
    office["postalCode"] = json!("411038");
    let body = json!({ "parcel": { "weight": 500 }, "address": office });
    let r = w.done(&at("rates"), body).await;
    assert_eq!(r["parcel"]["waiting"], "rates");
    assert_eq!(r["parcel"]["from"]["postalCode"], "411038");
    let (_, asked) = w.asked().await;
    let of = |k: &str| asked[k].clone();
    assert_eq!((of("kind"), of("back")), (json!("rates"), json!(true)));
    assert_eq!(
        (of("fromPostcode"), of("toPostcode"), of("weightKg")),
        (json!("411038"), json!("411001"), json!(0.5))
    );
    let early = w.refused(&at("book"), json!({}), CONFLICT, "").await;
    assert!(early.contains("prices first"), "{early}");
    w.answer(Ok(parcels::prices("INR"))).await;
    let r = w.done(&at("book"), json!({})).await;
    assert_eq!(r["parcel"]["status"], "asked");
    let (_, asked) = w.asked().await;
    assert_eq!(
        (&asked["kind"], &asked["order"], &asked["courier"]),
        (
            &json!("book-return"),
            &r["record"]["values"]["number"],
            &json!("7")
        )
    );
    assert_eq!(asked["from"]["postcode"], "411038");
    assert_eq!(asked["items"][0]["quantity"], 1);
    assert_eq!((&asked["to"], &asked["cod"]), (&Value::Null, &Value::Null));

    // It is not given up while the courier comes.
    let no = json!({ "status": "rejected" });
    let why = w.refused(&step, no.clone(), CONFLICT, "").await;
    assert!(why.contains("Cancel the courier"), "{why}");
    w.refused(&at("book"), json!({}), CONFLICT, "").await;
    w.refused(&at("paint"), json!({}), NOT_FOUND, "").await;
    let told = w.events("ecomm.notices.created").await;
    for _ in 0..2 {
        w.answer(Ok(parcels::at_courier("booked", "BACK1"))).await;
    }
    assert_eq!(w.events("ecomm.notices.created").await, told + 1);
    let letter = w.list("notices").await.pop().unwrap();
    assert!(
        letter["subject"]
            .as_str()
            .unwrap()
            .contains("fetches your return")
    );
    let r = w.get(&format!("/returns/{id}")).await;
    assert_eq!(r["record"]["values"]["pickup"], "booked");
    assert_eq!(r["parcel"]["labelUrl"], "https://label.example/1.pdf");
    let number = r["record"]["values"]["number"].as_str().unwrap().to_owned();
    w.done(&at("track"), json!({})).await;
    let why = w.refused(&at("label"), json!({}), CONFLICT, "").await;
    assert!(why.contains("not answered"), "{why}");
    w.answer(Ok(parcels::at_courier("in-transit", "BACK1")))
        .await;
    let why = w.refused(&at("cancel"), json!({}), CONFLICT, "").await;
    assert!(why.contains("already has the parcel"), "{why}");

    // The order the goods came from does not move, and nobody gets money before the goods were looked at.
    let order = r["record"]["values"]["order"].as_str().unwrap().to_owned();
    w.news(&number, "delivered", "BACK1").await;
    let r = w.get(&format!("/returns/{id}")).await;
    assert_eq!(r["record"]["values"]["status"], "approved");
    assert_eq!(r["record"]["values"]["pickup"], "delivered");
    assert_eq!(r["actions"]["refund"], false);
    assert_eq!(r["parcel"]["can"]["track"], false);
    assert_eq!(w.values("orders", &order).await["status"], "delivered");
    let letter = w.list("notices").await.pop().unwrap();
    assert_eq!(letter["email"], "team@acme.com");
    w.done(&step, json!({ "status": "received" })).await;
    w.h.drop().await;
}

#[tokio::test]
async fn a_courier_for_a_return_can_be_cancelled_and_is_nobody_elses() {
    let w = parcels::sending().await;
    // Orders and returns of this shop are numbered alike.
    w.settings(json!({ "returnPrefix": "ORD-", "pickupPostcode": "" }))
        .await;
    let (id, path) = to_fetch(&w).await;
    let at = |what: &str| format!("{path}/{what}");
    let step = format!("/returns/{id}/status");
    w.done(&step, json!({ "status": "approved" })).await;
    let why = w.refused(&at("cancel"), json!({}), CONFLICT, "").await;
    assert!(why.contains("no parcel"), "{why}");
    let theirs = format!("/api/o/other/shop/returns/{id}/parcel/rates");
    let (s, _) =
        w.h.call(Method::POST, &theirs, Some(json!({})), Some(&w.other))
            .await;
    assert_eq!(s, NOT_FOUND);

    w.done(&at("rates"), json!({})).await;
    let (_, asked) = w.asked().await;
    assert_eq!(asked["order"], "ORD-1001-R", "no order is called so");
    assert_eq!(asked["toPostcode"], Value::Null);
    w.answer(Ok(parcels::prices("EUR"))).await;
    let why = w.refused(&at("book"), json!({}), CONFLICT, "").await;
    assert!(why.contains("EUR"), "{why}");
    w.done(&at("rates"), json!({})).await;
    w.answer(Ok(parcels::prices("INR"))).await;
    w.done(&at("book"), json!({ "courier": "9" })).await;
    w.answer(Err("No courier comes there.")).await;
    let r = w.get(&format!("/returns/{id}")).await;
    assert_eq!(
        (&r["parcel"]["status"], &r["parcel"]["error"]),
        (&json!("failed"), &json!("No courier comes there."))
    );
    // Again, and called back this time.
    w.done(&at("book"), json!({ "courier": "9" })).await;
    w.answer(Ok(parcels::at_courier("booked", "BACK2"))).await;
    w.done(&at("cancel"), json!({})).await;
    w.answer(Ok(json!({ "status": "cancelled" }))).await;
    let r = w.get(&format!("/returns/{id}")).await;
    assert_eq!(r["record"]["values"]["pickup"], "cancelled");
    assert_eq!(r["parcel"]["can"]["rates"], true);
    w.done(&step, json!({ "status": "rejected" })).await;
    w.settings(json!({ "shippingOn": false })).await;
    w.refused(&at("rates"), json!({}), CONFLICT, "").await;
    w.h.drop().await;
}

#[tokio::test]
async fn tools_send_a_courier_for_a_return() {
    let w = parcels::sending().await;
    let (id, _) = to_fetch(&w).await;
    let step = format!("/returns/{id}/status");
    w.done(&step, json!({ "status": "approved" })).await;
    let mut t = tools::Tools(w.h.mcp().await);
    let of = || json!({ "id": id });
    let mut asked = of();
    asked["fetch"] = json!({ "parcel": { "weight": 700 } });
    let r = t.write("ask_return_pickup_prices", asked).await;
    assert_eq!(r["parcel"]["size"]["weight"], 700);
    w.answer(Ok(parcels::prices("INR"))).await;
    let no = t.tried("book_return_pickup", of(), json!({ "reason": "x" }));
    assert!(no.await.unwrap_err().contains("confirm"));
    t.confirmed("book_return_pickup", of()).await;
    w.answer(Ok(parcels::at_courier("booked", "BACK3"))).await;
    t.write("track_return_pickup", of()).await;
    w.answer(Ok(parcels::at_courier("booked", "BACK3"))).await;
    t.write("get_return_pickup_label", of()).await;
    w.answer(Ok(parcels::at_courier("booked", "BACK3"))).await;
    let r = t.confirmed("cancel_return_pickup", of()).await;
    assert_eq!(r["parcel"]["waiting"], "cancel");
    w.h.drop().await;
}
