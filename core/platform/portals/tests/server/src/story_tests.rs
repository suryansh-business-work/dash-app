//! End to end: errors of apps that become bugs, the list of screens, code reports, load tests, scenarios, the changes
//! of a case and the front page.

use crate::tests::{ORG, World, save, world};
use axum::http::StatusCode;
use mongodb::bson::{Document, doc};
use portal_engine::events::{Envelope, OUTBOX};
use serde_json::{Value, json};

fn event(kind: &str, values: Value) -> Envelope {
    let title = values["title"].as_str().unwrap_or("TypeError: no cart");
    let data = json!({ "id": "x", "title": title, "values": values.clone(), "changed": [] });
    Envelope::new(kind, "logs", ORG, "key:shop", 0, data)
}

/// Logs says: this error was seen `total` times in all.
fn report(print: &str, total: i64, more: Value) -> Envelope {
    let mut v = json!({ "fingerprint": print, "count": 1, "total": total, "people": 2, "status": "open", "new": total == 1, "again": false,
        "errorName": "TypeError", "message": "no cart", "stack": "at cart.ts:3", "level": "error", "app": "Shop", "page": "/cart", "component": "",
        "environment": "production", "release": "1.4.0", "firstSeenAt": crate::util::now(), "lastSeenAt": crate::util::now() });
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    event("logs.error-reports.created", v)
}

impl World {
    async fn bugs(&self) -> Vec<Value> {
        let v = self.get("/m/bugs").await;
        v["items"].as_array().unwrap().clone()
    }

    /// Changes the status of a bug as a person does.
    async fn mark(&self, bug: &Value, status: &str) {
        let path = format!("/m/bugs/{}", bug["id"].as_str().unwrap());
        let now = self.get(&path).await;
        let mut values = now["values"].clone();
        values["status"] = json!(status);
        let body = json!({ "values": values, "version": now["version"] });
        let put = axum::http::Method::PUT;
        let (s, v) = self.call(&self.member, put, &path, body).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
}

#[tokio::test]
async fn an_error_seen_often_enough_becomes_one_bug() {
    let w = world().await;
    for total in 1..=4 {
        w.h.send(report("f1", total, json!({}))).await;
    }
    assert!(w.bugs().await.is_empty(), "not often enough yet");
    let fifth = report("f1", 5, json!({ "level": "fatal" }));
    w.h.send(fifth.clone()).await;
    w.h.send(fifth).await;
    w.h.send(report("f1", 9, json!({}))).await;
    w.h.send(report("f1", 7, json!({}))).await;
    let bugs = w.bugs().await;
    assert_eq!(bugs.len(), 1, "{bugs:?}");
    let v = &bugs[0]["values"];
    assert_eq!(
        (&v["occurrences"], &v["people"], &v["severity"], &v["found"]),
        (&json!(9), &json!(2), &json!("high"), &json!("error"))
    );
    assert_eq!(
        (&v["title"], &v["build"]),
        (&json!("TypeError: no cart"), &json!("1.4.0"))
    );
    let about = v["description"].as_str().unwrap();
    assert!(
        about.contains("Page: /cart") && about.contains("at cart.ts:3"),
        "{about}"
    );

    // Marked fixed, it happens again; news that is already known opens nothing.
    w.mark(&bugs[0], "fixed").await;
    w.h.send(report("f1", 9, json!({}))).await;
    assert_eq!(w.bugs().await[0]["values"]["status"], "fixed");
    w.h.send(report("f1", 10, json!({}))).await;
    assert_eq!(w.bugs().await[0]["values"]["status"], "open");

    // A closed bug is settled: a new one needs as many errors again.
    w.mark(&bugs[0], "closed").await;
    w.h.send(report("f1", 14, json!({}))).await;
    assert_eq!(w.bugs().await.len(), 1);
    w.h.send(report("f1", 15, json!({}))).await;
    assert_eq!(w.bugs().await.len(), 2);

    // Somebody asks for a bug of it: it has one, and Logs' count goes on it.
    let ask = json!({ "title": "Cart breaks", "severity": "critical", "fingerprint": "f1", "app": "Shop", "count": 40, "people": 12 });
    w.h.send(event("logs.bug-requests.created", ask)).await;
    let bugs = w.bugs().await;
    let open = bugs
        .iter()
        .find(|b| b["values"]["status"] == "open")
        .unwrap();
    assert_eq!(
        (&open["values"]["occurrences"], &open["values"]["people"]),
        (&json!(40), &json!(12))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn what_is_decided_in_logs_holds_for_the_bug() {
    let w = world().await;
    save(&w, |s| s["errorBugs"] = json!(1)).await;
    w.h.send(report("f1", 1, json!({}))).await;
    w.h.send(report("quiet", 1, json!({ "status": "ignored" })))
        .await;
    w.h.send(report("", 1, json!({}))).await;
    assert_eq!(w.bugs().await.len(), 1);
    let decide = |status: &str| {
        event(
            "logs.error-decisions.created",
            json!({ "fingerprint": "f1", "status": status, "app": "Shop" }),
        )
    };
    let status = || async { w.bugs().await[0]["values"]["status"].clone() };
    let resolved = decide("resolved");
    w.h.send(resolved.clone()).await;
    assert_eq!(status().await, "fixed");
    w.mark(&w.bugs().await[0], "in-progress").await;
    w.h.send(resolved).await;
    w.h.send(decide("open")).await;
    w.h.send(decide("odd")).await;
    assert_eq!(status().await, "in-progress", "what people did stays");
    w.h.send(decide("ignored")).await;
    assert_eq!(status().await, "not-a-bug");
    let unknown = json!({ "fingerprint": "none", "status": "resolved" });
    w.h.send(event("logs.error-decisions.created", unknown))
        .await;

    // Switched off, nothing becomes a bug; and one bad day does not fill the list.
    save(&w, |s| s["errorBugs"] = json!(0)).await;
    w.h.send(report("f2", 50, json!({}))).await;
    assert_eq!(w.bugs().await.len(), 1);
    save(&w, |s| s["errorBugs"] = json!(1)).await;
    for i in 0..25 {
        w.h.send(report(&format!("many{i}"), 1, json!({}))).await;
    }
    assert_eq!(w.get("/m/bugs").await["total"], 20);
    w.h.drop().await;
}

#[tokio::test]
async fn screens_with_errors_are_listed_worst_first() {
    let w = world().await;
    save(&w, |s| s["errorBugs"] = json!(8)).await;
    for ev in [
        report("a", 3, json!({})),
        report("b", 8, json!({ "component": "CartTotal", "people": 5 })),
        report("c", 2, json!({ "app": "Admin", "page": "/users" })),
        report(
            "d",
            1,
            json!({ "lastSeenAt": "2020-01-01T00:00:00Z", "page": "/old" }),
        ),
    ] {
        w.h.send(ev).await;
    }
    let all = w.get("/screens").await;
    assert_eq!(all["apps"], json!(["Admin", "Shop"]));
    let rows = all["items"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let cart = &rows[0];
    assert_eq!(
        (
            &cart["page"],
            &cart["kinds"],
            &cart["total"],
            &cart["people"]
        ),
        (&json!("/cart"), &json!(2), &json!(11), &json!(5))
    );
    assert_eq!(cart["errors"][0]["fingerprint"], "b");
    assert_eq!(cart["errors"][0]["bug"]["status"], "open");
    assert_eq!(cart["errors"][1]["bug"], json!(null));
    let crashed = w.get("/screens?crashed=true&app=Shop&days=7").await;
    assert_eq!(crashed["items"][0]["total"], 8);
    assert_eq!(
        w.get("/screens?app=Admin").await["items"][0]["page"],
        "/users"
    );
    w.h.drop().await;
}

const SCAN: &str = r#"{"kind":"sonar","gate":"ERROR","bugs":2,"vulnerabilities":1,"hotspots":0,"smells":40,"duplicationPercent":1.5,
    "issues":[{"type":"BUG","severity":"MAJOR","message":"Null is used","rule":"ts:S1","file":"src/a.ts","line":3}]}"#;

#[tokio::test]
async fn a_code_report_is_kept_shown_and_stands_in_the_way() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (_, token) = w.token(&project).await;
    w.run(&token, "run=1&branch=main", &[("a", "passed")]).await;
    let at = "quality?branch=main&commit=c1&link=https://ci.example/1";
    let (s, v) = w.ci(&token, at, SCAN).await;
    assert_eq!((s, &v["gate"]), (StatusCode::CREATED, &json!("failed")));
    assert!(v["url"].as_str().unwrap().contains("/code?project="));
    assert_eq!(w.ci(&token, at, SCAN).await.0, StatusCode::OK);
    let other = r#"{"tool":"Lint","gate":"passed","smells":1}"#;
    let (s, _) = w.ci(&token, "quality?branch=side&commit=c2", other).await;
    assert_eq!(s, StatusCode::CREATED);
    for (path, body, status) in [
        ("quality", "{}", StatusCode::UNPROCESSABLE_ENTITY),
        (
            "quality?run=1&chunk=1&chunks=2",
            SCAN,
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        assert_eq!(w.ci(&token, path, body).await.0, status, "{path}");
    }
    assert_eq!(w.ci("", "quality", SCAN).await.0, StatusCode::UNAUTHORIZED);

    let path = format!("/code-quality?project={project}");
    let page = w.get(&path).await;
    assert_eq!(page["newest"].as_array().unwrap().len(), 2);
    assert_eq!(page["history"].as_array().unwrap().len(), 2);
    assert_eq!(page["branches"], json!(["main", "side"]));
    let main = w.get(&format!("{path}&branch=main")).await;
    let scan = &main["newest"][0];
    assert_eq!(
        (&scan["tool"], &scan["bugs"], &scan["issues"][0]["type"]),
        (&json!("SonarQube"), &json!(2), &json!("bug"))
    );
    assert_eq!(main["history"][0]["issues"], json!([]));

    let quality = format!("/quality?project={project}");
    let blockers = w.get(&quality).await["blockers"].clone();
    assert_eq!(blockers, json!(["The quality gate of SonarQube failed."]));
    save(&w, |s| s["codeGate"] = json!(false)).await;
    assert_eq!(w.get(&quality).await["blockers"], json!([]));

    // Old reports go, the newest of each tool stays.
    let coll = w.h.records.db.collection::<Document>("code_reports");
    w.ci(&token, "quality?branch=main&commit=c0", SCAN).await;
    let old = doc! { "$set": { "at": crate::util::days_ago(400) } };
    coll.update_many(doc! { "commit": { "$ne": "c0" } }, old)
        .await
        .unwrap();
    w.h.run_schedules().await;
    assert_eq!(w.rows("code_reports").await, 2);
    w.h.drop().await;
}

#[tokio::test]
async fn the_ci_counts_tests_and_mocks_of_every_place() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (_, token) = w.token(&project).await;
    let count = |tests: u32| {
        json!({ "places": [{ "name": "src/cart", "files": 4, "tests": tests, "mocks": 2 }, { "name": "src/tax", "files": 3 }] })
            .to_string()
    };
    let at = "inventory?branch=main&commit=abc1234";
    let (s, v) = w.ci(&token, at, count(5)).await;
    assert_eq!((s, &v["places"]), (StatusCode::CREATED, &json!(2)));
    assert_eq!(w.ci(&token, at, count(9)).await.0, StatusCode::OK);
    let (s, _) = w
        .ci(&token, "inventory?branch=side", r#"{"places":[]}"#)
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(w.ci("", at, count(1)).await.0, StatusCode::UNAUTHORIZED);
    let page = w.get(&format!("/inventory?project={project}")).await;
    let counts = page["counts"].as_array().unwrap();
    assert_eq!(counts.len(), 1);
    assert_eq!(counts[0]["places"][0]["tests"], 9);
    assert_eq!(counts[0]["places"][1]["mocks"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn load_tests_are_followed_over_time_and_by_address() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (_, token) = w.token(&project).await;
    let speed = format!("/speed?project={project}");
    assert_eq!(w.get(&speed).await["run"], json!(null));
    let load = |p95: i64| {
        json!({ "status": "passed", "metrics": { "p95Ms": p95 }, "timeline": { "seconds": [0, 10], "series": { "users": [1, 50], "p95Ms": [80, p95] } },
            "endpoints": [{ "name": "GET /health", "count": 10, "p50Ms": 2 }, { "name": "GET /orders?page=2", "count": 100, "errors": 3, "p50Ms": 40, "p95Ms": p95 }] })
        .to_string()
    };
    let mut ids = Vec::new();
    for (run, p95) in [("1", 200), ("2", 320)] {
        let at = format!("results?kind=performance&branch=main&run={run}");
        let (s, v) = w.ci(&token, &at, load(p95)).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        ids.push(v["id"].as_str().unwrap().to_owned());
    }
    w.run(&token, "run=3&branch=main", &[("a", "passed")]).await;
    let one = w.get(&format!("/runs/{}", ids[1])).await;
    assert_eq!(one["timelines"][0]["series"]["p95Ms"], json!([80.0, 320.0]));
    assert_eq!(one["timelines"][0]["part"], "main");
    assert_eq!(one["endpoints"].as_array().unwrap().len(), 2);

    let now = w.get(&speed).await;
    assert_eq!(
        (&now["run"]["id"], &now["before"]["id"]),
        (&json!(ids[1]), &json!(ids[0]))
    );
    let first = &now["items"][0];
    assert_eq!(
        (&first["name"], &first["errors"], &first["p95Ms"]),
        (&json!("GET /orders"), &json!(3.0), &json!(320.0))
    );
    assert_eq!(first["before"]["p95Ms"], 200.0);
    let figures = w
        .get(&format!("/figures?project={project}&kind=performance"))
        .await;
    let seen: Vec<&Value> = figures["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["metrics"]["p95Ms"])
        .collect();
    assert_eq!(seen, [&json!(200.0), &json!(320.0)]);
    let (s, v) = w
        .ci(
            &token,
            "results?kind=performance&run=4",
            r#"{"timeline":{"seconds":[],"series":{}}}"#,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn scenarios_show_their_last_result() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (_, token) = w.token(&project).await;
    let case = w
        .add(
            "cases",
            json!({ "title": "Pay", "project": project, "priority": "high", "automatedBy": "pays" }),
        )
        .await;
    w.add("cases", json!({ "title": "Old", "project": project, "priority": "low", "automatedBy": "gone test" }))
        .await;
    w.run(
        &token,
        "run=1&kind=e2e&branch=main",
        &[("pays", "passed"), ("adds", "passed")],
    )
    .await;
    let body = json!({ "tests": [{ "name": "pays", "suite": "basket", "status": "failed", "message": "no button",
        "steps": [{ "name": "Open the basket", "status": "passed" }], "links": [{ "label": "Video", "url": "https://ci.example/v" }] }] });
    let (_, second) = w
        .ci(
            &token,
            "results?run=2&kind=e2e&branch=main",
            body.to_string(),
        )
        .await;
    let v = w
        .get(&format!("/scenarios?project={project}&kind=e2e"))
        .await;
    let rows = v["items"].as_array().unwrap();
    assert_eq!((rows.len(), &v["runs"]), (2, &json!(2)));
    let pays = rows.iter().find(|r| r["name"] == "pays").unwrap();
    assert_eq!(
        (&pays["status"], &pays["runs"], &pays["failed"]),
        (&json!("failed"), &json!(2), &json!(1))
    );
    assert_eq!(
        (&pays["run"], &pays["case"]["id"]),
        (&second["id"], &json!(case))
    );
    assert_eq!(pays["links"][0]["label"], "Video");
    assert_eq!(pays["steps"][0]["name"], "Open the basket");
    assert_eq!(v["lost"][0]["test"], "gone test");
    let none = w
        .get(&format!("/scenarios?project={project}&kind=unit"))
        .await;
    assert_eq!(none["items"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn a_case_tells_who_changed_what() {
    let w = world().await;
    let project = w.project("Shop").await;
    let other = w.project("Website").await;
    let case = w
        .add(
            "cases",
            json!({ "title": "Pay", "project": project, "priority": "high", "stage": "to-write" }),
        )
        .await;
    let path = format!("/m/cases/{case}");
    let mut values = w.get(&path).await["values"].clone();
    for (key, to) in [
        ("stage", json!("ready")),
        ("project", json!(other)),
        ("tags", json!(["cards", "money"])),
        ("retired", json!(true)),
    ] {
        values[key] = to;
    }
    let put = axum::http::Method::PUT;
    let body = json!({ "values": values, "version": 1 });
    let (s, v) = w.call(&w.member, put, &path, body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let rows: Vec<Document> = {
        use futures::TryStreamExt;
        let outbox = w.h.records.db.collection::<Document>(OUTBOX);
        let found = outbox.find(doc! {}).await.unwrap();
        found.try_collect().await.unwrap()
    };
    let mut heard: Vec<Envelope> = rows
        .iter()
        .filter_map(|d| serde_json::from_str::<Envelope>(d.get_str("body").ok()?).ok())
        .filter(|e| e.kind.starts_with("tests.cases."))
        .collect();
    assert_eq!(heard.len(), 2, "{rows:?}");
    let created = heard
        .iter()
        .position(|e| e.kind.ends_with("created"))
        .unwrap();
    heard[created].occurred_at = "2026-01-01T10:00:00Z".into();
    let twice = [heard[0].clone(), heard[1].clone(), heard[0].clone()];
    for ev in twice {
        w.h.send(ev).await;
    }
    let v = w.get(&format!("/cases/{case}/changes")).await;
    let rows = v["items"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{v}");
    assert_eq!(
        (&rows[0]["what"], &rows[0]["by"]),
        (&json!("updated"), &json!("max@acme.com"))
    );
    let said: Vec<String> = rows[0]["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| format!("{}: {} > {}", c["field"], c["from"], c["to"]).replace('"', ""))
        .collect();
    assert_eq!(
        said,
        [
            "Project: Shop > Website",
            "Stage: To write > Ready",
            "Tags:  > cards, money",
            "Retired: No > Yes"
        ]
    );
    assert_eq!(
        (&rows[1]["what"], &rows[1]["changes"]),
        (&json!("created"), &json!([]))
    );

    // A case from before the log: the first change names its fields, without what they were.
    let log = w.h.records.db.collection::<Document>(crate::case_log::LOG);
    log.delete_one(doc! { "what": "created" }).await.unwrap();
    let v = w.get(&format!("/cases/{case}/changes")).await;
    let stage = &v["items"][0]["changes"][1];
    assert_eq!(
        (&stage["from"], &stage["to"]),
        (&json!(null), &json!("Ready"))
    );
    let (s, _) = w
        .call(
            &w.member,
            axum::http::Method::GET,
            "/cases/none/changes",
            json!(null),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn the_front_page_says_what_happened_lately() {
    let w = world().await;
    let empty = w.get("/front").await;
    assert_eq!(
        (&empty["runs"], &empty["code"]),
        (&json!({ "passed": 0, "failed": 0 }), &json!([]))
    );
    let project = w.project("Shop").await;
    let (_, token) = w.token(&project).await;
    w.run(&token, "run=1&branch=main", &[("a", "passed")]).await;
    w.run(&token, "run=2&branch=main", &[("a", "failed")]).await;
    w.ci(&token, "quality?branch=main&commit=c1", SCAN).await;
    w.add(
        "bugs",
        json!({ "title": "B", "project": project, "status": "open", "severity": "critical" }),
    )
    .await;
    let priority = json!({ "title": "Pay", "project": project, "priority": "high" });
    w.add("cases", priority).await;
    for (due, retired) in [
        ("2020-01-31", false),
        ("2020-01-31", true),
        ("2999-01-31", false),
    ] {
        w.add(
            "cases",
            json!({ "title": "Due", "project": project, "priority": "low", "dueDate": due, "retired": retired }),
        )
        .await;
    }
    w.post("/manual-runs", json!({ "name": "R", "project": project }))
        .await;
    w.h.send(report("f", 1, json!({ "component": "Cart" })))
        .await;
    let v = w.get("/front").await;
    assert_eq!(v["runs"], json!({ "passed": 1, "failed": 1 }));
    assert_eq!(v["failed"].as_array().unwrap().len(), 1);
    assert_eq!(v["openBugs"], json!({ "critical": 1 }));
    assert_eq!(
        (&empty["lateCases"], &v["lateCases"]),
        (&json!(0), &json!(1))
    );
    assert_eq!(
        (&v["crashed"], &v["screens"][0]["page"]),
        (&json!(1), &json!("/cart"))
    );
    assert_eq!(
        (
            &v["manual"]["open"],
            &v["manual"]["items"][0]["projectName"]
        ),
        (&json!(1), &json!("Shop"))
    );
    assert_eq!(
        (&v["code"][0]["projectName"], &v["code"][0]["gate"]),
        (&json!("Shop"), &json!("failed"))
    );
    let mut mcp = w.h.mcp().await;
    for (tool, args, part) in [
        ("tests_overview", json!({}), "\"crashed\""),
        ("tests_error_screens", json!({ "app": "Shop" }), "/cart"),
        (
            "tests_scenarios",
            json!({ "project": project }),
            "\"items\"",
        ),
        ("tests_figures", json!({ "project": project }), "\"items\""),
        ("tests_api_speed", json!({ "project": project }), "\"run\""),
        (
            "tests_code_quality",
            json!({ "project": project }),
            "SonarQube",
        ),
    ] {
        let mut args = args;
        args["org"] = json!(ORG);
        let said = mcp.call(tool, args).await.unwrap().to_string();
        assert!(said.contains(part), "{tool}: {said}");
    }
    let case = w.get("/m/cases").await["items"][0]["id"].clone();
    let said = mcp
        .call("tests_case_changes", json!({ "org": ORG, "case": case }))
        .await
        .unwrap();
    assert_eq!(said["items"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn a_bug_has_its_own_page() {
    let w = world().await;
    let seen = |total: i64, environment: &str, platform: &str, count: i64| {
        report(
            "f1",
            total,
            json!({ "environment": environment, "platform": platform, "count": count }),
        )
    };
    for ev in [
        seen(1, "production", "ios", 1),
        seen(2, "production", "ios", 1),
        seen(3, "production", "ios", 1),
        seen(4, "staging", "web", 2),
    ] {
        w.h.send(ev).await;
    }
    let last = seen(5, "production", "android", 1);
    w.h.send(last.clone()).await;
    // Told twice, counted once.
    w.h.send(last).await;
    let bugs = w.bugs().await;
    assert_eq!(bugs.len(), 1);
    let id = bugs[0]["id"].as_str().unwrap().to_owned();

    let page = w.get(&format!("/bugs/{id}/page")).await;
    assert_eq!(page["bug"]["values"]["occurrences"], 5);
    assert_eq!(page["bug"]["values"]["people"], 2);
    let places: Vec<(String, i64, String)> = page["environments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["environment"].as_str().unwrap().to_owned(),
                e["count"].as_i64().unwrap(),
                e["platform"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        places,
        [
            ("production".to_owned(), 4, "android".to_owned()),
            ("staging".to_owned(), 2, "web".to_owned())
        ]
    );
    assert_eq!(page["lastDevice"], "android");
    assert_eq!(page["stack"], "at cart.ts:3");
    assert_eq!(page["error"]["name"], "TypeError");
    assert_eq!(page["error"]["page"], "/cart");
    assert_eq!(page["statusChanges"], json!([]));

    w.mark(&bugs[0], "fixed").await;
    let page = w.get(&format!("/bugs/{id}/page")).await;
    let change = &page["statusChanges"][0];
    assert_eq!(
        (&change["from"], &change["to"], &change["by"]),
        (&json!("open"), &json!("fixed"), &json!("max@acme.com"))
    );

    // A bug somebody wrote knows what they wrote and nothing more.
    let project = w.project("Blog").await;
    let by_hand = w
        .add(
            "bugs",
            json!({ "title": "Typo", "project": project, "severity": "low", "status": "open" }),
        )
        .await;
    let page = w.get(&format!("/bugs/{by_hand}/page")).await;
    assert_eq!(
        (&page["environments"], &page["error"], &page["stack"]),
        (&json!([]), &Value::Null, &json!(""))
    );

    let missing = w
        .call(
            &w.member,
            axum::http::Method::GET,
            "/bugs/nope/page",
            json!(null),
        )
        .await;
    assert_eq!(missing.0, StatusCode::NOT_FOUND);
    let stranger = portal_engine::testing::sso("sam@other.com", false);
    let (s, _) = w
        .call(
            &stranger,
            axum::http::Method::GET,
            &format!("/bugs/{id}/page"),
            json!(null),
        )
        .await;
    assert!(
        s == StatusCode::FORBIDDEN || s == StatusCode::NOT_FOUND,
        "{s}"
    );

    let mut mcp = w.h.mcp().await;
    let told = mcp
        .call("tests_get_bug", json!({ "org": ORG, "bug": id }))
        .await
        .unwrap();
    assert_eq!(told["lastDevice"], "android");
    w.h.drop().await;
}

#[tokio::test]
async fn a_bug_is_read_by_an_outsider_through_a_link() {
    let w = world().await;
    let project = w.project("Shop").await;
    let bug = w
        .add(
            "bugs",
            json!({ "title": "Cart is empty", "project": project, "status": "open", "severity": "high",
                "assignee": "mia@acme.com", "environment": "production", "dueDate": "2026-12-20",
                "description": "It loses the items.", "steps": "1. Open the cart\n2. Press Pay => It opens" }),
        )
        .await;
    let at = format!("/bugs/{bug}/share");
    let (s, _) = w
        .call(
            &w.member,
            axum::http::Method::POST,
            &at,
            json!({ "expiresInDays": 0 }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = w
        .call(
            &portal_engine::testing::sso("sam@other.com", false),
            axum::http::Method::POST,
            &at,
            json!({}),
        )
        .await;
    assert!(s.is_client_error());
    let made = w.post(&at, json!({ "expiresInDays": 30 })).await;
    let token = made["url"].as_str().unwrap().rsplit('/').next().unwrap();
    let path = format!("/api/t/{token}");
    let (s, v) = w.h.call(axum::http::Method::GET, &path, None, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let page = &v["page"];
    assert_eq!(
        (&page["title"], &page["project"], &page["statusLabel"]),
        (&json!("Cart is empty"), &json!("Shop"), &json!("Open"))
    );
    assert_eq!(page["environment"], "Production");
    assert_eq!(
        page["steps"],
        json!(["Open the cart", "Press Pay: It opens"])
    );
    assert!(!v.to_string().contains("mia@acme.com"));
    let id = made["id"].as_str().unwrap();
    let listed = w.get(&format!("/links?kind=bug&subject={bug}")).await;
    assert_eq!(listed["items"][0]["id"], id);
    assert!(listed["items"][0]["url"].is_null());
    w.post(&format!("/links/{id}/revoke"), json!({})).await;
    let (s, _) = w.h.call(axum::http::Method::GET, &path, None, None).await;
    assert_eq!(s, StatusCode::GONE);
    // Each bug has a limit of working links, and one that is deleted is gone for its links too.
    for _ in 0..20 {
        w.post(&at, json!({})).await;
    }
    let (s, _) = w
        .call(&w.member, axum::http::Method::POST, &at, json!({}))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}
