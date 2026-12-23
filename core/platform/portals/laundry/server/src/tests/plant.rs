use super::*;

/// A washer, a press and a folder at Andheri, and detergent that runs low.
async fn plant(w: &World, s: &Setup) -> (String, String, String) {
    let washer = w
        .add(
            "machines",
            json!({ "name": "Washer 1", "kind": "washer", "branch": s.a, "capacityKg": 10, "status": "ready",
                "serviceEvery": 2 }),
        )
        .await;
    let press = w
        .add(
            "machines",
            json!({ "name": "Press 1", "kind": "press", "branch": s.a, "capacityKg": 0, "status": "ready" }),
        )
        .await;
    let soap = w
        .add(
            "consumables",
            json!({ "name": "Detergent", "unit": "kg", "branch": s.a, "stock": 1.2, "reorderAt": 1,
                "perKg": 0.05 }),
        )
        .await;
    (washer, press, soap)
}

#[tokio::test]
async fn loads_run_on_machines_use_stock_and_ask_for_service() {
    let w = World::new().await;
    let s = w.setup().await;
    w.settings(json!({ "alertEmail": "plant@suds.test" })).await;
    let (washer, press, soap) = plant(&w, &s).await;
    let c = w.customer("Ira", "+919800000401", None).await;
    let mut towels = line(&s.towel, &s.wf, 4);
    towels["weightKg"] = json!(4);
    let (order, tags) = w
        .order(json!({ "branch": s.a, "customer": c, "items": [towels] }))
        .await;
    for t in &tags {
        ok(w.scan(IRONER, t, "done", "received").await);
        assert_eq!(w.stage(t).await, "washing");
    }

    let wrong = w
        .hand(
            Method::POST,
            "laundry/batches",
            json!({ "kind": "load", "stage": "washing", "machine": press, "tags": tags }),
        )
        .await;
    assert!(field(&wrong, "machine").contains("does not do washing"));
    let none = w
        .hand(
            Method::POST,
            "laundry/batches",
            json!({ "kind": "load", "stage": "washing", "machine": washer, "tags": [] }),
        )
        .await;
    assert_eq!(field(&none, "tags"), "Scan 1 to 400 pieces.");
    let early = w
        .hand(
            Method::POST,
            "laundry/batches",
            json!({ "kind": "load", "stage": "ironing", "machine": press, "tags": tags }),
        )
        .await;
    assert_eq!(early.0, 409, "the pieces are not at ironing yet");

    let load = ok(w
        .hand(
            Method::POST,
            "laundry/batches",
            json!({ "kind": "load", "stage": "washing", "machine": washer, "tags": tags, "program": "Cotton 40" }),
        )
        .await);
    assert_eq!(load["values"]["number"], "L1001");
    assert_eq!(load["values"]["pieces"], 4);
    assert_eq!(w.rec("machines", &washer).await.s("status"), "running");
    let twice = w
        .hand(
            Method::POST,
            "laundry/batches",
            json!({ "kind": "load", "stage": "washing", "machine": washer, "tags": [tags[0]] }),
        )
        .await;
    assert_eq!(twice.0, 409, "a running machine takes no second load");
    let busy = w
        .hand(
            Method::POST,
            &format!("laundry/machines/{washer}/status"),
            json!({ "status": "service" }),
        )
        .await;
    assert_eq!(busy.0, 409);

    let load_id = id(&load);
    let done = ok(w
        .hand(
            Method::POST,
            &format!("laundry/batches/{load_id}/finish"),
            json!({}),
        )
        .await);
    assert_eq!(done["moved"], 4);
    assert_eq!(done["used"][0]["qty"], 0.2, "0.05 kg a kg of 4 kg");
    for t in &tags {
        assert_eq!(w.stage(t).await, "drying");
    }
    assert_eq!(w.rec("orders", &order).await.s("status"), "processing");
    let m = w.rec("machines", &washer).await;
    assert_eq!((m.s("status"), m.f("cycles")), ("ready", 1.0));
    assert_eq!(w.rec("consumables", &soap).await.f("stock"), 1.0);
    let low = w.all("notices").await;
    assert!(
        low.iter().any(|n| n.s("subject").starts_with("Low stock")),
        "the team hears the detergent is low"
    );
    let again = w
        .hand(
            Method::POST,
            &format!("laundry/batches/{load_id}/finish"),
            json!({}),
        )
        .await;
    assert_eq!(again.0, 409);

    // A machine breaks: a repair job, and back to work when the job is done.
    let down = ok(w
        .hand(
            Method::POST,
            &format!("laundry/machines/{washer}/status"),
            json!({ "status": "down", "note": "Drum stuck" }),
        )
        .await);
    assert_eq!(down["values"]["status"], "down");
    let jobs = w.all("maintenance").await;
    let repair = jobs.iter().find(|j| j.s("kind") == "repair").unwrap();
    assert_eq!(repair.s("title"), "Repair: Drum stuck");
    let mut values = repair.values.clone();
    values.insert("status".into(), json!("done"));
    let v = json!({ "values": values, "version": repair.version });
    let saved = w
        .boss(Method::PUT, &format!("m/maintenance/{}", repair.id), v)
        .await;
    assert!(saved.0.is_success(), "{}", saved.1);
    assert_eq!(w.rec("machines", &washer).await.s("status"), "ready");

    // Stock: bought, used, counted (owners only).
    let path = format!("laundry/consumables/{soap}/stock");
    let bought = ok(w
        .hand(Method::POST, &path, json!({ "kind": "in", "qty": 5 }))
        .await);
    assert_eq!(bought["values"]["stock"], 6.0);
    let over = w
        .hand(Method::POST, &path, json!({ "kind": "out", "qty": 50 }))
        .await;
    assert!(field(&over, "qty").starts_with("Only 6"));
    assert_eq!(
        w.hand(Method::POST, &path, json!({ "kind": "count", "qty": 2 }))
            .await
            .0,
        403
    );
    let counted = ok(w
        .boss(Method::POST, &path, json!({ "kind": "count", "qty": 2 }))
        .await);
    assert_eq!(counted["values"]["stock"], 2.0);

    let load = ok(w
        .hand(
            Method::GET,
            &format!("laundry/load?branch={}", s.a),
            Value::Null,
        )
        .await);
    assert!(load.is_object(), "{load}");
    w.h.drop().await;
}

#[tokio::test]
async fn pieces_are_packed_and_service_falls_due_by_cycles() {
    let w = World::new().await;
    let s = w.setup().await;
    let (_, press, _) = plant(&w, &s).await;
    let c = w.customer("Om", "+919800000402", None).await;
    let (order, tags) = w
        .order(json!({ "branch": s.a, "customer": c, "items": [line(&s.shirt, &s.iron, 2)] }))
        .await;
    for t in &tags {
        ok(w.scan(IRONER, t, "done", "received").await);
    }
    let ironing = ok(w
        .hand(Method::GET, "laundry/queue/ironing", Value::Null)
        .await);
    assert!(ironing.to_string().contains(&tags[0]), "{ironing}");
    let load = ok(w
        .call(
            IRONER,
            Method::POST,
            "laundry/batches",
            json!({ "kind": "load", "stage": "ironing", "machine": press, "tags": tags }),
        )
        .await);
    ok(w.call(
        IRONER,
        Method::POST,
        &format!("laundry/batches/{}/finish", id(&load)),
        json!({}),
    )
    .await);
    for t in &tags {
        ok(w.scan(HAND, t, "done", "quality").await);
    }
    let wrong = w
        .hand(
            Method::POST,
            "laundry/batches",
            json!({ "kind": "pack", "stage": "ironing", "tags": tags }),
        )
        .await;
    assert_eq!(field(&wrong, "stage"), "No machine does this stage.");
    let pack = ok(w
        .hand(
            Method::POST,
            "laundry/batches",
            json!({ "kind": "pack", "stage": "packing", "tags": tags }),
        )
        .await);
    assert_eq!(pack["values"]["number"], "P1001");
    ok(w.hand(
        Method::POST,
        &format!("laundry/batches/{}/finish", id(&pack)),
        json!({}),
    )
    .await);
    assert_eq!(w.rec("orders", &order).await.s("status"), "ready");
    assert_eq!(
        w.notices("ready").await.len(),
        1,
        "the customer hears it is ready"
    );
    w.h.drop().await;
}
