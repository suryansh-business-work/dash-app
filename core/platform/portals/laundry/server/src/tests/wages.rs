use super::*;

#[tokio::test]
async fn piece_wages_are_worked_out_approved_by_another_owner_and_paid_by_finance() {
    let w = World::new().await;
    let s = w.setup().await;
    w.staff(IRONER, "worker", &s.a, json!(["ironing"])).await;
    w.staff(BOSS, "supervisor", &s.a, json!([])).await;
    let c = w.customer("Lina", "+919800000701", None).await;
    let (_, tags) = w
        .order(json!({ "branch": s.a, "customer": c, "items": [line(&s.shirt, &s.iron, 3)] }))
        .await;
    for t in &tags {
        ok(w.scan(HAND, t, "done", "received").await);
        ok(w.scan(IRONER, t, "done", "ironing").await);
    }
    // The boss irons one piece too, and approves no wages of their own.
    let (_, more) = w
        .order(json!({ "branch": s.a, "customer": c, "items": [line(&s.shirt, &s.iron, 1)] }))
        .await;
    ok(w.scan(HAND, &more[0], "done", "received").await);
    ok(w.scan(BOSS, &more[0], "done", "ironing").await);

    let period = json!({ "from": day(-1), "until": day(0) });
    assert_eq!(
        w.hand(Method::POST, "laundry/wages/run", period.clone())
            .await
            .0,
        403
    );
    let bad = w
        .boss(
            Method::POST,
            "laundry/wages/run",
            json!({ "from": day(1), "until": day(0) }),
        )
        .await;
    assert_eq!(bad.0, 422);
    let run = ok(w
        .boss(Method::POST, "laundry/wages/run", period.clone())
        .await);
    let sheets = run["items"].as_array().unwrap();
    let mine = sheets
        .iter()
        .find(|x| x["values"]["person"] == IRONER)
        .unwrap_or_else(|| panic!("no sheet of the ironer: {run}"));
    assert_eq!(mine["values"]["pieces"], 3);
    assert!(mine["values"]["amount"].as_f64().unwrap() > 0.0);
    assert_eq!(mine["values"]["status"], "draft");
    let own = sheets
        .iter()
        .find(|x| x["values"]["person"] == BOSS)
        .unwrap();
    let refused = w
        .boss(
            Method::POST,
            &format!("laundry/wages/{}/approve", id(own)),
            json!({}),
        )
        .await;
    assert_eq!(
        refused.0, 403,
        "nobody approves their own wages: {}",
        refused.1
    );

    let sheet = id(mine);
    let approved = ok(w
        .boss(
            Method::POST,
            &format!("laundry/wages/{sheet}/approve"),
            json!({}),
        )
        .await);
    assert_eq!(approved["values"]["status"], "approved");
    assert_eq!(
        w.call(
            PARTNER,
            Method::POST,
            &format!("laundry/wages/{sheet}/approve"),
            json!({})
        )
        .await
        .0,
        409
    );
    let rerun = ok(w.boss(Method::POST, "laundry/wages/run", period).await);
    assert!(
        rerun["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x["values"]["person"] != IRONER),
        "an approved sheet is kept as it is"
    );

    // Finance pays it.
    let paid = Envelope::new(
        "finance.payouts.updated",
        "finance",
        ORG,
        "finance@events",
        2,
        json!({ "id": "payout-1", "title": "Wages", "values": { "status": "paid" }, "changed": ["status"],
            "source": format!("laundry.wages:{sheet}") }),
    );
    w.h.send(paid).await;
    assert_eq!(w.rec("wages", &sheet).await.s("status"), "paid");

    let earned = ok(w.call(IRONER, Method::GET, "laundry/me", Value::Null).await);
    assert!(earned.to_string().contains("todayPieces"), "{earned}");
    w.h.drop().await;
}

#[tokio::test]
async fn monthly_packages_are_sold_once_per_month_and_renewed() {
    let w = World::new().await;
    w.setup().await;
    let c = w.customer("Rhea", "+919800000702", None).await;
    let plan = w
        .add(
            "plans",
            json!({ "name": "Ironing 60", "price": 499, "pieces": 60, "kg": 0, "services": ["i"],
                "carryOver": true, "active": true }),
        )
        .await;
    let sub = |start: &str| json!({ "customer": c, "plan": plan, "start": start });
    let first = ok(w
        .hand(Method::POST, "laundry/subscriptions", sub(&day(-40)))
        .await);
    assert_eq!(first["values"]["piecesLeft"], 60.0);
    let twice = w
        .hand(Method::POST, "laundry/subscriptions", sub(&day(-40)))
        .await;
    assert_eq!(twice.0, 409);
    let bad = w
        .hand(Method::POST, "laundry/subscriptions", sub("someday"))
        .await;
    assert_eq!(field(&bad, "start"), "Choose a day.");

    // The month is over: the round ends it and renews it.
    let n = crate::subs::round(&w.h.records, ORG).await.unwrap();
    assert_eq!(n, 1);
    assert_eq!(
        w.rec("subscriptions", &id(&first)).await.s("status"),
        "ended"
    );
    let all = w.all("subscriptions").await;
    let now = all
        .iter()
        .find(|x| x.s("status") == "active")
        .expect("renewed");
    assert!(
        now.f("piecesLeft") >= 60.0,
        "with what was left carried over"
    );
    let path = format!("laundry/subscriptions/{}/cancel", now.id);
    assert_eq!(w.hand(Method::POST, &path, json!({})).await.0, 403);
    let cancelled = ok(w.boss(Method::POST, &path, json!({})).await);
    assert_eq!(cancelled["values"]["status"], "cancelled");
    assert_eq!(w.boss(Method::POST, &path, json!({})).await.0, 409);
    w.h.drop().await;
}
