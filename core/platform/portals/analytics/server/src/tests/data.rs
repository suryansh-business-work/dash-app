//! The tracked data itself: single events, files, journeys, how often people come, the health of tracking, the
//! register of names, and deleting one person.

use super::*;
use crate::period::DAY_MS;
use axum::http::header;

const REASON: &str = "She asked us to by email";

impl World {
    /// Puts visits of one event each, `(user, device, days ago, event, screen)`, straight into the store: the address
    /// takes only a week of the past.
    pub(super) async fn history(&self, rows: &[(Option<&str>, &str, i64, &str, &str)]) {
        let db = &self.h.records.db;
        for &(user, device, days, name, screen) in rows {
            let at = DateTime::from_millis(store::now() - days * DAY_MS - MINUTE);
            let session = format!("{device}-{days}");
            store::coll(db, store::EVENTS)
                .insert_one(doc! {
                    "_id": store::uuid_like(), "orgId": ORG, "userId": user, "deviceId": device,
                    "clientEventId": format!("h{days}"), "sessionId": &session, "eventName": name, "platform": "web",
                    "screenName": screen, "occurredAt": at, "properties": {},
                })
                .await
                .unwrap();
            store::coll(db, store::SESSIONS)
                .insert_one(doc! {
                    "_id": store::uuid_like(), "orgId": ORG, "userId": user, "deviceId": device, "sessionId": &session,
                    "platform": "web", "deviceType": "phone", "os": "Android", "country": "IN", "channel": "search",
                    "startedAt": at, "endedAt": at, "events": 1_i64, "screenViews": 1_i64, "foregroundMs": 60_000_i64,
                })
                .await
                .unwrap();
        }
    }

    /// The data of every event told to the other portals under a name.
    pub(super) async fn told(&self, kind: &str) -> Vec<Value> {
        use futures::TryStreamExt;
        let rows: Vec<Document> = store::coll(&self.h.records.db, "_outbox")
            .find(doc! { "routingKey": kind })
            .sort(doc! { "createdAt": 1 })
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        rows.iter()
            .map(|d| {
                let body: Value = serde_json::from_str(d.get_str("body").unwrap()).unwrap();
                body["data"].clone()
            })
            .collect()
    }

    /// A web app with a key, and [`visit`] sent with it.
    async fn visited(&self) {
        let source = self
            .seed(
                "sources",
                json!({ "name": "Web app", "kind": "web-app", "status": "active" }),
            )
            .await;
        let key = self.key_for(&source).await;
        let (s, out) = self.ingest(Some(&key), None, visit()).await;
        assert_eq!(s, StatusCode::ACCEPTED, "{out}");
    }

    async fn file(&self, who: &str, path: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let path = format!("/api/o/{ORG}/analytics/export/{path}");
        let res = self
            .h
            .raw(Method::GET, &path, Body::empty(), None, Some(who))
            .await;
        let (status, headers) = (res.status(), res.headers().clone());
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, headers, bytes.to_vec())
    }
}

fn names(v: &Value) -> Vec<&str> {
    v["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect()
}

/// The entry of a list whose `field` is `value`.
fn entry(list: &Value, field: &str, value: &str) -> Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|x| x[field] == value)
        .unwrap_or_else(|| panic!("no {value} in {list}"))
        .clone()
}

#[tokio::test]
async fn events_are_listed_a_page_at_a_time_and_opened() {
    let w = world().await;
    w.visited().await;
    let list = async |q: &str| {
        let (s, out) = w.get(&format!("/analytics/event-list?days=7&{q}")).await;
        assert_eq!(s, StatusCode::OK, "{q}: {out}");
        out
    };
    let page = list("pageSize=2&page=1").await;
    assert_eq!((&page["total"], &page["more"]), (&json!(5), &json!(false)));
    assert_eq!(names(&page), ["purchase", "screen_view"]);
    assert!(page["events"][0].get("properties").is_none());
    assert_eq!(names(&list("pageSize=2&page=3").await), ["screen_view"]);
    assert_eq!(names(&list("kind=clicks").await), ["element_click"]);
    assert_eq!(list("kind=screens").await["total"], 2);
    assert_eq!(list("kind=errors").await["total"], 0);
    assert_eq!(list("kind=frustration").await["total"], 0);
    assert_eq!(names(&list("name=sign_up&kind=clicks").await), ["sign_up"]);
    assert_eq!(list("screen=Home").await["total"], 2);
    assert_eq!(list("element=Start").await["total"], 1);
    assert_eq!(list("person=u-1").await["total"], 3);
    assert_eq!(list("person=d:dev-1").await["total"], 2);
    assert_eq!(list("session=other").await["total"], 0);
    assert_eq!(list("platform=ios").await["total"], 0);
    let (s, _) = w.get("/analytics/event-list?kind=all").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let id = page["events"][0]["id"].as_str().unwrap();
    let (s, one) = w.get(&format!("/analytics/event-list/{id}")).await;
    assert_eq!(s, StatusCode::OK, "{one}");
    assert_eq!(
        (&one["properties"], &one["sourceName"], &one["actor"]),
        (&json!({ "plan": "pro" }), &json!("Web app"), &json!("u-1"))
    );
    assert!(one["receivedAt"].as_str().unwrap().starts_with("20"));
    let (s, _) = w.get("/analytics/event-list/nope").await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Another organization sees none of it, and cannot open one by its id.
    w.h.send(org_event("globex", 1, "Globex")).await;
    let gina = member_event("globex", "gina@globex.com", "owner", &["analytics"], 1);
    w.h.send(gina).await;
    let gina = sso("gina@globex.com", false);
    let theirs = async |path: &str| {
        let path = format!("/api/o/globex/analytics/{path}");
        w.h.call(Method::GET, &path, None, Some(&gina)).await
    };
    assert_eq!(theirs("event-list").await.1["total"], 0);
    let opened = theirs(&format!("event-list/{id}")).await.0;
    assert_eq!(opened, StatusCode::NOT_FOUND);
    assert_eq!(theirs("event-names").await.1["names"], json!([]));
    assert_eq!(theirs("tracking-health").await.1["sources"], json!([]));
    assert_eq!(theirs("journeys").await.1["sessions"], 0);
    assert_eq!(theirs("person-data?person=u-1").await.1["events"], 0);
    for path in ["event-list", "export/events", "funnel-steps"] {
        let path = format!("/api/o/{ORG}/analytics/{path}");
        let (s, _) = w.h.call(Method::GET, &path, None, Some(&gina)).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn files_hold_what_the_pages_show_and_are_told_to_the_audit() {
    let w = world_with(true).await;
    w.visited().await;
    let (s, ..) = w.file(&w.member, "events").await;
    assert_eq!(s, StatusCode::FORBIDDEN, "owners and admins only");
    let (s, headers, bytes) = w.file(&w.owner, "events?days=7&name=purchase").await;
    let csv = String::from_utf8(bytes).unwrap();
    assert_eq!(s, StatusCode::OK, "{csv}");
    assert_eq!(
        headers[header::CONTENT_DISPOSITION],
        "attachment; filename=\"analytics-events.csv\""
    );
    let lines: Vec<&str> = csv.trim().lines().collect();
    assert_eq!(lines.len(), 2, "{csv}");
    assert!(lines[0].contains("Time,Event,Person"));
    assert!(lines[1].contains("purchase,u-1,s1") && lines[1].contains("pro"));
    for what in ["sessions", "screens", "clicks", "product", "revenue"] {
        let path = format!("{what}?days=7&format=json");
        let (s, _, bytes) = w.file(&w.owner, &path).await;
        assert_eq!(s, StatusCode::OK, "{what}");
        let rows: Value = serde_json::from_slice(&bytes).unwrap();
        let first = &rows[0];
        match what {
            "sessions" => assert_eq!(first["Screen views"], 2),
            "screens" => assert_eq!(first["Views"], 1),
            "clicks" => assert_eq!(first["Element"], "Start"),
            _ => assert!(first["Figure"].is_string()),
        }
    }
    let (s, headers, bytes) = w.file(&w.owner, "sessions?format=xlsx&person=u-1").await;
    assert_eq!((s, &bytes[..2]), (StatusCode::OK, &b"PK"[..]));
    assert!(!headers.contains_key(crate::explorer::CUT_HEADER));
    for (path, want) in [
        ("testing", StatusCode::NOT_FOUND),
        ("pets", StatusCode::NOT_FOUND),
        ("events?format=pdf", StatusCode::BAD_REQUEST),
        ("sessions?problem=pets", StatusCode::BAD_REQUEST),
    ] {
        assert_eq!(w.file(&w.owner, path).await.0, want, "{path}");
    }
    let told = w.told("analytics.tracking-data.exported").await;
    assert_eq!(told.len(), 7);
    assert_eq!(
        told[0]["values"],
        json!({ "what": "events", "format": "csv", "rows": 1 })
    );
    // So are keys, made and taken back, and the settings.
    assert_eq!(w.told("analytics.ingestion-keys.created").await.len(), 1);
    let (_, listed) = w.get("/analytics/keys").await;
    let id = listed["keys"][0]["id"].as_str().unwrap();
    let path = format!("/analytics/keys/{id}/revoke");
    w.call(&w.owner, Method::POST, &path, None).await;
    let told = w.told("analytics.ingestion-keys.revoked").await;
    assert_eq!(told[0]["id"], id);
    w.save_settings(json!({ "samplePercent": 40 })).await;
    let told = w.told("analytics.tracking-settings.updated").await;
    assert_eq!(told[0]["values"]["samplePercent"], 40);
    w.h.drop().await;
}

#[tokio::test]
async fn the_overview_tells_how_often_people_come() {
    let w = world().await;
    // Nothing measured: the figures are empty, not zero.
    let (_, none) = w.get("/analytics/product?days=7").await;
    for key in ["product-weekly", "product-day1", "product-churn"] {
        let tile = entry(&none["habits"], "key", key);
        assert_eq!(tile["value"], Value::Null, "{key}");
    }
    w.history(&[
        // Asha comes most days, also signed out on her own phone; Ravi came before and never again.
        (Some("asha"), "a1", 5, "screen_view", "Home"),
        (None, "a1", 4, "screen_view", "Home"),
        (Some("asha"), "a1", 2, "purchase", "Cart"),
        (Some("ravi"), "r1", 12, "screen_view", "Home"),
        (None, "new", 1, "screen_view", "Home"),
        (None, "old", 40, "screen_view", "Home"),
        (None, "old", 3, "screen_view", "Home"),
    ])
    .await;
    let (s, v) = w.get("/analytics/product?days=7").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    for (key, value) in [
        ("product-weekly", json!(3.0)),
        ("product-monthly", json!(4.0)),
        // Asha was new 5 days ago and back the next day; "new" came yesterday and not today.
        ("product-day1", json!(50.0)),
        ("product-day7", Value::Null),
        ("product-churn", json!(100.0)),
        ("product-new-devices", json!(2.0)),
        ("product-conversion", json!(33.3)),
    ] {
        assert_eq!(entry(&v["habits"], "key", key)["value"], value, "{key}");
    }
    assert_eq!(v["overview"]["devices"][0]["key"], "phone");
    assert_eq!(v["overview"]["systems"][0]["key"], "Android");
    // The same figures are on the dashboard alerts and mails read.
    let (_, board) = w.get("/analytics/board/product?days=7").await;
    let weekly = entry(&board["board"]["tiles"], "key", "product-weekly");
    assert_eq!(weekly["value"], 3.0);

    // One person's page.
    let (_, asha) = w.get("/analytics/users/asha").await;
    let facts = &asha["facts"];
    assert_eq!(
        (&facts["sessions"], &facts["countries"][0]["key"]),
        (&json!(2), &json!("IN"))
    );
    assert_eq!(facts["firstChannel"], "search");
    let (_, time) = w.get("/analytics/time-spent?days=7").await;
    let monthly = time["timeSpent"]["users"][0]["avgMonthlyMs"].as_i64();
    assert!(monthly.unwrap() >= 60_000);
    w.h.drop().await;
}

#[tokio::test]
async fn journeys_clicks_and_funnels_open_up() {
    let w = world().await;
    w.visited().await;
    let (s, v) = w.get("/analytics/journeys?days=7&length=3").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v["journeys"][0],
        json!({ "screens": ["Home", "Checkout"], "ended": true, "sessions": 1, "people": 1, "share": 100.0 })
    );
    let (_, v) = w.get("/analytics/journeys?days=7&start=Checkout").await;
    assert_eq!(v["journeys"][0]["screens"], json!(["Checkout"]));

    let path = "/analytics/elements?days=7&element=cta&screen=Home";
    let (_, v) = w.get(path).await;
    let detail = &v["detail"];
    assert_eq!(
        (&detail["clicks"], &detail["people"][0]["key"]),
        (&json!(1), &json!("u-1"))
    );
    let (_, v) = w.get("/analytics/elements?days=7").await;
    assert_eq!(v["detail"], Value::Null);
    let (_, v) = w.get("/analytics/events?days=7").await;
    assert_eq!(
        (&v["people"], &v["events"][0]["adoption"]),
        (&json!(1), &json!(100.0))
    );

    let (_, steps) = w.get("/analytics/funnel-steps").await;
    assert_eq!(steps["events"][0]["step"], "event:screen_view");
    assert_eq!(steps["elements"][0]["step"], "element:Home|cta");
    assert_eq!(
        steps["ready"][0],
        json!({ "name": "A visit to sign up", "steps": ["event:screen_view", "event:sign_up"] })
    );
    assert_eq!(steps["ready"].as_array().unwrap().len(), 3);
    // Every offered step is one a funnel takes.
    let body = json!({ "steps": "element:Home|cta\nevent:refund" });
    let path = "/analytics/funnel?days=7";
    let (s, f) = w.call(&w.owner, Method::POST, path, Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{f}");
    assert_eq!(f["result"][0]["entered"], 1);
    assert_eq!(
        f["afterStopping"],
        json!([[{ "key": "Checkout", "count": 1 }], []])
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_health_of_tracking_says_what_was_taken_and_why_not() {
    let w = world().await;
    let health = async || w.get("/analytics/tracking-health?days=7").await.1;
    let before = health().await;
    assert_eq!(
        (&before["measured"], &before["sources"]),
        (&json!(false), &json!([]))
    );
    let key = w.website().await;
    let app = json!({ "name": "App", "kind": "ios", "status": "active" });
    w.seed("sources", app).await;
    w.save_settings(json!({ "excludedEvents": ["scroll"] }))
        .await;
    let site = "https://shop.example.test";
    let send = async |headers: &[(&str, &str)], ids: &[(&str, &str)]| {
        let events: Vec<Value> = ids
            .iter()
            .map(|(id, name)| json!({ "eventName": name, "clientEventId": id, "sessionId": "s1", "occurredAt": ago(5), "platform": "web", "appVersion": "2.1.0" }))
            .collect();
        let body = json!({ "deviceId": "dev-1", "events": events });
        w.browse(&key, headers, &body).await.0
    };
    let ok = [("origin", site)];
    let three = [("1", "screen_view"), ("2", "scroll"), ("3", "app_crash")];
    send(&ok, &three).await;
    send(&ok, &[("1", "screen_view")]).await;
    let robot = "Mozilla/5.0 (compatible; Googlebot/2.1)";
    for (name, value) in [("dnt", "1"), ("user-agent", robot)] {
        let headers = [("origin", site), (name, value)];
        send(&headers, &[("4", "screen_view")]).await;
    }
    let copied = send(&[("origin", "https://copy.test")], &[("6", "x")]).await;
    assert_eq!(copied, StatusCode::FORBIDDEN);
    let bad = send(&ok, &[("7", "Bad Name")]).await;
    assert_eq!(bad, StatusCode::UNPROCESSABLE_ENTITY);

    let v = health().await;
    let total = &v["total"];
    assert_eq!(
        (&total["accepted"], &total["duplicates"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(
        total["left"],
        json!({ "excluded": 1, "asked": 1, "robot": 1 })
    );
    assert_eq!(total["refused"], json!({ "domain": 1, "invalid": 1 }));
    for (line, n) in [("accepted", 2), ("left", 3), ("refused", 2)] {
        let sum: i64 = v[line]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_i64().unwrap())
            .sum();
        assert_eq!(sum, n, "{line}");
        assert_eq!(
            v[line].as_array().unwrap().len(),
            v["days"].as_array().unwrap().len()
        );
    }
    assert_eq!(entry(&v["sources"], "name", "App")["state"], "waiting");
    let shop = entry(&v["sources"], "name", "Shop");
    assert_eq!(shop["state"], "ok");
    let version = &shop["versions"][0];
    assert_eq!(
        (&version["version"], &version["errors"]),
        (&json!("2.1.0"), &json!(1))
    );
    // Two days without an event: it went quiet.
    let long_ago = DateTime::from_millis(store::now() - 2 * DAY_MS);
    store::coll(&w.h.records.db, crate::health::DAYS)
        .update_many(
            doc! { "orgId": ORG },
            doc! { "$set": { "lastAt": long_ago } },
        )
        .await
        .unwrap();
    let v = health().await;
    assert_eq!(entry(&v["sources"], "name", "Shop")["state"], "quiet");
    // Stopped tracking counts too.
    w.save_settings(json!({ "collecting": false })).await;
    send(&ok, &[("8", "screen_view")]).await;
    let v = health().await;
    assert_eq!(
        (&v["total"]["left"]["off"], &v["collecting"]),
        (&json!(1), &json!(false))
    );
    // Old counts go with the sweep.
    let later = store::now() + 900 * DAY_MS;
    crate::health::sweep(&w.h.records.db, ORG, later)
        .await
        .unwrap();
    assert_eq!(health().await["measured"], false);
    w.h.drop().await;
}

#[tokio::test]
async fn event_names_are_registered_and_described() {
    let w = world_with(true).await;
    w.visited().await;
    w.history(&[(None, "d9", 3, "shared", "")]).await;
    let (s, v) = w.get("/analytics/event-names").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["names"].as_array().unwrap().len(), 5);
    assert_eq!(entry(&v["names"], "name", "screen_view")["count"], 2);
    assert_eq!(entry(&v["names"], "name", "sign_up")["goal"], true);
    let put = async |who: &str, name: &str, words: &str| {
        let path = format!("/analytics/event-names/{name}");
        let body = json!({ "description": words });
        w.call(who, Method::PUT, &path, Some(body)).await
    };
    let (s, _) = put(&w.member, "sign_up", "x").await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, bad) = put(&w.owner, "Sign-Up", &"x".repeat(301)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad["fields"].as_object().unwrap().len(), 2);
    let (s, _) = put(&w.owner, "never_seen", "x").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // One from before the register began can be described too.
    for name in ["sign_up", "shared"] {
        let (s, out) = put(&w.owner, name, " Made an account ").await;
        assert_eq!(s, StatusCode::OK, "{out}");
    }
    let (_, v) = w.get("/analytics/event-names").await;
    for name in ["sign_up", "shared"] {
        let row = entry(&v["names"], "name", name);
        assert_eq!(row["description"], "Made an account");
    }
    assert_eq!(w.told("analytics.event-names.updated").await.len(), 2);

    // A key is public: the names made up with it are not kept without end.
    let full: Vec<Document> = (0..500)
        .map(|i| doc! { "_id": format!("{ORG}|n_{i}"), "orgId": ORG, "name": format!("n_{i}") })
        .collect();
    let c = store::coll(&w.h.records.db, crate::health::NAMES);
    c.insert_many(full).await.unwrap();
    let many = std::collections::HashSet::from(["one_more", "sign_up"]);
    crate::health::note_names(&w.h.records.db, ORG, &many, store::now()).await;
    let more = c.count_documents(doc! { "name": "one_more" }).await;
    assert_eq!(more.unwrap(), 0);
    w.history(&[(None, "d8", 2, "late_one", "")]).await;
    let (s, _) = put(&w.owner, "late_one", "x").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "the register is full");
    w.h.drop().await;
}

#[tokio::test]
async fn one_persons_data_is_counted_then_deleted() {
    let w = world_with(true).await;
    w.history(&[
        (Some("asha"), "phone", 9, "screen_view", "Home"),
        (None, "phone", 8, "screen_view", "Home"),
        // A shared computer: Ravi signed in on it last, so what it did signed out is his.
        (Some("asha"), "shared", 7, "screen_view", "Home"),
        (None, "shared", 6, "screen_view", "Home"),
        (Some("ravi"), "shared", 5, "screen_view", "Home"),
        (None, "stranger", 4, "screen_view", "Home"),
    ])
    .await;
    let count = async |who: &str, person: &str| {
        let path = format!("/analytics/person-data?person={person}");
        w.call(who, Method::GET, &path, None).await
    };
    assert_eq!(count(&w.member, "asha").await.0, StatusCode::FORBIDDEN);
    let (s, _) = count(&w.owner, "").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        count(&w.owner, "asha").await.1,
        json!({ "person": "asha", "events": 3, "sessions": 3, "devices": 2, "named": false })
    );
    let delete = async |who: &str, person: &str, reason: &str| {
        let body = json!({ "person": person, "reason": reason });
        let path = "/analytics/person-data/delete";
        w.call(who, Method::POST, path, Some(body)).await
    };
    let (s, _) = delete(&w.member, "asha", REASON).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, bad) = delete(&w.owner, " ", "x").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad["fields"].as_object().unwrap().len(), 2);
    assert_eq!(w.stored().await, 6, "nothing went yet");
    let (s, gone) = delete(&w.owner, "asha", REASON).await;
    assert_eq!((s, &gone["events"]), (StatusCode::OK, &json!(3)), "{gone}");
    assert_eq!(w.stored().await, 3);
    assert_eq!(count(&w.owner, "ravi").await.1["events"], 2);
    let (s, _) = delete(&w.owner, "asha", REASON).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, gone) = delete(&w.owner, "d:stranger", REASON).await;
    assert_eq!(gone["sessions"], 1);
    let told = w.told("analytics.tracking-data.deleted").await;
    assert_eq!(told.len(), 2);
    let values = &told[0]["values"];
    assert_eq!(
        (&values["reason"], &values["events"]),
        (&json!(REASON), &json!(3))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn assistants_read_and_look_after_the_tracked_data() {
    let w = world().await;
    w.visited().await;
    let report = w.seed("reports", json!({ "name": "Monday", "schedule": "weekly", "pages": ["product"], "recipients": ["olga@acme.com"] })).await;
    let (_, list) = w.get("/analytics/event-list?days=7").await;
    let event = list["events"][0]["id"].clone();
    let mut mcp = w.h.mcp().await;
    mcp.tools().await;
    let week = json!({ "days": 7 });
    let status = format!("/{report}/status");
    for (tool, args, at, want) in [
        (
            "list_events",
            json!({ "period": week, "person": "u-1", "page_size": 1 }),
            "/total",
            json!(3),
        ),
        (
            "get_event",
            json!({ "id": event }),
            "/properties/plan",
            json!("pro"),
        ),
        (
            "get_person",
            json!({ "person": "u-1" }),
            "/facts/sessions",
            json!(1),
        ),
        (
            "get_journeys",
            json!({ "period": week, "length": 2 }),
            "/sessions",
            json!(1),
        ),
        (
            "list_funnel_steps",
            json!({}),
            "/ready/0/steps/1",
            json!("event:sign_up"),
        ),
        (
            "get_tracking_health",
            json!({ "period": week }),
            "/total/accepted",
            json!(5),
        ),
        (
            "list_event_names",
            json!({}),
            "/names/0/name",
            json!("element_click"),
        ),
        (
            "get_saved_report",
            json!({ "id": report }),
            "/pages/0/area",
            json!("product"),
        ),
        ("get_report_mail_status", json!({}), &status, Value::Null),
        (
            "count_person_data",
            json!({ "person": "u-1" }),
            "/events",
            json!(5),
        ),
        (
            "get_click_report",
            json!({ "period": week, "element": "cta", "screen": "Home" }),
            "/detail/clicks",
            json!(1),
        ),
    ] {
        let mut args = args;
        args["org"] = json!(ORG);
        let out = mcp
            .call(tool, args)
            .await
            .unwrap_or_else(|e| panic!("{tool}: {e}"));
        assert_eq!(out.pointer(at), Some(&want), "{tool}: {out}");
    }
    let about = |v: Value| {
        let mut v = v;
        v["org"] = json!(ORG);
        v["reason"] = json!(REASON);
        v
    };
    let words = about(json!({ "name": "sign_up", "description": "New account" }));
    let out = mcp.call("describe_event_name", words).await.unwrap();
    assert_eq!(out["description"], "New account");
    let goal = about(json!({ "figure": "revenue-collected", "value": 500 }));
    let out = mcp.call("set_figure_target", goal).await.unwrap();
    assert_eq!(out["target"], 500.0);
    let goal = about(json!({ "figure": "testing-coverage", "value": 90 }));
    let refused = mcp.call("set_figure_target", goal).await;
    assert!(refused.unwrap_err().contains("platform team"));
    for (tool, args, at, want) in [
        (
            "send_saved_report",
            json!({ "id": report }),
            "/sent",
            json!(1),
        ),
        (
            "delete_person_data",
            json!({ "person": "u-1" }),
            "/events",
            json!(5),
        ),
    ] {
        let mut args = about(args);
        let unasked = mcp.call(tool, args.clone()).await;
        assert!(unasked.is_err(), "{tool} asks first");
        args["confirm"] = json!(true);
        let out = mcp.call(tool, args).await.unwrap();
        assert_eq!(out.pointer(at), Some(&want), "{tool}: {out}");
    }
    assert_eq!(w.stored().await, 0);
    w.h.drop().await;
}
