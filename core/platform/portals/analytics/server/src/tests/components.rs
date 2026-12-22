//! The parts of a screen: seen, for how long, and used.

use super::pictures::PNG;
use super::*;

fn seen(id: &str, session: &str, part: &str, screen: &str, ms: i64, at: (f64, f64)) -> Value {
    json!({ "eventName": "component_view", "clientEventId": id, "sessionId": session, "occurredAt": ago(20), "platform": "web",
        "screenName": screen, "elementId": part, "properties": { "exposure_ms": ms, "box_x": at.0, "box_y": at.1, "box_w": 40, "box_h": 10, "page_w": 1000, "page_h": 3000 } })
}

#[tokio::test]
async fn the_parts_of_a_screen_are_counted_by_what_was_seen_and_used() {
    let w = world().await;
    let (_, key) = w.source(json!({})).await;
    let mut events = vec![];
    // 25 visits saw the banner for 2 seconds and one clicked it; the footer link was seen by 25 and used by nobody.
    for i in 0..25 {
        let s = format!("s{i}");
        events.push(json!({ "eventName": "screen_view", "clientEventId": format!("v{i}"), "sessionId": s, "occurredAt": ago(30), "platform": "web", "screenName": "/shop" }));
        events.push(seen(
            &format!("b{i}"),
            &s,
            "banner",
            "/shop",
            2000,
            (10.0, 5.0),
        ));
        events.push(seen(
            &format!("f{i}"),
            &s,
            "footer-link",
            "/shop",
            600,
            (10.0, 95.0),
        ));
    }
    events.push(json!({ "eventName": "element_click", "clientEventId": "k1", "sessionId": "s0", "occurredAt": ago(19), "platform": "web", "screenName": "/shop", "elementId": "banner" }));
    // Another screen, another platform and a part with no place.
    events.push(seen("o1", "s0", "cart-total", "/cart", 900, (0.0, 0.0)));
    let mut phone = seen("p1", "s0", "banner", "/shop", 500, (10.0, 5.0));
    phone["platform"] = json!("ios");
    events.push(phone);
    let mut nowhere = seen("n1", "s0", "newsletter", "/shop", 800, (0.0, 0.0));
    nowhere["properties"] = json!({ "exposure_ms": 800 });
    events.push(nowhere);
    for chunk in events.chunks(50) {
        let (s, took) = w
            .ingest(
                Some(&key),
                None,
                json!({ "deviceId": "d1", "events": chunk }),
            )
            .await;
        assert_eq!(s, StatusCode::ACCEPTED, "{took}");
    }

    let (s, c) = w
        .call(
            &w.member,
            Method::GET,
            "/analytics/components?days=7&platform=web",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    // The screen with most views of its parts comes first.
    assert_eq!(c["screens"], json!(["/shop", "/cart"]));
    assert_eq!(
        (&c["screen"], &c["pageViews"], &c["pageRatio"]),
        (&json!("/shop"), &json!(25), &json!(3.0))
    );
    let part = |c: &Value, name: &str| {
        c["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .cloned()
            .unwrap_or(Value::Null)
    };
    let banner = part(&c, "banner");
    assert_eq!(
        (&banner["views"], &banner["clicks"], &banner["clickRate"]),
        (&json!(25), &json!(1), &json!(4.0))
    );
    assert_eq!(
        (
            &banner["averageExposureMs"],
            &banner["seenShare"],
            &banner["ignored"]
        ),
        (&json!(2000), &json!(100.0), &json!(false))
    );
    assert_eq!(
        banner["box"],
        json!({ "x": 10.0, "y": 5.0, "w": 40.0, "h": 10.0 })
    );
    // Seen and never used; one with no place has none; each only on the platform asked for.
    let footer = part(&c, "footer-link");
    assert_eq!(
        (
            &footer["clicks"],
            &footer["ignored"],
            &footer["averageExposureMs"]
        ),
        (&json!(0), &json!(true), &json!(600))
    );
    let loose = part(&c, "newsletter");
    assert_eq!(
        (&loose["box"], &loose["ignored"]),
        (&Value::Null, &json!(false))
    );

    let (_, all) = w.get("/analytics/components?days=7&screen=/shop").await;
    assert_eq!(part(&all, "banner")["views"], 26);
    let (_, phone) = w
        .get("/analytics/components?days=7&screen=/shop&platform=ios")
        .await;
    assert_eq!(phone["parts"].as_array().unwrap().len(), 1);
    // A screen with no parts seen, and the picture kept for a screen with parts.
    let (_, none) = w.get("/analytics/components?days=7&screen=/nowhere").await;
    assert_eq!(
        (&none["parts"], &none["picture"]),
        (&json!([]), &Value::Null)
    );
    let file = w.upload("shop.png", PNG).await;
    assert_eq!(
        w.picture("/cart", "any", &file).await.0,
        StatusCode::CREATED
    );
    let (_, cart) = w.get("/analytics/components?days=7&screen=/cart").await;
    assert_eq!(cart["picture"]["id"], json!(file));
    assert_eq!(part(&cart, "cart-total")["views"], 1);
    assert_eq!(
        w.get("/analytics/components?days=7&platform=fax").await.0,
        StatusCode::BAD_REQUEST
    );

    // Another organization sees none of it, and not a member of Analytics at all.
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "eve@other.com",
        "owner",
        &["analytics"],
        1,
    ))
    .await;
    let eve = sso("eve@other.com", false);
    let (_, none) =
        w.h.call(
            Method::GET,
            "/api/o/other/analytics/components?days=7&screen=/shop",
            None,
            Some(&eve),
        )
        .await;
    assert_eq!((&none["parts"], &none["screens"]), (&json!([]), &json!([])));
    assert_eq!(
        w.call(&eve, Method::GET, "/analytics/components?days=7", None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    let mut mcp = w.h.mcp().await;
    let out = mcp
        .call(
            "get_component_heatmap",
            json!({ "org": ORG, "period": { "days": 7, "platform": "web" }, "screen": "/shop" }),
        )
        .await
        .unwrap();
    assert_eq!(part(&out, "footer-link")["ignored"], true);
    w.h.drop().await;
}
