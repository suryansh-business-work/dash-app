use super::*;

#[tokio::test]
async fn problems_are_reported_reworked_held_and_settled() {
    let w = World::new().await;
    let s = w.setup().await;
    let c = w.customer("Zoya", "+919800000501", None).await;
    let (_, tags) = w
        .order(json!({ "branch": s.a, "customer": c, "items": [line(&s.saree, &s.iron, 3)] }))
        .await;
    for t in &tags {
        ok(w.scan(IRONER, t, "done", "received").await);
        ok(w.scan(IRONER, t, "done", "ironing").await);
    }

    let bad = w
        .hand(
            Method::POST,
            "laundry/issues",
            json!({ "tag": tags[0], "kind": "nonsense" }),
        )
        .await;
    assert_eq!(field(&bad, "kind"), "Choose what is wrong.");

    // A poor finish found at quality goes back to be done again, and nobody outside hears about it.
    let rework = ok(w
        .hand(
            Method::POST,
            "laundry/issues",
            json!({ "tag": tags[0], "kind": "poor-finish" }),
        )
        .await);
    assert_eq!(rework["issue"]["values"]["status"], "rework");
    assert_eq!(
        rework["issue"]["values"]["worker"], IRONER,
        "the ironer answers for it"
    );
    assert_eq!(rework["item"]["values"]["stage"], "rework");
    let twice = w
        .hand(
            Method::POST,
            "laundry/issues",
            json!({ "tag": tags[0], "kind": "poor-finish" }),
        )
        .await;
    assert_eq!(twice.0, 409);
    assert!(w.notices("issue").await.is_empty());

    // Real damage is held as a claim; the customer and the team are told.
    let claim = ok(w
        .hand(
            Method::POST,
            "laundry/issues",
            json!({ "tag": tags[1], "kind": "damaged", "severity": "major", "notes": "Iron mark on the pallu" }),
        )
        .await);
    assert_eq!(claim["issue"]["values"]["status"], "claim");
    assert_eq!(claim["item"]["values"]["stage"], "hold");
    assert_eq!(w.notices("issue").await.len(), 1);
    let path = format!("laundry/issues/{}/settle", id(&claim["issue"]));
    let deal = json!({ "status": "settled", "compensation": 500, "deduction": 100, "notes": "Paid in cash" });
    assert_eq!(w.hand(Method::POST, &path, deal.clone()).await.0, 403);
    let found = w
        .boss(Method::POST, &path, json!({ "status": "found" }))
        .await;
    assert_eq!(
        field(&found, "status"),
        "Only a missing piece can be found."
    );
    let settled = ok(w.boss(Method::POST, &path, deal.clone()).await);
    assert_eq!(settled["values"]["compensation"], 500.0);
    assert_eq!(w.stage(&tags[1]).await, "quality", "back where it was");
    assert_eq!(w.boss(Method::POST, &path, deal).await.0, 409);

    // A lost piece is missing until it is found.
    let lost = ok(w
        .hand(
            Method::POST,
            "laundry/issues",
            json!({ "tag": tags[2], "kind": "missing" }),
        )
        .await);
    assert_eq!(lost["item"]["values"]["stage"], "missing");
    let path = format!("laundry/issues/{}/settle", id(&lost["issue"]));
    let found = ok(w
        .boss(
            Method::POST,
            &path,
            json!({ "status": "found", "deduction": 10 }),
        )
        .await);
    assert_eq!(found["values"]["deduction"], 10.0, "the ironer last had it");
    assert_eq!(w.stage(&tags[2]).await, "quality");
    w.h.drop().await;
}

#[tokio::test]
async fn transfers_move_pieces_between_branches_and_count_what_is_lost() {
    let w = World::new().await;
    let s = w.setup().await;
    let c = w.customer("Kabir", "+919800000502", None).await;
    let (order, tags) = w
        .order(json!({ "branch": s.a, "customer": c, "items": [line(&s.shirt, &s.iron, 3)] }))
        .await;
    for t in &tags {
        ok(w.scan(HAND, t, "done", "received").await);
    }
    let same = w
        .hand(
            Method::POST,
            "laundry/transfers",
            json!({ "from": s.a, "to": s.a, "tags": tags }),
        )
        .await;
    assert_eq!(field(&same, "to"), "Choose another branch.");
    let elsewhere = w
        .hand(
            Method::POST,
            "laundry/transfers",
            json!({ "from": s.b, "to": s.a, "tags": tags }),
        )
        .await;
    assert_eq!(elsewhere.0, 409);

    let sent = ok(w
        .hand(
            Method::POST,
            "laundry/transfers",
            json!({ "from": s.a, "to": s.b, "tags": tags }),
        )
        .await);
    assert_eq!(sent["values"]["number"], "TR101");
    assert_eq!(sent["values"]["pieces"], 3);
    for t in &tags {
        assert_eq!(w.stage(t).await, "transfer");
    }
    let tr = id(&sent);
    let page = ok(w
        .hand(Method::GET, &format!("laundry/transfers/{tr}"), Value::Null)
        .await);
    assert!(page.to_string().contains(&tags[0]), "{page}");
    let path = format!("laundry/transfers/{tr}/receive");
    let stray = w
        .hand(Method::POST, &path, json!({ "tags": ["NOPE1-01"] }))
        .await;
    assert!(field(&stray, "tags").contains("not in this transfer"));
    let got = ok(w
        .hand(
            Method::POST,
            &path,
            json!({ "tags": [tags[0].to_lowercase(), tags[1]] }),
        )
        .await);
    assert!(got.to_string().contains("short"), "{got}");
    assert_eq!(
        w.stage(&tags[0]).await,
        "ironing",
        "work goes on where it stopped"
    );
    let moved = ok(w
        .hand(
            Method::GET,
            &format!("laundry/tag/{}", tags[0]),
            Value::Null,
        )
        .await);
    assert_eq!(moved["item"]["values"]["branch"], s.b);
    assert_eq!(w.stage(&tags[2]).await, "missing");
    let issues = w.all("issues").await;
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].s("kind"), "missing");
    assert_eq!(
        w.hand(Method::POST, &path, json!({ "tags": [] })).await.0,
        409
    );
    assert_eq!(w.rec("orders", &order).await.s("status"), "processing");
    w.h.drop().await;
}
