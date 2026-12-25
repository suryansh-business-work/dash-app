//! The platform team's end to end and stress tests: who may use them, what is asked of Integrations (played by
//! `serve`), the safety mode around a run, results that settle a run, the schedule and the timeouts, the limits of a
//! stress test, and what its runner may say. Against MongoDB (`TEST_MONGODB_URI`).

use crate::github::LINE;
use crate::tests::{ORG, World, world};
use crate::{e2e, stress};
use axum::http::{Method, StatusCode};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::asks::serve;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::RecordView;
use portal_engine::testing::sso;
use serde_json::{Value, json};

fn root() -> String {
    sso("root@dashapp.cloud", true)
}

fn ok(_: &Value) -> Result<Value, String> {
    Ok(json!({ "dispatched": true }))
}

fn minutes_ago(n: i64) -> DateTime {
    DateTime::from_millis(DateTime::now().timestamp_millis() - n * 60_000)
}

impl World {
    async fn as_root(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(&root(), method, path, body).await
    }

    /// What the platform team reads.
    async fn root_get(&self, path: &str) -> Value {
        let (s, v) = self.as_root(Method::GET, path, json!(null)).await;
        assert_eq!(s, StatusCode::OK, "{path}: {v}");
        v
    }

    /// Saves settings over the version that was read.
    async fn root_put(&self, path: &str, settings: Value) -> (StatusCode, Value) {
        let version = self.root_get(path).await["version"].clone();
        self.as_root(
            Method::PUT,
            path,
            json!({ "settings": settings, "version": version }),
        )
        .await
    }

    /// Delivers the events this portal queued of a kind, as the queue would.
    async fn relay(&self, prefix: &str) {
        let outbox = self.h.records.db.collection::<Document>(OUTBOX);
        let rows: Vec<Document> = outbox
            .find(doc! {})
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        for d in rows {
            if let Ok(ev) = serde_json::from_str::<Envelope>(d.get_str("body").unwrap_or_default())
                && ev.kind.starts_with(prefix)
            {
                self.h.send(ev).await;
            }
        }
    }

    async fn start_e2e(&self, body: Value) -> ((StatusCode, Value), Vec<Value>) {
        serve(
            &LINE,
            &self.h,
            ORG,
            self.as_root(Method::POST, "/e2e/runs", body),
            ok,
        )
        .await
    }

    async fn set_runs(&self, module: &str, changes: Document) {
        self.h
            .records
            .coll(module)
            .update_many(doc! {}, doc! { "$set": changes })
            .await
            .unwrap();
    }
}

fn e2e_settings(project: &str) -> Value {
    json!({
        "project": project, "repo": "acme/web", "workflow": "e2e.yml", "ref": "main", "suites": ["checkout"],
        "schedule": false, "frequency": "daily", "timeOfDay": "02:00", "weekday": 1,
        "muteMessages": true, "holdOtp": true, "purgeAfter": true, "testDomain": "test.example.com", "testPhone": "",
        "safetyMinutes": 90, "alert": true, "slackChannel": "C01BUILDS", "slackChannelName": "builds",
    })
}

fn stress_settings(project: &str) -> Value {
    json!({
        "enabled": true, "project": project, "repo": "acme/web", "workflow": "stress.yml", "ref": "main",
        "allowedHost": "staging.example.com", "maxUsers": 50, "maxDurationSeconds": 120, "abortErrorPercent": 40,
    })
}

fn stress_start(users: u32) -> Value {
    json!({ "scenario": "load", "users": users, "durationSeconds": 60, "rampSeconds": 10, "target": "https://api.staging.example.com/health" })
}

async fn safety_on(w: &World) -> bool {
    w.root_get("/e2e/runs").await["safety"]["values"]["active"] == json!(true)
}

/* ------------------------------------- end to end ------------------------------------- */

#[tokio::test]
async fn only_the_platform_team_reads_and_changes_the_end_to_end_settings() {
    let w = world().await;
    let project = w.project("Shop").await;
    for who in [&w.owner, &w.member] {
        for (m, path) in [
            (Method::GET, "/e2e/settings"),
            (Method::GET, "/e2e/runs"),
            (Method::GET, "/e2e/channels"),
            (Method::POST, "/e2e/safety/end"),
            (Method::POST, "/e2e/runs"),
        ] {
            let (s, v) = w.call(who, m, path, json!({})).await;
            assert_eq!(s, StatusCode::FORBIDDEN, "{path}: {v}");
        }
        let (s, _) = w
            .call(
                who,
                Method::PUT,
                "/e2e/settings",
                json!({ "settings": {}, "version": 0 }),
            )
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
    }
    let first = w.root_get("/e2e/settings").await;
    assert_eq!(
        (
            first["version"].clone(),
            first["settings"]["ref"].clone(),
            first["settings"]["safetyMinutes"].clone()
        ),
        (json!(0), json!("main"), json!(90))
    );
    // A mistake is said under its own field.
    for (edit, field) in [
        (json!({ "repo": "acme" }), "repo"),
        (json!({ "project": "nope" }), "project"),
        (json!({ "schedule": true, "project": "" }), "schedule"),
        (json!({ "alert": true, "slackChannel": "" }), "slackChannel"),
        (json!({ "timeOfDay": "7pm" }), "timeOfDay"),
        (json!({ "safetyMinutes": 5 }), "safetyMinutes"),
        (
            json!({ "purgeAfter": true, "testDomain": "" }),
            "purgeAfter",
        ),
    ] {
        let mut s = e2e_settings(&project);
        s.as_object_mut()
            .unwrap()
            .extend(edit.as_object().unwrap().clone());
        let (st, v) = w.root_put("/e2e/settings", s).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let (s, v) = w.root_put("/e2e/settings", e2e_settings(&project)).await;
    assert_eq!((s, v["version"].clone()), (StatusCode::OK, json!(1)), "{v}");
    // Someone else saved meanwhile.
    let (s, _) = w
        .as_root(
            Method::PUT,
            "/e2e/settings",
            json!({ "settings": e2e_settings(&project), "version": 0 }),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let again = w.root_get("/e2e/settings").await;
    assert_eq!(again["settings"]["repo"], "acme/web");
    w.h.drop().await;
}

#[tokio::test]
async fn a_run_is_started_through_integrations_with_the_safety_mode_around_it() {
    let w = world().await;
    let project = w.project("Shop").await;
    // Nothing is configured yet.
    let (s, v) = w.as_root(Method::POST, "/e2e/runs", json!({})).await;
    assert_eq!(
        (s, v["fields"]["repo"].is_string()),
        (StatusCode::UNPROCESSABLE_ENTITY, true),
        "{v}"
    );
    let (s, _) = w.root_put("/e2e/settings", e2e_settings(&project)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w.root_get("/e2e/runs").await["ready"], true);
    // A bad request is refused before anything is asked.
    for (body, field) in [
        (json!({ "project": "nope" }), "project"),
        (json!({ "ref": "a..b" }), "ref"),
        (json!({ "suites": [""] }), "suites"),
    ] {
        let ((s, v), asked) = w.start_e2e(body).await;
        assert_eq!(
            (s, asked.len()),
            (StatusCode::UNPROCESSABLE_ENTITY, 0),
            "{v}"
        );
        assert!(v["fields"][field].is_string(), "{v}");
    }

    let ((s, run), asked) = w
        .start_e2e(json!({ "suites": ["login", "cart"], "ref": "release/1" }))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{run}");
    let v = &run["values"];
    assert_eq!(
        (&v["status"], &v["trigger"], &v["startedBy"], &v["ref"]),
        (
            &json!("started"),
            &json!("manual"),
            &json!("root@dashapp.cloud"),
            &json!("release/1")
        )
    );
    assert_eq!(v["suites"], json!(["login", "cart"]));
    let dispatch = v["dispatchId"].as_str().unwrap().to_owned();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["kind"], "github.workflow-dispatch");
    assert_eq!(
        asked[0]["args"],
        json!({ "owner": "acme", "repo": "web", "workflow": "e2e.yml", "ref": "release/1",
            "inputs": { "dispatch_id": dispatch, "suites": "login,cart", "safety_mode": "true" } })
    );
    assert!(safety_on(&w).await);
    // One run at a time.
    let ((s, v), asked) = w.start_e2e(json!({})).await;
    assert_eq!((s, asked.len()), (StatusCode::CONFLICT, 0), "{v}");

    // Its results arrive with its id: the run is settled, the mode ends, and Slack is told once.
    let (_, token) = w.token(&project).await;
    w.run(
        &token,
        &format!("run={dispatch}&kind=e2e&branch=release/1"),
        &[
            ("pays", "failed"),
            ("adds", "passed"),
            ("logs in", "passed"),
        ],
    )
    .await;
    w.relay("tests.test-runs.").await;
    let now = w.root_get("/e2e/runs").await;
    let v = &now["items"][0]["values"];
    assert_eq!(
        (&v["status"], &v["message"]),
        (&json!("failed"), &json!("1 of 3 tests failed."))
    );
    assert!(
        v["testRun"].is_string() && now["safety"]["values"]["active"] == json!(false),
        "{now}"
    );
    assert_eq!(now["items"][0]["refs"]["project"]["title"], "Shop");
    let told = w.h.told("tests.alerts.created").await;
    assert_eq!(told.len(), 1);
    assert_eq!(
        (&told[0]["channel"], &told[0]["status"]),
        (&json!("C01BUILDS"), &json!("queued"))
    );
    assert!(
        told[0]["text"].as_str().unwrap().contains("failed"),
        "{told:?}"
    );
    w.relay("tests.test-runs.").await;
    assert_eq!(w.h.told("tests.alerts.created").await.len(), 1);
    // The safety mode was told to others as events.
    assert!(!w.h.told("tests.safety-mode.created").await.is_empty());
    assert!(!w.h.told("tests.safety-mode.updated").await.is_empty());

    // A passing run tells nobody, and a run of someone else's id is no business of ours.
    let ((_, run), _) = w.start_e2e(json!({})).await;
    let dispatch = run["values"]["dispatchId"].as_str().unwrap().to_owned();
    w.run(&token, "run=unrelated&kind=e2e", &[("a", "passed")])
        .await;
    w.relay("tests.test-runs.").await;
    assert_eq!(
        w.root_get("/e2e/runs").await["items"][0]["values"]["status"],
        "started"
    );
    w.run(
        &token,
        &format!("run={dispatch}&kind=e2e"),
        &[("a", "passed")],
    )
    .await;
    w.relay("tests.test-runs.").await;
    assert_eq!(
        w.root_get("/e2e/runs").await["items"][0]["values"]["status"],
        "passed"
    );
    assert_eq!(w.h.told("tests.alerts.created").await.len(), 1);
    // A test run without an id settles nothing.
    w.run(&token, "kind=e2e&commit=abc", &[("a", "passed")])
        .await;
    w.relay("tests.test-runs.").await;
    w.h.drop().await;
}

#[tokio::test]
async fn a_run_that_does_not_start_leaves_nothing_on() {
    let w = world().await;
    let project = w.project("Shop").await;
    w.root_put("/e2e/settings", e2e_settings(&project)).await;
    let ((s, v), asked) = serve(
        &LINE,
        &w.h,
        ORG,
        w.as_root(Method::POST, "/e2e/runs", json!({})),
        |_| Err("GitHub: 404 Not Found".into()),
    )
    .await;
    assert_eq!((s, asked.len()), (StatusCode::BAD_GATEWAY, 1), "{v}");
    assert!(v["error"].as_str().unwrap().contains("404"), "{v}");
    let now = w.root_get("/e2e/runs").await;
    let run = &now["items"][0]["values"];
    assert_eq!(run["status"], "error");
    assert!(run["message"].as_str().unwrap().contains("404"));
    assert_eq!(now["safety"]["values"]["active"], false);
    // It is over, so another may start.
    let ((s, _), _) = w.start_e2e(json!({})).await;
    assert_eq!(s, StatusCode::CREATED);
    w.set_runs("e2e-runs", doc! { "values.status": "passed" })
        .await;
    w.set_runs("projects", doc! { "values.archived": true })
        .await;
    let ((s, v), _) = w.start_e2e(json!({})).await;
    assert_eq!(
        (s, v["fields"]["project"].is_string()),
        (StatusCode::UNPROCESSABLE_ENTITY, true),
        "{v}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_safety_mode_can_be_ended_by_hand_and_ends_by_itself() {
    let w = world().await;
    let project = w.project("Shop").await;
    w.root_put("/e2e/settings", e2e_settings(&project)).await;
    let ((s, _), _) = w.start_e2e(json!({})).await;
    assert_eq!(s, StatusCode::CREATED);
    assert!(safety_on(&w).await);
    let (s, v) = w.as_root(Method::POST, "/e2e/safety/end", json!({})).await;
    assert_eq!(
        (s, v["ended"].clone()),
        (StatusCode::OK, json!(true)),
        "{v}"
    );
    assert!(!safety_on(&w).await);
    let (_, v) = w.as_root(Method::POST, "/e2e/safety/end", json!({})).await;
    assert_eq!(v["ended"], false);

    // On again for a later run; its time runs out.
    w.set_runs("e2e-runs", doc! { "values.status": "passed" })
        .await;
    let ((_, run), _) = w.start_e2e(json!({})).await;
    assert!(safety_on(&w).await);
    let past = crate::util::iso(minutes_ago(1));
    w.set_runs("safety-mode", doc! { "values.until": past })
        .await;
    e2e::tick(&w.h.records).await.unwrap();
    assert!(!safety_on(&w).await);
    assert_eq!(
        w.root_get("/e2e/runs").await["safety"]["values"]["reason"],
        "Its time was up."
    );
    // The end of an earlier run cannot end the mode of a later one.
    let s = e2e::E2eSettings {
        mute_messages: true,
        ..Default::default()
    };
    crate::safety::begin(&w.h.records, ORG, &s, "other-run", "t@x.com")
        .await
        .unwrap();
    let ended = crate::safety::end(
        &w.h.records,
        ORG,
        run["id"].as_str().unwrap(),
        "x",
        "t@x.com",
    )
    .await
    .unwrap();
    assert!(!ended && safety_on(&w).await);
    // A run that changes nothing about messages needs no mode.
    w.as_root(Method::POST, "/e2e/safety/end", json!({})).await;
    crate::safety::begin(
        &w.h.records,
        ORG,
        &e2e::E2eSettings::default(),
        "r",
        "t@x.com",
    )
    .await
    .unwrap();
    assert!(!safety_on(&w).await);
    w.h.drop().await;
}

#[tokio::test]
async fn the_schedule_starts_a_run_once_a_day_and_runs_without_results_time_out() {
    let w = world().await;
    let project = w.project("Shop").await;
    let mut s = e2e_settings(&project);
    s["schedule"] = json!(true);
    s["timeOfDay"] = json!("00:00");
    s["safetyMinutes"] = json!(10);
    let (st, v) = w.root_put("/e2e/settings", s).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (done, asked) = serve(&LINE, &w.h, ORG, e2e::tick(&w.h.records), ok).await;
    done.unwrap();
    assert_eq!(asked.len(), 1);
    let runs = w.root_get("/e2e/runs").await;
    assert_eq!(runs["items"][0]["values"]["trigger"], "schedule");
    // The same day does not start another, whatever the run's state.
    w.set_runs("e2e-runs", doc! { "values.status": "passed" })
        .await;
    let (done, asked) = serve(&LINE, &w.h, ORG, e2e::tick(&w.h.records), ok).await;
    done.unwrap();
    assert_eq!(asked.len(), 0);

    // A run that gave no results in time is over, the mode with it, and Slack is told.
    let ((_, run), _) = w.start_e2e(json!({})).await;
    assert!(safety_on(&w).await);
    w.h.records
        .coll("e2e-runs")
        .update_one(
            doc! { "_id": run["id"].as_str().unwrap() },
            doc! { "$set": { "createdAt": minutes_ago(11) } },
        )
        .await
        .unwrap();
    e2e::tick(&w.h.records).await.unwrap();
    let now = w.root_get("/e2e/runs").await;
    let timed = now["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == run["id"])
        .unwrap();
    assert_eq!(timed["values"]["status"], "timed-out");
    assert_eq!(now["safety"]["values"]["active"], false);
    let told = w.h.told("tests.alerts.created").await;
    assert!(
        told[0]["text"]
            .as_str()
            .unwrap()
            .contains("gave no results in time"),
        "{told:?}"
    );
    w.h.drop().await;
}

#[test]
fn a_schedule_is_due_at_its_time_on_its_days() {
    let s = e2e::E2eSettings {
        schedule: true,
        project: "p".into(),
        repo: "a/b".into(),
        workflow: "e2e.yml".into(),
        time_of_day: "02:30".into(),
        ..Default::default()
    };
    let day = 20_000_i64;
    let at = |min: i64| day * 86_400_000 + min * 60_000;
    assert_eq!(e2e::due(&s, at(149), 0), None);
    assert_eq!(e2e::due(&s, at(150), 0), Some(day));
    assert_eq!(e2e::due(&s, at(150), day), None);
    let off = e2e::E2eSettings {
        schedule: false,
        ..s.clone()
    };
    assert_eq!(e2e::due(&off, at(900), 0), None);
    // Weekly: only on its weekday (day 20000 is a Friday: 5).
    let weekly = e2e::E2eSettings {
        frequency: "weekly".into(),
        weekday: 5,
        ..s.clone()
    };
    assert_eq!(e2e::due(&weekly, at(200), 0), Some(day));
    let other = e2e::E2eSettings {
        weekday: 6,
        ..weekly
    };
    assert_eq!(e2e::due(&other, at(200), 0), None);
    let bad = e2e::E2eSettings {
        time_of_day: "xx".into(),
        ..s
    };
    assert_eq!(e2e::due(&bad, at(200), 0), None);
}

#[tokio::test]
async fn the_channels_of_the_workspace_come_from_integrations() {
    let w = world().await;
    let workspace = json!({ "team": "Acme", "channels": [{ "id": "C01BUILDS", "name": "builds", "private": false, "member": true }] });
    let ((s, v), asked) = serve(
        &LINE,
        &w.h,
        ORG,
        w.as_root(Method::GET, "/e2e/channels", json!(null)),
        |_| Ok(workspace.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["channels"][0]["name"], "builds");
    assert_eq!(asked[0]["kind"], "slack.channels");
    let ((s, v), _) = serve(
        &LINE,
        &w.h,
        ORG,
        w.as_root(Method::GET, "/e2e/channels", json!(null)),
        |_| Err("Slack is not connected.".into()),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_GATEWAY, "{v}");
    w.h.drop().await;
}

/* ------------------------------------- stress tests ------------------------------------- */

#[tokio::test]
async fn limits_are_kept_on_the_server_and_only_for_the_platform_team() {
    let w = world().await;
    let project = w.project("Shop").await;
    for who in [&w.owner, &w.member] {
        for (m, path) in [
            (Method::GET, "/stress/settings"),
            (Method::GET, "/stress/runs"),
            (Method::GET, "/stress/runs/x"),
            (Method::POST, "/stress/runs/x/stop"),
        ] {
            let (s, _) = w.call(who, m, path, json!({})).await;
            assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
        }
        let (s, _) = w
            .call(who, Method::POST, "/stress/runs", stress_start(5))
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        let (s, _) = w
            .call(
                who,
                Method::PUT,
                "/stress/settings",
                json!({ "settings": {}, "version": 0 }),
            )
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
    }
    // Switched off until the platform team switches it on.
    let (s, v) = w
        .as_root(Method::POST, "/stress/runs", stress_start(5))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["error"].as_str().unwrap().contains("switched off"));
    // Only a staging host can be allowed.
    for (edit, field) in [
        (json!({ "allowedHost": "app.example.com" }), "allowedHost"),
        (json!({ "maxUsers": 0 }), "maxUsers"),
        (json!({ "project": "nope" }), "project"),
        (json!({ "workflow": "" }), "enabled"),
    ] {
        let mut s = stress_settings(&project);
        s.as_object_mut()
            .unwrap()
            .extend(edit.as_object().unwrap().clone());
        let (st, v) = w.root_put("/stress/settings", s).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let (s, v) = w
        .root_put("/stress/settings", stress_settings(&project))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, _) = w
        .as_root(
            Method::PUT,
            "/stress/settings",
            json!({ "settings": stress_settings(&project), "version": 0 }),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let lists = w.root_get("/stress/runs").await;
    assert_eq!(
        (&lists["enabled"], &lists["allowedHost"], &lists["maxUsers"]),
        (&json!(true), &json!("staging.example.com"), &json!(50))
    );

    for (edit, field) in [
        (json!({ "users": 51 }), "users"),
        (json!({ "users": 0 }), "users"),
        (json!({ "durationSeconds": 121 }), "durationSeconds"),
        (json!({ "durationSeconds": 5 }), "durationSeconds"),
        (json!({ "rampSeconds": 61 }), "rampSeconds"),
        (json!({ "scenario": "" }), "scenario"),
        (json!({ "target": "https://example.com" }), "target"),
        (json!({ "target": "http://staging.example.com" }), "target"),
        (
            json!({ "target": "https://staging.example.com@evil.net" }),
            "target",
        ),
        (
            json!({ "target": "https://staging.example.com.evil.net" }),
            "target",
        ),
        (json!({ "project": "nope" }), "project"),
    ] {
        let mut body = stress_start(10);
        body.as_object_mut()
            .unwrap()
            .extend(edit.as_object().unwrap().clone());
        let ((s, v), asked) = serve(
            &LINE,
            &w.h,
            ORG,
            w.as_root(Method::POST, "/stress/runs", body),
            ok,
        )
        .await;
        assert!(v["fields"][field].is_string(), "{field}: {v}");
        assert_eq!(
            (s, asked.len()),
            (StatusCode::UNPROCESSABLE_ENTITY, 0),
            "{field}"
        );
    }
    assert_eq!(
        w.root_get("/stress/runs").await["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    w.h.drop().await;
}

async fn started(w: &World, project: &str) -> (String, String, String) {
    w.root_put("/stress/settings", stress_settings(project))
        .await;
    let ((s, run), asked) = serve(
        &LINE,
        &w.h,
        ORG,
        w.as_root(Method::POST, "/stress/runs", stress_start(20)),
        ok,
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{run}");
    assert_eq!(
        asked[0]["args"]["inputs"],
        json!({ "dispatch_id": run["values"]["dispatchId"], "scenario": "load", "users": "20", "duration_seconds": "60",
            "ramp_seconds": "10", "target": "https://api.staging.example.com/health" })
    );
    assert_eq!(asked[0]["args"]["workflow"], "stress.yml");
    let (_, token) = w.token(project).await;
    (
        run["id"].as_str().unwrap().to_owned(),
        run["values"]["dispatchId"].as_str().unwrap().to_owned(),
        token,
    )
}

#[tokio::test]
async fn a_runner_claims_reports_and_finishes_and_the_live_view_follows() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (id, dispatch, token) = started(&w, &project).await;
    // One at a time.
    let ((s, _), asked) = serve(
        &LINE,
        &w.h,
        ORG,
        w.as_root(Method::POST, "/stress/runs", stress_start(5)),
        ok,
    )
    .await;
    assert_eq!((s, asked.len()), (StatusCode::CONFLICT, 0));

    let path = |what: &str| format!("stress/{dispatch}/{what}");
    // Only the project's own token, and only the run's own id.
    let other = w.project("Website").await;
    let (_, other_token) = w.token(&other).await;
    for (t, d) in [
        (&other_token[..], dispatch.as_str()),
        (&token[..], "unknown"),
    ] {
        let (s, _) = w.ci(t, &format!("stress/{d}/claim"), "").await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{d}");
    }
    let (s, _) = w.ci("", &path("claim"), "").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    let (s, v) = w.ci(&token, &path("claim"), "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (
            &v["accepted"],
            &v["stop"],
            &v["run"]["users"],
            &v["run"]["target"]
        ),
        (
            &json!(true),
            &json!(false),
            &json!(20),
            &json!("https://api.staging.example.com/health")
        )
    );
    // A second runner of the same run joins it.
    let (_, again) = w.ci(&token, &path("claim"), "").await;
    assert_eq!(again["accepted"], true);

    for (users, requests, errors) in [(5, 100, 1), (20, 400, 4)] {
        let body = json!({ "users": users, "requests": requests, "errors": errors, "rps": 80.5, "p50Ms": 40, "p95Ms": 220, "p99Ms": 400 }).to_string();
        let (s, v) = w.ci(&token, &path("report"), body).await;
        assert_eq!((s, &v["stop"]), (StatusCode::OK, &json!(false)), "{v}");
    }
    let live = w.root_get(&format!("/stress/runs/{id}")).await;
    let run = &live["run"]["values"];
    assert_eq!(run["status"], "running");
    assert_eq!(
        (
            &run["requests"],
            &run["errors"],
            &run["peakUsers"],
            &run["p95Ms"],
            &run["errorRate"]
        ),
        (&json!(500), &json!(5), &json!(20), &json!(220), &json!(1))
    );
    assert_eq!(live["live"], true);
    assert_eq!(live["samples"].as_array().unwrap().len(), 2);
    assert_eq!(live["samples"][1]["users"], 20.0);
    assert_eq!(live["samples"][0]["rps"], 80.5);

    // Someone presses Stop: the runner hears it at its next report, and finishing is then a stop.
    let (s, v) = w
        .as_root(Method::POST, &format!("/stress/runs/{id}/stop"), json!({}))
        .await;
    assert_eq!(
        (s, &v["values"]["status"]),
        (StatusCode::OK, &json!("stopping")),
        "{v}"
    );
    let (_, v) = w
        .ci(
            &token,
            &path("report"),
            json!({ "users": 3, "requests": 10 }).to_string(),
        )
        .await;
    assert_eq!(v["stop"], true);
    assert!(
        v["reason"]
            .as_str()
            .unwrap()
            .contains("Stopped by root@dashapp.cloud"),
        "{v}"
    );
    let (_, v) = w
        .ci(
            &token,
            &path("finish"),
            json!({ "summary": { "requests": 600, "errors": 6, "rps": 70, "p95Ms": 300 }, "message": "ok\u{7}" }).to_string(),
        )
        .await;
    assert_eq!(v["status"], "aborted");
    let done = w.root_get(&format!("/stress/runs/{id}")).await;
    let run = &done["run"]["values"];
    assert_eq!(
        (
            &run["status"],
            &run["requests"],
            &run["errorRate"],
            &run["p95Ms"]
        ),
        (&json!("aborted"), &json!(600), &json!(1), &json!(300))
    );
    assert_eq!(done["live"], false);
    // Over is over: reports are told to stop and a second finish changes nothing.
    let (_, v) = w.ci(&token, &path("report"), "{}").await;
    assert_eq!(v["stop"], true);
    let (_, v) = w.ci(&token, &path("claim"), "").await;
    assert_eq!(v["accepted"], false);
    let (_, v) = w
        .ci(
            &token,
            &path("finish"),
            json!({ "outcome": "failed" }).to_string(),
        )
        .await;
    assert_eq!(v["status"], "aborted");
    let (s, _) = w
        .as_root(Method::POST, &format!("/stress/runs/{id}/stop"), json!({}))
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = w
        .as_root(Method::GET, "/stress/runs/none", json!(null))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn too_many_errors_stop_a_run_and_a_run_ends_as_its_runner_says() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (id, dispatch, token) = started(&w, &project).await;
    let path = |what: &str| format!("stress/{dispatch}/{what}");
    // 50 of 100 failing is over the limit of 40%.
    let (s, v) = w
        .ci(
            &token,
            &path("report"),
            json!({ "users": 10, "requests": 100, "errors": 50 }).to_string(),
        )
        .await;
    assert_eq!((s, &v["stop"]), (StatusCode::OK, &json!(true)), "{v}");
    assert!(
        v["reason"]
            .as_str()
            .unwrap()
            .contains("50% of requests failed"),
        "{v}"
    );
    let run = w.root_get(&format!("/stress/runs/{id}")).await["run"]["values"].clone();
    assert_eq!(
        (&run["status"], &run["stopRequested"]),
        (&json!("stopping"), &json!(true))
    );
    let (s, _) = w.ci(&token, &path("report"), "not json").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = w.ci(&token, &path("finish"), "[1]").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, v) = w
        .ci(
            &token,
            &path("finish"),
            json!({ "outcome": "failed", "message": "The runner crashed." }).to_string(),
        )
        .await;
    assert_eq!(v["status"], "failed");
    assert_eq!(
        w.root_get(&format!("/stress/runs/{id}")).await["run"]["values"]["message"],
        "The runner crashed."
    );

    // A run that finishes by itself is completed; too few requests are no reason to stop it.
    w.set_runs("stress-runs", doc! { "values.status": "failed" })
        .await;
    let (id, dispatch, _) = started(&w, &project).await;
    let (_, v) = w
        .ci(
            &token,
            &format!("stress/{dispatch}/report"),
            json!({ "users": 10, "requests": 5, "errors": 5 }).to_string(),
        )
        .await;
    assert_eq!(v["stop"], false);
    let (_, v) = w.ci(&token, &format!("stress/{dispatch}/finish"), "").await;
    assert_eq!(v["status"], "completed");
    assert_eq!(
        w.root_get(&format!("/stress/runs/{id}")).await["run"]["values"]["status"],
        "completed"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_stress_test_that_is_no_longer_allowed_does_not_begin() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (id, dispatch, token) = started(&w, &project).await;
    let mut tighter = stress_settings(&project);
    tighter["maxUsers"] = json!(10);
    let (s, _) = w.root_put("/stress/settings", tighter).await;
    assert_eq!(s, StatusCode::OK);
    let (_, v) = w.ci(&token, &format!("stress/{dispatch}/claim"), "").await;
    assert_eq!(v["accepted"], false);
    assert!(v["reason"].as_str().unwrap().contains("no longer allowed"));
    assert_eq!(
        w.root_get(&format!("/stress/runs/{id}")).await["run"]["values"]["status"],
        "failed"
    );
    // A start that cannot be dispatched is over at once; one that was waiting is stopped before it began.
    let ((s, _), _) = serve(
        &LINE,
        &w.h,
        ORG,
        w.as_root(Method::POST, "/stress/runs", stress_start(5)),
        |_| Err("GitHub: 422".into()),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert_eq!(
        w.root_get("/stress/runs").await["items"][0]["values"]["status"],
        "error"
    );
    let ((_, run), _) = serve(
        &LINE,
        &w.h,
        ORG,
        w.as_root(Method::POST, "/stress/runs", stress_start(5)),
        ok,
    )
    .await;
    let (s, v) = w
        .as_root(
            Method::POST,
            &format!("/stress/runs/{}/stop", run["id"].as_str().unwrap()),
            json!({}),
        )
        .await;
    assert_eq!(
        (s, &v["values"]["status"]),
        (StatusCode::OK, &json!("aborted")),
        "{v}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn runs_that_never_came_or_went_silent_are_given_up() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (id, _, _) = started(&w, &project).await;
    let now = DateTime::now().timestamp_millis();
    stress::sweep(&w.h.records, ORG, now).await.unwrap();
    assert_eq!(
        w.root_get(&format!("/stress/runs/{id}")).await["run"]["values"]["status"],
        "queued"
    );
    stress::tick(&w.h.records).await.unwrap();
    stress::sweep(&w.h.records, ORG, now + 16 * 60_000)
        .await
        .unwrap();
    let v = w.root_get(&format!("/stress/runs/{id}")).await["run"]["values"].clone();
    assert_eq!(
        (&v["status"], &v["message"]),
        (
            &json!("timed-out"),
            &json!("No runner picked this stress test up.")
        )
    );
    // A running one that stopped reporting.
    w.set_runs("stress-runs", doc! { "values.status": "failed" })
        .await;
    let (id, dispatch, token) = started(&w, &project).await;
    w.ci(&token, &format!("stress/{dispatch}/claim"), "").await;
    stress::sweep(&w.h.records, ORG, now + 2 * 60_000)
        .await
        .unwrap();
    assert_eq!(
        w.root_get(&format!("/stress/runs/{id}")).await["run"]["values"]["status"],
        "running"
    );
    stress::sweep(&w.h.records, ORG, now + 4 * 60_000)
        .await
        .unwrap();
    let v = w.root_get(&format!("/stress/runs/{id}")).await["run"]["values"].clone();
    assert_eq!(
        (&v["status"], &v["message"]),
        (&json!("failed"), &json!("The runner stopped reporting."))
    );
    w.h.drop().await;
}

#[test]
fn a_run_far_past_its_length_is_given_up() {
    let run = |status: &str, created: &str, extra: Document| {
        let mut values = doc! { "status": status, "durationSeconds": 60 };
        values.extend(extra);
        RecordView::from_doc(
            &doc! { "_id": "r", "createdAt": DateTime::parse_rfc3339_str(created).unwrap_or(DateTime::from_millis(0)), "values": values },
        )
    };
    let at = |s: &str| DateTime::parse_rfc3339_str(s).unwrap().timestamp_millis();
    let began = "2026-01-01T10:00:00Z";
    let r = run(
        "running",
        began,
        doc! { "startedAt": began, "lastReportAt": "2026-01-01T10:11:00Z" },
    );
    assert_eq!(
        stress::lost(&r, at("2026-01-01T10:11:30Z")).map(|l| l.0),
        Some("failed")
    );
    assert_eq!(
        stress::lost(&r, at("2026-01-01T10:11:30Z")).map(|l| l.1),
        Some("The stress test ran far past its length.")
    );
    let r = run("running", began, doc! { "startedAt": began });
    assert_eq!(stress::lost(&r, at("2026-01-01T10:00:30Z")), None);
    assert_eq!(
        stress::lost(&r, at("2026-01-01T10:04:00Z")).map(|l| l.1),
        Some("The runner stopped reporting.")
    );
    let r = run("running", began, doc! {});
    assert_eq!(stress::lost(&r, at("2026-01-01T10:04:00Z")), None);
    let r = run("queued", began, doc! {});
    assert_eq!(stress::lost(&r, at("2026-01-01T10:10:00Z")), None);
    assert_eq!(
        stress::lost(&r, at("2026-01-01T10:16:00Z")).map(|l| l.0),
        Some("timed-out")
    );
    let r = RecordView::from_doc(&doc! { "_id": "r", "values": { "status": "queued" } });
    assert_eq!(stress::lost(&r, 0), None);
}

/* ------------------------------------------ MCP ------------------------------------------ */

#[tokio::test]
async fn an_ai_client_of_the_platform_team_does_what_the_pages_do() {
    let w = world().await;
    let project = w.project("Shop").await;
    let mut mcp = w.h.mcp().await;
    macro_rules! tool {
        ($name:literal, $args:tt) => {{
            let mut args = json!($args);
            args["org"] = json!(ORG);
            mcp.call($name, args).await.unwrap()
        }};
    }
    let saved = tool!("tests_e2e_get_settings", {});
    assert_eq!(saved["version"], 0);
    let saved = tool!("tests_e2e_save_settings", { "settings": e2e_settings(&project), "expectedVersion": 0, "reason": "set up" });
    assert_eq!(saved["version"], 1);
    assert_eq!(tool!("tests_e2e_runs", {})["ready"], true);
    assert_eq!(tool!("tests_safety_mode", {})["safety"], json!(null));
    // Starting needs a person's yes; asking for it is not starting.
    let no = mcp
        .call(
            "tests_e2e_start",
            json!({ "org": ORG, "reason": "nightly check" }),
        )
        .await;
    assert!(no.is_err(), "asks first: {no:?}");
    let (made, asked) = serve(
        &LINE,
        &w.h,
        ORG,
        async {
            mcp.call(
                "tests_e2e_start",
                json!({ "org": ORG, "reason": "nightly check", "confirm": true, "suites": ["cart"] }),
            )
            .await
        },
        ok,
    )
    .await;
    let made = made.unwrap();
    assert_eq!(
        (&made["values"]["status"], asked.len()),
        (&json!("started"), 1),
        "{made}"
    );
    assert_eq!(
        tool!("tests_safety_mode", {})["safety"]["values"]["active"],
        true
    );
    assert_eq!(
        tool!("tests_safety_mode_end", { "reason": "enough" })["ended"],
        true
    );
    let (channels, _) = serve(
        &LINE,
        &w.h,
        ORG,
        async {
            mcp.call("tests_slack_channels", json!({ "org": ORG }))
                .await
        },
        |_| Ok(json!({ "team": "Acme", "channels": [] })),
    )
    .await;
    assert_eq!(channels.unwrap()["team"], "Acme");

    let saved = tool!("tests_stress_get_settings", {});
    assert_eq!(saved["settings"]["enabled"], false);
    let saved = tool!("tests_stress_save_settings", { "settings": stress_settings(&project), "expectedVersion": 0, "reason": "set up" });
    assert_eq!(saved["version"], 1);
    let (made, _) = serve(
        &LINE,
        &w.h,
        ORG,
        async {
            mcp.call(
                "tests_stress_start",
                json!({ "org": ORG, "reason": "capacity", "confirm": true, "scenario": "smoke", "users": 5, "durationSeconds": 30, "target": "https://staging.example.com/" }),
            )
            .await
        },
        ok,
    )
    .await;
    let made = made.unwrap();
    let id = made["id"].as_str().unwrap().to_owned();
    assert_eq!(tool!("tests_stress_runs", {})["items"][0]["id"], json!(id));
    assert_eq!(tool!("tests_stress_live", { "run": id })["live"], true);
    assert_eq!(
        tool!("tests_stress_stop", { "run": id, "reason": "enough" })["values"]["status"],
        "aborted"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_person_of_the_organization_is_not_the_platform_team_for_an_ai_client() {
    let w = world().await;
    let mut mcp = w.h.mcp_as(ORG, "olga@acme.com", true).await;
    for (tool, args) in [
        ("tests_e2e_runs", json!({})),
        ("tests_e2e_get_settings", json!({})),
        ("tests_safety_mode", json!({})),
        ("tests_stress_runs", json!({})),
        ("tests_stress_live", json!({ "run": "x" })),
        ("tests_stress_get_settings", json!({})),
        ("tests_slack_channels", json!({})),
    ] {
        let mut args = args;
        args["org"] = json!(ORG);
        let e = mcp.call(tool, args).await.unwrap_err();
        assert!(e.contains("platform team"), "{tool}: {e}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_server_that_is_full_twice_stops_the_stress_test() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (id, dispatch, token) = started(&w, &project).await;
    let path = |what: &str| format!("stress/{dispatch}/{what}");
    let load = |cpu: f64, memory: f64, from: &str| {
        let data = json!({ "id": "l1", "title": "", "values": { "run": id, "cpu": cpu, "memory": memory }, "changed": [], "source": null });
        Envelope::new(stress::LOAD, from, ORG, "platform", 1, data)
    };
    // Before the first report there is nothing to write it on.
    w.ci(&token, &path("claim"), "").await;
    w.h.send(load(99.0, 99.0, "tech")).await;
    let report = r#"{"users":5,"requests":50,"errors":0,"rps":10}"#;
    for (cpu, memory, from) in [
        (95.0, 40.0, "crm"),
        (95.0, 40.0, "tech"),
        (50.0, 95.0, "tech"),
    ] {
        let (_, v) = w.ci(&token, &path("report"), report).await;
        assert_eq!(v["stop"], false, "{v}");
        w.h.send(load(cpu, memory, from)).await;
    }
    let live = w.root_get(&format!("/stress/runs/{id}")).await;
    assert_eq!(live["samples"][0]["serverCpu"], Value::Null);
    assert_eq!(live["samples"][2]["serverMemory"], 95.0);
    w.ci(&token, &path("report"), report).await;
    w.h.send(load(50.0, 96.04, "tech")).await;
    let (_, v) = w.ci(&token, &path("report"), report).await;
    assert_eq!(
        (&v["stop"], &v["reason"]),
        (
            &json!(true),
            &json!("Stopped: the memory of the server was 96% full, over the limit of 90%.")
        )
    );
    // Said again while it stops, and after it ended, nothing changes.
    w.h.send(load(99.0, 99.0, "tech")).await;
    w.h.send(load(99.0, 99.0, "tech")).await;
    w.ci(&token, &path("finish"), "{}").await;
    w.h.send(load(99.0, 99.0, "tech")).await;
    let live = w.root_get(&format!("/stress/runs/{id}")).await;
    assert_eq!(live["run"]["values"]["status"], "aborted");
    w.h.drop().await;
}
