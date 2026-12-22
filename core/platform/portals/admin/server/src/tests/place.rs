//! An admin limited to some places sees and changes only the people, waiting lists and documents of those places.

use super::*;

struct Places {
    w: World,
    pune: String,
    goa: String,
}

async fn places() -> Places {
    let w = world_with(true).await;
    let by = "owner@acme.com";
    for (email, role) in [("pune@acme.com", "member"), ("goa@acme.com", "member")] {
        w.h.send(member_event(ORG, email, role, &["admin"], 1))
            .await;
    }
    let site = |name: &str, city: &str| json!({ "name": name, "type": "store", "city": city, "active": true, "launchStatus": "coming-soon", "launchDate": "2090-01-01" });
    let (pune, _) = w.seed("locations", by, site("Pune store", "Pune")).await;
    let (goa, _) = w.seed("locations", by, site("Goa store", "Goa")).await;
    for (email, city) in [("pune@acme.com", "pune"), ("goa@acme.com", "Goa")] {
        let body = json!({ "values": { "name": email, "city": city } });
        let (s, v) = w
            .call(
                &w.owner,
                Method::PUT,
                &format!("/members/{email}/profile"),
                Some(body),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    Places { w, pune, goa }
}

impl Places {
    async fn limit(&self, who: &str, places: &[&str]) -> (StatusCode, Value) {
        let body = json!({ "places": places, "reason": "Works in Pune" });
        self.w
            .call(
                who,
                Method::PUT,
                "/members/admin@acme.com/places",
                Some(body),
            )
            .await
    }

    async fn emails(&self) -> Vec<String> {
        let (s, v) = self
            .w
            .call(&self.w.admin, Method::GET, "/members", None)
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["email"].as_str().unwrap().to_owned())
            .collect()
    }
}

#[tokio::test]
async fn only_an_owner_limits_an_admin_and_only_to_places_that_exist() {
    let p = places().await;
    let (s, _) = p.limit(&p.w.admin, &[&p.pune]).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "not even for oneself");
    let (s, _) = p.limit(&p.w.member, &[&p.pune]).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, e) = p.limit(&p.w.owner, &["nowhere"]).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    let body = json!({ "places": [p.pune], "reason": "x" });
    let (s, _) =
        p.w.call(
            &p.w.owner,
            Method::PUT,
            "/members/admin@acme.com/places",
            Some(body),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "a reason is needed");
    let body = json!({ "places": [p.pune], "reason": "Works in Pune" });
    let (s, e) =
        p.w.call(
            &p.w.owner,
            Method::PUT,
            "/members/member@acme.com/places",
            Some(body.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "only an admin: {e}");
    let (s, _) =
        p.w.call(
            &p.w.owner,
            Method::PUT,
            "/members/ghost@acme.com/places",
            Some(body),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (s, v) = p.limit(&p.w.owner, &[&p.pune]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["values"]["placeScope"], json!([p.pune]));
    let (_, again) = p.limit(&p.w.owner, &[&p.pune]).await;
    assert_eq!(again["version"], v["version"], "nothing changed");
    let (_, history) =
        p.w.call(
            &p.w.owner,
            Method::GET,
            "/members/admin@acme.com/history",
            None,
        )
        .await;
    assert_eq!(history["items"][0]["action"], "places");
    let said = p.w.h.told("admin.member-places.snapshot").await;
    assert_eq!(
        (&said[0]["email"], &said[0]["cities"]),
        (&json!("admin@acme.com"), &json!(["pune"]))
    );
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_limited_admin_reaches_only_the_people_of_their_places() {
    let p = places().await;
    assert_eq!(p.emails().await.len(), 5, "not limited yet");
    p.limit(&p.w.owner, &[&p.pune]).await;
    assert_eq!(p.emails().await, ["admin@acme.com", "pune@acme.com"]);
    let w = &p.w;
    let goa = "/members/goa@acme.com";
    for path in [
        goa.to_owned(),
        format!("{goa}/history"),
        format!("{goa}/activity"),
        format!("{goa}/health"),
        "/members/owner@acme.com".to_owned(),
    ] {
        let (s, _) = w.call(&w.admin, Method::GET, &path, None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}");
    }
    for path in [
        "/members/pune@acme.com",
        "/members/admin@acme.com/history",
        "/members/pune@acme.com/health",
    ] {
        let (s, v) = w.call(&w.admin, Method::GET, path, None).await;
        assert_eq!(s, StatusCode::OK, "{path}: {v}");
    }
    let (s, _) = w
        .call(
            &w.admin,
            Method::PUT,
            &format!("{goa}/profile"),
            Some(json!({ "values": { "bio": "x" } })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .call(
            &w.admin,
            Method::PUT,
            &format!("{goa}/roles"),
            Some(json!({ "roles": [], "reason": "Test it" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .call(
            &w.admin,
            Method::POST,
            &format!("{goa}/health"),
            Some(json!({ "points": -5, "reason": "Late" })),
        )
        .await;
    assert!(
        s == StatusCode::FORBIDDEN || s == StatusCode::NOT_FOUND,
        "{s}"
    );
    let ask = |email: &str| json!({ "action": "suspend", "email": email, "reason": "On leave" });
    let (s, _) = w
        .call(
            &w.admin,
            Method::POST,
            "/member-changes",
            Some(ask("goa@acme.com")),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w
        .call(
            &w.admin,
            Method::POST,
            "/member-changes",
            Some(ask("pune@acme.com")),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let (s, _) = w.call(&w.admin, Method::POST, "/member-changes", Some(json!({ "action": "invite", "email": "new@acme.com", "role": "member", "portals": ["crm"], "reason": "Joins" }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "nobody is invited into no place");
    let (s, _) = w.call(&w.admin, Method::GET, "/member-stats", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "the whole organization");
    let (s, _) = w.call(&w.admin, Method::GET, "/live-figures", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .call(&w.admin, Method::GET, "/live-figures?city=Goa", None)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w
        .call(&w.admin, Method::GET, "/live-figures?city=PUNE", None)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");

    // The owner sees everybody, and lifting the limit gives the admin everybody back.
    let (s, all) = w.call(&w.owner, Method::GET, "/members", None).await;
    assert!(s == StatusCode::OK && all["items"].as_array().unwrap().len() == 5);
    let (s, _) = p.limit(&p.w.owner, &[]).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(p.emails().await.len(), 5);
    let (s, _) = w.call(&w.admin, Method::GET, "/member-stats", None).await;
    assert_eq!(s, StatusCode::OK);
    p.w.h.drop().await;
}

#[tokio::test]
async fn a_limited_admin_reads_the_waiting_lists_and_documents_of_their_places_only() {
    let p = places().await;
    let w = &p.w;
    for (place, email) in [(&p.pune, "a@rao.test"), (&p.goa, "b@rao.test")] {
        let ip = format!("203.0.113.{}", email.len() + place.len() % 200);
        let headers = [("x-real-ip", ip.as_str())];
        let body = json!({ "email": email, "place": place });
        let (s, v) =
            w.h.call_with(
                Method::POST,
                "/api/p/acme/waitlist",
                Some(body),
                None,
                &headers,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    let (_, v) = w.call(&w.admin, Method::GET, "/waitlist", None).await;
    assert_eq!(v["places"].as_array().unwrap().len(), 2);
    p.limit(&w.owner, &[&p.pune]).await;
    let (_, v) = w.call(&w.admin, Method::GET, "/waitlist", None).await;
    let seen: Vec<&Value> = v["places"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| &l["id"])
        .collect();
    assert_eq!(seen, [&json!(p.pune)]);
    let (s, v) = w
        .call(
            &w.admin,
            Method::GET,
            &format!("/waitlist/people?place={}", p.pune),
            None,
        )
        .await;
    assert!(
        s == StatusCode::OK && v["items"][0]["email"] == "a@rao.test",
        "{v}"
    );
    for (method, path, body) in [
        (
            Method::GET,
            format!("/waitlist/people?place={}", p.goa),
            None,
        ),
        (
            Method::POST,
            "/waitlist/launch".to_owned(),
            Some(json!({ "place": p.goa, "subject": "Open", "text": "Come" })),
        ),
        (
            Method::POST,
            "/waitlist/remove".to_owned(),
            Some(json!({ "place": p.goa, "email": "b@rao.test" })),
        ),
        (Method::GET, "/waitlist/people?city=goa".to_owned(), None),
    ] {
        let (s, _) = w.call(&w.admin, method, &path, body).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
    }

    // Documents: only the people of their places.
    let ask = json!({ "people": ["pune@acme.com", "goa@acme.com"], "kinds": ["passport"], "note": "", "dueOn": "" });
    let (s, _) = w
        .call(&w.admin, Method::POST, "/identity/ask", Some(ask.clone()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{s}");
    let ask =
        json!({ "people": ["pune@acme.com"], "kinds": ["passport"], "note": "", "dueOn": "" });
    let (s, v) = w
        .call(&w.admin, Method::POST, "/identity/ask", Some(ask))
        .await;
    assert!(
        s == StatusCode::OK || s == StatusCode::UNPROCESSABLE_ENTITY,
        "{s}: {v}"
    );
    p.w.h.drop().await;
}

#[tokio::test]
async fn an_ai_app_limits_an_admin_with_the_owners_say() {
    let p = places().await;
    let mut mcp = p.w.h.mcp_as(ORG, "owner@acme.com", true).await;
    let args = json!({ "email": "admin@acme.com", "places": [p.goa], "reason": "Moves to Goa" });
    assert_eq!(
        mcp.call("set_member_places", args).await.unwrap()["places"],
        json!([p.goa])
    );
    let mut admin = p.w.h.mcp_as(ORG, "admin@acme.com", true).await;
    let args = json!({ "email": "admin@acme.com", "places": [], "reason": "Lift it" });
    assert!(
        admin.call("set_member_places", args).await.is_err(),
        "an admin does not lift their own limit"
    );
    let seen = admin.call("list_members", json!({})).await.unwrap();
    assert_eq!(seen["items"].as_array().unwrap().len(), 2, "{seen}");
    p.w.h.drop().await;
}
