//! Where people click and scroll, who they are, the Google tag of a website, and alerts told in Slack.

use super::*;

fn click(id: &str, session: &str, (x, y): (f64, f64), more: Value) -> Value {
    let mut e = json!({ "eventName": "element_click", "clientEventId": id, "sessionId": session, "occurredAt": ago(20),
        "platform": "web", "screenName": "/shop", "elementName": "Buy", "properties": { "click_x": x, "click_y": y } });
    for (k, v) in more.as_object().unwrap() {
        e[k] = v.clone();
    }
    e
}

impl World {
    pub(super) async fn source(&self, values: Value) -> (String, String) {
        let mut all = json!({ "name": "Shop", "kind": "website", "status": "active" });
        for (k, v) in values.as_object().unwrap() {
            all[k] = v.clone();
        }
        let id = self.seed("sources", all).await;
        let key = self.key_for(&id).await;
        (id, key)
    }

    async fn site(&self, key: &str, origin: &str) -> (StatusCode, Value) {
        let req = Request::get("/api/analytics/site")
            .header(KEY_HEADER, key)
            .header("origin", origin)
            .body(Body::empty())
            .unwrap();
        let res = self.h.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }
}

#[tokio::test]
async fn a_heatmap_shows_where_a_screen_is_clicked_and_how_far_it_is_read() {
    let w = world().await;
    let (_, key) = w.source(json!({})).await;
    let left = |id: &str, session: &str, depth: i64| {
        json!({ "eventName": "app_background", "clientEventId": id, "sessionId": session, "occurredAt": ago(10),
            "platform": "web", "screenName": "/shop", "properties": { "scroll_depth": depth } })
    };
    let body = json!({ "deviceId": "d1", "events": [
        { "eventName": "screen_view", "clientEventId": "v1", "sessionId": "s1", "occurredAt": ago(30), "platform": "web", "screenName": "/shop" },
        click("c1", "s1", (5.0, 2.0), json!({})),
        click("c2", "s1", (8.5, 4.9), json!({})),
        click("c3", "s1", (100.0, 100.0), json!({ "elementName": "Terms" })),
        // No place, a place off the page, and another screen: not on this heatmap.
        click("c4", "s1", (1.0, 1.0), json!({ "properties": {} })),
        click("c5", "s1", (140.0, 1.0), json!({})),
        click("c6", "s1", (1.0, 1.0), json!({ "screenName": "/cart" })),
        click("c7", "s1", (55.0, 50.0), json!({ "platform": "ios", "appVersion": "2.0" })),
        left("l1", "s1", 40),
        left("l2", "s1", 60),
        left("l3", "s2", 100),
        { "eventName": "screen_view", "clientEventId": "v2", "sessionId": "s3", "occurredAt": ago(9), "platform": "web",
            "screenName": "/cart", "previousScreen": "/shop", "properties": { "scroll_depth": 20 } },
    ] });
    let (s, took) = w.ingest(Some(&key), None, body).await;
    assert_eq!(
        (s, &took["accepted"]),
        (StatusCode::ACCEPTED, &json!(12)),
        "{took}"
    );

    let path = "/analytics/heatmap?days=7";
    // Members look at it too, and the screen seen most comes first.
    let (s, h) = w
        .call(
            &w.member,
            Method::GET,
            &format!("{path}&platform=web"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{h}");
    assert_eq!(h["screens"], json!(["/cart", "/shop"]));
    assert_eq!(h["screen"], "/cart");
    let shop = format!("{path}&platform=web&screen=/shop");
    let (_, h) = w.get(&shop).await;
    assert_eq!(h["heat"]["clicks"], 3);
    let cell = |row: i64, column: i64, clicks: i64, share: f64, element: &str| json!({ "row": row, "column": column, "clicks": clicks, "share": share, "element": element });
    assert_eq!(
        h["heat"]["cells"],
        json!([cell(0, 0, 2, 66.7, "Buy"), cell(19, 9, 1, 33.3, "Terms")])
    );
    // The furthest of each visit: 60, 100 and 20.
    assert_eq!(
        (&h["heat"]["visits"], &h["heat"]["averageDepth"]),
        (&json!(3), &json!(60.0))
    );
    assert_eq!(
        h["heat"]["reach"][1],
        json!({ "depth": 20, "visits": 3, "share": 100.0 })
    );
    assert_eq!(
        h["heat"]["reach"][5],
        json!({ "depth": 60, "visits": 2, "share": 66.7 })
    );
    assert_eq!(h["compared"], Value::Null);

    let (_, h) = w.get(&format!("{shop}&by=platform&against=ios")).await;
    assert_eq!(
        h["compared"]["cells"],
        json!([cell(10, 5, 1, 100.0, "Buy")])
    );
    assert_eq!(
        h["difference"][0],
        json!({ "row": 10, "column": 5, "points": -100.0 })
    );
    let (_, h) = w
        .get(&format!("{path}&screen=/shop&by=version&against=2.0"))
        .await;
    assert_eq!(
        (&h["heat"]["clicks"], &h["compared"]["clicks"]),
        (&json!(4), &json!(1))
    );
    let (_, h) = w.get(&format!("{shop}&by=before")).await;
    assert_eq!(
        h["compared"],
        json!({ "clicks": 0, "cells": [], "visits": 0, "averageDepth": null, "reach": [] })
    );
    for wrong in ["by=version", "by=weather&against=x"] {
        let (s, _) = w.get(&format!("{shop}&{wrong}")).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{wrong}");
    }

    // Another organization has nothing of it.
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
            &format!("/api/o/other{shop}"),
            None,
            Some(&eve),
        )
        .await;
    assert_eq!(
        (&none["screens"], &none["heat"]["clicks"]),
        (&json!([]), &json!(0))
    );
    assert_eq!(
        w.call(&eve, Method::GET, &shop, None).await.0,
        StatusCode::FORBIDDEN
    );

    let mut mcp = w.h.mcp().await;
    let ask = json!({ "org": ORG, "period": { "days": 7, "platform": "web" }, "screen": "/shop", "compare_by": "platform", "against": "ios" });
    let out = mcp.call("get_heatmap", ask).await.unwrap();
    assert_eq!(out["compared"]["clicks"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn people_are_found_by_name_email_and_phone_once_names_are_kept() {
    let w = world().await;
    let (_, key) = w.source(json!({})).await;
    let batch = |id: &str, user: &str, person: Value| {
        json!({ "deviceId": id, "userId": user, "person": person, "events": [
            { "eventName": "screen_view", "clientEventId": id, "sessionId": id, "occurredAt": ago(5), "platform": "web", "screenName": "Home" }] })
    };
    let asha =
        json!({ "name": "Asha Rao", "email": "Asha@Example.com", "phone": "+49 (30) 123-456" });
    let found = async |q: &str| {
        let (s, v) = w.get(&format!("/analytics/users?days=7&q={q}")).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["users"].clone()
    };
    // From the start nothing of it is kept.
    w.ingest(Some(&key), None, batch("e1", "u-1", asha.clone()))
        .await;
    assert_eq!(found("asha").await, json!([]));
    assert_eq!(found("u-1").await[0]["known"], Value::Null);

    w.save_settings(json!({ "keepNames": true })).await;
    let (s, bad) = w
        .ingest(Some(&key), None, batch("e9", "u-1", json!("Asha")))
        .await;
    assert_eq!(
        (s, &bad["fields"]["person"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("Must be an object")
        )
    );
    w.ingest(Some(&key), None, batch("e2", "u-1", asha)).await;
    // What is no address and no number is left out, and the rest stays.
    let half = json!({ "name": "Asha R. (Rao)", "email": "not one", "phone": "12" });
    w.ingest(Some(&key), None, batch("e3", "u-1", half)).await;
    w.ingest(
        Some(&key),
        None,
        batch("e4", "u-2", json!({ "name": "Ben" })),
    )
    .await;
    for q in [
        "asha%20r",
        "EXAMPLE.com",
        "u-1",
        "030%201",
        "4930123",
        "r.%20(rao)",
    ] {
        let list = found(q).await;
        // 030 is how it is dialled at home; the number is kept as +49 30.
        if q == "030%201" {
            assert_eq!(list, json!([]), "{q}");
            continue;
        }
        assert_eq!(list.as_array().unwrap().len(), 1, "{q}: {list}");
        assert_eq!(
            list[0]["known"],
            json!({ "name": "Asha R. (Rao)", "email": "asha@example.com", "phone": "+49 (30) 123-456" }),
            "{q}"
        );
    }
    assert_eq!(found(".*").await, json!([]), "typed text is no pattern");
    let (_, profile) = w.get("/analytics/users/u-1?days=7").await;
    assert_eq!(profile["known"]["email"], "asha@example.com");

    // Only who may look at single people searches them, and nobody of another organization.
    w.save_settings(json!({ "keepNames": true, "membersSeePeople": false }))
        .await;
    let path = "/analytics/users?days=7&q=asha";
    assert_eq!(
        w.call(&w.member, Method::GET, path, None).await.0,
        StatusCode::FORBIDDEN
    );
    let others = crate::known::find(&w.h.records.db, "other", "asha").await;
    assert!(others.unwrap().is_empty());

    // Somebody's name goes with their data, and everybody's once names are no longer kept.
    let (_, n) = w.get("/analytics/person-data?person=u-1").await;
    assert_eq!(n["named"], true);
    let gone = json!({ "person": "u-1", "reason": "They asked for it" });
    let path = "/analytics/person-data/delete";
    let (s, _) = w.call(&w.owner, Method::POST, path, Some(gone)).await;
    assert_eq!(s, StatusCode::OK);
    let db = &w.h.records.db;
    assert_eq!(crate::known::count(db, ORG, "u-1").await.unwrap(), 0);
    let year = store::now() + 400 * crate::period::DAY_MS;
    w.save_settings(json!({ "keepNames": true, "retentionDays": 365 }))
        .await;
    crate::settings::sweep(db, ORG, store::now()).await.unwrap();
    assert_eq!(crate::known::count(db, ORG, "u-2").await.unwrap(), 1);
    crate::settings::sweep(db, ORG, year).await.unwrap();
    assert_eq!(crate::known::count(db, ORG, "u-2").await.unwrap(), 0);
    w.ingest(
        Some(&key),
        None,
        batch("e5", "u-2", json!({ "name": "Ben" })),
    )
    .await;
    w.save_settings(json!({ "keepNames": false })).await;
    assert_eq!(found("ben").await, json!([]));
    crate::settings::sweep(db, ORG, store::now()).await.unwrap();
    assert_eq!(crate::known::count(db, ORG, "u-2").await.unwrap(), 0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_website_tells_its_tracker_which_google_tag_to_load() {
    let w = world().await;
    let (id, key) = w.source(json!({ "domain": "shop.test" })).await;
    let home = "https://shop.test";
    assert_eq!(
        w.site(&key, home).await,
        (StatusCode::OK, json!({ "googleTag": null }))
    );
    assert_eq!(w.site("pak_wrong", home).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        w.site(&key, "https://else.test").await.0,
        StatusCode::FORBIDDEN
    );
    let path = format!("/m/sources/{id}");
    let save = async |version: i64, more: Value| {
        let mut values =
            json!({ "name": "Shop", "kind": "website", "domain": "shop.test", "status": "active" });
        for (k, v) in more.as_object().unwrap() {
            values[k] = v.clone();
        }
        let body = json!({ "version": version, "values": values });
        w.call(&w.owner, Method::PUT, &path, Some(body)).await
    };
    for (wrong, field) in [
        (json!({ "googleTag": "UA-1234-1" }), "googleTag"),
        (json!({ "googleTagOn": true }), "googleTag"),
        (
            json!({ "googleTag": "G-AB12CD34", "googleTagOn": true, "kind": "ios" }),
            "googleTagOn",
        ),
    ] {
        let (s, e) = save(1, wrong).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
        assert!(e["fields"][field].is_string(), "{field}: {e}");
    }
    let (s, r) = save(
        1,
        json!({ "googleTag": " g-ab12cd34 ", "googleTagOn": false }),
    )
    .await;
    assert_eq!(
        (s, &r["values"]["googleTag"]),
        (StatusCode::OK, &json!("G-AB12CD34")),
        "{r}"
    );
    assert_eq!(
        w.site(&key, home).await.1["googleTag"],
        Value::Null,
        "switched off"
    );
    let on = json!({ "googleTag": "G-AB12CD34", "googleTagOn": true });
    assert_eq!(save(2, on.clone()).await.0, StatusCode::OK);
    assert_eq!(w.site(&key, home).await.1["googleTag"], "G-AB12CD34");
    let mut paused = on;
    paused["status"] = json!("paused");
    assert_eq!(save(3, paused).await.0, StatusCode::OK);
    assert_eq!(w.site(&key, home).await.1["googleTag"], Value::Null);
    w.h.drop().await;
}

#[tokio::test]
async fn an_alert_is_told_in_slack_and_the_answer_comes_back() {
    let w = world().await;
    let today = crate::period::day_key(store::now(), 0);
    let paid = json!({ "reference": "P-1", "amount": 1000, "status": "captured", "paidOn": today });
    w.seed("revenue", paid).await;
    let make = async |channel: &str| {
        let values = json!({ "name": "Big day", "tile": "revenue-collected", "condition": "above", "threshold": 500,
            "days": "7", "active": true, "slackChannel": channel });
        let body = json!({ "values": values });
        w.call(&w.owner, Method::POST, "/m/alerts", Some(body))
            .await
    };
    for wrong in ["two words", "#", "#a,b"] {
        let (s, e) = make(wrong).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{wrong}");
        assert!(e["fields"]["slackChannel"].is_string());
    }
    let (_, by_id) = make("C0123ABCDE").await;
    assert_eq!(by_id["values"]["slackChannel"], "C0123ABCDE");
    let (s, alert) = make(" Big-Days ").await;
    assert_eq!(
        (s, &alert["values"]["slackChannel"]),
        (StatusCode::CREATED, &json!("#big-days")),
        "{alert}"
    );
    let check = format!("/analytics/alerts/{}/check", alert["id"].as_str().unwrap());
    let (_, out) = w.call(&w.owner, Method::POST, &check, None).await;
    assert_eq!(out["notified"], true, "a channel is enough");
    assert!(w.deliveries().await.is_empty());
    let queued = async || w.get("/m/alert-messages").await.1["items"].clone();
    let notice = queued().await[0].clone();
    let v = &notice["values"];
    assert_eq!(
        (&v["to"], &v["channel"], &v["status"], &v["subject"]),
        (
            &json!("#big-days"),
            &json!("slack"),
            &json!("queued"),
            &json!("Alert: Big day")
        )
    );
    let text = v["body"].as_str().unwrap();
    assert!(text.starts_with("*Alert: Big day*\n"), "{text}");
    assert!(
        text.contains("\nNow: ") && text.contains("Open the figure: http"),
        "{text}"
    );

    // How it went comes back by event, for the notice it was made from.
    let id = notice["id"].as_str().unwrap();
    let went = json!({ "id": "sm-1", "values": { "status": "failed", "error": "channel_not_found" }, "changed": ["status"], "source": format!("analytics.alert-messages:{id}") });
    let kind = "communications.slack-messages.updated";
    let ev = Envelope::new(kind, "communications", ORG, "system", 0, went);
    w.h.send(ev).await;
    let v = queued().await[0]["values"].clone();
    assert_eq!(
        (&v["status"], &v["error"]),
        (&json!("failed"), &json!("channel_not_found")),
        "{v}"
    );
    w.h.drop().await;
}
