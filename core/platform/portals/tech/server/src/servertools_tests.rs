//! The server tools' pages against a stand-in for the worker, which writes down what Tech asked it.

use crate::Tech;
use crate::servertools::{ServerTools, sweep};
use crate::settings::SERVER_PLACE;
use crate::store::save_section;
use crate::tests::{ORG, World, world_of};
use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::events::OUTBOX;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tower::ServiceExt as _;

const TOKEN: &str = "a-token-of-the-tests-0123456789";

#[derive(Default)]
struct Stand {
    /// Method and path, who for, and the body.
    asked: Mutex<Vec<(String, String, Bytes)>>,
    backups: Mutex<Value>,
    busy: Mutex<bool>,
}

type Shared = Arc<Stand>;

async fn answer(State(s): State<Shared>, h: HeaderMap, req: Request) -> Response {
    let word = |k: &str| {
        let v = h.get(k).and_then(|v| v.to_str().ok());
        v.unwrap_or_default().to_owned()
    };
    let path = req.uri().path_and_query().unwrap().to_string();
    let what = format!("{} {path}", req.method());
    let body = axum::body::to_bytes(req.into_body(), 32 << 20)
        .await
        .unwrap();
    s.asked
        .lock()
        .unwrap()
        .push((what.clone(), word("x-internal-actor"), body));
    if word("authorization") != format!("Bearer {TOKEN}") {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "no" }))).into_response();
    }
    if what.ends_with("/file") {
        return ([("content-length", "5")], "bytes").into_response();
    }
    if what.contains("/stop") {
        let why =
            json!({ "error": "Everything depends on this one: it can be restarted, not stopped." });
        return (StatusCode::CONFLICT, Json(why)).into_response();
    }
    if what.contains("/odd") {
        return (StatusCode::BAD_REQUEST, "not json").into_response();
    }
    let job = s.busy.lock().unwrap().then(|| json!({ "kind": "backup" }));
    Json(match what.as_str() {
        "GET /status" => json!({ "databases": ["platform-mongo", "mongo"], "job": job }),
        "GET /containers?usage=true" => {
            let cpu = if *s.busy.lock().unwrap() { 9.0 } else { 3.0 };
            let used = |cpu: f64, memory: f64| json!({ "cpu": cpu, "memory": memory });
            json!({ "containers": [
                { "service": "portal-crm", "usage": used(cpu, 10.0) }, { "service": "mongo", "usage": used(1.0, 50.0) },
                { "service": "portal-hr", "usage": null }, { "service": "", "usage": used(1.0, 1.0) },
            ] })
        }
        "GET /backups" => json!({ "backups": *s.backups.lock().unwrap() }),
        _ => json!({ "ok": true }),
    })
    .into_response()
}

async fn stand() -> (Shared, String) {
    let s = Shared::default();
    *s.backups.lock().unwrap() = json!([]);
    let app = Router::new().fallback(answer).with_state(s.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (s, at)
}

/// A request with a body as it is; the answer with its heads and bytes.
async fn raw(
    w: &World,
    method: Method,
    path: &str,
    body: Vec<u8>,
) -> (StatusCode, HeaderMap, Bytes) {
    let req = Request::builder()
        .method(method)
        .uri(format!("/api/o/{ORG}/tech{path}"))
        .header(
            "cookie",
            format!("{}={}", portal_engine::auth::COOKIE, w.root),
        )
        .header("x-portal-request", "1")
        .body(Body::from(body))
        .unwrap();
    let res = w.h.app.clone().oneshot(req).await.unwrap();
    let (head, body) = res.into_parts();
    let body = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    (head.status, head.headers, body)
}

async fn world(base: &str, token: &str) -> World {
    world_of(Tech {
        tools: ServerTools::at(base, token),
        ..Tech::default()
    })
    .await
}

fn asked(s: &Shared) -> Vec<String> {
    let mut all = s.asked.lock().unwrap();
    all.drain(..).map(|(what, _, _)| what).collect()
}

#[tokio::test]
async fn only_platform_admins_reach_the_tools_and_each_action_is_told() {
    let (s, at) = stand().await;
    let w = world(&at, TOKEN).await;
    let why = Some(json!({ "reason": "a test" }));
    for (method, path) in [
        (Method::GET, "/server-tools"),
        (Method::GET, "/server-tools/backups"),
        (Method::GET, "/server-tools-file/b1"),
        (Method::GET, "/server-tools-app/food/1.0.0/a.apk"),
        (Method::POST, "/server-tools/installers/build"),
        (Method::POST, "/server-tools/backups"),
        (Method::POST, "/server-tools/commands/disk"),
        (Method::POST, "/server-tools/containers/portal-crm/stop"),
        (Method::POST, "/server-tools-piece/u1?at=0"),
    ] {
        for who in [&w.owner, &w.dev] {
            let body = (method == Method::POST).then(|| json!({ "reason": "mine" }));
            let (code, r) = w.call(who, method.clone(), path, body).await;
            assert_eq!(code, StatusCode::FORBIDDEN, "{method} {path}: {r}");
        }
    }
    assert!(asked(&s).is_empty(), "nothing went on to the tools");

    let (_, all) = w.call(&w.root, Method::GET, "/server-tools", None).await;
    assert_eq!(all["reachable"], true, "{all}");
    assert_eq!(all["schedule"]["enabled"], false);
    assert_eq!(all["installerRule"], json!({ "auto": false, "keep": 5 }));
    assert_eq!(all["locked"], false);
    let path = "/server-tools/containers/portal-crm/logs?tail=50";
    let (code, _) = w.call(&w.root, Method::GET, path, None).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(
        asked(&s).last().unwrap(),
        "GET /containers/portal-crm/logs?usage=false&tail=50"
    );

    let post = |path: &'static str| w.call(&w.root, Method::POST, path, why.clone());
    let (code, r) = post("/server-tools/clone").await;
    assert_eq!((code, &r["ok"]), (StatusCode::OK, &json!(true)));
    let last = s.asked.lock().unwrap().pop().unwrap();
    assert_eq!(
        (last.0.as_str(), last.1.as_str()),
        ("POST /clone", "root@dashapp.cloud")
    );
    let sent: Value = serde_json::from_slice(&last.2).unwrap();
    assert!(sent["known"].is_array(), "{sent}");
    let (code, r) = post("/server-tools/containers/rabbitmq/stop").await;
    assert_eq!(code, StatusCode::CONFLICT);
    assert!(r["error"].as_str().unwrap().contains("not stopped"), "{r}");
    let (code, r) = post("/server-tools/commands/odd").await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    assert_eq!(r["error"], "The server tools could not do this.");
    asked(&s);
    for bad in [
        "status",
        "backups/../status",
        "backups//x",
        "backups/a%2Fb/%2e%2e",
        "backups/b1/file",
    ] {
        let path = format!("/server-tools/{bad}");
        let (code, _) = w.call(&w.root, Method::GET, &path, None).await;
        assert_eq!(code, StatusCode::NOT_FOUND, "{bad}");
    }
    assert!(asked(&s).is_empty());

    let outbox = w.h.records.db.collection::<Document>(OUTBOX);
    let which = doc! { "routingKey": "tech.server-actions.created" };
    assert_eq!(outbox.count_documents(which).await.unwrap(), 3);
    w.h.drop().await;
}

#[tokio::test]
async fn files_go_through_whole_and_the_code_guards_every_change() {
    let (s, at) = stand().await;
    let w = world(&at, TOKEN).await;
    let big = vec![7_u8; 1 << 20];
    let w = &w;
    let send = |path: &'static str, body: Vec<u8>| raw(w, Method::POST, path, body);
    assert_eq!(
        send("/server-tools-piece/u1?at=16", big.clone()).await.0,
        StatusCode::OK
    );
    let last = s.asked.lock().unwrap().pop().unwrap();
    assert_eq!(last.0, "POST /uploads/u1?at=16");
    assert_eq!(last.2.len(), big.len());
    assert_eq!(
        send("/server-tools-piece/a.b?at=0", vec![1]).await.0,
        StatusCode::NOT_FOUND
    );

    let get = |path: &'static str| raw(w, Method::GET, path, Vec::new());
    let (code, headers, body) = get("/server-tools-file/b1").await;
    assert_eq!((code, &body[..]), (StatusCode::OK, &b"bytes"[..]));
    assert_eq!(
        headers["content-disposition"],
        "attachment; filename=\"backup-b1.archive.gz\""
    );
    assert_eq!(headers["content-length"], "5");
    assert_eq!(get("/server-tools-file/b.1").await.0, StatusCode::NOT_FOUND);
    asked(&s);
    let (code, headers, body) = get("/server-tools-app/food/1.0.0/DashApp-Food-1.0.0.apk").await;
    assert_eq!((code, &body[..]), (StatusCode::OK, &b"bytes"[..]));
    assert_eq!(
        headers["content-disposition"],
        "attachment; filename=\"DashApp-Food-1.0.0.apk\""
    );
    assert_eq!(
        headers["content-type"],
        "application/vnd.android.package-archive"
    );
    let (_, headers, _) = get("/server-tools-app/tracker/1.0.0/a.exe").await;
    assert_eq!(headers["content-type"], "application/octet-stream");
    for no in [
        "/server-tools-app/food/1.0.0/..%2Fa",
        "/server-tools-app/food/%2E%2E/a.apk",
        "/server-tools-app/a.b/1.0.0/a.apk",
    ] {
        assert_eq!(get(no).await.0, StatusCode::NOT_FOUND, "{no}");
    }
    assert_eq!(
        asked(&s),
        [
            "GET /installers/food/1.0.0/DashApp-Food-1.0.0.apk/file",
            "GET /installers/tracker/1.0.0/a.exe/file"
        ]
    );

    // With the code of the server's keys on, looking stays open and changing does not.
    let locks = w.h.records.db.collection::<Document>("tech_unlocks");
    locks
        .insert_one(doc! { "_id": "setting", "on": true })
        .await
        .unwrap();
    asked(&s);
    let (_, all) = w.call(&w.root, Method::GET, "/server-tools", None).await;
    assert_eq!(all["locked"], true);
    assert_eq!(get("/server-tools-file/b1").await.0, StatusCode::FORBIDDEN);
    assert_eq!(
        send("/server-tools-piece/u1?at=0", vec![1]).await.0,
        StatusCode::FORBIDDEN
    );
    let why = Some(json!({ "reason": "a test" }));
    let (code, _) = w
        .call(&w.root, Method::POST, "/server-tools/backups", why)
        .await;
    assert_eq!(code, StatusCode::FORBIDDEN);
    assert_eq!(asked(&s), ["GET /status"]);
    let _ = w.h.records.db.drop().await;
}

#[tokio::test]
async fn a_server_without_tools_or_with_silent_ones_says_so() {
    let w = world("", "").await;
    let (_, all) = w.call(&w.root, Method::GET, "/server-tools", None).await;
    assert_eq!(all["configured"], false);
    let (code, _) = w
        .call(&w.root, Method::GET, "/server-tools/backups", None)
        .await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    sweep(&w.h.records, &ServerTools::default()).await.unwrap();

    let silent = ServerTools::at("http://127.0.0.1:1/", TOKEN);
    let w2 = world("http://127.0.0.1:1/", TOKEN).await;
    let (_, all) = w2.call(&w2.root, Method::GET, "/server-tools", None).await;
    assert_eq!(all["reachable"], false);
    assert_eq!(
        all["why"],
        "The server tools do not answer. Try again in a minute."
    );
    let on = json!({ "enabled": true, "frequency": "daily", "timeOfDay": "03:00", "weekday": 0, "keepLast": 3, "utcOffset": "+00:00" });
    save_section(&w2.h.records.db, SERVER_PLACE, "backups", &on, "r@x")
        .await
        .unwrap();
    assert!(sweep(&w2.h.records, &silent).await.is_err());

    // Their refusal of Tech's own token is not a sign-in problem of the person.
    let (_, at) = stand().await;
    let w3 = world(&at, "another-token-0123456789-0123").await;
    let (code, _) = w3
        .call(&w3.root, Method::GET, "/server-tools/audit", None)
        .await;
    assert_eq!(code, StatusCode::BAD_GATEWAY);
    for one in [w, w2, w3] {
        one.h.drop().await;
    }
}

#[tokio::test]
async fn the_schedule_starts_what_is_due_and_tells_of_a_failure() {
    let (s, at) = stand().await;
    let w = world(&at, TOKEN).await;
    let tools = ServerTools::at(&at, TOKEN);
    let run = || sweep(&w.h.records, &tools);
    run().await.unwrap();
    assert!(asked(&s).is_empty(), "both schedules are off at first");

    // Saved on the page of any organization, they are the server's.
    let put = |section: &str, body: Value| {
        let path = format!("/settings/{section}");
        let w = &w;
        async move { w.call(&w.root, Method::PUT, &path, Some(body)).await }
    };
    let on = json!({ "enabled": true, "frequency": "daily", "timeOfDay": "03:00", "weekday": 0, "keepLast": 3, "utcOffset": "+00:00" });
    assert_eq!(put("backups", on).await.0, StatusCode::OK);
    let (code, r) = put("installers", json!({ "auto": true, "keep": 99 })).await;
    assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    assert_eq!(
        put("installers", json!({ "auto": true, "keep": 4 }))
            .await
            .0,
        StatusCode::OK
    );
    let mine = crate::store::settings(&w.h.records.db, ORG).await.unwrap();
    assert!(mine.is_none(), "nothing was saved under the organization");

    run().await.unwrap();
    let done = asked(&s);
    let all = [
        "POST /installers/tidy",
        "GET /status",
        "GET /backups",
        "POST /backups",
        "POST /backups/prune",
    ];
    assert_eq!(done, all, "one job at a time");

    // The first database is done for today, the second one failed just now: it waits an hour, and the run says why.
    let now = crate::clock::now_ms();
    let b = |source: &str, status: &str, at: i64| json!({ "kind": "scheduled", "source": source, "status": status, "startedAt": at, "error": "no room" });
    let fine = b("platform-mongo", "completed", now);
    *s.backups.lock().unwrap() = json!([b("mongo", "failed", now), &fine]);
    let e = run().await.unwrap_err();
    assert_eq!(e, "The backup of mongo failed: no room");
    assert!(!asked(&s).contains(&"POST /backups".to_owned()));
    *s.backups.lock().unwrap() = json!([b("mongo", "failed", now - 2 * 3_600_000), fine]);
    assert!(run().await.is_err());
    assert!(asked(&s).contains(&"POST /backups".to_owned()));

    *s.busy.lock().unwrap() = true;
    run().await.unwrap();
    assert_eq!(asked(&s), ["POST /installers/tidy", "GET /status"]);
    *s.busy.lock().unwrap() = false;

    let mut operator = w.h.mcp().await;
    let args = json!({ "org": ORG });
    let text = operator.call("server_backups", args.clone()).await.unwrap();
    assert_eq!(text["schedule"]["keepLast"], 3, "{text}");
    assert_eq!(text["backups"].as_array().unwrap().len(), 2);
    let mut owner = w.h.mcp_as(ORG, "olga@acme.com", false).await;
    assert!(owner.call("server_backups", args).await.is_err());
    w.h.drop().await;
}

#[tokio::test]
async fn what_each_service_used_is_kept_by_the_hour() {
    let (s, at) = stand().await;
    let w = world(&at, TOKEN).await;
    let tools = ServerTools::at(&at, TOKEN);
    let seen = |more: &str| {
        let path = format!("/container-usage{more}");
        let w = &w;
        async move { w.call(&w.root, Method::GET, &path, None).await.1 }
    };
    assert_eq!(seen("").await["services"], json!([]));
    crate::usage::keep(&w.h.records, &ServerTools::default())
        .await
        .unwrap();
    for busy in [false, true] {
        *s.busy.lock().unwrap() = busy;
        crate::usage::keep(&w.h.records, &tools).await.unwrap();
    }
    let r = seen("?days=1").await;
    assert_eq!(
        r["services"],
        json!([
            { "name": "portal-crm", "cpu": 6.0, "cpuPeak": 9.0, "memory": 10.0, "memoryPeak": 10.0 },
            { "name": "mongo", "cpu": 1.0, "cpuPeak": 1.0, "memory": 50.0, "memoryPeak": 50.0 },
        ])
    );
    assert_eq!(
        (&r["chosen"], &r["days"]),
        (&json!("portal-crm"), &json!(1))
    );
    assert_eq!(r["points"][0]["cpu"], 6.0);
    let r = seen("?days=30&service=mongo").await;
    assert_eq!(
        (&r["chosen"], &r["points"][0]["memory"]),
        (&json!("mongo"), &json!(50.0))
    );
    assert_eq!(seen("?service=nobody").await["chosen"], "portal-crm");
    let (code, _) = w
        .call(&w.owner, Method::GET, "/container-usage", None)
        .await;
    assert_eq!(code, StatusCode::FORBIDDEN);
    let away = ServerTools::at("http://127.0.0.1:1", TOKEN);
    assert!(crate::usage::keep(&w.h.records, &away).await.is_err());
    w.h.drop().await;
}
