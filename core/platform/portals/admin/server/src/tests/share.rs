//! The card of a shared link: a plan, a place that is not open yet, a badge; what is hidden has none.

use super::*;

impl World {
    async fn page_of(&self, path: &str) -> (StatusCode, String) {
        let res = self
            .h
            .raw(
                Method::GET,
                &format!("/api/p/acme/share/{path}"),
                axum::body::Body::empty(),
                None,
                None,
            )
            .await;
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, String::from_utf8(bytes.to_vec()).unwrap())
    }
}

#[tokio::test]
async fn a_link_to_a_plan_a_waiting_place_or_a_badge_has_a_card() {
    let w = world().await;
    let gold = json!({ "name": "Gold <b>", "key": "gold", "billing": "monthly", "tagline": "For <i>busy</i> teams", "priceLabel": "99 a month", "active": true });
    w.seed("membership-plans", "owner@acme.com", gold).await;
    let hidden =
        json!({ "name": "Secret", "key": "secret", "billing": "monthly", "active": false });
    w.seed("membership-plans", "owner@acme.com", hidden).await;
    let soon = json!({ "name": "Pune Camp", "type": "store", "city": "Pune", "active": true, "launchStatus": "coming-soon" });
    let soon = w.seed("locations", "owner@acme.com", soon).await.0;
    let open = json!({ "name": "Pune One", "type": "store", "city": "Pune", "active": true, "launchStatus": "live" });
    let open = w.seed("locations", "owner@acme.com", open).await.0;
    let noted = json!({ "name": "Goa Hub", "type": "store", "city": "Goa", "active": true, "launchStatus": "planned", "launchNote": "Opening <b>next</b>   spring" });
    let noted = w.seed("locations", "owner@acme.com", noted).await.0;
    let star = w
        .seed(
            "badges",
            "owner@acme.com",
            json!({ "title": "Star", "description": "For a great quarter", "condition": "manual" }),
        )
        .await
        .0;
    let old = w
        .seed(
            "badges",
            "owner@acme.com",
            json!({ "title": "Old", "condition": "manual", "active": false }),
        )
        .await
        .0;

    let get = |path: String| {
        let w = &w;
        async move {
            w.public(Method::GET, &format!("acme/share/{path}"), None)
                .await
        }
    };
    let (s, v) = get("plan/gold".into()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["title"], &v["description"], &v["siteName"]),
        (
            &json!("Gold"),
            &json!("For busy teams. 99 a month"),
            &json!("Acme")
        )
    );
    assert!(v["url"].as_str().unwrap().ends_with("/o/acme/plans"));
    assert!(
        v["canonical"]
            .as_str()
            .unwrap()
            .ends_with("/api/p/acme/share/plan/gold/page")
    );
    assert_eq!(v["image"], Value::Null);

    let (_, v) = get(format!("place/{soon}")).await;
    assert_eq!(v["title"], "Pune Camp");
    assert!(
        v["description"]
            .as_str()
            .unwrap()
            .contains("is coming soon")
    );
    assert!(v["url"].as_str().unwrap().ends_with("/waitlist/acme"));
    let (_, v) = get(format!("place/{noted}")).await;
    assert_eq!(v["description"], "Opening next spring");
    let (_, v) = get(format!("badge/{star}")).await;
    assert_eq!(
        (&v["title"], &v["description"]),
        (&json!("Star"), &json!("For a great quarter"))
    );

    for path in [
        "plan/secret".to_owned(),
        "plan/nothing".to_owned(),
        format!("place/{open}"),
        "place/nothing".to_owned(),
        format!("badge/{old}"),
        "badge/nothing".to_owned(),
        "member/asha".to_owned(),
    ] {
        let (s, _) = get(path.clone()).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}");
    }
    let (s, _) = w.public(Method::GET, "nowhere/share/plan/gold", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "an unknown organization");
    w.h.drop().await;
}

#[tokio::test]
async fn a_crawler_reads_the_tags_and_a_person_is_sent_on() {
    let w = world().await;
    let plan = json!({ "name": "Gold \"best\"", "key": "gold", "billing": "monthly", "tagline": "A & B", "active": true });
    w.seed("membership-plans", "owner@acme.com", plan).await;
    let (s, page) = w.page_of("plan/gold/page").await;
    assert_eq!(s, StatusCode::OK);
    assert!(
        page.contains("<meta property=\"og:title\" content=\"Gold &quot;best&quot;\">"),
        "{page}"
    );
    assert!(page.contains("<meta property=\"og:description\" content=\"A &amp; B\">"));
    assert!(page.contains("<meta http-equiv=\"refresh\" content=\"0; url="));
    assert!(page.contains("og:site_name\" content=\"Acme\""));
    assert!(!page.contains("og:image"), "no logo, no picture");

    // A link to nothing is the organization's own card, so it never looks broken.
    let (s, page) = w.page_of("plan/nothing/page").await;
    assert_eq!(s, StatusCode::OK);
    assert!(page.contains("<title>Acme</title>"), "{page}");
    let (s, _) = w.page_of("plan/gold/page").await;
    assert_eq!(s, StatusCode::OK);
    let res =
        w.h.raw(
            Method::GET,
            "/api/p/nowhere/share/plan/gold/page",
            axum::body::Body::empty(),
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    w.h.drop().await;
}
