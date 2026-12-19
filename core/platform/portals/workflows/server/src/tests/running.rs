//! Runs from start to end: every step, failures, limits and the controls.

use super::*;

#[tokio::test]
async fn a_run_goes_through_branches_loops_and_data() {
    let w = World::new().await;
    let only = json!([{ "left": "{{item.line}}", "op": "contains", "right": "ravi" }]);
    let enough =
        json!([{ "left": "{{steps.each.count}}", "op": "gte", "right": "{{vars.least}}" }]);
    let d = draw(
        &[
            (
                "list",
                "set_values",
                set(json!({ "names": "{{input.names}}", "least": 2 })),
            ),
            ("each", "loop", json!({ "items": "{{vars.names}}" })),
            (
                "say",
                "set_values",
                set(json!({ "line": "{{index}}: {{item}}" })),
            ),
            ("big", "condition", json!({ "rules": enough })),
            (
                "which",
                "switch",
                json!({ "value": "{{steps.each.items.1.line}}",
                    "options": [{ "key": "ravi", "label": "Ravi", "when": "1: Ravi" }] }),
            ),
            (
                "only",
                "change_data",
                json!({ "list": "{{steps.each.items}}", "operation": "filter", "rules": only }),
            ),
            (
                "end",
                "finish",
                json!({ "output": "{{steps.only.items}}", "message": "Done" }),
            ),
            ("small", "finish", json!({ "status": "failed" })),
        ],
        &[
            "start>list",
            "list>each",
            "each.each>say",
            "each.done>big",
            "big.no>small",
            "big.yes>which",
            "which.ravi>only",
            "which.other>small",
            "only>end",
        ],
    );
    let d = with_inputs(
        d,
        json!([{ "key": "names", "kind": "longtext", "required": true }]),
    );
    let run = w.whole(&d, json!({ "names": "Asha\nRavi" })).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert_eq!(run["output"], json!([{ "line": "1: Ravi" }]));
    assert_eq!(
        step(&run, "each[0]/say")["output"],
        json!({ "line": "0: Asha" })
    );
    assert_eq!(step(&run, "each")["output"]["count"], 2);
    assert_eq!(step(&run, "big")["exit"], "yes");
    assert!(step(&run, "list")["startedAt"].is_string());
    // The end is told to other portals.
    let told = w.sent("workflows.runs.updated").await.pop().unwrap();
    assert_eq!(told.data["values"]["status"], "succeeded");
    // Missing inputs are named.
    let id = w.live("Again", &d).await;
    let (s, v) = w
        .call(
            CEO,
            Method::POST,
            &format!("~/flows/{id}/run"),
            Some(json!({})),
        )
        .await;
    assert!(s.is_client_error());
    assert!(v["fields"]["names"].is_string(), "{v}");
    // Fewer names than needed ends it as failed.
    let run = w.run(CEO, &id, json!({ "names": "Asha" })).await;
    let run = w.after(&run).await;
    assert_eq!(run["status"], "failed", "{run}");
    w.h.drop().await;
}

#[tokio::test]
async fn lists_can_be_changed_without_ai() {
    let w = World::new().await;
    let list = json!([{ "n": 3 }, { "n": 1 }, { "n": 3 }]);
    for (mut config, want) in [
        (
            json!({ "operation": "sort", "field": "n" }),
            json!([{ "n": 1 }, { "n": 3 }, { "n": 3 }]),
        ),
        (
            json!({ "operation": "sort", "field": "n", "direction": "desc" }),
            json!([{ "n": 3 }, { "n": 3 }, { "n": 1 }]),
        ),
        (
            json!({ "operation": "limit", "limit": 1 }),
            json!([{ "n": 3 }]),
        ),
        (
            json!({ "operation": "unique", "field": "n" }),
            json!([{ "n": 3 }, { "n": 1 }]),
        ),
        (
            json!({ "operation": "pick", "field": "n" }),
            json!([3, 1, 3]),
        ),
        (json!({ "operation": "count" }), list.clone()),
    ] {
        config["list"] = json!(list.to_string());
        let run = w.whole(&single("change_data", config), json!({})).await;
        let out = &step(&run, "a")["output"];
        assert_eq!(out["items"], want, "{run}");
        assert_eq!(out["count"], json!(want.as_array().unwrap().len()));
    }
    // An empty list goes straight on.
    let d = draw(
        &[
            ("l", "loop", json!({ "items": "{{input.none}}" })),
            ("x", "merge", json!({})),
        ],
        &["start>l", "l.each>x"],
    );
    let d = with_inputs(d, json!([{ "key": "none", "kind": "text" }]));
    let run = w.whole(&d, json!({})).await;
    assert_eq!(run["status"], "succeeded");
    assert_eq!(
        step(&run, "l")["output"],
        json!({ "items": [], "count": 0, "failed": 0 })
    );
    w.h.drop().await;
}

/// A local server that answers `/ok` with JSON, `/big` with too much and everything else with a failure.
pub async fn server() -> (String, tokio::task::JoinHandle<()>) {
    use axum::routing::any;
    let echo = |h: axum::http::HeaderMap, body: String| async move {
        let kind = h.get("content-type").and_then(|v| v.to_str().ok());
        axum::Json(json!({ "got": body, "type": kind }))
    };
    let app = axum::Router::new()
        .route("/ok", any(echo))
        .route("/big", any(|| async { "x".repeat(300_000) }))
        .route("/text", any(|| async { "plain" }))
        .fallback(|| async { (StatusCode::BAD_GATEWAY, "upstream is down") });
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (base, task)
}

fn web(path: &str, more: Value) -> Value {
    let mut config = json!({ "url": format!("https://api.example.com/{path}") });
    for (k, v) in more.as_object().unwrap() {
        config[k] = v.clone();
    }
    config
}

#[tokio::test]
async fn web_requests_answer_retry_and_fail() {
    let (base, server) = server().await;
    let w = World::reaching(Some(base)).await;
    let post = web(
        "ok",
        json!({ "method": "POST", "headers": rows(json!({ "x-one": "1" })), "body": "{\"a\": 1}" }),
    );
    let run = w.whole(&single("http", post.clone()), json!({})).await;
    let out = &step(&run, "a")["output"];
    assert_eq!(out["status"], 200, "{run}");
    assert_eq!(out["body"]["type"], "application/json");
    let run = w
        .whole(&single("http", web("text?x=1", json!({}))), json!({}))
        .await;
    assert_eq!(step(&run, "a")["output"]["body"], "plain");
    let secret = json!({ "headers": rows(json!({ "Authorization": "Bearer x" })) });
    for (config, why) in [
        (web("big", json!({})), "256 KB"),
        (web("down", json!({})), "502"),
        (json!({ "url": "https://localhost/ok" }), "public"),
        (web("ok", secret), "Integrations"),
    ] {
        let d = single("http", config);
        let (s, v) = w
            .call(
                CEO,
                Method::POST,
                "~/flows",
                Some(json!({ "name": "Bad", "drawing": d })),
            )
            .await;
        assert!(s.is_success(), "{v}");
        // What is wrong in the drawing already stops it going live; the rest fails the run.
        if v["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["level"] == "error")
        {
            assert!(v["issues"].to_string().contains(why), "{why}: {v}");
            continue;
        }
        let run = w.whole(&d, json!({})).await;
        assert_eq!(run["status"], "failed");
        says(&run, why);
    }
    // Tries again later, then leaves by the error exit.
    let again = json!({ "retries": 1, "retryWait": 5, "onError": "branch" });
    let d = draw(
        &[
            ("a", "http", web("down", again)),
            (
                "note",
                "set_values",
                set(json!({ "why": "{{steps.a.error}}" })),
            ),
        ],
        &["start>a", "a.error>note"],
    );
    let run = w.whole(&d, json!({})).await;
    assert_eq!(run["status"], "waiting", "{run}");
    assert_eq!(step(&run, "a")["wait"], "retry");
    w.skip_time().await;
    let run = w.after(&text(&run["id"])).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert_eq!(step(&run, "a")["attempt"], 2);
    assert!(text(&step(&run, "note")["output"]["why"]).contains("502"));
    // Carries on without a result.
    let d = draw(
        &[
            ("a", "http", web("down", json!({ "onError": "continue" }))),
            ("b", "merge", json!({})),
        ],
        &["start>a", "a>b"],
    );
    assert_eq!(w.whole(&d, json!({})).await["status"], "succeeded");
    // A loop that goes on when an item fails.
    let d = draw(
        &[
            (
                "l",
                "loop",
                json!({ "items": "ok\ndown", "keepGoing": true }),
            ),
            (
                "a",
                "http",
                json!({ "url": "https://api.example.com/{{item}}" }),
            ),
        ],
        &["start>l", "l.each>a"],
    );
    let run = w.whole(&d, json!({})).await;
    assert_eq!(step(&run, "l")["output"]["failed"], 1, "{run}");
    // A test changes nothing outside.
    let id = w.draft(CEO, "Test", &single("http", post)).await;
    let v = w
        .post(
            CEO,
            &format!("~/flows/{id}/run"),
            json!({ "test": true, "inputs": {} }),
        )
        .await;
    let run = w.after(&text(&v["id"])).await;
    assert_eq!(step(&run, "a")["output"]["test"], true, "{run}");
    server.abort();
    w.h.drop().await;
}

#[tokio::test]
async fn pause_resume_stop_retry_and_run_again() {
    let w = World::new().await;
    let d = draw(
        &[
            ("w", "delay", json!({ "amount": 1 })),
            ("b", "set_values", set(json!({ "x": 1 }))),
        ],
        &["start>w", "w>b"],
    );
    let run = w.whole(&d, json!({})).await;
    let id = text(&run["id"]);
    let act = |what: &str| format!("~/flow-runs/{id}/{what}");
    assert_eq!(
        w.post(CEO, &act("pause"), json!({})).await["status"],
        "paused"
    );
    // Its time comes while it is paused: it goes on once resumed.
    w.skip_time().await;
    assert_eq!(w.after(&id).await["status"], "paused");
    w.post(CEO, &act("resume"), json!({})).await;
    assert_eq!(w.after(&id).await["status"], "succeeded");
    for (what, why) in [
        ("pause", "not ended"),
        ("resume", "not paused"),
        ("stop", "already ended"),
        ("retry", "failed or stopped"),
    ] {
        let (s, said) = w.refused(CEO, Method::POST, &act(what), json!({})).await;
        assert_eq!((s, said.contains(why)), (409, true), "{what}: {said}");
    }
    assert_eq!(
        w.refused(CEO, Method::POST, &act("dance"), json!({}))
            .await
            .0,
        404
    );
    let again = w.post(ADMIN, &act("rerun"), json!({})).await;
    assert_eq!(again["trigger"], "again");
    assert_eq!(again["startedBy"], ADMIN);
    let again = text(&again["id"]);
    assert_eq!(w.after(&again).await["status"], "waiting");
    let stopped = w
        .post(CEO, &format!("~/flow-runs/{again}/stop"), json!({}))
        .await;
    assert_eq!(stopped["status"], "stopped");
    says(&stopped, CEO);
    assert_eq!(step(&w.after(&again).await, "w")["status"], "stopped");
    w.post(CEO, &format!("~/flow-runs/{again}/retry"), json!({}))
        .await;
    assert_eq!(w.after(&again).await["status"], "waiting");
    // Stars, once it has ended.
    let open = format!("~/flow-runs/{again}/rate");
    assert_eq!(
        w.refused(CEO, Method::POST, &open, json!({ "stars": 5 }))
            .await
            .0,
        409
    );
    assert_eq!(
        w.refused(CEO, Method::POST, &act("rate"), json!({ "stars": 9 }))
            .await
            .0,
        400
    );
    w.post(CEO, &act("rate"), json!({ "stars": 4, "comment": "Good" }))
        .await;
    let run = w.after(&id).await;
    assert_eq!(
        (&run["rating"], &run["comment"]),
        (&json!(4), &json!("Good"))
    );
    w.h.drop().await;
}

/// The run looks as if its worker died an hour ago in the middle of step `a`.
async fn cut_off(w: &World, run: &str) {
    let s = store::of(&w.h.records);
    let long_ago = later(-3600);
    s.raw(store::STEPS)
        .update_one(
            doc! { "run": run, "key": "a" },
            doc! { "$set": { "status": "running", "exit": null, "startedAt": long_ago } },
        )
        .await
        .unwrap();
    s.raw(store::RUNS)
        .update_one(
            doc! { "_id": run },
            doc! { "$set": { "status": "running", "touchedAt": long_ago, "finishedAt": null } },
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn a_run_survives_a_restart() {
    let w = World::new().await;
    let d = draw(
        &[
            ("a", "set_values", set(json!({ "x": 1 }))),
            ("b", "set_values", set(json!({ "y": 2 }))),
        ],
        &["start>a", "a>b"],
    );
    let run = text(&w.whole(&d, json!({})).await["id"]);
    let s = store::of(&w.h.records);
    s.raw(store::STEPS)
        .delete_one(doc! { "run": &run, "key": "b" })
        .await
        .unwrap();
    cut_off(&w, &run).await;
    w.tick().await;
    let v = w.after(&run).await;
    assert_eq!(v["status"], "succeeded", "{v}");
    assert_eq!(step(&v, "a")["attempt"], 2);
    assert_eq!(step(&v, "b")["output"], json!({ "y": 2 }));
    // A request that changes something is not sent twice on its own.
    let d = single("http", web("x", json!({ "method": "POST" })));
    let run = text(&w.whole(&d, json!({})).await["id"]);
    cut_off(&w, &run).await;
    w.tick().await;
    says(&w.after(&run).await, "may or may not");
    // Brought back again and again: given up.
    cut_off(&w, &run).await;
    s.raw(store::RUNS)
        .update_one(doc! { "_id": &run }, doc! { "$set": { "revived": 9 } })
        .await
        .unwrap();
    w.tick().await;
    assert_eq!(w.after(&run).await["status"], "failed");
    w.h.drop().await;
}

#[tokio::test]
async fn limits_stop_or_hold_a_run() {
    let w = World::new().await;
    let mut d = draw(
        &[
            ("l", "loop", json!({ "items": "1\n2\n3\n4\n5\n6" })),
            ("x", "merge", json!({})),
        ],
        &["start>l", "l.each>x"],
    );
    d.limits.max_steps = 3;
    let run = w.whole(&d, json!({})).await;
    assert_eq!(run["status"], "failed", "{run}");
    says(&run, "limit");
    // One at a time: the second stands in line, or is refused.
    let mut d = single("delay", json!({ "amount": 1 }));
    d.limits.at_once = 1;
    let id = w.live("Line", &d).await;
    let first = w.run(CEO, &id, json!({})).await;
    w.after(&first).await;
    let second = w.run(CEO, &id, json!({})).await;
    assert_eq!(w.after(&second).await["status"], "queued");
    w.post(CEO, &format!("~/flow-runs/{first}/stop"), json!({}))
        .await;
    w.tick().await;
    assert_eq!(w.after(&second).await["status"], "waiting");
    d.limits.when_busy = "skip".into();
    let id = w.live("Skip", &d).await;
    let first = w.run(CEO, &id, json!({})).await;
    w.after(&first).await;
    let path = format!("~/flows/{id}/run");
    let (_, said) = w.refused(CEO, Method::POST, &path, json!({})).await;
    assert!(said.contains("already running"), "{said}");
    d.limits.at_once = 0;
    d.limits.runs_per_day = 1;
    let id = w.live("Daily", &d).await;
    w.run(CEO, &id, json!({})).await;
    let path = format!("~/flows/{id}/run");
    let (_, said) = w.refused(CEO, Method::POST, &path, json!({})).await;
    assert!(said.contains("24 hours"), "{said}");
    w.h.drop().await;
}

#[tokio::test]
async fn pausing_everything_holds_every_run() {
    let w = World::new().await;
    let id = w
        .live("Wait", &single("delay", json!({ "amount": 1 })))
        .await;
    let held = w.run(CEO, &id, json!({})).await;
    let own = w.run(CEO, &id, json!({})).await;
    w.work().await;
    w.post(CEO, &format!("~/flow-runs/{own}/pause"), json!({}))
        .await;
    assert_eq!(
        w.refused(ASHA, Method::POST, "~/flow-settings/pause-all", json!({}))
            .await
            .0,
        403
    );
    w.post(ADMIN, "~/flow-settings/pause-all", json!({})).await;
    assert_eq!(w.after(&held).await["status"], "paused");
    let settings = w.get(CEO, "~/flow-settings").await;
    assert!(settings.to_string().contains(ADMIN), "{settings}");
    for (path, body) in [
        (format!("~/flows/{id}/run"), json!({})),
        (format!("~/flow-runs/{held}/resume"), json!({})),
    ] {
        let (s, said) = w.refused(CEO, Method::POST, &path, body).await;
        assert_eq!((s, said.contains("paused")), (409, true), "{said}");
    }
    w.post(ADMIN, "~/flow-settings/resume-all", json!({})).await;
    assert_eq!(w.after(&held).await["status"], "waiting");
    // What a person paused on their own stays paused.
    assert_eq!(w.after(&own).await["status"], "paused");
    w.h.drop().await;
}

#[tokio::test]
async fn old_runs_are_removed_and_a_broken_end_is_mailed() {
    let w = World::new().await;
    let run = text(&w.whole(&single("merge", json!({})), json!({})).await["id"]);
    assert_eq!(
        crate::runs::clean_up(&w.h.records, "acme").await.unwrap(),
        0
    );
    let s = store::of(&w.h.records);
    s.raw(store::RUNS)
        .update_one(
            doc! { "_id": &run },
            doc! { "$set": { "finishedAt": later(-400 * 86_400) } },
        )
        .await
        .unwrap();
    assert_eq!(
        crate::runs::clean_up(&w.h.records, "acme").await.unwrap(),
        1
    );
    let left = s
        .raw(store::STEPS)
        .count_documents(doc! { "run": &run })
        .await
        .unwrap();
    assert_eq!(left, 0);
    // Nobody watches a run that an event started, so its owner hears of the failure.
    let mut d = single(
        "finish",
        json!({ "status": "failed", "message": "Too late" }),
    );
    d.starts.events = serde_json::from_value(json!([{ "event": "crm.leads.created" }])).unwrap();
    w.live("Broken", &d).await;
    let ev = event(
        "crm.leads.created",
        "acme",
        0,
        "l1",
        json!({ "name": "Sam" }),
        json!([]),
    );
    w.h.send(ev).await;
    w.work().await;
    let mails = w.sent("workflows.messages.created").await;
    let mail = &mails.last().expect("no mail").data["values"];
    assert_eq!(mail["recipient"], CEO);
    assert!(text(&mail["subject"]).contains("Broken"), "{mail}");
    w.h.drop().await;
}
