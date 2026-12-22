use super::*;

#[tokio::test]
async fn pickups_and_deliveries_become_short_rounds_for_riders() {
    let w = World::new().await;
    let s = w.setup().await;
    w.staff(RIDER, "rider", &s.a, json!([])).await;
    w.staff(RIDER2, "rider", &s.a, json!([])).await;
    let tomorrow = day(1);

    let plan = |riders: Value| json!({ "branch": s.a, "date": tomorrow, "riders": riders });
    let nobody = w
        .hand(Method::POST, "laundry/trips/plan", plan(json!([])))
        .await;
    assert_eq!(
        field(&nobody, "riders"),
        "No rider of this branch is on duty."
    );
    let stranger = w
        .hand(Method::POST, "laundry/trips/plan", plan(json!([HAND])))
        .await;
    assert!(field(&stranger, "riders").contains("not an active rider"));
    let no_map = w
        .hand(
            Method::POST,
            "laundry/trips/plan",
            json!({ "branch": s.b, "date": "soon" }),
        )
        .await;
    assert_eq!(field(&no_map, "date"), "Choose a day.");

    // Riders come on duty and say where they are.
    for r in [RIDER, RIDER2] {
        let on = ok(w
            .call(
                r,
                Method::POST,
                "laundry/duty",
                json!({ "on": true, "lat": 19.1, "lng": 72.84 }),
            )
            .await);
        assert_eq!(on["values"]["onDuty"], true);
    }
    let not_staff = w
        .call(IRONER, Method::POST, "laundry/duty", json!({ "on": true }))
        .await;
    assert_eq!(not_staff.0, 422);

    // Three pickups booked for tomorrow, one without a place.
    let at = format!("{tomorrow}T10:00");
    let mut booked = vec![];
    for (n, place) in [
        (1, Some((19.13, 72.86))),
        (2, Some((19.15, 72.88))),
        (3, Some((19.10, 72.83))),
        (4, None),
    ] {
        let c = w
            .customer(&format!("Home {n}"), &format!("+91980000060{n}"), place)
            .await;
        let mut p = json!({ "customer": c, "branch": s.a, "pickupAt": at, "address": format!("House {n}") });
        if let Some((lat, lng)) = place {
            p["lat"] = json!(lat);
            p["lng"] = json!(lng);
        }
        let o = ok(w.hand(Method::POST, "laundry/pickups", p).await);
        assert_eq!(o["values"]["status"], "booked", "{o}");
        booked.push(id(&o));
    }

    let planned = ok(w
        .hand(Method::POST, "laundry/trips/plan", plan(json!([])))
        .await);
    let trips = planned["trips"].as_array().unwrap();
    assert!(!trips.is_empty() && trips.len() <= 2, "{planned}");
    assert_eq!(planned["unplaced"].as_array().unwrap().len(), 1);
    let stops: u64 = trips
        .iter()
        .map(|t| t["values"]["stops"].as_u64().unwrap())
        .sum();
    assert_eq!(stops, 3);
    let again = ok(w
        .hand(Method::POST, "laundry/trips/plan", plan(json!([])))
        .await);
    assert!(
        again["trips"].as_array().unwrap().is_empty(),
        "a stop is on one trip only"
    );

    let trip = &trips[0];
    let tid = id(trip);
    let rider = trip["values"]["rider"].as_str().unwrap();
    let other = if rider == RIDER { RIDER2 } else { RIDER };
    let page = ok(w
        .call(
            rider,
            Method::GET,
            &format!("laundry/trips/{tid}"),
            Value::Null,
        )
        .await);
    let first = page["stops"][0]["id"].as_str().unwrap().to_owned();
    let stop_path = format!("laundry/trips/{tid}/stops/{first}");
    let early = w
        .call(rider, Method::POST, &stop_path, json!({ "status": "done" }))
        .await;
    assert_eq!(early.0, 409, "start the trip first");
    assert_eq!(
        w.call(
            other,
            Method::POST,
            &format!("laundry/trips/{tid}/start"),
            json!({})
        )
        .await
        .0,
        403,
        "another rider's trip"
    );
    ok(w.call(
        rider,
        Method::POST,
        &format!("laundry/trips/{tid}/start"),
        json!({}),
    )
    .await);
    let done = ok(w
        .call(
            rider,
            Method::POST,
            &stop_path,
            json!({ "status": "done", "lat": 19.13, "lng": 72.86 }),
        )
        .await);
    assert!(done.is_object());
    let picked = page["stops"][0]["order"].as_str().unwrap();
    assert_eq!(w.rec("orders", picked).await.s("status"), "picked-up");
    assert_eq!(
        w.call(rider, Method::POST, &stop_path, json!({ "status": "done" }))
            .await
            .0,
        409
    );

    // The picked-up order is taken in at the counter.
    let taken = ok(w
        .take_in(
            HAND,
            json!({ "branch": s.a, "order": picked, "items": [line(&s.shirt, &s.iron, 2)] }),
        )
        .await);
    assert_eq!(taken["order"]["values"]["status"], "received");
    let me = ok(w.call(rider, Method::GET, "laundry/me", Value::Null).await);
    assert!(me.is_object(), "{me}");
    if trips.len() == 2 {
        let t2 = id(&trips[1]);
        ok(w.boss(
            Method::POST,
            &format!("laundry/trips/{t2}/cancel"),
            json!({}),
        )
        .await);
    }
    w.h.drop().await;
}
