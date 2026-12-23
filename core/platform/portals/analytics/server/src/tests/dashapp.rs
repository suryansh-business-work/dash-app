//! The use of DashApp itself (counted pages and clicks, replays), screen recordings of an organization's apps, manual
//! test runs, and what Analytics reads from providers through Integrations.

use super::*;
use crate::outside::LINE;
use portal_engine::asks::serve;

/// What the engine tells when someone used a portal of DashApp.
fn used(portal: &str, session: &str, steps: Value) -> Envelope {
    let data = json!({ "id": format!("{portal}:{session}"), "title": "Use of DashApp", "changed": [],
        "values": { "session": session, "person": "a1b2c3d4e5f6", "steps": steps } });
    Envelope::new(
        &format!("{portal}.usage.created"),
        portal,
        ORG,
        "usage",
        0,
        data,
    )
}

fn steps() -> Value {
    let t = store::now() - MINUTE;
    json!([
        { "k": "view", "t": t, "page": "/deals", "w": 1200, "h": 800 },
        { "k": "frame", "t": t + 10, "boxes": [[0, 0, 100, 40, "button", "New deal"]] },
        { "k": "click", "t": t + 500, "x": 20, "y": 20, "label": "New deal", "kind": "button" },
        { "k": "click", "t": t + 900, "x": 20, "y": 20, "label": "New deal", "kind": "button" },
    ])
}

fn tile(v: &Value, key: &str) -> Value {
    let tiles = v["board"]["tiles"].as_array().unwrap();
    tiles
        .iter()
        .find(|t| t["key"] == key)
        .unwrap_or_else(|| panic!("no {key}: {v}"))["value"]
        .clone()
}

impl World {
    async fn send_as(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        self.call(who, method, path, Some(body)).await
    }

    async fn frame(&self, key: &str, query: &str, body: Vec<u8>) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(Method::POST)
            .uri(format!("/api/analytics/recordings/frames?{query}"))
            .header("content-type", "image/jpeg")
            .header(KEY_HEADER, key)
            .body(Body::from(body))
            .unwrap();
        let res = self.h.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
}

#[tokio::test]
async fn the_use_of_dashapp_is_counted_and_kept_as_replays_only_when_switched_on() {
    let w = world().await;
    // Another portal cannot speak for one: the batch must come from the portal it names.
    let mut forged = used("crm", "s0", steps());
    forged.source = "hr".into();
    w.h.send(forged).await;
    w.h.send(used("crm", "s1", steps())).await;

    let (s, v) = w.get("/analytics/dashapp-use?days=7").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(tile(&v, "dashapp-people"), json!(1.0), "{v}");
    assert_eq!(tile(&v, "dashapp-pages"), json!(1.0));
    assert_eq!(tile(&v, "dashapp-clicks"), json!(2.0));
    assert_eq!(v["clicks"][0]["label"], "New deal");
    assert_eq!(v["clicks"][0]["clicks"], 2);
    assert_eq!(
        v["settings"],
        json!({ "count": true, "replay": false, "replayDays": 30 })
    );

    // Members do not see it, and only the platform team reads every organization.
    let (s, _) = w
        .call(&w.member, Method::GET, "/analytics/dashapp-use", None)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w.get("/analytics/dashapp-use?all=true").await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // No replay is kept while replays are off.
    let (_, list) = w.get("/analytics/replays").await;
    assert_eq!(list["total"], 0);
    let on = json!({ "count": true, "replay": true, "replayDays": 120 });
    let (s, v) = w
        .send_as(&w.owner, Method::PUT, "/analytics/dashapp-use/settings", on)
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let on = json!({ "count": true, "replay": true, "replayDays": 14 });
    let (s, _) = w
        .send_as(
            &w.member,
            Method::PUT,
            "/analytics/dashapp-use/settings",
            on.clone(),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w
        .send_as(&w.owner, Method::PUT, "/analytics/dashapp-use/settings", on)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    w.h.send(used("crm", "s2", steps())).await;
    w.h.send(used(
        "crm",
        "s2",
        json!([{ "k": "view", "t": store::now(), "page": "/leads" }]),
    ))
    .await;

    let (_, list) = w.get("/analytics/replays").await;
    assert_eq!(list["total"], 1, "{list}");
    let row = &list["items"][0];
    assert_eq!(
        (row["clicks"].as_i64(), row["steps"].as_i64()),
        (Some(2), Some(5))
    );
    let id = row["id"].as_str().unwrap().replace('|', "%7C");

    // Watching needs a reason, which is written down.
    let watch = format!("/analytics/replays/{id}/watch");
    let (s, _) = w
        .send_as(&w.owner, Method::POST, &watch, json!({ "reason": " " }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = w
        .send_as(
            &w.member,
            Method::POST,
            &watch,
            json!({ "reason": "Support case" }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w
        .send_as(
            &w.owner,
            Method::POST,
            &watch,
            json!({ "reason": "Support case" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["steps"].as_array().unwrap().len(), 5);
    assert_eq!(v["steps"][2]["label"], "New deal");

    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/analytics/replays/{id}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/analytics/replays/{id}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Switching replays off deletes what was kept.
    w.h.send(used("crm", "s3", steps())).await;
    let off = json!({ "count": false, "replay": false, "replayDays": 14 });
    w.send_as(
        &w.owner,
        Method::PUT,
        "/analytics/dashapp-use/settings",
        off,
    )
    .await;
    let (_, list) = w.get("/analytics/replays").await;
    assert_eq!(list["total"], 0, "{list}");
    w.h.send(used("crm", "s4", steps())).await;
    let (_, v) = w.get("/analytics/dashapp-use?days=7").await;
    assert_eq!(
        tile(&v, "dashapp-clicks"),
        json!(6.0),
        "counting is off: {v}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_app_sends_screen_frames_only_with_consent_and_while_recordings_are_on() {
    let w = world().await;
    let app = w
        .seed(
            "sources",
            json!({ "name": "Phone app", "kind": "android", "status": "active" }),
        )
        .await;
    let key = w.key_for(&app).await;
    let site = w
        .seed(
            "sources",
            json!({ "name": "Site", "kind": "website", "status": "active" }),
        )
        .await;
    let site_key = w.key_for(&site).await;
    let jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3];
    let q = "session=s1&screen=Checkout&platform=android&consent=true";

    let (s, _) = w.frame(&site_key, q, jpeg.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w.frame(&key, q, b"not a picture".to_vec()).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let (s, v) = w.frame(&key, q, jpeg.clone()).await;
    assert_eq!(
        (s, v["accepted"].as_i64()),
        (StatusCode::ACCEPTED, Some(0)),
        "off: {v}"
    );

    let (s, _) = w
        .send_as(
            &w.member,
            Method::PUT,
            "/analytics/recordings/settings",
            json!({ "on": true, "days": 7 }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w
        .send_as(
            &w.owner,
            Method::PUT,
            "/analytics/recordings/settings",
            json!({ "on": true, "days": 3 }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, v) = w
        .frame(&key, "session=s1&consent=false", jpeg.clone())
        .await;
    assert_eq!(v["accepted"], 0, "no consent: {v}");
    for _ in 0..2 {
        let (_, v) = w.frame(&key, q, jpeg.clone()).await;
        assert_eq!(v["accepted"], 1, "{v}");
    }

    let (_, list) = w.get("/analytics/recordings").await;
    assert_eq!(
        (list["total"].as_i64(), list["settings"]["on"].as_bool()),
        (Some(1), Some(true)),
        "{list}"
    );
    assert_eq!(list["items"][0]["frames"], 2);
    let id = list["items"][0]["id"].as_str().unwrap().replace('|', "%7C");
    let (s, _) = w
        .call(&w.member, Method::GET, "/analytics/recordings", None)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let (s, v) = w
        .send_as(
            &w.owner,
            Method::POST,
            &format!("/analytics/recordings/{id}/watch"),
            json!({ "reason": "Checkout bug" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let file = v["frames"][0]["file"].as_str().unwrap().to_owned();
    let frame = format!("/analytics/recordings/frames/{file}");
    let (s, _) = w.call(&w.owner, Method::GET, &frame, None).await;
    assert_eq!(s, StatusCode::OK);

    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/analytics/recordings/{id}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = w.call(&w.owner, Method::GET, &frame, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "the frames go with the recording");
    w.h.drop().await;
}

#[tokio::test]
async fn manual_test_runs_have_their_dashboard() {
    let w = world().await;
    w.h.hear_definitions().await;
    let run = |status: &str, passed: i64, failed: i64| {
        let data = json!({ "id": store::uuid_like(), "title": "Run", "changed": [], "source": null, "values": {
            "status": status, "environment": "staging", "total": 10, "passed": passed, "failed": failed, "blocked": 0, "skipped": 0, "left": 10 - passed - failed } });
        Envelope::new(
            "tests.manual-runs.created",
            "tests",
            ORG,
            "asha@acme.com",
            0,
            data,
        )
    };
    w.h.send(run("finished", 8, 2)).await;
    w.h.send(run("in-progress", 3, 0)).await;
    let (s, v) = w.get("/analytics/board/manual?days=7").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(tile(&v, "manual-runs"), json!(2.0), "{v}");
    assert_eq!(tile(&v, "manual-failed"), json!(2.0));
    w.h.drop().await;
}

#[tokio::test]
async fn providers_are_read_through_integrations_with_what_the_owner_chose() {
    let w = world_with(true).await;
    let (s, v) = w.get("/analytics/outside/google?days=7").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("Google Analytics property id"),
        "{v}"
    );

    let bad = json!({ "gaProperty": "G-1", "playPackage": "shop", "sonarProject": "my project" });
    let (s, v) = w
        .send_as(&w.owner, Method::PUT, "/analytics/outside", bad)
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let set = json!({ "gaProperty": "312345678", "appleAppId": "1234567890", "playPackage": "com.acme.shop", "sonarProject": "shop", "sonarBranch": "main" });
    let (s, _) = w
        .send_as(&w.member, Method::PUT, "/analytics/outside", set.clone())
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w
        .send_as(&w.owner, Method::PUT, "/analytics/outside", set)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");

    let ga = w.get("/analytics/outside/google?days=7");
    let ((s, v), asked) = serve(&LINE, &w.h, ORG, ga, |_| {
        Ok(json!({ "totals": { "activeUsers": 40, "newUsers": 10, "sessions": 60, "screenPageViews": 200, "engagementRate": 0.5, "averageSessionDuration": 90 },
            "previous": { "activeUsers": 20 }, "days": [], "sources": [], "pages": [{ "page": "/", "views": 120 }], "countries": [], "devices": [] }))
    })
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (
            asked[0]["kind"].as_str(),
            asked[0]["args"]["property"].as_str()
        ),
        (Some("analytics.ga-report"), Some("312345678"))
    );
    assert_eq!(v["property"], "312345678");

    let stores = w.get("/analytics/outside/stores?days=7");
    let ((s, v), asked) = serve(&LINE, &w.h, ORG, stores, |q| {
        if q["kind"] == "applestats.reviews" {
            Ok(json!({ "reviews": [{ "rating": 5, "title": "Great", "at": iso(store::now()) }] }))
        } else {
            Err("The Google Play key may not read reviews.".into())
        }
    })
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(asked.len(), 2);
    assert_eq!(v["reviews"][0]["title"], "Great");
    assert_eq!(
        v["problems"][0]["error"],
        "The Google Play key may not read reviews."
    );

    let code = w.get("/analytics/outside/code");
    let ((s, v), asked) = serve(&LINE, &w.h, ORG, code, |_| {
        Ok(json!({ "gate": "OK", "conditions": [], "measures": { "bugs": 1 }, "issues": [{ "type": "BUG", "severity": "MAJOR", "message": "Null", "component": "a.rs", "line": 3 }] }))
    })
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (
            asked[0]["kind"].as_str(),
            asked[0]["args"]["branch"].as_str()
        ),
        (Some("sonarqube.quality"), Some("main"))
    );
    assert_eq!(
        (v["gate"].as_str(), v["issues"][0]["file"].as_str()),
        (Some("OK"), Some("a.rs"))
    );

    // A second read within ten minutes is the kept answer: nothing is asked.
    let (s, again) = w.get("/analytics/outside/code").await;
    assert_eq!((s, &again["gate"]), (StatusCode::OK, &json!("OK")));
    w.h.drop().await;
}
