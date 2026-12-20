//! Who writes the plain lists, the zones places serve, and what a website reads without signing in.

use super::*;
use mongodb::bson::doc;

impl World {
    /// The generic API of a module, as its pages use it.
    async fn records(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let path = format!("/api/o/{ORG}/m/{path}");
        self.h.call(method, &path, body, Some(who)).await
    }

    async fn place(&self, values: Value) -> Value {
        let body = Some(json!({ "values": values }));
        let (s, v) = self
            .records(&self.owner, Method::POST, "locations", body)
            .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v
    }

    /// Without signing in, from one address.
    pub async fn public(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let headers = [("x-real-ip", "203.0.113.7")];
        let path = format!("/api/p/{path}");
        self.h.call_with(method, &path, body, None, &headers).await
    }
}

fn zones(text: &Value) -> Value {
    serde_json::from_str(text.as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn plain_members_read_the_lists_and_only_managers_write_them() {
    let w = world().await;
    let rows = [
        (
            "departments",
            json!({ "name": "Sales", "status": "active" }),
        ),
        ("locations", json!({ "name": "HQ", "type": "head-office" })),
        ("badges", json!({ "title": "Star", "condition": "manual" })),
    ];
    for (module, values) in rows {
        let body = json!({ "values": values });
        let (s, e) = w
            .records(&w.member, Method::POST, module, Some(body.clone()))
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{module}: {e}");
        let (s, made) = w.records(&w.admin, Method::POST, module, Some(body)).await;
        assert_eq!(s, StatusCode::CREATED, "{module}: {made}");
        let one = format!("{module}/{}", made["id"].as_str().unwrap());
        let edit = json!({ "values": made["values"], "version": made["version"] });
        let (s, _) = w.records(&w.member, Method::PUT, &one, Some(edit)).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{module}");
        let gone = format!("{one}?version={}", made["version"]);
        let (s, _) = w.records(&w.member, Method::DELETE, &gone, None).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{module}");
        let (s, v) = w.records(&w.member, Method::GET, &one, None).await;
        assert_eq!((s, &v["id"]), (StatusCode::OK, &made["id"]), "{module}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_place_keeps_the_zones_it_serves() {
    let w = world().await;
    let made = w
        .place(json!({ "name": "Bengaluru", "type": "store", "postalCode": "560-001", "active": true }))
        .await;
    let one = format!("locations/{}", made["id"].as_str().unwrap());
    let path = format!("/{one}/zones");
    let body = |zones: Value, version: &Value| Some(json!({ "zones": zones, "version": version }));
    let clean = json!([{ "name": " Indiranagar ", "pins": ["560 038", "560038"] }]);

    let mine = body(clean.clone(), &made["version"]);
    let (s, _) = w.call(&w.member, Method::PUT, &path, mine.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, saved) = w.call(&w.admin, Method::PUT, &path, mine.clone()).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    let kept = json!([{ "name": "Indiranagar", "pins": ["560038"] }]);
    assert_eq!(zones(&saved["values"]["zones"]), kept);
    let (s, _) = w.call(&w.admin, Method::PUT, &path, mine).await;
    assert_eq!(s, StatusCode::CONFLICT, "someone saved meanwhile");
    let bad =
        json!([{ "name": "A", "pins": ["560038"] }, { "name": "", "pins": ["560038", "here"] }]);
    let (s, e) = w
        .call(&w.admin, Method::PUT, &path, body(bad, &saved["version"]))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["zones.1.name"].is_string() && e["fields"]["zones.1.pins"].is_string());

    // The plain form of a location does not know the zones: saving it keeps them.
    let mut values = saved["values"].clone();
    values.as_object_mut().unwrap().remove("zones");
    values["phone"] = json!("+91 98765 43210");
    let edit = json!({ "values": values, "version": saved["version"] });
    let (s, v) = w.records(&w.admin, Method::PUT, &one, Some(edit)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(zones(&v["values"]["zones"]), kept);

    for (key, value) in [
        ("zones", json!("not a list")),
        ("zones", json!(r#"[{"name":"A","pins":["x"]}]"#)),
        ("launchTarget", json!(0.5)),
        ("launchDate", json!("2999-01-01")),
    ] {
        let mut values = v["values"].clone();
        values[key] = value;
        let edit = json!({ "values": values, "version": v["version"] });
        let (s, e) = w.records(&w.admin, Method::PUT, &one, Some(edit)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{key}: {e}");
        assert!(e["fields"][key].is_string(), "{e}");
    }
    let (s, v) = w
        .call(&w.admin, Method::PUT, &path, body(json!([]), &v["version"]))
        .await;
    assert_eq!((s, &v["values"]["zones"]), (StatusCode::OK, &Value::Null));
    let (s, _) = w
        .call(
            &w.admin,
            Method::PUT,
            "/locations/nothing/zones",
            body(clean, &json!(1)),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn anyone_finds_out_whether_a_pin_code_is_served() {
    let w = world().await;
    let zoned =
        |pin: &str| json!(json!([{ "name": "Centre", "pins": [pin, "400001"] }]).to_string());
    w.place(
        json!({ "name": "Live", "type": "store", "city": "Pune", "active": true, "zones": zoned("411001") }),
    )
    .await;
    w.place(
        json!({ "name": "Soon", "type": "store", "active": true, "launchStatus": "coming-soon",
        "launchDate": "2999-01-01", "launchNote": "After the rains", "zones": zoned("411002") }),
    )
    .await;
    w.place(json!({ "name": "Secret", "type": "store", "active": true, "launchStatus": "planned", "postalCode": "411003" }))
        .await;
    w.place(json!({ "name": "Off", "type": "store", "active": false, "postalCode": "411001" }))
        .await;
    let find = async |pin: &str| {
        let path = format!("/service-area?pin={pin}");
        let (s, mine) = w.call(&w.member, Method::GET, &path, None).await;
        assert_eq!(s, StatusCode::OK, "{mine}");
        let path = format!("{ORG}/service-area?pin={pin}");
        let (s, open) = w.public(Method::GET, &path, None).await;
        assert_eq!(s, StatusCode::OK, "{open}");
        (mine, open)
    };
    let (mine, open) = find("411%20001").await;
    assert_eq!(
        (&mine["served"], &open["served"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(mine["places"].as_array().unwrap().len(), 1);
    assert_eq!(open["places"][0]["zone"], "Centre");
    assert!(mine["places"][0]["id"].is_string() && open["places"][0].get("id").is_none());
    let (_, open) = find("411002").await;
    assert_eq!(open["served"], false);
    assert_eq!(open["places"][0]["status"], "coming-soon");
    assert_eq!(open["places"][0]["note"], "After the rains");
    let (mine, open) = find("411003").await;
    assert_eq!(mine["places"][0]["status"], "planned");
    assert_eq!(open["places"], json!([]), "plans are not told to anyone");
    let (_, open) = find("400001").await;
    assert_eq!(open["places"].as_array().unwrap().len(), 2);

    for path in ["acme/service-area?pin=x", "acme/service-area"] {
        let (s, _) = w.public(Method::GET, path, None).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let (_, other) = w
        .public(Method::GET, "other/service-area?pin=411001", None)
        .await;
    assert_eq!(
        other["places"],
        json!([]),
        "another organization's places stay its own"
    );

    w.opens_mcp().await;
    let mut member = w.h.mcp_as(ORG, "member@acme.com", true).await;
    let ask = json!({ "org": ORG, "pin": "411001" });
    let out = member.call("check_service_area", ask).await.unwrap();
    assert_eq!(out["served"], true);
    w.h.drop().await;
}

#[tokio::test]
async fn the_ai_suggests_zones_and_saves_nothing() {
    let w = world_with(true).await;
    let ask = |city: &str| Some(json!({ "city": city, "state": "Karnataka", "country": "India" }));
    let path = "/suggest-zones";
    let (s, _) = w
        .call(&w.member, Method::POST, path, ask("Bengaluru"))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    for city in ["", &"x".repeat(81)] {
        let (s, e) = w.call(&w.admin, Method::POST, path, ask(city)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(e["fields"]["city"].is_string());
    }
    let good = r#"{"zones":[{"name":"Indiranagar","pins":["560038","unknown"]},{"name":"Nowhere","pins":[]}]}"#;
    let ((s, v), _) = tokio::join!(
        w.call(&w.admin, Method::POST, path, ask("Bengaluru")),
        w.h.ai_reply(ORG, Ok(good), 10)
    );
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v["zones"],
        json!([{ "name": "Indiranagar", "pins": ["560038"] }])
    );
    let ((s, e), _) = tokio::join!(
        w.call(&w.admin, Method::POST, path, ask("Atlantis")),
        w.h.ai_reply(ORG, Ok(r#"{"zones":[]}"#), 10)
    );
    assert_eq!(s, StatusCode::BAD_GATEWAY, "{e}");

    let made = w
        .place(json!({ "name": "HQ", "type": "head-office" }))
        .await;
    let mut mcp = w.h.mcp().await;
    let args = json!({ "org": ORG, "id": made["id"], "zones": [{ "name": "Centre", "pins": ["560001"] }],
        "reason": "New area" });
    let saved = mcp.call("set_location_zones", args).await.unwrap();
    assert!(
        saved["values"]["zones"]
            .as_str()
            .unwrap()
            .contains("Centre")
    );
    let args = json!({ "org": ORG, "city": "Mysuru" });
    let (out, _) = tokio::join!(
        mcp.call("suggest_location_zones", args),
        w.h.ai_reply(ORG, Ok(good), 10)
    );
    assert_eq!(out.unwrap()["zones"].as_array().unwrap().len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_website_shows_the_plans_and_takes_sign_ups() {
    let w = world().await;
    let by = "owner@acme.com";
    let plan = |key: &str, name: &str, order: i64, active: bool| json!({ "key": key, "name": name, "price": 499, "billing": "monthly", "sortOrder": order, "active": active });
    let (gold, _) = w
        .seed("membership-plans", by, plan("gold", "Gold", 2, true))
        .await;
    w.seed("membership-plans", by, plan("free", "Free", 1, true))
        .await;
    w.seed("membership-plans", by, plan("old", "Old", 0, false))
        .await;
    let cells = json!({ "gold": true, "old": true }).to_string();
    let row =
        json!({ "label": "Priority help", "group": "Support", "cells": cells, "active": true });
    w.seed("membership-benefits", by, row).await;

    let (s, v) = w.public(Method::GET, "acme/plans", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let keys: Vec<&Value> = v["plans"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["key"])
        .collect();
    assert_eq!(keys, ["free", "gold"]);
    assert_eq!(v["benefits"][0]["cells"], json!({ "gold": true }));
    assert!(v["plans"][0].get("id").is_none() && v["currency"].is_string());
    let (s, _) = w.public(Method::GET, "nobody/plans", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Each from its own address, so the limit of one address does not matter here.
    let mut n = 0;
    let mut sign_up = async |org: &str, body: Value| {
        n += 1;
        let (path, ip) = (
            format!("/api/p/{org}/plan-subscribers"),
            format!("203.0.113.{n}"),
        );
        let headers = [("x-real-ip", ip.as_str())];
        w.h.call_with(Method::POST, &path, Some(body), None, &headers)
            .await
    };
    for (body, field) in [
        (json!({ "email": "asha" }), "email"),
        (json!({ "email": "asha@home.in", "plan": "old" }), "plan"),
        (
            json!({ "email": "asha@home.in", "channel": "manual" }),
            "channel",
        ),
        (
            json!({ "email": "asha@home.in", "name": "x".repeat(121) }),
            "name",
        ),
    ] {
        let (s, e) = sign_up(ORG, body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(e["fields"][field].is_string(), "{field}: {e}");
    }
    let robot = json!({ "email": "robot@home.in", "website": "http://spam" });
    let first = json!({ "email": " Asha@Home.in ", "name": "Asha" });
    let then = json!({ "email": "asha@home.in", "plan": "gold", "channel": "app" });
    for body in [robot, first, then.clone(), then] {
        let (s, v) = sign_up(ORG, body).await;
        assert_eq!((s, &v), (StatusCode::OK, &json!({ "ok": true })));
    }
    let (s, _) = sign_up("nobody", json!({ "email": "asha@home.in" })).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let all = Map::new();
    let rows = w.h.records.all(ORG, "membership-subscribers", &all);
    let rows = rows.await.unwrap();
    assert_eq!(rows.len(), 1, "one line for one address, none for a robot");
    assert_eq!(rows[0].values["plan"], json!(gold));
    assert_eq!(rows[0].values["name"], "Asha");

    // Someone who joined stays a member, whatever the form says.
    let joined = json!({ "email": "ravi@home.in", "status": "member" });
    w.seed("membership-subscribers", by, joined).await;
    sign_up(ORG, json!({ "email": "ravi@home.in", "plan": "gold" })).await;
    let (s, v) = w.call(&w.admin, Method::GET, "/plan-interest", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v["total"],
        json!({ "plan": null, "subscribed": 1, "members": 1, "unsubscribed": 0 })
    );
    let of = |name: Value| {
        let mut all = v["plans"].as_array().unwrap().iter();
        all.find(|p| p["plan"] == name).unwrap()
    };
    assert_eq!(of(json!("Gold"))["subscribed"], 1);
    assert_eq!(of(Value::Null)["members"], 1, "who chose no plan");
    let (s, _) = w.call(&w.member, Method::GET, "/plan-interest", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let list = w.records(&w.member, Method::GET, "membership-subscribers", None);
    assert_eq!(list.await.1["total"], 0, "other people's addresses");
    let mut mcp = w.h.mcp().await;
    let out = mcp.call("get_plan_interest", json!({ "org": ORG })).await;
    assert_eq!(out.unwrap()["total"]["subscribed"], 1);

    // One address cannot fill the list.
    let mut last = StatusCode::OK;
    for i in 0..6 {
        let body = json!({ "email": format!("p{i}@home.in") });
        last = w
            .public(Method::POST, "acme/plan-subscribers", Some(body))
            .await
            .0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    w.h.drop().await;
}

/// The Website portal draws the plans: it hears the whole list after a change and when it starts.
#[tokio::test]
async fn the_website_hears_the_plans() {
    let w = world_with(true).await;
    let outbox = w.h.records.coll("_outbox");
    let said = async |ev: Envelope| {
        outbox.delete_many(doc! {}).await.unwrap();
        w.h.send(ev).await;
        let row = outbox
            .find_one(doc! { "routingKey": crate::plans::PRICING })
            .await
            .unwrap();
        row.map(|r| serde_json::from_str::<Envelope>(r.get_str("body").unwrap()).unwrap())
    };
    let starts = |who: &str| Envelope::new(setup::SNAPSHOT_REQUEST, who, "", "", 0, json!({}));
    assert!(
        said(starts("website")).await.is_none(),
        "there are no plans"
    );
    let plan = json!({ "key": "gold", "name": "Gold", "price": 499, "billing": "monthly", "active": true });
    let (id, _) = w.seed("membership-plans", "owner@acme.com", plan).await;
    assert!(said(starts("crm")).await.is_none());
    let changed = Envelope::new(
        "admin.membership-plans.updated",
        "admin",
        ORG,
        "owner@acme.com",
        0,
        json!({ "id": id, "title": "Gold", "values": {}, "changed": [], "source": null }),
    );
    for ev in [starts("website"), changed] {
        let heard = said(ev).await.unwrap();
        assert_eq!(
            (
                heard.org_id.as_str(),
                &heard.data["org"],
                &heard.data["plans"][0]["name"]
            ),
            ("", &json!(ORG), &json!("Gold"))
        );
    }
    w.h.drop().await;
}
