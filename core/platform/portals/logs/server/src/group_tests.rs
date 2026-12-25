//! Error groups end to end against MongoDB: counting what apps send, opening again, opening a bug, the alert rules on
//! them, what is forgotten, websites of a key, and DashApp's own errors. Who may do what is checked for each.

use crate::find::now_ms;
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::sso;
use serde_json::{Value, json};

const GROUPS: &str = "/error-groups";
const OWN: &str = "/own-errors";
const DAY: i64 = 86_400_000;

fn oops(n: u32, who: &str, release: &str) -> Value {
    json!({ "errorName": "TypeError", "message": format!("Order {n} failed"), "stack": "at pay", "page": "/pay", "userEmail": who,
        "appVersion": release, "environment": "staging" })
}

impl World {
    async fn send(&self, logs: Vec<Value>) {
        let key = self.key("write").await;
        let (s, v) = self.ingest(&key, json!({ "logs": logs })).await;
        assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    }

    async fn groups(&self, query: &str) -> Value {
        self.ok(Method::GET, &format!("{GROUPS}?{query}"), None)
            .await
    }
}

fn id(list: &Value, i: usize) -> String {
    list["items"][i]["id"].as_str().unwrap().to_owned()
}

/// What the limiter of a portal says when somebody goes over a limit.
fn over(source: &str, mode: &str, client: &str, at: i64) -> Envelope {
    let kind = format!("{source}.blocked-requests.created");
    let values = json!({ "ruleId": "r1", "rule": "Burst", "mode": mode, "keyBy": "user", "client": client, "surface": "portal", "app": source,
        "method": "GET", "path": "/api/o/acme/m/deals", "hits": 11, "limit": 10, "retryAfter": 60, "ip": "1.1.1.1", "userEmail": client, "at": at });
    let data = json!({ "id": "b", "title": "x", "values": values });
    Envelope::new(&kind, source, ORG, portal_engine::limits::ACTOR, 0, data)
}

#[tokio::test]
async fn blocked_requests_come_from_the_portals_only() {
    let w = world().await;
    let first = over("crm", "enforce", "max@acme.com", now_ms());
    w.h.send(first.clone()).await;
    let mut again = first.clone();
    again.id.clone_from(&first.id);
    w.h.send(again).await;
    w.h.send(over("logs", "monitor", "9.9.9.9", now_ms())).await;
    w.h.send(over("hr", "enforce", "max@acme.com", now_ms() - 2 * DAY))
        .await;
    // Anybody else's event of that name is not a block.
    let mut other = over("crm", "enforce", "eve@acme.com", now_ms());
    other.actor = "eve@acme.com".into();
    w.h.send(other).await;

    let list = w.ok(Method::GET, "/m/blocked-requests?q=max", None).await;
    assert_eq!(list["total"], 2, "{list}");
    let row = &list["items"][0]["values"];
    assert_eq!(
        (&row["surface"], &row["count"]),
        (&json!("web"), &json!(11))
    );
    let made = json!({ "summary": "Mine", "mode": "enforce" });
    let (s, _) = w
        .call(&w.owner, Method::POST, "/m/blocked-requests", Some(made))
        .await;
    assert!(s.is_client_error(), "nobody writes one by hand: {s}");

    let st = w.ok(Method::GET, "/blocked-stats", None).await;
    assert_eq!(
        (&st["refused"], &st["watched"]),
        (&json!(1.0), &json!(1.0)),
        "{st}"
    );
    assert_eq!(st["hours"].as_array().unwrap().len(), 24);
    assert_eq!(st["rules"], json!([{ "name": "Burst", "count": 2.0 }]));
    assert_eq!(
        st["callers"][1],
        json!({ "name": "max@acme.com", "count": 1.0 })
    );
    let (s, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/blocked-stats"),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    w.h.drop().await;
}

#[tokio::test]
async fn the_same_error_is_one_group() {
    let w = world().await;
    w.send(vec![
        oops(1, "asha@acme.com", "1.0"),
        oops(2, "max@acme.com", "1.1"),
        oops(3, "asha@acme.com", "1.1"),
        json!({ "errorName": "RangeError", "message": "Too long", "app": "admin" }),
        json!({ "level": "warn", "message": "Slow" }),
    ])
    .await;
    let all = w.groups("sort=count").await;
    assert_eq!(all["total"], 2, "{all}");
    assert_eq!(all["apps"], json!(["Web shop", "admin"]));
    assert_eq!(
        all["states"],
        json!({ "open": 2.0, "resolved": 0.0, "ignored": 0.0 })
    );
    let first = &all["items"][0];
    assert_eq!(
        (&first["count"], &first["people"], &first["status"]),
        (&json!(3.0), &json!(2.0), &json!("open"))
    );
    assert_eq!(first["environments"], json!(["staging"]));
    assert_eq!(first["releases"].as_array().unwrap().len(), 2);
    assert!(!all.to_string().contains("asha@"), "nobody is named");

    for (query, n) in [
        ("q=too%20LONG", 1),
        ("q=(", 0),
        ("app=admin", 1),
        ("environment=staging", 1),
        ("status=resolved", 0),
        ("page=2", 0),
        ("sort=people", 2),
        ("sort=first", 2),
    ] {
        let found = w.groups(query).await;
        assert_eq!(found["items"].as_array().unwrap().len(), n, "{query}");
    }
    for bad in ["status=gone", "sort=size"] {
        let path = format!("{GROUPS}?{bad}");
        let code = w.code(&w.owner, Method::GET, &path, json!({})).await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
    }

    let path = format!("{GROUPS}/{}", id(&all, 0));
    let one = w.ok(Method::GET, &path, None).await;
    assert_eq!(one["stack"], "at pay");
    let days = one["days"].as_array().unwrap();
    assert_eq!((days.len(), &days[29]["count"]), (30, &json!(3.0)));
    assert_eq!(one["logs"].as_array().unwrap().len(), 3);
    assert_eq!(one["logs"][0]["page"], "/pay");
    // The explorer finds the logs of a group.
    let filter = json!({ "filters": [{ "field": "group", "op": "eq", "value": id(&all, 0) }] });
    assert_eq!(w.find("telemetry", filter).await["total"], 3);

    let reports = w.told("logs.error-reports.created").await;
    let seen = reports.iter().find(|r| r["errorName"] == "TypeError");
    let seen = seen.unwrap();
    assert_eq!(
        (
            &seen["total"],
            &seen["people"],
            &seen["new"],
            &seen["again"]
        ),
        (&json!(3), &json!(2), &json!(true), &json!(false))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_resolved_error_opens_again_when_it_happens_again() {
    let w = world().await;
    w.send(vec![oops(1, "asha@acme.com", "1.0")]).await;
    let list = w.groups("").await;
    let path = format!("{GROUPS}/{}", id(&list, 0));
    let decide = |status: &str| Some(json!({ "status": status, "note": " Fixed, password=x " }));
    let done = w.ok(Method::PUT, &path, decide("resolved")).await;
    assert_eq!(
        (&done["status"], &done["statusBy"], &done["note"]),
        (
            &json!("resolved"),
            &json!("olga@acme.com"),
            &json!("Fixed, password=[hidden]")
        )
    );
    let told = w.told("logs.error-decisions.created").await;
    assert_eq!(told[0]["status"], "resolved");

    // One that happened before it was resolved, and comes late, changes nothing but the count.
    let mut late = oops(2, "asha@acme.com", "1.0");
    late["occurredAt"] = json!("2020-01-01T00:00:00Z");
    w.send(vec![late]).await;
    let one = w.ok(Method::GET, &path, None).await;
    assert_eq!(
        (&one["status"], &one["count"], &one["returns"]),
        (&json!("resolved"), &json!(2.0), &json!(0.0))
    );
    assert_eq!(one["firstSeenAt"], "2020-01-01T00:00:00Z");
    // To the millisecond: one that happens after it.
    let coll = w.h.records.db.collection::<Document>("logs_groups");
    let hour = mongodb::bson::DateTime::from_millis(now_ms() - 3_600_000);
    let back = doc! { "$set": { "statusAt": hour } };
    coll.update_many(doc! {}, back).await.unwrap();
    w.send(vec![oops(3, "asha@acme.com", "1.2")]).await;
    let one = w.ok(Method::GET, &path, None).await;
    assert_eq!(
        (&one["status"], &one["returns"]),
        (&json!("open"), &json!(1.0))
    );
    let last = w.told("logs.error-reports.created").await;
    assert!(last.iter().any(|r| r["again"] == true && r["total"] == 3));

    w.ok(Method::PUT, &path, decide("ignored")).await;
    w.send(vec![oops(4, "", "")]).await;
    let one = w.ok(Method::GET, &path, None).await;
    assert_eq!(
        (&one["status"], &one["count"]),
        (&json!("ignored"), &json!(4.0))
    );

    for bad in [
        json!({ "status": "gone" }),
        json!({ "status": "open", "note": "x".repeat(501) }),
    ] {
        let code = w.code(&w.owner, Method::PUT, &path, bad).await;
        assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let gone = format!("{GROUPS}/nope");
    let code = w
        .code(&w.owner, Method::PUT, &gone, json!({ "status": "open" }))
        .await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn a_bug_is_asked_for_once() {
    let w = world().await;
    w.send(vec![oops(1, "asha@acme.com", "1.0")]).await;
    let list = w.groups("").await;
    let path = format!("{GROUPS}/{}/bug", id(&list, 0));
    for bad in [
        json!({ "severity": "huge" }),
        json!({ "title": "x".repeat(181) }),
        json!({ "description": "x".repeat(2001) }),
    ] {
        let code = w.code(&w.member, Method::POST, &path, bad).await;
        assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let (s, made) = w
        .call(
            &w.member,
            Method::POST,
            &path,
            Some(json!({ "severity": "high" })),
        )
        .await;
    assert_eq!(
        (s, &made["bugBy"]),
        (StatusCode::OK, &json!("max@acme.com"))
    );
    let again = w.code(&w.owner, Method::POST, &path, json!({})).await;
    assert_eq!(again, StatusCode::CONFLICT);
    let asked = w.told("logs.bug-requests.created").await;
    assert_eq!(asked.len(), 1);
    assert_eq!(
        (
            &asked[0]["title"],
            &asked[0]["severity"],
            &asked[0]["release"]
        ),
        (
            &json!("TypeError: Order 1 failed"),
            &json!("high"),
            &json!("1.0")
        )
    );
    assert_eq!(asked[0]["error"], "Order 1 failed\nat pay");

    // Another organization sees none of it, and cannot decide or ask.
    let bea = crate::service_tests::stranger(&w).await;
    let of = format!("{GROUPS}/{}", id(&list, 0));
    for (method, path) in [
        (Method::GET, GROUPS),
        (Method::GET, &of),
        (Method::PUT, &of),
        (Method::POST, &path),
    ] {
        let body = json!({ "status": "open" });
        let body = if method == Method::POST {
            json!({})
        } else {
            body
        };
        assert_eq!(
            w.code(&bea, method.clone(), path, body.clone()).await,
            StatusCode::FORBIDDEN
        );
        let body = (method != Method::GET).then_some(body);
        let theirs = format!("/api/o/beta{path}");
        let (s, v) = w.h.call(method, &theirs, body, Some(&bea)).await;
        assert!(s == StatusCode::NOT_FOUND || v["total"] == 0, "{s} {v}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn rules_watch_one_error_and_new_ones() {
    let w = world().await;
    let rule = |name: &str, watch: &str, more: Value| {
        let mut v = json!({ "name": name, "watch": watch, "threshold": 2, "minutes": "15", "recipient": "olga@acme.com" });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    w.rule(rule("Same", "groups", json!({}))).await;
    w.rule(rule(
        "Rise",
        "groups",
        json!({ "when": "rise", "threshold": 50 }),
    ))
    .await;
    w.rule(rule(
        "New",
        "new-errors",
        json!({ "environment": "staging", "threshold": 1 }),
    ))
    .await;
    w.send(vec![
        json!({ "errorName": "A", "message": "a" }),
        json!({ "errorName": "B", "message": "b" }),
    ])
    .await;
    assert_eq!(
        w.check(now_ms()).await,
        0,
        "two errors, but each once and not in staging"
    );
    let six: Vec<Value> = (0..6).map(|n| oops(n, "", "")).collect();
    w.send(six).await;
    assert_eq!(w.check(now_ms()).await, 3);
    let raised = w.alerts().await;
    let body = |name: &str| {
        let of = raised
            .iter()
            .find(|a| a["subject"].as_str().unwrap().starts_with(name));
        of.unwrap()["body"].as_str().unwrap().to_owned()
    };
    assert!(body("Same").starts_with("6 errors of one kind in the last 15 minutes."));
    assert!(body("Same").contains("TypeError: Order 5 failed"));
    assert!(body("Rise").contains("Usually there are 0."));
    assert!(body("New").starts_with("1 new kinds of errors in staging"));

    // An ignored error wakes nobody.
    let list = w.groups("q=TypeError").await;
    let path = format!("{GROUPS}/{}", id(&list, 0));
    w.ok(Method::PUT, &path, Some(json!({ "status": "ignored" })))
        .await;
    let state = w.h.records.db.collection::<Document>("logs_alert_state");
    state.delete_many(doc! {}).await.unwrap();
    assert_eq!(w.check(now_ms()).await, 0);
    w.h.drop().await;
}

#[tokio::test]
async fn old_errors_are_forgotten_with_their_people() {
    let w = world().await;
    w.send(vec![
        oops(1, "asha@acme.com", "1.0"),
        json!({ "errorName": "New", "message": "n" }),
    ])
    .await;
    let db = &w.h.records.db;
    let groups = db.collection::<Document>("logs_groups");
    let old = mongodb::bson::DateTime::from_millis(now_ms() - 400 * DAY);
    let set = doc! { "$set": { "lastSeenAt": old } };
    let one = doc! { "errorName": "TypeError" };
    groups.update_one(one, set).await.unwrap();
    crate::settings::clean_up(w.h.records.clone())
        .await
        .unwrap();
    assert_eq!(w.groups("").await["total"], 1);
    let people = db.collection::<Document>("logs_group_people");
    assert_eq!(people.count_documents(doc! {}).await.unwrap(), 0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_key_works_on_its_websites_only() {
    let w = world().await;
    let make = |body: Value| w.call(&w.owner, Method::POST, "/log-keys", Some(body));
    for bad in [
        json!({ "name": "a", "may": "write", "sites": ["shop"] }),
        json!({ "name": "a", "may": "read", "sites": ["https://shop.example"] }),
        json!({ "name": "a", "may": "write", "sites": (0..21).map(|n| format!("https://s{n}.example")).collect::<Vec<_>>() }),
    ] {
        let (s, v) = make(bad).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["fields"]["sites"].is_string(), "{v}");
    }
    let sites = ["https://Shop.example/", "https://shop.example", " "];
    let (_, made) = make(json!({ "name": "Shop", "may": "write", "sites": sites })).await;
    assert_eq!(made["sites"], json!(["https://shop.example"]));
    let key = made["key"].as_str().unwrap().to_owned();
    let post = async |key: &str, origin: Option<&str>| {
        let mut headers = vec![("x-api-key", key)];
        headers.extend(origin.map(|o| ("origin", o)));
        let body = Some(json!({ "message": "Hi" }));
        let path = "/api/logs/v1/ingest";
        w.h.call_with(Method::POST, path, body, None, &headers)
            .await
            .0
    };
    assert_eq!(
        post(&key, Some("https://shop.example")).await,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        post(&key, Some("https://evil.example")).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(post(&key, None).await, StatusCode::FORBIDDEN);
    let anywhere = w.key("write").await;
    assert_eq!(
        post(&anywhere, Some("https://evil.example")).await,
        StatusCode::ACCEPTED
    );

    // A key that reads stays on a server.
    let read = w.key("read").await;
    let headers = [
        ("x-api-key", read.as_str()),
        ("origin", "https://shop.example"),
    ];
    let path = "/api/logs/v1/logs";
    let (s, _) = w.h.call_with(Method::GET, path, None, None, &headers).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(w.feed(&read, "").await.0, StatusCode::OK);
    w.h.drop().await;
}

#[tokio::test]
async fn what_breaks_in_a_portal_is_for_platform_admins() {
    let w = world().await;
    let errors = json!([
        { "name": "TypeError", "message": "x of undefined", "stack": "at Page", "component": "Panel", "page": "/o/acme/runs?token=abc", "release": "1" },
        { "name": " " },
    ]);
    let (s, v) = w
        .call(
            &w.member,
            Method::POST,
            OWN,
            Some(json!({ "errors": errors })),
        )
        .await;
    assert_eq!((s, &v["saved"]), (StatusCode::ACCEPTED, &json!(1)), "{v}");
    let say = |source: &str, kind: &str| {
        let data = json!({ "title": "Error", "values": { "errors": errors, "person": "p1" } });
        Envelope::new(kind, source, "platform", "platform", 0, data)
    };
    let heard = say("tests", "tests.screen-errors.created");
    for ev in [
        heard.clone(),
        heard,
        say("tests", "crm.screen-errors.created"),
        say("tests", "tests.bugs.created"),
        Envelope::new(
            "hr.server-errors.created",
            "hr",
            "platform",
            "platform",
            0,
            json!({ "values": { "errors": [
            { "name": "Panic", "message": "index out of bounds", "component": "GET /api/o/{org}/m/{module}" }], "person": "" } }),
        ),
    ] {
        w.h.send(ev).await;
    }
    let empty = Envelope::new(
        "tech.screen-errors.created",
        "tech",
        "platform",
        "",
        0,
        json!({}),
    );
    w.h.send(empty).await;

    for who in [&w.owner, &w.member] {
        assert_eq!(
            w.code(who, Method::GET, OWN, json!({})).await,
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        w.groups("").await["total"],
        0,
        "not among the organization's errors"
    );
    let admin = sso("root@dashapp.cloud", true);
    let (s, all) = w.call(&admin, Method::GET, OWN, None).await;
    assert_eq!((s, &all["total"]), (StatusCode::OK, &json!(3)), "{all}");
    assert_eq!(all["apps"], json!(["hr", "logs", "tests"]));
    let server = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["app"] == "hr");
    assert_eq!(server.unwrap()["platform"], "server");
    let mine = all["items"].as_array().unwrap().iter();
    let mut mine = mine.filter(|g| g["app"] == "tests");
    let mine = mine.next().unwrap();
    assert_eq!(
        (&mine["count"], &mine["page"]),
        (&json!(1.0), &json!("/o/acme/runs?token=[hidden]"))
    );
    let one = format!("{OWN}/{}", mine["id"].as_str().unwrap());
    let (bug, decided) = (format!("{one}/bug"), json!({ "status": "resolved" }));
    for (method, path, body) in [
        (Method::GET, &one, json!({})),
        (Method::PUT, &one, decided.clone()),
        (Method::POST, &bug, json!({})),
    ] {
        let code = w.code(&w.owner, method.clone(), path, body.clone()).await;
        assert_eq!(code, StatusCode::FORBIDDEN);
        let code = w.code(&admin, method, path, body).await;
        assert_eq!(code, StatusCode::OK);
    }
    assert_eq!(w.told("logs.error-decisions.created").await.len(), 0);
    let asked = w.told("logs.bug-requests.created").await;
    assert_eq!(
        asked[0]["app"], "tests",
        "for the Tests portal of the organization in view"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn phone_apps_errors_are_among_dashapps_own() {
    let w = world().await;
    let error = json!({ "name": "java.lang.IllegalStateException", "message": "No route", "component": "phone app", "page": "orders/:id", "release": "1.4.0",
        "stack": "Casa (acme), food app · Pixel 8 · Android 15 · ended the app, 1 times\nat cloud.dashapp.mobile.Shell.draw(Shell.kt:88)" });
    let say = |kind: &str, platform: &str| {
        let values = json!({ "errors": [error], "person": "p1", "platform": platform });
        let data = json!({ "title": "Errors", "values": values });
        Envelope::new(kind, "mobile", "platform", "platform", 0, data)
    };
    w.h.send(say("mobile.screen-errors.created", "android"))
        .await;
    let admin = sso("root@dashapp.cloud", true);
    let (s, all) = w.call(&admin, Method::GET, OWN, None).await;
    assert_eq!((s, &all["total"]), (StatusCode::OK, &json!(1)), "{all}");
    let one = &all["items"][0];
    assert_eq!(
        [
            &one["app"],
            &one["platform"],
            &one["releases"][0],
            &one["page"]
        ],
        ["mobile", "android", "1.4.0", "orders/:id"]
    );
    let path = format!("{OWN}/{}", one["id"].as_str().unwrap());
    let (_, v) = w.call(&admin, Method::GET, &path, None).await;
    assert!(v.to_string().contains("Pixel 8"), "{v}");
    // A server's error is a server's, whatever else is said.
    w.h.send(say("mobile.server-errors.created", "windows"))
        .await;
    let (_, all) = w.call(&admin, Method::GET, OWN, None).await;
    assert_eq!(all["items"][0]["platform"], "server");
    w.h.drop().await;
}

#[tokio::test]
async fn ai_apps_sort_out_errors_too() {
    let w = world().await;
    w.ai_for_everyone().await;
    w.send(vec![oops(1, "asha@acme.com", "1.0")]).await;
    let mut max = w.h.mcp_as(ORG, "max@acme.com", true).await;
    let list = max
        .call("error_groups", json!({ "org": ORG }))
        .await
        .unwrap();
    let id = id(&list, 0);
    let one = max
        .call("error_group", json!({ "org": ORG, "id": id }))
        .await
        .unwrap();
    assert_eq!(one["stack"], "at pay");
    let why = "It is fixed in 1.1";
    let asked = json!({ "org": ORG, "id": id, "reason": why });
    max.call("open_error_bug", asked).await.unwrap();
    let done = json!({ "org": ORG, "id": id, "status": "resolved", "reason": why });
    let done = max.call("decide_error_group", done).await.unwrap();
    assert_eq!(done["status"], "resolved");
    w.h.drop().await;
}
