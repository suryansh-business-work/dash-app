use super::*;

#[tokio::test]
async fn ai_apps_take_orders_scan_and_see_the_plant() {
    let w = World::new().await;
    let s = w.setup().await;
    let c = w.customer("Tara", "+919800000901", None).await;
    w.opens_mcp().await;
    let mut ai = w.h.mcp_as(ORG, HAND, true).await;
    let names: Vec<String> = ai
        .tools()
        .await
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .filter(|n| n.starts_with("laundry_"))
        .collect();
    assert_eq!(
        names.len(),
        14,
        "a member sees no wages or claims to decide: {names:?}"
    );

    let intake = json!({ "org": ORG, "branch": s.a, "customer": c, "items": [line(&s.shirt, &s.iron, 2)],
        "reason": "Counter order by phone" });
    let mut discounted = intake.clone();
    discounted["discount"] = json!(5);
    let no = ai.call("laundry_take_in", discounted).await;
    assert!(
        no.unwrap_err().contains("discount"),
        "only owners give discounts"
    );
    let mut asked = intake.clone();
    asked.as_object_mut().unwrap().remove("reason");
    let q = ai.call("laundry_quote", asked).await.unwrap();
    assert_eq!(q["total"], 20.0);
    let made = ai.call("laundry_take_in", intake).await.unwrap();
    let order = id(&made["order"]);
    let tag = made["items"][0]["values"]["tag"]
        .as_str()
        .unwrap()
        .to_owned();
    let found = ai
        .call(
            "laundry_find_orders",
            json!({ "org": ORG, "q": "+919800000901" }),
        )
        .await
        .unwrap();
    assert!(found.to_string().contains(&order), "{found}");
    let page = ai
        .call("laundry_order", json!({ "org": ORG, "id": order }))
        .await
        .unwrap();
    assert!(page.to_string().contains(&tag));
    let moved = ai
        .call(
            "laundry_scan",
            json!({ "org": ORG, "tag": tag, "act": "done", "stage": "received", "reason": "Sorted" }),
        )
        .await
        .unwrap();
    assert_eq!(moved["to"], "ironing");
    let where_ = ai
        .call("laundry_tag", json!({ "org": ORG, "tag": tag }))
        .await
        .unwrap();
    assert_eq!(where_["item"]["values"]["stage"], "ironing");
    let paid = ai
        .call(
            "laundry_pay",
            json!({ "org": ORG, "id": order, "amount": 20, "method": "cash", "reason": "Paid at the counter" }),
        )
        .await
        .unwrap();
    assert_eq!(paid["values"]["payment"], "paid");
    let load = ai
        .call("laundry_workload", json!({ "org": ORG, "branch": s.a }))
        .await
        .unwrap();
    assert!(load.is_object());
    let figures = ai
        .call("laundry_daily_figures", json!({ "org": ORG }))
        .await
        .unwrap();
    assert!(figures.is_object());
    let boss_only = ai
        .call(
            "laundry_run_wages",
            json!({ "org": ORG, "from": day(-1), "until": day(0), "reason": "Month end" }),
        )
        .await;
    assert!(boss_only.is_err(), "a member does not work out wages");

    // AI care advice for a garment, answered as Integrations would.
    let ask = json!({ "garment": s.saree, "fabric": s.silk, "remarks": ["zari border"] });
    let advice = r#"{"stages":["stain","dry-cleaning"],"maxTemp":0,"warnings":["Zari: no steam"],"customerNote":"Dry clean only."}"#;
    let (got, _) = tokio::join!(
        w.hand(Method::POST, "laundry/care", ask),
        w.h.ai_reply(ORG, Ok(advice), 10)
    );
    let got = ok(got);
    assert!(got.to_string().contains("Dry clean only."), "{got}");
    w.h.drop().await;
}

#[tokio::test]
async fn worker_and_rider_screens_pass_and_people_from_hr_become_staff() {
    let w = World::new().await;
    let s = w.setup().await;
    w.staff(IRONER, "worker", &s.a, json!(["ironing"])).await;
    for route in ["home", "scan", "trip", "earnings"] {
        let screen = w
            .call(
                IRONER,
                Method::GET,
                &format!("laundry/screens/{route}"),
                Value::Null,
            )
            .await;
        assert!(screen.0.is_success(), "{route}: {}", screen.1);
        assert!(screen.1["root"].is_object(), "{route}: {}", screen.1);
    }
    let outsider =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/laundry/screens/home"),
            None,
            Some(&sso("nobody@else.test", false)),
        )
        .await;
    assert_eq!(outsider.0, 403);

    // HR hires and lets go.
    let hired = Envelope::new(
        "hr.employees.created",
        "hr",
        ORG,
        "hr@events",
        1,
        json!({ "id": "emp-1", "title": "Ravi", "values": { "name": "Ravi", "email": "ravi@suds.test", "status": "active" },
            "changed": [] }),
    );
    w.h.send(hired).await;
    let staff = w.all("staff").await;
    assert!(
        staff.iter().any(|x| x.s("email") == "ravi@suds.test"),
        "a new worker"
    );
    w.h.drop().await;
}
