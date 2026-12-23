use super::*;

#[tokio::test]
async fn pieces_follow_their_path_and_the_order_follows_its_pieces() {
    let w = World::new().await;
    let s = w.setup().await;
    let c = w.customer("Dev", "+919800000303", None).await;
    let (order, tags) = w
        .order(json!({ "branch": s.a, "customer": c, "items": [line(&s.saree, &s.iron, 3)] }))
        .await;
    let (one, two) = (&tags[0], &tags[1]);
    let total = w.rec("orders", &order).await.f("total");
    assert_eq!(total, 120.0);

    // One piece along the iron path: received, ironing, quality, packing, ready.
    let moved = ok(w.scan(IRONER, one, "done", "received").await);
    assert_eq!(
        (moved["from"].clone(), moved["to"].clone()),
        (json!("received"), json!("ironing"))
    );
    assert_eq!(moved["order"]["values"]["status"], "processing");
    let wrong = w.scan(IRONER, one, "done", "quality").await;
    assert_eq!(
        wrong.0, 409,
        "a scan at the wrong station does not move it: {}",
        wrong.1
    );
    assert_eq!(w.stage(one).await, "ironing");
    let early = w.scan(HAND, one, "rework", "").await;
    assert_eq!(early.0, 422, "only quality sends back");
    ok(w.scan(IRONER, &one.to_lowercase(), "done", "ironing").await);
    assert_eq!(w.stage(one).await, "quality", "tags are read in any case");
    let back = ok(w.scan(HAND, one, "rework", "").await);
    assert_eq!(back["to"], "rework");
    let again = ok(w.scan(IRONER, one, "done", "rework").await);
    assert_eq!(again["to"], "quality", "re-work goes back to quality");
    w.until(HAND, one, "ready").await;
    assert_eq!(w.stage(one).await, "ready");
    assert_eq!(
        w.scan(HAND, one, "done", "").await.0,
        422,
        "a ready piece is finished"
    );

    // Another is held, resumed, lost and found.
    let held = ok(w.scan(HAND, two, "hold", "").await);
    assert_eq!(held["to"], "hold");
    assert!(field(&w.scan(HAND, two, "done", "").await, "tag").contains("resume it first"));
    assert_eq!(ok(w.scan(HAND, two, "resume", "").await)["to"], "received");
    ok(w.scan(IRONER, two, "done", "received").await);
    assert_eq!(ok(w.scan(HAND, two, "missing", "").await)["to"], "missing");
    assert_eq!(
        ok(w.scan(HAND, two, "resume", "").await)["to"],
        "ironing",
        "found where it was"
    );
    assert_eq!(w.scan(HAND, two, "resume", "").await.0, 422);
    let tag = ok(w
        .hand(Method::GET, &format!("laundry/tag/{two}"), Value::Null)
        .await);
    let acts: Vec<&str> = tag["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["act"].as_str().unwrap())
        .collect();
    assert_eq!(
        acts,
        ["resume", "missing", "done", "resume", "hold", "in"],
        "newest first"
    );
    let two_id = id(&tag["item"]);
    let history = ok(w
        .hand(
            Method::GET,
            &format!("laundry/items/{two_id}/history"),
            Value::Null,
        )
        .await);
    assert_eq!(history["items"].as_array().unwrap().len(), 6);
    assert_eq!(history["items"][0]["by"], HAND);
    let queue = ok(w
        .hand(
            Method::GET,
            &format!("laundry/queue/ironing?branch={}", s.a),
            Value::Null,
        )
        .await);
    assert_eq!(queue["total"], 1);
    assert_eq!(queue["items"][0]["tag"], two.as_str());
    assert_eq!(
        w.hand(Method::GET, "laundry/tag/NOPE-01", Value::Null)
            .await
            .0,
        404
    );

    w.until(IRONER, two, "ready").await;
    w.until(IRONER, &tags[2], "ready").await;
    let o = w.rec("orders", &order).await;
    assert_eq!(o.s("status"), "ready");
    let ready = w.notices("ready").await;
    assert_eq!(ready.len(), 1, "told once that it is ready");
    assert!(ready[0].s("body").contains(o.s("number")));

    // Handing back wants the money first.
    let handover = format!("laundry/orders/{order}/handover");
    let due = w.hand(Method::POST, &handover, json!({})).await;
    assert_eq!(due.0, 409, "{}", due.1);
    assert_eq!(
        w.hand(Method::POST, &handover, json!({ "unpaidOk": true }))
            .await
            .0,
        403
    );
    let pay = format!("laundry/orders/{order}/pay");
    assert!(
        !field(
            &w.hand(Method::POST, &pay, json!({ "amount": 500 })).await,
            "amount"
        )
        .is_empty()
    );
    assert!(
        !field(
            &w.hand(
                Method::POST,
                &pay,
                json!({ "amount": 20, "method": "gold" })
            )
            .await,
            "method"
        )
        .is_empty()
    );
    let part = ok(w
        .hand(
            Method::POST,
            &pay,
            json!({ "amount": 20, "method": "cash" }),
        )
        .await);
    assert_eq!(
        (
            part["values"]["payment"].clone(),
            part["values"]["due"].clone()
        ),
        (json!("partly"), json!(100.0))
    );
    let paid = ok(w
        .hand(
            Method::POST,
            &pay,
            json!({ "amount": 100, "method": "upi" }),
        )
        .await);
    assert_eq!(paid["values"]["payment"], "paid");
    let done = ok(w.hand(Method::POST, &handover, json!({})).await);
    assert_eq!(done["handed"], 3);
    assert_eq!(done["order"]["values"]["status"], "delivered");
    assert!(
        !done["order"]["values"]["deliveryAt"]
            .as_str()
            .unwrap_or_default()
            .is_empty()
    );
    assert_eq!(w.stage(one).await, "delivered");
    assert_eq!(
        w.hand(Method::POST, &handover, json!({})).await.0,
        409,
        "nothing is ready any more"
    );

    // Points for the customer, and the other portals hear it was delivered.
    let o = w.rec("orders", &order).await;
    assert_eq!(o.f("points"), 1.0);
    assert_eq!(w.rec("customers", &c).await.f("points"), 1.0);
    let told = w.h.told("laundry.orders.updated").await;
    assert!(
        told.iter()
            .any(|v| v["status"] == "delivered" && v["number"] == o.s("number"))
    );
    assert_eq!(w.notices("delivered").await.len(), 1);
    let cancel = w
        .hand(
            Method::POST,
            &format!("laundry/orders/{order}/cancel"),
            json!({}),
        )
        .await;
    assert_eq!(cancel.0, 409);
    w.h.drop().await;
}

#[tokio::test]
async fn an_owner_may_hand_over_an_unpaid_order() {
    let w = World::new().await;
    let s = w.setup().await;
    let c = w.customer("Esha", "+919800000304", None).await;
    let (order, tags) = w
        .order(json!({ "branch": s.a, "customer": c, "items": [line(&s.shirt, &s.iron, 1)] }))
        .await;
    let early = w
        .boss(
            Method::POST,
            &format!("laundry/orders/{order}/handover"),
            json!({ "unpaidOk": true }),
        )
        .await;
    assert_eq!(early.0, 409, "nothing is ready yet");
    w.until(IRONER, &tags[0], "ready").await;
    let busy = w
        .hand(
            Method::POST,
            &format!("laundry/orders/{order}/cancel"),
            json!({}),
        )
        .await;
    assert_eq!(busy.0, 409, "pieces were worked on");
    let done = ok(w
        .boss(
            Method::POST,
            &format!("laundry/orders/{order}/handover"),
            json!({ "unpaidOk": true }),
        )
        .await);
    assert_eq!(done["order"]["values"]["status"], "delivered");
    assert_eq!(done["order"]["values"]["due"], 10.0, "still owed");
    w.h.drop().await;
}
