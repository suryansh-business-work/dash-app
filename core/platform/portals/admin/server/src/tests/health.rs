//! The points of an account: given, corrected, taken back and lifted by an appeal.

use super::*;

const PATH: &str = "/members/member@acme.com/health";

impl World {
    async fn points(&self, who: &str, points: i64, reason: &str) -> (StatusCode, Value) {
        let body = json!({ "points": points, "reason": reason });
        self.call(who, Method::POST, PATH, Some(body)).await
    }
}

fn appeal(number: &str, status: &str, email: &str, message: &str) -> Envelope {
    let values = json!({ "appealNo": number, "status": status, "appellantEmail": email, "subject": "Points",
        "message": message, "decidedBy": "legal@acme.com", "decisionNote": "Fair enough" });
    let data = json!({ "id": number, "title": "Points", "values": values });
    Envelope::new(
        "legal.appeals.updated",
        "legal",
        ORG,
        "legal@acme.com",
        0,
        data,
    )
}

#[tokio::test]
async fn points_are_given_with_a_reason_and_never_to_oneself() {
    let w = world().await;
    let (s, v) = w.call(&w.member, Method::GET, PATH, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((&v["score"], &v["band"]), (&json!(100), &json!("good")));

    assert_eq!(
        w.points(&w.member, 5, "Because").await.0,
        StatusCode::FORBIDDEN
    );
    let (s, v) = w.points(&w.owner, 0, "").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        v["fields"]["points"].is_string() && v["fields"]["reason"].is_string(),
        "{v}"
    );
    assert_eq!(
        w.points(&w.owner, -101, "Too much").await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let own = json!({ "points": 5, "reason": "I am good" });
    let (s, _) = w
        .call(
            &w.admin,
            Method::POST,
            "/members/admin@acme.com/health",
            Some(own),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let nobody = json!({ "points": 5, "reason": "Who is it" });
    let (s, _) = w
        .call(
            &w.admin,
            Method::POST,
            "/members/no@acme.com/health",
            Some(nobody),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (s, v) = w.points(&w.owner, -35, "Missed three shifts").await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(
        (&v["score"], &v["band"], &v["sum"]),
        (&json!(65), &json!("fair"), &json!(-35))
    );
    assert_eq!(v["items"][0]["by"], "owner@acme.com");
    let (_, v) = w.points(&w.admin, -90, "Broke the rules again").await;
    assert_eq!(
        (&v["score"], &v["band"]),
        (&json!(0), &json!("low")),
        "never below 0"
    );
    let (s, _) = w
        .call(
            &w.member,
            Method::GET,
            "/members/owner@acme.com/health",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "their own only");

    // Another organization sees nothing of it.
    w.h.send(org_event("globex", 1, "Globex")).await;
    for who in ["owner@acme.com", "member@acme.com"] {
        w.h.send(member_event("globex", who, "owner", &["admin"], 1))
            .await;
    }
    let path = "/api/o/globex/admin/members/member@acme.com/health";
    let (s, other) = w.h.call(Method::GET, path, None, Some(&w.owner)).await;
    assert_eq!((s, &other["score"]), (StatusCode::OK, &json!(100)));
    w.h.drop().await;
}

#[tokio::test]
async fn a_correction_keeps_what_it_was_and_what_is_taken_back_stays() {
    let w = world().await;
    let (_, v) = w.points(&w.owner, -20, "Late again").await;
    let id = v["items"][0]["id"].as_str().unwrap().to_owned();
    let one = format!("{PATH}/{id}");
    let fix = |points: i64| Some(json!({ "points": points, "reason": "Late once" }));
    let (s, v) = w.call(&w.admin, Method::PUT, &one, fix(-10)).await;
    assert_eq!((s, &v["score"]), (StatusCode::OK, &json!(90)), "{v}");
    let was = &v["items"][0]["was"][0];
    assert_eq!(
        (&was["points"], &was["by"]),
        (&json!(-20), &json!("admin@acme.com"))
    );
    let (s, _) = w.call(&w.admin, Method::PUT, &one, fix(-10)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "nothing changed");
    let (s, _) = w
        .call(&w.admin, Method::PUT, &format!("{PATH}/nope"), fix(-5))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let mut mcp = w.h.mcp().await;
    let args =
        json!({ "org": ORG, "email": "member@acme.com", "id": id, "reason": "Wrong person" });
    let e = mcp
        .call("remove_member_points", args.clone())
        .await
        .unwrap_err();
    assert!(e.contains("confirm"), "{e}");
    let mut sure = args;
    sure["confirm"] = json!(true);
    let v = mcp.call("remove_member_points", sure).await.unwrap();
    assert_eq!(v["score"], 100);
    assert_eq!(v["items"][0]["removed"]["reason"], "Wrong person");
    let (s, _) = w.call(&w.owner, Method::PUT, &one, fix(-5)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let body = Some(json!({ "reason": "Once more" }));
    let (s, _) = w
        .call(&w.owner, Method::POST, &format!("{one}/remove"), body)
        .await;
    assert_eq!(s, StatusCode::CONFLICT);

    let args = json!({ "org": ORG, "email": "member@acme.com", "points": -5, "reason": "Left the door open" });
    let v = mcp.call("change_member_points", args).await.unwrap();
    assert_eq!(v["score"], 95);
    let id = &v["items"][0]["id"];
    let args = json!({ "org": ORG, "email": "member@acme.com", "points": -6, "id": id, "reason": "Left two doors open" });
    assert_eq!(
        mcp.call("change_member_points", args).await.unwrap()["score"],
        94
    );
    let args = json!({ "org": ORG, "email": "member@acme.com" });
    assert_eq!(
        mcp.call("get_member_health", args).await.unwrap()["score"],
        94
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_accepted_appeal_lifts_the_points() {
    let w = world().await;
    w.points(&w.owner, -30, "Complaint").await;
    let (_, v) = w.points(&w.owner, -10, "Late").await;
    let number = v["items"][1]["number"].as_str().unwrap().to_owned();
    let quoted = format!("About {}: it was not me", number.to_lowercase());
    let now = async || w.call(&w.member, Method::GET, PATH, None).await.1;

    w.h.send(appeal("APL-1", "pending", "other@acme.com", &quoted))
        .await;
    w.h.send(appeal("APL-1", "pending", "member@acme.com", "No number"))
        .await;
    assert!(now().await["items"][1]["appeal"].is_null());
    w.h.send(appeal("APL-2", "pending", "member@acme.com", &quoted))
        .await;
    let v = now().await;
    assert_eq!(
        (&v["items"][1]["appeal"]["status"], &v["score"]),
        (&json!("pending"), &json!(60))
    );
    w.h.send(appeal("APL-2", "accepted", "member@acme.com", &quoted))
        .await;
    w.h.send(appeal("APL-2", "pending", "member@acme.com", &quoted))
        .await;
    let v = now().await;
    assert_eq!(
        (&v["items"][1]["appeal"]["status"], &v["score"]),
        (&json!("accepted"), &json!(90))
    );
    assert_eq!(v["items"][1]["removed"]["by"], "legal@acme.com");
    assert!(v["items"][0]["appeal"].is_null(), "the other one stays");
    w.h.drop().await;
}
