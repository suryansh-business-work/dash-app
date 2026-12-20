//! Waiting for a place to open: the public form, the counts, and the one email when it does.

use super::*;

impl World {
    async fn waits(&self, body: Value) -> (StatusCode, Value) {
        // Another address for each body, as one may send only a few a minute.
        let ip = body.to_string().bytes().map(u32::from).sum::<u32>() % 250;
        let headers = [("x-real-ip", format!("203.0.113.{ip}"))];
        let headers = headers.each_ref().map(|(k, v)| (*k, v.as_str()));
        let path = "/api/p/acme/waitlist";
        self.h
            .call_with(Method::POST, path, Some(body), None, &headers)
            .await
    }

    async fn counts(&self) -> Value {
        let (s, v) = self.call(&self.owner, Method::GET, "/waitlist", None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    async fn launches(&self, who: &str, change: Value) -> (StatusCode, Value) {
        let mut all =
            json!({ "subject": "{{city}} is open", "text": "Hello {{name}},\n\ncome & see." });
        all.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        self.call(who, Method::POST, "/waitlist/launch", Some(all))
            .await
    }

    async fn site(&self, name: &str, status: &str) -> String {
        let place = json!({ "name": name, "type": "store", "city": "Pune", "active": true, "launchStatus": status, "launchDate": "2090-01-01", "launchTarget": 10 });
        self.seed("locations", "owner@acme.com", place).await.0
    }
}

#[tokio::test]
async fn people_wait_for_a_place_or_a_city() {
    let w = world().await;
    let id = w.site("Pune Camp", "coming-soon").await;
    w.site("Pune One", "live").await;
    w.site("Pune Two", "planned").await;
    let (s, page) = w.public(Method::GET, "acme/waitlist", None).await;
    assert_eq!(
        (s, &page["org"]),
        (StatusCode::OK, &json!("Acme")),
        "{page}"
    );
    let places = page["places"].as_array().unwrap();
    assert_eq!(places.len(), 2, "not those open already");
    let dates: Vec<_> = places.iter().map(|p| p["date"].clone()).collect();
    assert_eq!(
        dates,
        [json!("2090-01-01"), Value::Null],
        "a planned place promises no day"
    );

    for (body, field) in [
        (json!({ "email": "no", "city": "Goa" }), "email"),
        (json!({ "email": "a@b.test" }), "city"),
        (json!({ "email": "a@b.test", "place": "nowhere" }), "place"),
        (
            json!({ "email": "a@b.test", "city": "Goa", "name": "x".repeat(121) }),
            "name",
        ),
    ] {
        let (s, v) = w.waits(body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let ok = (StatusCode::OK, json!({ "ok": true }));
    for body in [
        json!({ "email": "Gita@rao.test", "name": "Gita", "place": id }),
        json!({ "email": "gita@rao.test", "place": id }),
        json!({ "email": "gita@rao.test", "city": " new  DELHI" }),
        json!({ "email": "robot@rao.test", "city": "Goa", "website": "x" }),
    ] {
        assert_eq!(w.waits(body).await, ok);
    }
    let v = w.counts().await;
    assert!(v["page"].as_str().unwrap().ends_with("/waitlist/acme"));
    let places = v["places"].as_array().unwrap();
    let camp = places.iter().find(|p| p["id"] == json!(id)).unwrap();
    assert_eq!(
        (&camp["people"]["waiting"], &camp["target"]),
        (&json!(1), &json!(10)),
        "once each"
    );
    assert_eq!(places.len(), 2);
    assert_eq!(v["cities"][0]["key"], "new delhi");
    assert_eq!(v["cities"].as_array().unwrap().len(), 1, "no robots");

    let path = "/waitlist/people?city=New Delhi&q=GITA".replace(' ', "%20");
    let (_, people) = w.call(&w.owner, Method::GET, &path, None).await;
    assert_eq!(people["items"][0]["email"], "gita@rao.test");
    let off = json!({ "city": "new delhi", "email": "gita@rao.test" });
    let path = "/waitlist/remove";
    let (s, _) = w
        .call(&w.owner, Method::POST, path, Some(off.clone()))
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = w.call(&w.owner, Method::POST, path, Some(off)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w.public(Method::GET, "nowhere/waitlist", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    for _ in 0..5 {
        w.waits(json!({ "email": "often@rao.test" })).await;
    }
    let (s, _) = w.waits(json!({ "email": "often@rao.test" })).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn each_gets_one_email_when_it_opens() {
    let w = world_with(true).await;
    let id = w.site("Pune Camp", "coming-soon").await;
    for (email, name) in [("gita@rao.test", "Gita <b>"), ("ravi@rao.test", "")] {
        w.waits(json!({ "email": email, "name": name, "place": id }))
            .await;
    }
    for (change, field) in [
        (json!({}), "place"),
        (json!({ "place": id, "subject": " " }), "subject"),
        (json!({ "place": id, "text": "x".repeat(4001) }), "text"),
    ] {
        let (s, v) = w.launches(&w.admin, change).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let here = json!({ "place": id });
    let (s, v) = w.launches(&w.admin, here.clone()).await;
    assert_eq!(
        (s, &v),
        (StatusCode::OK, &json!({ "sent": 2, "left": 0 })),
        "{v}"
    );
    let (_, v) = w.launches(&w.admin, here).await;
    assert_eq!(v["sent"], 0, "nobody is told twice");
    let letters = w.h.told("admin.mails.created").await;
    assert_eq!(letters.len(), 2);
    let gita = letters
        .iter()
        .find(|l| l["email"] == "gita@rao.test")
        .unwrap();
    assert_eq!(
        (&gita["category"], &gita["subject"]),
        (&json!("marketing"), &json!("Pune is open"))
    );
    let body = gita["body"].as_str().unwrap();
    assert!(
        body.contains("Hello Gita &lt;b&gt;,") && body.contains("come &amp; see."),
        "{body}"
    );

    // Communications says how it went: one had unsubscribed.
    let rows =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>("_location_waitlist");
    for (email, status) in [("gita@rao.test", "sent"), ("ravi@rao.test", "skipped")] {
        let row = rows
            .find_one(mongodb::bson::doc! { "email": email })
            .await
            .unwrap()
            .unwrap();
        let source = format!("admin.mails:{}", row.get_str("letter").unwrap());
        let data = json!({ "id": "m1", "source": source, "values": { "status": status, "error": "Unsubscribed" } });
        let kind = "communications.messages.updated";
        w.h.send(Envelope::new(kind, "communications", ORG, "", 0, data))
            .await;
    }
    let v = w.counts().await;
    let people = &v["places"][0]["people"];
    assert_eq!(
        people,
        &json!({ "waiting": 0, "told": 1, "skipped": 1, "failed": 0 })
    );
}

#[tokio::test]
async fn only_managers_of_the_organization_see_who_waits() {
    let w = world().await;
    w.waits(json!({ "email": "gita@rao.test", "city": "Goa" }))
        .await;
    for (method, path) in [
        (Method::GET, "/waitlist"),
        (Method::GET, "/waitlist/people?city=goa"),
        (Method::POST, "/waitlist/launch"),
        (Method::POST, "/waitlist/remove"),
    ] {
        let body = (method == Method::POST).then(|| json!({ "city": "goa" }));
        let (s, _) = w.call(&w.member, method, path, body).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
    }
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "boss@other.test",
        "owner",
        &["admin"],
        1,
    ))
    .await;
    let boss = sso("boss@other.test", false);
    let path = "/api/o/other/admin/waitlist";
    let (_, v) = w.h.call(Method::GET, path, None, Some(&boss)).await;
    assert_eq!(v["cities"], json!([]));
    // Without the bus nothing is marked as told.
    let (s, _) = w.launches(&w.owner, json!({ "city": "Goa" })).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(w.counts().await["cities"][0]["people"]["waiting"], 1);
}

#[tokio::test]
async fn an_ai_app_counts_and_launches_with_a_yes() {
    let w = world_with(true).await;
    w.waits(json!({ "email": "gita@rao.test", "city": "Goa" }))
        .await;
    let mut admin = w.h.mcp_as(ORG, "admin@acme.com", true).await;
    let v = admin
        .call("get_location_waitlist", json!({}))
        .await
        .unwrap();
    assert!(v["cities"][0]["people"]["waiting"] == 1 && !v.to_string().contains("gita"));
    let mut go =
        json!({ "city": "Goa", "subject": "Open", "text": "Come", "reason": "Opened today" });
    assert!(admin.call("send_launch_message", go.clone()).await.is_err());
    go["confirm"] = json!(true);
    let v = admin.call("send_launch_message", go).await.unwrap();
    assert_eq!(v["sent"], 1);
}

#[tokio::test]
async fn nobody_sends_a_link_through_the_list() {
    let w = world().await;
    for (key, text) in [
        ("name", "See https://evil.test"),
        ("name", "a@b"),
        ("city", "evil.test/goa"),
    ] {
        let mut body = json!({ "email": "gita@rao.test", "name": "Gita", "city": "Goa" });
        body[key] = json!(text);
        let (s, v) = w.waits(body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{text}");
        assert!(v["fields"][key].is_string(), "{v}");
    }
    w.waits(json!({ "email": "ali@rao.test", "name": "Md.Ali evil.test", "city": "St.Goa" }))
        .await;
    let (_, v) = w
        .call(
            &w.owner,
            Method::GET,
            "/waitlist/people?city=st.%20goa",
            None,
        )
        .await;
    assert_eq!(v["items"][0]["name"], "Md. Ali evil. test");
}
