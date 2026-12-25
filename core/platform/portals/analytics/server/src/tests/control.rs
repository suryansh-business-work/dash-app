//! Data control: the portal's jobs and their runs, what is stored and its limit, deleting a part, keeping visits apart
//! from events, and who opens the ready dashboards.

use super::*;
use crate::period::{DAY_MS, day_key};
use crate::{jobs, storage};

const REASON: &str = "The old website is gone";

pub fn root() -> String {
    sso("root@dashapp.cloud", true)
}

impl World {
    /// Another organization with its own owner.
    pub async fn globex(&self) -> String {
        self.h.send(org_event("globex", 1, "Globex")).await;
        let gina = member_event("globex", "gina@globex.com", "owner", &["analytics"], 1);
        self.h.send(gina).await;
        sso("gina@globex.com", false)
    }

    pub async fn as_globex(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let path = format!("/api/o/globex{path}");
        self.h.call(method, &path, body, Some(who)).await
    }

    pub async fn readers(&self, area: &str, rule: Value) -> (StatusCode, Value) {
        let path = format!("/analytics/readers/{area}");
        self.call(&self.owner, Method::PUT, &path, Some(rule)).await
    }
}

#[tokio::test]
async fn the_platform_team_sees_the_jobs_and_runs_one_now() {
    let w = world().await;
    for who in [&w.owner, &w.member] {
        let (s, _) = w.call(who, Method::GET, "/analytics/jobs", None).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "jobs are the platform team's");
    }
    let (root, sweep) = (root(), "/analytics/jobs/analytics.sweep");
    let run = format!("{sweep}/run");
    let post = async |path: &str| w.call(&root, Method::POST, path, None).await;
    assert_eq!(
        post("/analytics/jobs/rm-rf/run").await.0,
        StatusCode::NOT_FOUND
    );
    let ran = w.h.run_schedules().await;
    for job in [
        "analytics.notices",
        "analytics.sweep",
        "analytics.storage",
        "analytics.stores",
    ] {
        assert!(ran.iter().any(|r| r == job), "{ran:?}");
    }
    let (s, v) = w.call(&root, Method::GET, "/analytics/jobs", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let first = &v["jobs"][0];
    assert_eq!(
        (&first["key"], &first["everySeconds"], &first["runs"]),
        (&json!("analytics.notices"), &json!(300), &json!(1))
    );
    assert_eq!(first["last"]["outcome"], "done");
    assert_eq!(first["last"]["detail"], "0 alerts checked, 0 mails sent.");
    assert_eq!(
        v["jobs"][2]["last"]["detail"],
        "Counted 1 organizations, warned 0."
    );

    let (s, asked) = post(&run).await;
    assert_eq!(
        (s, &asked["asked"]),
        (StatusCode::ACCEPTED, &json!("Old data"))
    );
    assert_eq!(w.h.run_schedules().await, ["analytics.sweep"]);
    let (_, runs) = w
        .call(&root, Method::GET, &format!("{sweep}/runs?page=1"), None)
        .await;
    assert_eq!(runs["total"], 2);
    assert_eq!(runs["runs"][0]["by"], "root@dashapp.cloud");
    assert_eq!(runs["runs"][1]["by"], "", "the clock started it");
    w.h.drop().await;
}

#[tokio::test]
async fn a_run_that_failed_or_was_cut_off_says_so() {
    let w = world().await;
    let r = &w.h.records;
    let failed = jobs::booked(r, &jobs::SWEEP, async { Err("No database.".to_owned()) }).await;
    assert_eq!(failed, Err("No database.".to_owned()));
    let half = doc! { "_id": "half", "job": "analytics.sweep", "startedAt": DateTime::now(), "outcome": "running" };
    store::coll(&r.db, "_job_runs")
        .insert_one(half)
        .await
        .unwrap();
    let runs = jobs::runs_of(&r.db, "analytics.sweep", 1).await.unwrap();
    let mut said: Vec<&str> = runs["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["outcome"].as_str().unwrap())
        .collect();
    said.sort_unstable();
    assert_eq!(said, ["failed", "stopped"]);
    let all = jobs::list_of(&r.db).await.unwrap();
    assert_eq!(all["jobs"][1]["failed"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn storage_is_counted_per_organization_and_warns_near_its_limit() {
    let w = world_with(true).await;
    let gina = w.globex().await;
    let root = root();
    // More than the mail itself, which is stored too.
    let many: Vec<_> = (0..200)
        .map(|n| (Some("u-1"), "dev-1", n, "screen_view", "Home"))
        .collect();
    w.history(&many).await;
    let count = "/analytics/storage/count";
    let (s, _) = w.call(&w.member, Method::POST, count, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = w.call(&w.owner, Method::POST, count, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let events = &v["kinds"][0];
    assert_eq!(
        (&events["key"], &events["count"]),
        (&json!("events"), &json!(200))
    );
    let bytes = v["bytes"].as_i64().unwrap();
    assert!(bytes > 100);
    assert_eq!(
        (&v["limit"], &v["growthPerDay"]),
        (&Value::Null, &Value::Null)
    );
    let (_, other) = w.as_globex(&gina, Method::POST, count, None).await;
    assert_eq!(
        other["bytes"], 0,
        "another organization stores nothing: {other}"
    );

    // Only the platform team gives a limit, and says why.
    let all = "/analytics/storage/all";
    let limit = json!({ "org": ORG, "megabytes": 1, "reason": "Plan Start has 1 MB" });
    let put = async |who: &str, body: Value| w.call(who, Method::PUT, all, Some(body)).await;
    assert_eq!(put(&w.owner, limit.clone()).await.0, StatusCode::FORBIDDEN);
    let bad = json!({ "org": ORG, "megabytes": 1, "reason": "" });
    assert!(put(&root, bad).await.0.is_client_error());
    let none = json!({ "org": "nobody", "megabytes": 1, "reason": "Plan Start has 1 MB" });
    assert!(put(&root, none).await.0.is_client_error());
    let (s, v) = put(&root, limit).await;
    assert_eq!(s, StatusCode::OK, "{v}");

    // Close to it, the owner is mailed once.
    let db = &w.h.records.db;
    let near = doc! { "$set": { "bytes": bytes * 100 / 85 } };
    store::coll(db, "_storage_limits")
        .update_one(doc! { "_id": ORG }, near)
        .await
        .unwrap();
    let link = |org: &str| format!("https://analytics.example.test/o/{org}");
    storage::measure_all(&w.h.records, link).await.unwrap();
    storage::measure_all(&w.h.records, link).await.unwrap();
    let mails = w.deliveries().await;
    assert_eq!(mails.len(), 1, "{mails:?}");
    let said = mails[0]["values"].to_string();
    assert!(
        said.contains("olga@acme.com") && said.contains("% full"),
        "{said}"
    );
    assert!(said.contains("/o/acme/stored-data"));
    let (_, v) = w.get("/analytics/storage").await;
    assert_eq!(v["limit"]["step"], 80);
    let (_, list) = w.call(&root, Method::GET, all, None).await;
    assert_eq!(list["organizations"][0]["org"], ORG);
    let (_, other) = w
        .as_globex(&gina, Method::GET, "/analytics/storage", None)
        .await;
    assert_eq!(other["limit"], Value::Null);

    // Without megabytes the limit goes.
    let gone = json!({ "org": ORG, "megabytes": null, "reason": "Moved to plan Grow" });
    assert_eq!(put(&root, gone).await.0, StatusCode::OK);
    let (_, v) = w.get("/analytics/storage").await;
    assert_eq!(v["limit"], Value::Null);
    w.h.drop().await;
}

#[tokio::test]
async fn a_part_is_counted_before_it_is_deleted() {
    let w = world_with(true).await;
    let gina = w.globex().await;
    w.history(&[
        (Some("u-1"), "dev-1", 40, "screen_view", "Home"),
        (Some("u-1"), "dev-1", 39, "screen_view", "Home"),
        (Some("u-1"), "dev-1", 2, "screen_view", "Home"),
    ])
    .await;
    let day = |n: i64| day_key(store::now() - n * DAY_MS, 0);
    let part =
        json!({ "from": day(60), "to": day(30), "source": "", "events": true, "visits": true });
    let (count, delete) = ("/analytics/bulk-delete/count", "/analytics/bulk-delete");
    let post = async |who: &str, path: &str, body: &Value| {
        w.call(who, Method::POST, path, Some(body.clone())).await
    };
    assert_eq!(post(&w.member, count, &part).await.0, StatusCode::FORBIDDEN);
    let (s, counted) = post(&w.owner, count, &part).await;
    assert_eq!(s, StatusCode::OK, "{counted}");
    assert_eq!(
        (&counted["events"], &counted["visits"]),
        (&json!(2), &json!(2))
    );
    let everything = json!({ "events": true, "visits": true });
    let (s, v) = post(&w.owner, count, &everything).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        v["fields"]["from"],
        "Choose a first day, a last day or a source."
    );
    // The other organization counts its own, which is nothing.
    let (_, other) = w
        .as_globex(&gina, Method::POST, count, Some(part.clone()))
        .await;
    assert_eq!(other["events"], 0);

    let said = |events: i64| json!({ "until": counted["until"], "events": events, "visits": 2 });
    let body = |events: i64, reason: &str| json!({ "part": part, "counted": said(events), "reason": reason });
    assert!(
        post(&w.owner, delete, &body(2, ""))
            .await
            .0
            .is_client_error()
    );
    let (s, _) = post(&w.owner, delete, &body(1, REASON)).await;
    assert_eq!(s, StatusCode::CONFLICT, "not what was counted");
    let (s, v) = post(&w.owner, delete, &body(2, REASON)).await;
    assert_eq!(
        (s, &v),
        (StatusCode::OK, &json!({ "events": 2, "visits": 2 }))
    );
    let left = store::coll(&w.h.records.db, store::EVENTS)
        .count_documents(doc! { "orgId": ORG })
        .await
        .unwrap();
    assert_eq!(left, 1);
    let told = w.h.told("analytics.tracking-data.deleted").await;
    assert_eq!(
        (&told[0]["reason"], &told[0]["events"]),
        (&json!(REASON), &json!(2))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn one_source_is_deleted_by_itself() {
    let w = world().await;
    let key = w.source_key().await;
    assert_eq!(
        w.ingest(Some(&key), None, visit()).await.0,
        StatusCode::ACCEPTED
    );
    w.history(&[(None, "dev-2", 2, "screen_view", "Home")])
        .await;
    let (_, v) = w.get("/analytics/stored-sources").await;
    assert_eq!(
        (&v["sources"][0]["name"], &v["sources"][0]["events"]),
        (&json!("App"), &json!(5))
    );
    let part = json!({ "source": v["sources"][0]["id"], "events": true, "visits": false });
    let counted = w
        .ok(Method::POST, "/analytics/bulk-delete/count", part.clone())
        .await;
    assert_eq!(
        (&counted["events"], &counted["visits"]),
        (&json!(5), &json!(0))
    );
    let counted = json!({ "until": counted["until"], "events": 5, "visits": 0 });
    let body = json!({ "part": part, "counted": counted, "reason": REASON });
    let gone = w.ok(Method::POST, "/analytics/bulk-delete", body).await;
    assert_eq!(gone["events"], 5);
    let (_, sessions) = w.get("/analytics/sessions?days=7").await;
    assert_eq!(sessions["total"], 2, "the visits stay: {sessions}");
    w.h.drop().await;
}

#[tokio::test]
async fn events_and_visits_are_kept_for_their_own_time() {
    let w = world().await;
    w.history(&[
        (None, "dev-1", 100, "screen_view", "Home"),
        (None, "dev-1", 50, "screen_view", "Home"),
        (None, "dev-1", 5, "screen_view", "Home"),
    ])
    .await;
    let (_, mut s) = w.get("/analytics/settings").await;
    assert_eq!(s["visitRetentionDays"], Value::Null, "as long as events");
    s["retentionDays"] = json!(30);
    s["visitRetentionDays"] = json!(20);
    let (code, v) = w
        .call(
            &w.owner,
            Method::PUT,
            "/analytics/settings",
            Some(s.clone()),
        )
        .await;
    assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["fields"]["visitRetentionDays"].is_string(), "{v}");
    s["visitRetentionDays"] = json!(90);
    w.ok(Method::PUT, "/analytics/settings", s).await;
    w.h.run_schedules().await;
    let left = async |name: &str| {
        store::coll(&w.h.records.db, name)
            .count_documents(doc! { "orgId": ORG })
            .await
            .unwrap()
    };
    assert_eq!(
        (left(store::EVENTS).await, left(store::SESSIONS).await),
        (1, 2)
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_owner_says_who_opens_a_ready_dashboard() {
    let w = world_with(true).await;
    let today = day_key(store::now(), 0);
    let paid = json!({ "reference": "P-1", "amount": 1000, "status": "captured", "method": "card", "paidOn": today });
    w.seed("revenue", paid).await;
    let board = async |who: &str, area: &str| {
        let path = format!("/analytics/board/{area}?days=7");
        w.call(who, Method::GET, &path, None).await
    };
    assert_eq!(board(&w.member, "revenue").await.0, StatusCode::OK);
    let (s, v) = board(&w.member, "people").await;
    assert_eq!(s, StatusCode::FORBIDDEN, "he does not open HR");
    assert!(
        v.to_string()
            .contains("The dashboard People is not open to you."),
        "{v}"
    );

    // Choosing is for owners and admins, among their members.
    let list = "/analytics/readers";
    let (s, _) = w.call(&w.member, Method::GET, list, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, v) = w.get(list).await;
    assert_eq!(v["members"], json!(["max@acme.com"]));
    assert!(
        v["boards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["area"] == "revenue" && b["who"] == "usual")
    );
    for (rule, field) in [
        (
            json!({ "who": "people", "emails": [] }),
            "Choose 1 to 200 people.",
        ),
        (
            json!({ "who": "people", "emails": ["eve@evil.test"] }),
            "Choose members of this organization.",
        ),
    ] {
        let (s, v) = w.readers("revenue", rule).await;
        assert_eq!(
            (s, v["fields"]["emails"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(field))
        );
    }
    assert_eq!(
        w.readers("tracker", json!({ "who": "team" })).await.0,
        StatusCode::NOT_FOUND
    );

    let report = w
        .seed(
            "reports",
            json!({ "name": "Week", "pages": ["growth", "revenue"], "days": "7" }),
        )
        .await;
    let alert = w.seed("alerts", json!({ "name": "Low", "tile": "revenue-collected", "condition": "below", "threshold": 5000 })).await;
    w.call(
        &w.owner,
        Method::POST,
        &format!("/analytics/alerts/{alert}/check"),
        None,
    )
    .await;
    assert_eq!(
        w.readers("revenue", json!({ "who": "managers" })).await.0,
        StatusCode::OK
    );

    // Closed means closed everywhere: the page, figures, insights, saved reports, alerts and what mails say.
    assert_eq!(board(&w.member, "revenue").await.0, StatusCode::FORBIDDEN);
    assert_eq!(board(&w.owner, "revenue").await.0, StatusCode::OK);
    let figure = json!({ "source": "figures", "figure": "revenue-collected" });
    let read = async |who: &str| {
        let (_, v) = w
            .post(who, "/analytics/metrics/read?days=7", figure.clone())
            .await;
        v["reading"].clone()
    };
    assert_eq!(read(&w.owner).await["value"], 1000.0);
    let hidden = read(&w.member).await;
    assert_eq!(
        (&hidden["state"], &hidden["value"]),
        (&json!("hidden"), &Value::Null)
    );
    let get = async |path: &str| w.call(&w.member, Method::GET, path, None).await.1;
    assert!(
        !get("/analytics/metrics")
            .await
            .to_string()
            .contains("revenue-collected")
    );
    assert!(
        !get("/analytics/insights?days=7")
            .await
            .to_string()
            .contains("revenue-collected")
    );
    let saved = get(&format!("/analytics/reports/{report}")).await;
    assert_eq!(
        (saved["pages"].as_array().unwrap().len(), &saved["closed"]),
        (1, &json!(["Revenue"]))
    );
    assert_eq!(
        get("/analytics/alerts/state").await[&alert]["value"],
        Value::Null
    );
    let (_, mine) = w.get("/analytics/alerts/state").await;
    assert_eq!(mine[&alert]["value"], 1000.0);
    for (module, values, field) in [
        (
            "alerts",
            json!({ "name": "Mine", "tile": "revenue-net", "condition": "below", "threshold": 1 }),
            "tile",
        ),
        (
            "reports",
            json!({ "name": "Mine", "pages": ["growth", "revenue"], "days": "7" }),
            "pages",
        ),
    ] {
        let path = format!("/m/{module}");
        let (s, v) = w
            .call(
                &w.member,
                Method::POST,
                &path,
                Some(json!({ "values": values })),
            )
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert_eq!(
            v["fields"][field],
            "The dashboard Revenue is not open to you."
        );
    }

    // Named, he opens it; HR's dashboard can be opened to him too.
    let named = json!({ "who": "people", "emails": ["Max@acme.com "] });
    assert_eq!(
        w.readers("revenue", named).await.1["emails"],
        json!(["max@acme.com"])
    );
    assert_eq!(
        w.readers("people", json!({ "who": "team" })).await.0,
        StatusCode::OK
    );
    for area in ["revenue", "people"] {
        assert_eq!(board(&w.member, area).await.0, StatusCode::OK, "{area}");
    }
    assert_eq!(
        w.h.told("analytics.dashboard-readers.updated").await.len(),
        3
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_assistant_controls_the_data_too() {
    let w = world().await;
    let source = w
        .seed(
            "sources",
            json!({ "name": "App", "kind": "ios", "status": "active" }),
        )
        .await;
    w.history(&[(None, "dev-1", 40, "screen_view", "Home")])
        .await;
    w.h.run_schedules().await;
    let mut owner = w.h.mcp_as(ORG, "olga@acme.com", true).await;
    for tool in ["list_analytics_jobs", "list_storage_by_organization"] {
        let refused = owner.call(tool, json!({})).await.unwrap_err();
        assert!(refused.contains("platform team"), "{refused}");
    }
    let stored = owner.call("get_stored_data", json!({})).await.unwrap();
    assert_eq!(stored["kinds"][0]["count"], 1);
    let yesterday = day_key(store::now() - DAY_MS, 0);
    let days = json!([{ "day": yesterday, "platform": "ios", "country": "IN", "installs": 7 }]);
    let kept = owner
        .call(
            "record_app_downloads",
            json!({ "source": source, "days": days, "reason": REASON }),
        )
        .await
        .unwrap();
    assert_eq!(kept["kept"], 1);
    let missing = owner
        .call("list_days_without_app_downloads", json!({}))
        .await
        .unwrap();
    assert_eq!(missing.as_array().unwrap().len(), 30);
    let asked = json!({ "dashboard": "installs", "period": { "days": 7 } });
    let board = owner.call("get_business_dashboard", asked).await.unwrap();
    assert_eq!(board["board"]["tiles"][0]["value"], 7.0);

    let part =
        json!({ "to": day_key(store::now() - 30 * DAY_MS, 0), "events": true, "visits": true });
    let counted = owner
        .call("count_tracking_data", part.clone())
        .await
        .unwrap();
    let counted = json!({ "until": counted["until"], "events": counted["events"], "visits": counted["visits"] });
    let args = json!({ "part": part, "counted": counted, "reason": REASON, "confirm": true });
    let gone = owner.call("delete_tracking_data", args).await.unwrap();
    assert_eq!(gone, json!({ "events": 1, "visits": 1 }));
    let rule = json!({ "dashboard": "costs", "rule": { "who": "managers" }, "reason": REASON, "confirm": true });
    owner.call("set_dashboard_readers", rule).await.unwrap();
    let readers = owner
        .call("list_dashboard_readers", json!({}))
        .await
        .unwrap();
    assert!(
        readers["boards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["area"] == "costs" && b["who"] == "managers")
    );

    let mut operator = w.h.mcp().await;
    let args = json!({ "job": "analytics.sweep", "reason": REASON, "confirm": true, "org": ORG });
    operator.call("run_analytics_job", args).await.unwrap();
    let runs = json!({ "job": "analytics.sweep", "org": ORG });
    assert_eq!(
        operator
            .call("list_analytics_job_runs", runs)
            .await
            .unwrap()["total"],
        1
    );
    let args = json!({ "organization": ORG, "megabytes": 5, "reason": REASON, "confirm": true, "org": ORG });
    operator.call("set_storage_limit", args).await.unwrap();
    w.h.drop().await;
}
