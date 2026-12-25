//! The Tests API end to end against MongoDB (`TEST_MONGODB_URI`): what a CI may send and what it may not, how runs are
//! read, bugs, manual runs, settings and the MCP tools, for an owner, a member and somebody of another organization.

use crate::{Tests, runs, settings, tokens};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::extension::Extension;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

const DEFINITION: &str = include_str!("../../portal.json");
pub const ORG: &str = "acme";

pub struct World {
    pub h: Harness,
    pub owner: String,
    pub member: String,
    stranger: String,
}

pub async fn world() -> World {
    let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Tests))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(org_event("other", 1, "Other")).await;
    for (org, email, role) in [
        (ORG, "olga@acme.com", "owner"),
        (ORG, "max@acme.com", "member"),
        (ORG, "mia@acme.com", "member"),
        ("other", "sam@other.com", "owner"),
    ] {
        h.send(member_event(org, email, role, &["tests"], 1)).await;
    }
    World {
        h,
        owner: sso("olga@acme.com", false),
        member: sso("max@acme.com", false),
        stranger: sso("sam@other.com", false),
    }
}

impl World {
    pub async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let body = (method != Method::GET).then_some(body);
        self.h
            .call(method, &format!("/api/o/{ORG}{path}"), body, Some(who))
            .await
    }

    pub async fn get(&self, path: &str) -> Value {
        let (s, v) = self
            .call(&self.member, Method::GET, path, json!(null))
            .await;
        assert_eq!(s, StatusCode::OK, "{path}: {v}");
        v
    }

    pub async fn post(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.call(&self.member, Method::POST, path, body).await;
        assert!(s.is_success(), "{path}: {v}");
        v
    }

    /// A record made through the generic API; its id.
    pub async fn add(&self, module: &str, values: Value) -> String {
        let (s, v) = self
            .call(
                &self.member,
                Method::POST,
                &format!("/m/{module}"),
                json!({ "values": values }),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v["id"].as_str().unwrap().to_owned()
    }

    pub async fn project(&self, name: &str) -> String {
        self.add("projects", json!({ "name": name })).await
    }

    /// A new token of a project: `(id, secret)`.
    pub async fn token(&self, project: &str) -> (String, String) {
        let (s, v) = self
            .call(
                &self.owner,
                Method::POST,
                "/ci/tokens",
                json!({ "project": project, "name": "CI" }),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        (
            v["id"].as_str().unwrap().to_owned(),
            v["secret"].as_str().unwrap().to_owned(),
        )
    }

    /// What a CI sends.
    pub async fn ci(&self, token: &str, path: &str, body: impl Into<Body>) -> (StatusCode, Value) {
        let method = if path.starts_with("check") {
            Method::GET
        } else {
            Method::POST
        };
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/ci/{path}"));
        if !token.is_empty() {
            req = req.header("authorization", format!("Bearer {token}"));
        }
        let res = self
            .h
            .app
            .clone()
            .oneshot(req.body(body.into()).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// A run of tests given as `(name, status)`; the answer.
    pub async fn run(&self, token: &str, query: &str, tests: &[(&str, &str)]) -> Value {
        let (s, v) = self
            .ci(token, &format!("results?{query}"), report(tests))
            .await;
        assert!(s.is_success(), "{v}");
        v
    }

    pub async fn rows(&self, coll: &str) -> u64 {
        self.h
            .records
            .db
            .collection::<Document>(coll)
            .count_documents(doc! {})
            .await
            .unwrap()
    }
}

fn report(tests: &[(&str, &str)]) -> String {
    let tests: Vec<Value> = tests
        .iter()
        .map(|(name, status)| {
            let mut t =
                json!({ "name": name, "suite": "basket", "status": status, "durationMs": 100 });
            if *status == "failed" {
                t["message"] = json!(format!("{name} broke"));
                t["details"] = json!("at basket.ts:1");
            }
            if *status == "flaky" {
                t["status"] = json!("passed");
                t["flaky"] = json!(true);
            }
            t
        })
        .collect();
    json!({ "tests": tests }).to_string()
}

const JUNIT: &str = r#"<testsuites time="2.5"><testsuite name="basket" timestamp="2026-12-01T10:00:00">
<testcase classname="basket" name="adds" time="0.1"/>
<testcase classname="basket" name="pays" time="2"><failure message="expected 2, got 1">at basket.ts:14</failure></testcase>
<testcase classname="login" name="later"><skipped message="not now"/></testcase></testsuite></testsuites>"#;

const LCOV: &str = "SF:src/a.ts\nLF:10\nLH:8\nBRF:4\nBRH:2\nend_of_record\n";

#[tokio::test]
async fn a_ci_sends_a_run_once_however_often_it_posts_it() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (_, token) = w.token(&project).await;
    let q = "results?run=42&branch=main&commit=a1b2c3d4e5&link=https://ci.example/42&author=max&environment=ci";
    let (s, first) = w.ci(&token, q, JUNIT).await;
    assert_eq!(s, StatusCode::CREATED, "{first}");
    assert_eq!(
        (
            &first["total"],
            &first["passed"],
            &first["failed"],
            &first["skipped"]
        ),
        (&json!(3), &json!(1), &json!(1), &json!(1))
    );
    assert_eq!(first["status"], "failed");
    assert_eq!(first["passRate"], 50.0);
    assert_eq!(first["title"], "Unit tests on main (a1b2c3d)");
    let id = first["id"].as_str().unwrap();
    assert!(
        first["url"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/o/acme/runs?run={id}"))
    );

    // The same report again: the same run, nothing added.
    let (s, again) = w.ci(&token, q, JUNIT).await;
    assert_eq!((s, &again["repeated"]), (StatusCode::OK, &json!(true)));
    assert_eq!(again["id"], first["id"]);
    // The run tried again in CI: its part is replaced.
    let fixed = w
        .run(&token, "run=42", &[("adds", "passed"), ("pays", "passed")])
        .await;
    assert_eq!((&fixed["id"], &fixed["total"]), (&first["id"], &json!(2)));
    assert_eq!(fixed["status"], "passed");
    // Another shard adds to it, and coverage joins it.
    let shard = w
        .run(&token, "run=42&part=two", &[("ships", "passed")])
        .await;
    assert_eq!((&shard["id"], &shard["total"]), (&first["id"], &json!(3)));
    let (s, covered) = w.ci(&token, "coverage?run=42", LCOV).await;
    assert_eq!(
        (s, &covered["lineCoverage"]),
        (StatusCode::OK, &json!(80.0))
    );
    let (_, covered) = w.ci(&token, "coverage?run=42", LCOV).await;
    assert_eq!(covered["repeated"], true);
    assert_eq!(covered["total"], 3);

    let page = w.get("/m/test-runs").await;
    assert_eq!(page["total"], 1);
    let detail = w.get(&format!("/runs/{id}")).await;
    let v = &detail["run"]["values"];
    assert_eq!(
        (&v["commit"], &v["author"]),
        (&json!("a1b2c3d4e5"), &json!("max"))
    );
    assert_eq!(v["branchCoverage"], 50);
    assert_eq!(detail["run"]["createdBy"], "ci:CI");
    assert_eq!(detail["projectName"], "Shop");
    assert_eq!(detail["files"][0]["file"], "src/a.ts");
    assert_eq!(detail["suites"][0]["total"], 3);
    assert_eq!(detail["previous"], Value::Null);
    w.h.drop().await;
}

#[tokio::test]
async fn parts_that_arrive_together_make_one_run() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (_, token) = w.token(&project).await;
    let one = async |n: u32| {
        w.run(
            &token,
            &format!("run=7&part=shard-{n}"),
            &[(&format!("a{n}"), "passed"), (&format!("b{n}"), "failed")],
        )
        .await
    };
    let all = tokio::join!(one(1), one(2), one(3), one(4));
    assert_eq!(all.0["id"], all.3["id"]);
    let page = w.get("/m/test-runs").await;
    assert_eq!(page["total"], 1, "{page}");
    let v = &page["items"][0]["values"];
    assert_eq!((&v["total"], &v["failed"]), (&json!(8), &json!(4)));
    assert_eq!(v["durationMs"], 800);
    assert_eq!(w.rows(runs::LOCKS).await, 0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_big_report_comes_in_chunks() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (_, token) = w.token(&project).await;
    let (a, b) = JUNIT.split_at(200);
    let (s, v) = w.ci(&token, "results?commit=abc&chunk=2&chunks=2", b).await;
    assert_eq!(
        (s, v),
        (StatusCode::ACCEPTED, json!({ "received": 1, "of": 2 }))
    );
    let (s, v) = w.ci(&token, "results?commit=abc&chunk=1&chunks=2", a).await;
    assert_eq!((s, &v["total"]), (StatusCode::CREATED, &json!(3)), "{v}");
    assert_eq!(w.rows(runs::CHUNKS).await, 0);
    // One request holds 256 KB at most.
    let (s, _) = w.ci(&token, "results?run=1", "x".repeat(300 * 1024)).await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE);
    w.h.drop().await;
}

#[tokio::test]
async fn what_a_ci_sends_wrong_is_said_and_nothing_is_kept() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (_, token) = w.token(&project).await;
    let xxe = r#"<!DOCTYPE x [<!ENTITY e SYSTEM "file:///etc/passwd">]><testsuite><testcase name="&e;"/></testsuite>"#;
    for (path, body, status, part) in [
        (
            "results?run=1",
            "",
            StatusCode::BAD_REQUEST,
            "body is empty",
        ),
        (
            "results?run=1",
            "hello",
            StatusCode::UNPROCESSABLE_ENTITY,
            "JUnit XML",
        ),
        (
            "results?run=1",
            xxe,
            StatusCode::UNPROCESSABLE_ENTITY,
            "DOCTYPE",
        ),
        (
            "results?run=1&kind=magic",
            JUNIT,
            StatusCode::UNPROCESSABLE_ENTITY,
            "Use unit, integration",
        ),
        (
            "results?run=1&nope=1",
            JUNIT,
            StatusCode::UNPROCESSABLE_ENTITY,
            "\"nope\" is not known",
        ),
        (
            "coverage",
            LCOV,
            StatusCode::UNPROCESSABLE_ENTITY,
            "which run",
        ),
        (
            "coverage?run=1",
            "nothing",
            StatusCode::UNPROCESSABLE_ENTITY,
            "end_of_record",
        ),
    ] {
        let (s, v) = w.ci(&token, path, body).await;
        assert_eq!(s, status, "{path}: {v}");
        assert!(v["error"].as_str().unwrap().contains(part), "{path}: {v}");
    }
    assert_eq!(w.get("/m/test-runs").await["total"], 0);
    assert_eq!(w.rows(runs::TESTS).await, 0);
    // The kind by its label, and a run with only figures.
    let (s, v) = w
        .ci(
            &token,
            "results?run=9&kind=Performance&name=Load%20test",
            r#"{"metrics":{"p95Ms":320.5},"status":"failed"}"#,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(
        (&v["title"], &v["status"]),
        (&json!("Load test"), &json!("failed"))
    );
    let detail = w.get(&format!("/runs/{}", v["id"].as_str().unwrap())).await;
    assert_eq!(detail["metrics"]["p95Ms"], 320.5);
    // Coverage alone is a run that still waits for its results.
    let (_, v) = w.ci(&token, "coverage?run=10", r#"{"lines":81}"#).await;
    assert_eq!(v["status"], "no-results");
    w.h.drop().await;
}

#[tokio::test]
async fn only_a_working_token_gets_in() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (id, token) = w.token(&project).await;
    let (s, v) = w.ci(&token, "check", "").await;
    assert_eq!((s, &v["project"]), (StatusCode::OK, &json!("Shop")));
    let wrong = format!("{}x", &token[..token.len() - 1]);
    for bad in [
        "",
        "nonsense",
        "dtt_",
        "dtt_000000000000_abc",
        wrong.as_str(),
    ] {
        let (s, _) = w.ci(bad, "results?run=1", JUNIT).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{bad}");
    }
    // The same key in the header other tools use.
    let (s, _) =
        w.h.call_with(
            Method::GET,
            "/api/ci/check",
            None,
            None,
            &[("x-api-key", &token)],
        )
        .await;
    assert_eq!(s, StatusCode::OK);

    // Members see that it exists and when it was used, never the secret; they cannot make or revoke one.
    let list = w.get(&format!("/ci/tokens?project={project}")).await;
    assert_eq!(list["manages"], false);
    let t = &list["items"][0];
    assert_eq!(t["status"], "active");
    assert!(t["lastUsedAt"].is_string());
    assert!(token.ends_with(t["hint"].as_str().unwrap()));
    assert!(!list.to_string().contains(&token));
    let stored =
        w.h.records
            .db
            .collection::<Document>(tokens::TOKENS)
            .find_one(doc! {})
            .await
            .unwrap()
            .unwrap();
    assert!(!stored.to_string().contains(&token));
    let new = json!({ "project": project, "name": "x" });
    let (s, _) = w.call(&w.member, Method::POST, "/ci/tokens", new).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("/ci/tokens/{id}"),
            json!(null),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    for bad in [
        json!({ "project": project, "name": " " }),
        json!({ "project": project, "name": "x", "expiresInDays": 0 }),
    ] {
        let (s, _) = w.call(&w.owner, Method::POST, "/ci/tokens", bad).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let gone = json!({ "project": "0".repeat(32), "name": "x" });
    let (s, _) = w.call(&w.owner, Method::POST, "/ci/tokens", gone).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // An expired one, an archived project and a suspended organization stop it; revoking does for good.
    let db = &w.h.records.db;
    let coll = db.collection::<Document>(tokens::TOKENS);
    let set = async |v: Document| {
        coll.update_one(doc! { "_id": &id }, doc! { "$set": v })
            .await
            .unwrap();
    };
    set(doc! { "expiresAt": DateTime::from_millis(1) }).await;
    assert_eq!(w.ci(&token, "check", "").await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(w.get("/ci/tokens").await["items"][0]["status"], "expired");
    set(doc! { "expiresAt": null }).await;
    let projects = w.h.records.coll("projects");
    projects
        .update_one(
            doc! { "_id": &project },
            doc! { "$set": { "values.archived": true } },
        )
        .await
        .unwrap();
    assert_eq!(w.ci(&token, "check", "").await.0, StatusCode::FORBIDDEN);
    projects
        .update_one(
            doc! { "_id": &project },
            doc! { "$set": { "values.archived": false } },
        )
        .await
        .unwrap();
    let orgs = db.collection::<Document>("_orgs");
    orgs.update_one(
        doc! { "_id": ORG },
        doc! { "$set": { "status": "suspended" } },
    )
    .await
    .unwrap();
    assert_eq!(w.ci(&token, "check", "").await.0, StatusCode::UNAUTHORIZED);
    orgs.update_one(doc! { "_id": ORG }, doc! { "$set": { "status": "active" } })
        .await
        .unwrap();
    assert_eq!(w.ci(&token, "check", "").await.0, StatusCode::OK);
    let (s, v) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/ci/tokens/{id}"),
            json!(null),
        )
        .await;
    assert_eq!((s, &v["status"]), (StatusCode::OK, &json!("revoked")));
    assert_eq!(w.ci(&token, "check", "").await.0, StatusCode::UNAUTHORIZED);
    let (s, _) = w
        .call(&w.owner, Method::DELETE, "/ci/tokens/none", json!(null))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn one_address_cannot_try_tokens_without_end() {
    let w = world().await;
    let mut last = StatusCode::OK;
    for _ in 0..241 {
        last =
            w.h.call_with(
                Method::GET,
                "/api/ci/check",
                None,
                None,
                &[("x-real-ip", "9.9.9.9")],
            )
            .await
            .0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    w.h.drop().await;
}

#[tokio::test]
async fn a_project_has_at_most_twenty_working_tokens() {
    let w = world().await;
    let project = w.project("Shop").await;
    for _ in 0..20 {
        w.token(&project).await;
    }
    let (s, v) = w
        .call(
            &w.owner,
            Method::POST,
            "/ci/tokens",
            json!({ "project": project, "name": "one more" }),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn runs_are_searched_compared_and_followed() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (_, token) = w.token(&project).await;
    let id = |v: &Value| v["id"].as_str().unwrap().to_owned();
    let one = id(&w
        .run(
            &token,
            "run=1&branch=main&commit=c1",
            &[
                ("adds", "passed"),
                ("pays", "failed"),
                ("old", "passed"),
                ("moody", "passed"),
            ],
        )
        .await);
    let two = id(&w
        .run(
            &token,
            "run=2&branch=main&commit=c1",
            &[
                ("adds", "failed"),
                ("pays", "passed"),
                ("new", "passed"),
                ("moody", "flaky"),
            ],
        )
        .await);
    let on_branch = id(&w
        .run(&token, "run=3&branch=fix&commit=c2", &[("adds", "passed")])
        .await);

    // The tests of a run.
    let tests = w.get(&format!("/runs/{two}/tests")).await;
    assert_eq!(tests["total"], 4);
    assert_eq!(tests["items"][0]["name"], "adds");
    assert_eq!(tests["items"][0]["message"], "adds broke");
    assert_eq!(tests["items"][0]["bug"], Value::Null);
    for (q, total) in [
        ("status=failed", 1),
        ("status=flaky", 1),
        ("status=skipped", 0),
        ("q=PAYS", 1),
        ("q=.*", 0),
        ("suite=basket&sort=slowest", 4),
        ("suite=none", 0),
        ("page=2", 4),
    ] {
        let v = w.get(&format!("/runs/{two}/tests?{q}")).await;
        assert_eq!(v["total"], total, "{q}");
    }
    let (s, _) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/runs/{two}/tests?status=odd"),
            json!(null),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // Beside the one before it.
    let c = w.get(&format!("/runs/{two}/compare")).await;
    assert_eq!(c["base"]["id"], json!(one));
    for (part, name) in [
        ("newFailures", "adds"),
        ("fixed", "pays"),
        ("added", "new"),
        ("removed", "old"),
    ] {
        assert_eq!(c[part]["count"], 1, "{part}");
        assert_eq!(c[part]["items"][0]["name"], name);
    }
    assert_eq!(c["change"]["passRate"], 0.0);
    // The first run of a branch is compared with the main branch.
    let c = w.get(&format!("/runs/{on_branch}/compare")).await;
    assert_eq!(c["base"]["id"], json!(two));
    let c = w
        .get(&format!("/runs/{on_branch}/compare?with={one}"))
        .await;
    assert_eq!(c["base"]["id"], json!(one));
    let first = w.get(&format!("/runs/{one}/compare")).await;
    assert_eq!(first["base"], Value::Null);
    let (_, perf) = w
        .ci(
            &token,
            "results?run=4&kind=performance",
            r#"{"metrics":{"a":1}}"#,
        )
        .await;
    let (s, _) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/runs/{two}/compare?with={}", id(&perf)),
            json!(null),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // Flaky: mixed on one commit, or passed on a retry. "pays" and "adds" both went both ways on c1.
    let f = w
        .get(&format!("/flaky?project={project}&branch=main"))
        .await;
    assert_eq!(f["runs"], 2);
    let names: Vec<&str> = f["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["adds", "pays", "moody"]);
    assert_eq!(f["items"][2]["retries"], 1);
    assert_eq!(f["items"][0]["recent"][1]["status"], "failed");

    let key = f["items"][0]["key"].as_str().unwrap();
    let h = w.get(&format!("/history/{key}?project={project}")).await;
    assert_eq!(h["results"].as_array().unwrap().len(), 3);
    assert_eq!(h["results"][0]["run"]["id"], json!(on_branch));
    let (s, _) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/history/none?project={project}"),
            json!(null),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let t = w
        .get(&format!("/trend?project={project}&kind=unit&days=7"))
        .await;
    let at: Vec<&Value> = t["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["id"])
        .collect();
    assert_eq!(at, [&json!(one), &json!(two), &json!(on_branch)]);
    let c = w.get(&format!("/run-choices?project={project}")).await;
    assert_eq!(
        c,
        json!({ "mainBranch": "main", "branches": ["fix", "main"], "kinds": ["performance", "unit"] })
    );

    // Deleting is for owners and admins, and takes the tests along.
    let (s, _) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("/runs/{one}"),
            json!(null),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let before = w.rows(runs::TESTS).await;
    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/runs/{one}"),
            json!(null),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w.rows(runs::TESTS).await, before - 4);
    let (s, _) = w
        .call(&w.member, Method::GET, &format!("/runs/{one}"), json!(null))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // Sending it again makes it again.
    let back = w
        .run(&token, "run=1&branch=main", &[("adds", "passed")])
        .await;
    assert_ne!(id(&back), one);
    w.h.drop().await;
}

pub async fn save(w: &World, edit: impl Fn(&mut Value)) -> Value {
    let mut saved = w.get("/tests-settings").await;
    edit(&mut saved["settings"]);
    let (s, v) = w
        .call(
            &w.owner,
            Method::PUT,
            "/tests-settings",
            json!({ "settings": saved["settings"], "version": saved["version"] }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

#[tokio::test]
async fn a_failing_test_is_one_bug() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (_, token) = w.token(&project).await;
    let run = w
        .run(
            &token,
            "run=1&branch=main&commit=c1&link=https://ci.example/1",
            &[("pays", "failed"), ("adds", "passed")],
        )
        .await;
    assert_eq!(run["bugsRaised"], 0);
    let path = format!("/runs/{}/bugs", run["id"].as_str().unwrap());
    let tests = w
        .get(&format!("/runs/{}/tests", run["id"].as_str().unwrap()))
        .await;
    let key = |i: usize| tests["items"][i]["key"].as_str().unwrap().to_owned();
    let (s, v) = w
        .call(
            &w.member,
            Method::POST,
            &path,
            json!({ "test": key(0), "severity": "high", "description": "Cards only." }),
        )
        .await;
    assert_eq!(
        (s, &v["created"]),
        (StatusCode::CREATED, &json!(true)),
        "{v}"
    );
    let b = &v["bug"]["values"];
    assert_eq!(b["title"], "pays fails");
    assert_eq!(
        (&b["found"], &b["severity"], &b["build"]),
        (&json!("automated"), &json!("high"), &json!("c1"))
    );
    assert!(
        b["description"]
            .as_str()
            .unwrap()
            .starts_with("Cards only.\nTest: pays")
    );
    let bug = v["bug"]["id"].as_str().unwrap().to_owned();
    let (s, v) = w
        .call(&w.member, Method::POST, &path, json!({ "test": key(0) }))
        .await;
    assert_eq!(
        (s, &v["created"], &v["bug"]["id"]),
        (StatusCode::OK, &json!(false), &json!(bug))
    );
    for (body, status) in [
        (json!({ "test": key(1) }), StatusCode::BAD_REQUEST),
        (json!({ "test": "none" }), StatusCode::NOT_FOUND),
        (
            json!({ "test": key(0), "severity": "huge" }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "test": key(0), "assignee": "x@elsewhere.com" }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let (s, v) = w.call(&w.member, Method::POST, &path, body).await;
        assert_eq!(s, status, "{v}");
    }
    let row = w
        .get(&format!(
            "/runs/{}/tests?status=failed",
            run["id"].as_str().unwrap()
        ))
        .await;
    assert_eq!(row["items"][0]["bug"]["id"], json!(bug));

    // Marked fixed, it fails again: the same bug opens again and counts the run once.
    let at = format!("/m/bugs/{bug}");
    let now = w.get(&at).await;
    let mut values = now["values"].clone();
    values["status"] = json!("fixed");
    values["occurrences"] = json!(99);
    let (s, v) = w
        .call(
            &w.member,
            Method::PUT,
            &at,
            json!({ "values": values, "version": now["version"] }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v["values"]["occurrences"], 1,
        "people do not write what the portal counts"
    );
    w.run(&token, "run=2&branch=main", &[("pays", "failed")])
        .await;
    w.run(&token, "run=2&branch=main&part=b", &[("ships", "passed")])
        .await;
    w.run(&token, "run=3&branch=side", &[("pays", "failed")])
        .await;
    let now = w.get(&at).await;
    assert_eq!(
        (&now["values"]["status"], &now["values"]["occurrences"]),
        (&json!("open"), &json!(2))
    );

    // When the organization wants it, new failures on the main branch raise their own bugs.
    save(&w, |s| s["autoBugs"] = json!(true)).await;
    let many: Vec<String> = (0..25).map(|i| format!("t{i:02}")).collect();
    let mut tests: Vec<(&str, &str)> = many.iter().map(|n| (n.as_str(), "failed")).collect();
    tests.push(("pays", "failed"));
    let v = w.run(&token, "run=4&branch=main", &tests).await;
    assert_eq!(v["bugsRaised"], 20);
    let v = w
        .run(&token, "run=5&branch=side", &[("other", "failed")])
        .await;
    assert_eq!(v["bugsRaised"], 0);
    assert_eq!(w.get("/m/bugs").await["total"], 21);
    w.h.drop().await;
}

/// Three cases in two suites; their ids.
async fn cases(w: &World, project: &str) -> Vec<String> {
    let suite = w
        .add("suites", json!({ "name": "Checkout", "project": project }))
        .await;
    let mut out = Vec::new();
    for (title, priority, steps, suite) in [
        (
            "Pay by card",
            "critical",
            "1. Press Pay => The receipt opens\n2. Close it",
            json!(suite),
        ),
        ("Empty basket", "low", "", json!(suite)),
        (
            "Sign in",
            "high",
            "Open the page\nSign in => The name shows",
            Value::Null,
        ),
    ] {
        out.push(
            w.add("cases", json!({ "title": title, "project": project, "priority": priority, "steps": steps, "suite": suite, "caseType": "smoke" }))
                .await,
        );
    }
    out
}

#[tokio::test]
async fn people_run_cases_step_by_step() {
    let w = world().await;
    let project = w.project("Shop").await;
    cases(&w, &project).await;
    let (s, run) = w
        .call(
            &w.member,
            Method::POST,
            "/manual-runs",
            json!({ "name": "Release 2", "project": project, "environment": "staging", "build": "2.0", "dueDate": "2026-12-31", "assignee": "mia@acme.com" }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{run}");
    let id = run["run"]["id"].as_str().unwrap().to_owned();
    let titles: Vec<&str> = run["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["values"]["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        ["Sign in", "Pay by card", "Empty basket"],
        "by suite, then by priority"
    );
    assert_eq!(run["run"]["refs"]["project"]["title"], "Shop");
    assert_eq!(run["run"]["values"]["left"], 3);
    let result = |i: usize| run["results"][i]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        run["results"][1]["stepList"][0],
        json!({ "action": "Press Pay", "expected": "The receipt opens", "status": "", "note": "" })
    );
    assert_eq!(run["results"][0]["values"]["assignee"], "mia@acme.com");

    // One step, then the rest.
    let path = format!("/case-results/{}", result(0));
    let put = async |path: &str, body: Value| w.call(&w.member, Method::PUT, path, body).await;
    let (s, v) = put(
        &path,
        json!({ "marks": [{ "status": "passed" }], "version": 1 }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["result"]["values"]["status"], "in-progress");
    let (s, v) = put(
        &path,
        json!({ "marks": [{ "status": "passed" }, { "status": "passed" }], "version": 1 }),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let (_, v) = put(
        &path,
        json!({ "marks": [{ "status": "passed" }, { "status": "passed" }] }),
    )
    .await;
    assert_eq!(v["result"]["values"]["status"], "passed");
    assert_eq!(v["result"]["values"]["executedBy"], "max@acme.com");
    assert_eq!(
        (&v["run"]["values"]["passed"], &v["run"]["values"]["left"]),
        (&json!(1), &json!(2))
    );

    // A failure says what went wrong, with a file.
    let path = format!("/case-results/{}", result(1));
    for (body, name) in [
        (json!({ "marks": [{ "status": "failed" }] }), "note"),
        (
            json!({ "marks": [{ "status": "failed", "note": "x" }], "status": "passed" }),
            "status",
        ),
        (json!({ "status": "great" }), "status"),
        (json!({ "marks": [{}, {}, {}] }), "marks"),
    ] {
        let (s, v) = put(&path, body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["fields"][name].is_string(), "{v}");
    }
    let (s, file) =
        w.h.upload(
            &format!("/api/o/{ORG}/files"),
            "shot.txt",
            b"what I saw",
            Some(&w.member),
        )
        .await;
    assert!(s.is_success(), "{file}");
    let (s, v) = put(
        &path,
        json!({ "marks": [{ "status": "failed", "note": "stays empty" }], "note": "Twice.", "evidence": [{ "id": file["id"] }] }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["result"]["values"]["evidence"][0]["id"], file["id"]);

    // It raises one bug.
    let (s, b) = w
        .call(
            &w.member,
            Method::POST,
            &format!("{path}/bug"),
            json!({ "severity": "high" }),
        )
        .await;
    assert_eq!(
        (s, &b["created"]),
        (StatusCode::CREATED, &json!(true)),
        "{b}"
    );
    let values = &b["bug"]["values"];
    assert_eq!(
        (&values["found"], &values["build"], &values["environment"]),
        (&json!("manual-run"), &json!("2.0"), &json!("staging"))
    );
    assert!(
        values["description"]
            .as_str()
            .unwrap()
            .contains("1. Press Pay (expected: The receipt opens) - failed: stays empty")
    );
    let (s, again) = w
        .call(
            &w.member,
            Method::POST,
            &format!("{path}/bug"),
            json!({ "title": "Other" }),
        )
        .await;
    assert_eq!((s, &again["bug"]["id"]), (StatusCode::OK, &b["bug"]["id"]));
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/case-results/{}/bug", result(0)),
            json!({}),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let detail = w.get(&format!("/manual-runs/{id}")).await;
    assert_eq!(detail["owns"], true);
    assert_eq!(detail["results"][1]["bug"]["id"], b["bug"]["id"]);
    let report = &detail["report"];
    assert_eq!(report["passRate"], 33.33);
    assert_eq!(report["bySuite"][0]["name"], "Checkout");
    assert_eq!(report["byPriority"][0]["name"], "critical");
    assert_eq!(
        report["byPerson"][1],
        json!({ "name": "max@acme.com", "total": 2, "passed": 1, "failed": 1, "blocked": 0, "skipped": 0, "left": 0, "passRate": 50.0 })
    );

    // Finished is closed for changes, by who started it or an owner.
    let mia = sso("mia@acme.com", false);
    let (s, _) = w
        .call(
            &mia,
            Method::POST,
            &format!("/manual-runs/{id}/finish"),
            json!({}),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, v) = w
        .call(
            &mia,
            Method::GET,
            &format!("/manual-runs/{id}"),
            json!(null),
        )
        .await;
    assert_eq!(v["owns"], false);
    let done = w
        .post(&format!("/manual-runs/{id}/finish"), json!({}))
        .await;
    assert_eq!(
        (
            &done["run"]["values"]["status"],
            &done["run"]["values"]["finishedBy"]
        ),
        (&json!("finished"), &json!("max@acme.com"))
    );
    let (s, _) = put(&path, json!({ "status": "passed" })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let open = w
        .post(&format!("/manual-runs/{id}/reopen"), json!({}))
        .await;
    assert_eq!(open["run"]["values"]["finishedAt"], Value::Null);
    let (_, v) = put(
        &format!("/case-results/{}", result(0)),
        json!({ "status": "untested", "marks": [] }),
    )
    .await;
    assert_eq!(v["result"]["values"]["executedBy"], Value::Null);

    // What failed, again.
    let next = w
        .post(
            "/manual-runs",
            json!({ "name": "Again", "project": project, "failedOf": id }),
        )
        .await;
    assert_eq!(next["results"].as_array().unwrap().len(), 1);
    assert_eq!(next["results"][0]["values"]["title"], "Pay by card");

    let (s, _) = w
        .call(
            &mia,
            Method::DELETE,
            &format!("/manual-runs/{id}"),
            json!(null),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/manual-runs/{id}"),
            json!(null),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w.get("/m/case-results").await["total"], 1);
    assert_eq!(w.get("/m/bugs").await["total"], 1, "the bug stays");
    w.h.drop().await;
}

#[tokio::test]
async fn a_run_takes_the_cases_it_is_told_to() {
    let w = world().await;
    let project = w.project("Shop").await;
    let other = w.project("Blog").await;
    let ids = cases(&w, &project).await;
    let plan = w
        .add("plans", json!({ "name": "Important", "project": project, "priorities": ["critical", "high"], "caseTypes": ["smoke"] }))
        .await;
    let start = async |body: Value| w.call(&w.member, Method::POST, "/manual-runs", body).await;
    let (s, v) = start(json!({ "name": "P", "project": project, "plan": plan })).await;
    assert_eq!(
        (s, &v["run"]["values"]["total"]),
        (StatusCode::CREATED, &json!(2)),
        "{v}"
    );
    let (_, v) = start(json!({ "name": "C", "project": project, "cases": [ids[1]] })).await;
    let run = v["run"]["id"].as_str().unwrap().to_owned();
    assert_eq!(v["run"]["values"]["total"], 1);
    for (body, name) in [
        (json!({ "name": " ", "project": project }), "name"),
        (json!({ "name": "x", "project": "none" }), "project"),
        (json!({ "name": "x", "project": other }), "cases"),
        (
            json!({ "name": "x", "project": project, "cases": ["none"] }),
            "cases",
        ),
        (
            json!({ "name": "x", "project": project, "failedOf": run }),
            "cases",
        ),
        (
            json!({ "name": "x", "project": project, "assignee": "x@elsewhere.com" }),
            "assignee",
        ),
        (
            json!({ "name": "x", "project": project, "environment": "the moon" }),
            "environment",
        ),
    ] {
        let (s, v) = start(body.clone()).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {v}");
        assert!(v["fields"][name].is_string(), "{body}: {v}");
    }
    w.add(
        "cases",
        json!({ "title": "Post", "project": other, "priority": "low" }),
    )
    .await;
    let (s, v) = start(json!({ "name": "x", "project": other, "plan": plan })).await;
    assert_eq!(
        (s, v["fields"]["plan"].is_string()),
        (StatusCode::UNPROCESSABLE_ENTITY, true)
    );

    // Editing and giving the cases to somebody.
    let edit = json!({ "name": "C2", "build": "3.1", "version": 1 });
    let mia = sso("mia@acme.com", false);
    let path = format!("/manual-runs/{run}");
    let (s, _) = w.call(&mia, Method::PUT, &path, edit.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w.call(&w.member, Method::PUT, &path, edit.clone()).await;
    assert_eq!(
        (s, &v["run"]["values"]["build"]),
        (StatusCode::OK, &json!("3.1")),
        "{v}"
    );
    let (s, _) = w.call(&w.member, Method::PUT, &path, edit).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let v = w
        .post(
            &format!("{path}/assign"),
            json!({ "assignee": "mia@acme.com" }),
        )
        .await;
    assert_eq!(v["results"][0]["values"]["assignee"], "mia@acme.com");
    let one = v["results"][0]["id"].clone();
    let v = w
        .post(
            &format!("{path}/assign"),
            json!({ "assignee": "", "results": [one] }),
        )
        .await;
    assert_eq!(v["results"][0]["values"]["assignee"], Value::Null);
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("{path}/assign"),
            json!({ "assignee": "x@elsewhere.com" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    // The generic pages cannot write what only a run may.
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/m/manual-runs",
            json!({ "values": { "name": "x", "project": project } }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}

#[tokio::test]
async fn a_case_keeps_its_rules_and_shows_its_story() {
    let w = world().await;
    let project = w.project("Shop").await;
    let other = w.project("Blog").await;
    let foreign = w
        .add("suites", json!({ "name": "Posts", "project": other }))
        .await;
    let create = async |module: &str, values: Value| {
        w.call(
            &w.member,
            Method::POST,
            &format!("/m/{module}"),
            json!({ "values": values }),
        )
        .await
    };
    for (module, values, name) in [
        (
            "cases",
            json!({ "title": "x", "project": project, "priority": "low", "steps": "=> nothing" }),
            "steps",
        ),
        (
            "cases",
            json!({ "title": "x", "project": project, "priority": "low", "suite": foreign }),
            "suite",
        ),
        (
            "cases",
            json!({ "title": "x", "project": project, "priority": "low", "assignee": "x@elsewhere.com" }),
            "assignee",
        ),
        (
            "plans",
            json!({ "name": "x", "project": project, "suite": foreign }),
            "suite",
        ),
        (
            "bugs",
            json!({ "title": "x", "project": project, "severity": "low", "status": "open", "assignee": "x@elsewhere.com" }),
            "assignee",
        ),
    ] {
        let (s, v) = create(module, values).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][name].is_string(), "{v}");
    }
    let (_, bug) = create("bugs", json!({ "title": "Typo", "project": project, "severity": "low", "status": "open", "found": "automated", "testKey": "stolen" })).await;
    assert_eq!(
        (&bug["values"]["found"], &bug["values"]["testKey"]),
        (&json!("person"), &Value::Null)
    );

    let case = w
        .add("cases", json!({ "title": "Pay", "project": project, "priority": "high", "steps": "1) Press Pay=>Opens", "automatedBy": "pays" }))
        .await;
    let (_, token) = w.token(&project).await;
    w.run(&token, "run=1&branch=main", &[("pays", "passed")])
        .await;
    let run = w
        .post("/manual-runs", json!({ "name": "R", "project": project }))
        .await;
    let result = run["results"][0]["id"].as_str().unwrap();
    w.call(
        &w.member,
        Method::PUT,
        &format!("/case-results/{result}"),
        json!({ "status": "blocked", "note": "No card" }),
    )
    .await;
    w.post(&format!("/case-results/{result}/bug"), json!({}))
        .await;
    let said = w
        .post(
            &format!("/cases/{case}/comments"),
            json!({ "body": " Needs a test card. " }),
        )
        .await;
    let page = w.get(&format!("/cases/{case}/page")).await;
    assert_eq!(page["case"]["values"]["steps"], "Press Pay => Opens");
    assert_eq!(
        page["steps"],
        json!([{ "action": "Press Pay", "expected": "Opens" }])
    );
    assert_eq!(
        (
            &page["history"][0]["status"],
            &page["history"][0]["run"]["title"]
        ),
        (&json!("blocked"), &json!("R"))
    );
    assert_eq!(page["bugs"][0]["title"], "Pay fails");
    assert_eq!(page["automated"]["status"], "passed");
    assert_eq!(
        (&page["comments"][0]["body"], &page["comments"][0]["by"]),
        (&json!("Needs a test card."), &json!("max@acme.com"))
    );
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/cases/{case}/comments"),
            json!({ "body": " " }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let at = format!("/cases/{case}/comments/{}", said["id"].as_str().unwrap());
    // Its writer may change it; anybody else, an owner too, may not.
    let new = json!({ "body": "Needs two cards." });
    let (s, v) = w.call(&w.member, Method::PUT, &at, new.clone()).await;
    assert_eq!((s, &v["body"]), (StatusCode::OK, &new["body"]));
    assert!(said["editedAt"].is_null() && v["editedAt"].is_string());
    let (s, same) = w.call(&w.member, Method::PUT, &at, new.clone()).await;
    assert_eq!((s, &same["editedAt"]), (StatusCode::OK, &v["editedAt"]));
    let (s, _) = w.call(&w.owner, Method::PUT, &at, new.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w
        .call(&w.member, Method::PUT, &at, json!({ "body": "" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = w
        .call(
            &sso("mia@acme.com", false),
            Method::DELETE,
            &at,
            json!(null),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w.call(&w.member, Method::DELETE, &at, json!(null)).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = w.call(&w.member, Method::DELETE, &at, json!(null)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w.call(&w.member, Method::PUT, &at, new).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // A retired case is left out of runs; deleting one asks nothing of the rules.
    let now = w.get(&format!("/m/cases/{case}")).await;
    let mut values = now["values"].clone();
    values["retired"] = json!(true);
    w.call(
        &w.member,
        Method::PUT,
        &format!("/m/cases/{case}"),
        json!({ "values": values, "version": now["version"] }),
    )
    .await;
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/manual-runs",
            json!({ "name": "R2", "project": project }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("/m/cases/{case}"),
            json!({ "version": now["version"].as_i64().unwrap() + 1 }),
        )
        .await;
    assert!(s.is_success());
    w.h.drop().await;
}

#[tokio::test]
async fn confidence_follows_the_main_branch() {
    let w = world().await;
    let project = w.project("Shop").await;
    let (_, token) = w.token(&project).await;
    let v = w.get(&format!("/quality?project={project}")).await;
    assert_eq!(
        (&v["score"], &v["level"]),
        (&Value::Null, &json!("unknown"))
    );
    w.run(
        &token,
        "run=1&branch=main&commit=a",
        &[("adds", "passed"), ("pays", "passed")],
    )
    .await;
    w.ci(&token, "coverage?run=1&branch=main", r#"{"lines":90}"#)
        .await;
    let good = w.get(&format!("/quality?project={project}")).await;
    assert_eq!(
        (&good["level"], &good["ready"]),
        (&json!("high"), &json!(true)),
        "{good}"
    );
    assert_eq!(good["coverage"], 90.0);
    w.run(
        &token,
        "run=2&branch=main&commit=b",
        &[("adds", "passed"), ("pays", "failed")],
    )
    .await;
    w.run(&token, "run=3&branch=side", &[("adds", "failed")])
        .await;
    w.add("bugs", json!({ "title": "Money lost", "project": project, "severity": "critical", "status": "open" })).await;
    w.add("projects", json!({ "name": "Blog" })).await;
    w.add("projects", json!({ "name": "Old", "archived": true }))
        .await;
    let all = w.get("/quality").await;
    let names: Vec<&Value> = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["project"]["name"])
        .collect();
    assert_eq!(names, [&json!("Blog"), &json!("Shop")]);
    let shop = &all["items"][1];
    let signal = |id: &str| {
        shop["signals"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == id)
            .unwrap()["score"]
            .clone()
    };
    assert_eq!(
        (signal("automated"), signal("regression"), signal("bugs")),
        (json!(50.0), json!(80.0), json!(75.0))
    );
    assert_eq!(signal("manual"), Value::Null);
    assert_eq!(
        shop["blockers"],
        json!([
            "Unit tests on main (b): 1 test failed.",
            "1 critical bug open."
        ])
    );
    assert_eq!(shop["ready"], false);
    w.h.drop().await;
}

#[tokio::test]
async fn settings_belong_to_owners_and_clean_up_old_runs() {
    let w = world().await;
    let read = w.get("/tests-settings").await;
    assert_eq!(
        (&read["version"], &read["settings"]["keepDays"]),
        (&json!(0), &json!(180))
    );
    let body = json!({ "settings": read["settings"], "version": 0 });
    let (s, _) = w
        .call(&w.member, Method::PUT, "/tests-settings", body.clone())
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let saved = save(&w, |s| s["keepDays"] = json!(30)).await;
    assert_eq!(
        (&saved["version"], &saved["updatedBy"]),
        (&json!(1), &json!("olga@acme.com"))
    );
    let (s, v) = w.call(&w.owner, Method::PUT, "/tests-settings", body).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let mut bad = saved["settings"].clone();
    bad["keepDays"] = json!(1);
    let (s, _) = w
        .call(
            &w.owner,
            Method::PUT,
            "/tests-settings",
            json!({ "settings": bad, "version": 1 }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let project = w.project("Shop").await;
    let (_, token) = w.token(&project).await;
    let old = w.run(&token, "run=1", &[("a", "passed")]).await;
    w.run(&token, "run=2", &[("a", "passed")]).await;
    w.h.records
        .coll("test-runs")
        .update_one(
            doc! { "_id": old["id"].as_str().unwrap() },
            doc! { "$set": { "createdAt": crate::util::days_ago(31) } },
        )
        .await
        .unwrap();
    assert_eq!(w.h.run_schedules().await, ["tests.cleanup", "tests.runs"]);
    assert_eq!(w.get("/m/test-runs").await["total"], 1);
    assert_eq!(w.rows(runs::TESTS).await, 1);
    save(&w, |s| s["keepDays"] = json!(0)).await;
    settings::cleanup(&w.h.records).await.unwrap();
    assert_eq!(w.get("/m/test-runs").await["total"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn nobody_reaches_another_organization() {
    let w = world().await;
    let project = w.project("Shop").await;
    let ids = cases(&w, &project).await;
    let (token_id, token) = w.token(&project).await;
    let run = w.run(&token, "run=1&branch=main", &[("a", "failed")]).await;
    let run = run["id"].as_str().unwrap();
    let manual = w
        .post("/manual-runs", json!({ "name": "R", "project": project }))
        .await;
    let (manual, result) = (
        manual["run"]["id"].as_str().unwrap().to_owned(),
        manual["results"][0]["id"].as_str().unwrap().to_owned(),
    );
    let settings = w.get("/tests-settings").await["settings"].clone();
    let case = &ids[0];
    let get = Method::GET;
    let calls: Vec<(Method, String, Value)> = vec![
        (get.clone(), "/quality".into(), json!(null)),
        (
            get.clone(),
            format!("/quality?project={project}"),
            json!(null),
        ),
        (
            get.clone(),
            format!("/run-choices?project={project}"),
            json!(null),
        ),
        (
            get.clone(),
            format!("/trend?project={project}"),
            json!(null),
        ),
        (
            get.clone(),
            format!("/flaky?project={project}"),
            json!(null),
        ),
        (
            get.clone(),
            format!("/history/x?project={project}"),
            json!(null),
        ),
        (get.clone(), format!("/runs/{run}"), json!(null)),
        (get.clone(), format!("/runs/{run}/tests"), json!(null)),
        (get.clone(), format!("/runs/{run}/compare"), json!(null)),
        (Method::DELETE, format!("/runs/{run}"), json!(null)),
        (
            Method::POST,
            format!("/runs/{run}/bugs"),
            json!({ "test": "x" }),
        ),
        (get.clone(), "/ci/tokens".into(), json!(null)),
        (
            Method::POST,
            "/ci/tokens".into(),
            json!({ "project": project, "name": "x" }),
        ),
        (
            Method::DELETE,
            format!("/ci/tokens/{token_id}"),
            json!(null),
        ),
        (get.clone(), "/tests-settings".into(), json!(null)),
        (
            Method::PUT,
            "/tests-settings".into(),
            json!({ "settings": settings, "version": 0 }),
        ),
        (get.clone(), format!("/cases/{case}/page"), json!(null)),
        (
            Method::POST,
            format!("/cases/{case}/comments"),
            json!({ "body": "x" }),
        ),
        (
            Method::DELETE,
            format!("/cases/{case}/comments/x"),
            json!(null),
        ),
        (
            Method::POST,
            "/manual-runs".into(),
            json!({ "name": "x", "project": project }),
        ),
        (get.clone(), format!("/cases/{case}/changes"), json!(null)),
        (get.clone(), "/front".into(), json!(null)),
        (get.clone(), "/screens".into(), json!(null)),
        (
            get.clone(),
            format!("/code-quality?project={project}"),
            json!(null),
        ),
        (
            get.clone(),
            format!("/scenarios?project={project}"),
            json!(null),
        ),
        (
            get.clone(),
            format!("/figures?project={project}"),
            json!(null),
        ),
        (
            get.clone(),
            format!("/speed?project={project}"),
            json!(null),
        ),
        (get, format!("/manual-runs/{manual}"), json!(null)),
        (
            Method::PUT,
            format!("/manual-runs/{manual}"),
            json!({ "name": "x", "version": 1 }),
        ),
        (
            Method::DELETE,
            format!("/manual-runs/{manual}"),
            json!(null),
        ),
        (
            Method::POST,
            format!("/manual-runs/{manual}/assign"),
            json!({ "assignee": "" }),
        ),
        (
            Method::POST,
            format!("/manual-runs/{manual}/finish"),
            json!({}),
        ),
        (
            Method::POST,
            format!("/manual-runs/{manual}/reopen"),
            json!({}),
        ),
        (
            Method::PUT,
            format!("/case-results/{result}"),
            json!({ "status": "passed" }),
        ),
        (
            Method::POST,
            format!("/case-results/{result}/bug"),
            json!({}),
        ),
    ];
    for (method, path, body) in calls {
        let body = (method != Method::GET).then_some(body);
        // With no session, then somebody of another organization in this one.
        let (s, _) =
            w.h.call(
                method.clone(),
                &format!("/api/o/{ORG}{path}"),
                body.clone(),
                None,
            )
            .await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{method} {path}");
        let (s, _) =
            w.h.call(
                method.clone(),
                &format!("/api/o/{ORG}{path}"),
                body.clone(),
                Some(&w.stranger),
            )
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{method} {path}");
        // The ids of this organization, asked for in their own: not there, or nothing of it.
        let (s, v) =
            w.h.call(
                method.clone(),
                &format!("/api/o/other{path}"),
                body,
                Some(&w.stranger),
            )
            .await;
        assert!(
            !v.to_string().contains("Shop") && !v.to_string().contains(&project),
            "{method} {path}: {s} {v}"
        );
        if path.contains(run)
            || path.contains(&manual)
            || path.contains(&result)
            || path.contains(case.as_str())
            || path.contains(&token_id)
        {
            assert_eq!(s, StatusCode::NOT_FOUND, "{method} {path}: {v}");
        }
    }
    assert_eq!(w.ci(&token, "check", "").await.0, StatusCode::OK);
    w.h.drop().await;
}

#[tokio::test]
async fn an_ai_client_does_what_the_pages_do() {
    let w = world().await;
    let project = w.project("Shop").await;
    let ids = cases(&w, &project).await;
    let mut mcp = w.h.mcp().await;
    let names: Vec<String> = mcp
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .filter(|n| n.starts_with("tests_"))
        .collect();
    assert_eq!(names.len(), 47, "{names:?}");
    macro_rules! tool {
        ($name:literal, $args:tt) => {{
            let mut args = json!($args);
            args["org"] = json!(ORG);
            mcp.call($name, args).await.unwrap()
        }};
    }
    let made = tool!("tests_create_ci_token", { "project": project, "name": "CI", "reason": "connect CI" });
    let token = made["secret"].as_str().unwrap().to_owned();
    let one = w
        .run(
            &token,
            "run=1&branch=main&commit=c",
            &[("a", "passed"), ("b", "failed")],
        )
        .await["id"]
        .clone();
    let two = w
        .run(
            &token,
            "run=2&branch=main&commit=c",
            &[("a", "failed"), ("b", "flaky")],
        )
        .await["id"]
        .clone();
    assert_eq!(
        tool!("tests_release_confidence", {})["items"][0]["project"]["name"],
        "Shop"
    );
    assert_eq!(
        tool!("tests_release_confidence", { "project": project })["level"],
        "medium"
    );
    assert_eq!(
        tool!("tests_get_run", { "run": two })["previous"]["id"],
        one
    );
    let tests = tool!("tests_list_run_tests", { "run": two, "status": "failed" });
    let key = tests["items"][0]["key"].clone();
    assert_eq!(
        tool!("tests_compare_runs", { "run": two })["fixed"]["count"],
        1
    );
    assert_eq!(
        tool!("tests_flaky", { "project": project })["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        tool!("tests_history", { "project": project, "test": key })["name"],
        "a"
    );
    assert_eq!(
        tool!("tests_trend", { "project": project })["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        tool!("tests_raise_bug", { "run": two, "test": key, "reason": "it broke" })["created"],
        true
    );

    assert_eq!(
        tool!("tests_comment_case", { "case": ids[0], "body": "Hi", "reason": "note" })["body"],
        "Hi"
    );
    assert_eq!(
        tool!("tests_get_case", { "case": ids[0] })["comments"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let run = tool!("tests_start_manual_run", { "name": "R", "project": project, "cases": [ids[0]], "reason": "release" });
    let (id, result) = (run["run"]["id"].clone(), run["results"][0]["id"].clone());
    tool!("tests_assign_cases", { "run": id, "assignee": "mia@acme.com", "reason": "share" });
    let v = tool!("tests_record_result", { "result": result, "marks": [{ "status": "failed", "note": "no" }], "reason": "ran it" });
    assert_eq!(v["result"]["values"]["status"], "failed");
    assert_eq!(
        tool!("tests_raise_bug", { "result": result, "reason": "it failed" })["created"],
        true
    );
    tool!("tests_finish_manual_run", { "run": id, "reason": "done" });
    assert_eq!(
        tool!("tests_get_manual_run", { "run": id })["run"]["values"]["status"],
        "finished"
    );
    tool!("tests_reopen_manual_run", { "run": id, "reason": "not done" });
    let no = mcp
        .call(
            "tests_delete_manual_run",
            json!({ "org": ORG, "run": id, "reason": "tidy up" }),
        )
        .await;
    assert!(no.is_err(), "asks first: {no:?}");
    tool!("tests_delete_manual_run", { "run": id, "reason": "tidy up", "confirm": true });
    tool!("tests_delete_run", { "run": one, "reason": "tidy up", "confirm": true });

    let saved = tool!("tests_get_settings", {});
    let saved = tool!("tests_save_settings", { "settings": saved["settings"], "expectedVersion": 0, "reason": "keep" });
    assert_eq!(saved["version"], 1);
    let list = tool!("tests_list_ci_tokens", {});
    assert!(!list.to_string().contains(&token));
    let gone = tool!("tests_revoke_ci_token", { "token": list["items"][0]["id"], "reason": "tidy up", "confirm": true });
    assert_eq!(gone["status"], "revoked");
    w.h.drop().await;
}

#[test]
fn the_extension_names_its_parts() {
    let t = Arc::new(Tests);
    assert_eq!(t.clone().schedules().len(), 2);
    assert_eq!(t.clone().mcp_tools().len(), 47);
    let heard = t.bindings();
    assert!(heard.contains(&"logs.error-reports.created".to_owned()));
    assert!(heard.contains(&"tests.cases.*".to_owned()));
    assert!(heard.contains(&"tests.test-runs.*".to_owned()));
    assert!(heard.contains(&"integrations.connection-answers.created".to_owned()));
}

#[tokio::test]
async fn an_error_of_an_app_becomes_one_bug() {
    let w = world().await;
    let ask = |app: &str, print: &str| {
        Envelope::new(
            "tech.bug-requests.created",
            "tech",
            ORG,
            "olga@acme.com",
            0,
            json!({ "id": "b1", "title": "Cart is empty", "values": { "title": "Cart is empty", "description": "TypeError at cart.ts",
                "severity": "high", "app": app, "page": "/cart", "release": "1.4.0", "fingerprint": print, "reportedBy": "olga@acme.com" } }),
        )
    };
    let first = ask("Shop", "f1");
    for ev in [first.clone(), first, ask("shop", "f1"), ask("", "f2")] {
        w.h.send(ev).await;
    }
    let all = |module: &'static str| async {
        w.h.records
            .all(ORG, module, &serde_json::Map::new())
            .await
            .unwrap()
    };
    let projects = all("projects").await;
    let mut names: Vec<_> = projects
        .iter()
        .map(|p| p.values["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["Apps", "Shop"]);
    let shop = projects
        .iter()
        .find(|p| p.values["name"] == "Shop")
        .unwrap();
    let bugs = all("bugs").await;
    assert_eq!(bugs.len(), 2);
    let b = &bugs
        .iter()
        .find(|b| b.values["project"] == shop.id.as_str())
        .unwrap()
        .values;
    assert_eq!(b["occurrences"], 2, "the same event twice counts once");
    assert_eq!(b["found"], "error");
    assert_eq!(
        (&b["severity"], &b["build"], &b["status"]),
        (&json!("high"), &json!("1.4.0"), &json!("open"))
    );
    let said = b["description"].as_str().unwrap();
    assert!(
        said.contains("TypeError at cart.ts") && said.contains("Page: /cart"),
        "{said}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_bug_becomes_one_ticket_and_hears_how_it_goes() {
    let w = world().await;
    let project = w.project("Shop").await;
    let bug = json!({ "values": { "title": "Cart is empty", "project": project, "status": "open", "severity": "high", "ticket": "FAKE-1" } });
    let (s, b) = w.call(&w.member, Method::POST, "/m/bugs", bug).await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    assert!(b["values"]["ticket"].is_null(), "only the portal writes it");
    let id = b["id"].as_str().unwrap().to_owned();
    let (at, path) = (format!("/m/bugs/{id}"), format!("/bugs/{id}/ticket"));
    let (s, _) = w.call(&w.stranger, Method::POST, &path, json!({})).await;
    assert!(s.is_client_error());
    let (s, b) = w.call(&w.member, Method::POST, &path, json!({})).await;
    assert_eq!(
        (s, &b["values"]["ticketState"]),
        (StatusCode::OK, &json!("asked"))
    );
    let asked = w.h.told("tests.ticket-requests.created").await;
    assert_eq!(asked.len(), 1);
    assert_eq!(
        (&asked[0]["project"], &asked[0]["severity"]),
        (&json!("Shop"), &json!("high"))
    );
    let end = format!("/o/{ORG}/bugs?bug={id}");
    assert!(asked[0]["link"].as_str().unwrap().ends_with(&end));

    let told = |what: &str, from: &str, status: &str, at: &str| {
        let values = json!({ "key": "SHOP-1", "title": "Cart is empty", "status": status });
        let data = json!({ "id": "t1", "title": "", "values": values, "changed": [], "source": format!("tests.bugs:{id}") });
        let kind = format!("tracker.tasks.{what}");
        let mut ev = Envelope::new(&kind, from, ORG, "lee@acme.com", 0, data);
        ev.occurred_at = at.to_owned();
        ev
    };
    w.h.send(told("created", "crm", "open", "2026-12-25T08:00:00.000Z"))
        .await;
    assert!(w.get(&at).await["values"]["ticket"].is_null());
    w.h.send(told(
        "created",
        "tracker",
        "open",
        "2026-12-25T09:00:00.000Z",
    ))
    .await;
    w.h.send(told(
        "updated",
        "tracker",
        "done",
        "2026-12-25T10:00:00.000Z",
    ))
    .await;
    w.h.send(told(
        "updated",
        "tracker",
        "open",
        "2026-12-25T09:30:00.000Z",
    ))
    .await;
    let v = w.get(&at).await["values"].clone();
    assert_eq!(
        (&v["ticket"], &v["ticketState"], &v["status"]),
        (&json!("SHOP-1"), &json!("done"), &json!("open"))
    );
    assert!(
        v["ticketLink"]
            .as_str()
            .unwrap()
            .ends_with("/o/acme/board/SHOP-1")
    );
    let (s, _) = w.call(&w.member, Method::POST, &path, json!({})).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w.h.told("tests.ticket-requests.created").await.len(), 1);
    w.h.send(told(
        "deleted",
        "tracker",
        "done",
        "2026-12-25T11:00:00.000Z",
    ))
    .await;
    let mut now = w.get(&at).await;
    assert!(now["values"]["ticket"].is_null() && now["values"]["ticketState"].is_null());

    now["values"]["status"] = json!("closed");
    let body = json!({ "values": now["values"], "version": now["version"] });
    let (s, _) = w.call(&w.member, Method::PUT, &at, body).await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = w.call(&w.member, Method::POST, &path, json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
}
