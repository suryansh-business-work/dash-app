//! The status page, monitors, incidents, errors, releases, keys and domains end to end, with a local server in place
//! of the internet.

use crate::Tech;
use crate::clock::{DAY_MS, HOUR_MS, day_of, format, now_ms, today};
use crate::probe::tests::{World as Internet, internet, say};
use crate::tests::{ORG, World, world_of};
use axum::http::{Method, StatusCode};
use mongodb::bson::doc;
use portal_engine::events::Envelope;
use portal_engine::testing::{member_event, org_event, sso};
use serde_json::{Map, Value, json};

pub const GET: Method = Method::GET;
pub const POST: Method = Method::POST;
pub const PUT: Method = Method::PUT;
pub const DELETE: Method = Method::DELETE;
pub const REFUSED: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

pub async fn online() -> (World, Internet) {
    let (net, internet) = internet().await;
    let w = world_of(Tech {
        net,
        ..Tech::default()
    })
    .await;
    (w, internet)
}

impl World {
    /// A call that must answer 2xx.
    pub async fn ok(&self, who: &str, method: Method, path: &str, body: Option<Value>) -> Value {
        let (s, v) = self.call(who, method, path, body).await;
        assert!(s.is_success(), "{path}: {s} {v}");
        v
    }

    pub async fn status(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> StatusCode {
        self.call(who, method, path, body).await.0
    }

    /// A record through the plain module API, as the form saves it.
    pub async fn add(&self, module: &str, values: Value) -> (StatusCode, Value) {
        let path = format!("/api/o/{ORG}/m/{module}");
        let body = json!({ "values": values });
        self.h.call(POST, &path, Some(body), Some(&self.dev)).await
    }

    async fn monitor(&self, values: Value) -> String {
        let (s, v) = self.add("monitors", values).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v["id"].as_str().unwrap().to_owned()
    }

    /// Publishes the status page; the path its page reads.
    pub async fn published(&self) -> String {
        let v = self.ok(&self.owner, POST, "/status/link", None).await;
        let url = v["link"]["url"].as_str().unwrap();
        format!("/api/t/{}", url.rsplit_once("/s/").unwrap().1)
    }

    pub async fn told(&self, kind: &str) -> usize {
        use futures::TryStreamExt;
        let outbox = self
            .h
            .records
            .db
            .collection::<mongodb::bson::Document>("_outbox");
        let all: Vec<_> = outbox
            .find(doc! {})
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        all.iter().filter(|d| d.to_string().contains(kind)).count()
    }
}

#[tokio::test]
async fn a_monitor_opens_and_closes_its_incident() {
    let (w, net) = online().await;
    let (s, v) = w
        .add(
            "monitors",
            json!({ "name": "Inside", "url": "https://127.0.0.1/", "interval": "5" }),
        )
        .await;
    assert_eq!(s, REFUSED);
    assert!(
        v["fields"]["url"].as_str().unwrap().contains("public name"),
        "{v}"
    );
    say(&net, "/shop.example.com/", 200, "hi");
    let shop = json!({ "name": "Shop", "url": "https://shop.example.com/", "public": true });
    let id = w.monitor(shop).await;
    w.monitor(json!({ "name": "Paused", "url": "https://old.example.com/", "enabled": false }))
        .await;
    w.h.run_schedules().await;
    let v = w.ok(&w.dev, GET, "/monitors", None).await;
    let (paused, shop) = (&v["items"][0], &v["items"][1]);
    assert_eq!(paused["state"]["up"], Value::Null);
    assert_eq!(shop["state"]["up"], true);
    assert_eq!(shop["uptime"]["day"], 100.0);
    assert_eq!(shop["days"].as_array().unwrap().len(), 90);
    // Not due again yet.
    w.h.run_schedules().await;
    let v = w.ok(&w.dev, GET, &format!("/monitors/{id}"), None).await;
    assert_eq!(v["checks"].as_array().unwrap().len(), 1);
    // One failure is no outage; the second is, and opens an incident.
    say(&net, "/shop.example.com/", 503, "");
    let check = format!("/monitors/{id}/check");
    let v = w.ok(&w.dev, POST, &check, None).await;
    assert_eq!(v["monitor"]["state"]["up"], true);
    assert_eq!(v["incidents"], json!([]));
    let v = w.ok(&w.dev, POST, &check, None).await;
    assert_eq!(v["monitor"]["state"]["up"], false);
    assert_eq!(
        v["incidents"][0]["values"]["title"],
        "Shop is not answering"
    );
    assert_eq!(w.told("tech.monitor-changes.created").await, 1);
    let page = w.ok(&w.dev, GET, "/status", None).await;
    assert_eq!(page["page"]["overall"], "down");
    assert_eq!(page["open"][0]["updates"].as_array().unwrap().len(), 1);
    // It answers again: the incident closes itself.
    say(&net, "/shop.example.com/", 200, "hi");
    let v = w.ok(&w.dev, POST, &check, None).await;
    assert_eq!(v["incidents"][0]["values"]["status"], "resolved");
    assert_eq!(v["monitor"]["state"]["incident"], Value::Null);
    assert_eq!(v["monitor"]["uptime"]["day"], 50.0);
    assert_eq!(
        w.status(&w.dev, GET, "/monitors/nope", None).await,
        StatusCode::NOT_FOUND
    );
    for _ in 0..20 {
        w.status(&w.dev, POST, "/monitors/nope/check", None).await;
    }
    assert_eq!(
        w.status(&w.dev, POST, &check, None).await,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn planned_work_opens_no_incident_and_keeps_its_own_time() {
    let (w, _net) = online().await;
    let api = json!({ "name": "API", "url": "https://api.example.com/", "interval": "1", "public": true });
    let id = w.monitor(api).await;
    let now = now_ms();
    let window = |from: i64, to: i64, services: Value| json!({ "title": "Upgrade", "startsAt": format(now + from), "endsAt": format(now + to), "services": services });
    let (s, v) = w
        .add("maintenance", window(HOUR_MS, -HOUR_MS, json!([])))
        .await;
    assert_eq!(s, REFUSED);
    assert_eq!(v["fields"]["endsAt"], "It ends after it starts.");
    let (s, v) = w
        .add("maintenance", window(0, HOUR_MS, json!(["Nothing"])))
        .await;
    assert_eq!(s, REFUSED);
    assert!(
        v["fields"]["services"]
            .as_str()
            .unwrap()
            .contains("Nothing")
    );
    for good in [
        window(-HOUR_MS, HOUR_MS, json!(["API"])),
        window(-HOUR_MS, -HOUR_MS / 2, json!([])),
    ] {
        let (s, v) = w.add("maintenance", good).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
    }
    for _ in 0..2 {
        w.ok(&w.dev, POST, &format!("/monitors/{id}/check"), None)
            .await;
    }
    let v = w.ok(&w.dev, GET, &format!("/monitors/{id}"), None).await;
    assert_eq!(v["monitor"]["state"]["up"], false);
    assert_eq!(v["incidents"], json!([]));
    let v = w.ok(&w.dev, GET, "/status", None).await;
    assert_eq!(v["page"]["services"][0]["state"], "maintenance");
    assert_eq!(v["page"]["overall"], "maintenance");
    assert_eq!(v["page"]["maintenance"].as_array().unwrap().len(), 1);
    w.h.run_schedules().await;
    let all =
        w.h.records
            .all(ORG, "maintenance", &Map::new())
            .await
            .unwrap();
    assert_eq!(all[0].values["status"], "in-progress");
    assert_eq!(all[1].values["status"], "completed");
}

#[tokio::test]
async fn visitors_see_only_what_is_public() {
    let (w, net) = online().await;
    say(&net, "/shop.example.com/", 200, "hi");
    let shop = json!({ "name": "Shop", "url": "https://shop.example.com/", "public": true, "notes": "secret note" });
    w.monitor(shop).await;
    w.monitor(json!({ "name": "Hidden", "url": "https://hidden.example.com/" }))
        .await;
    w.h.run_schedules().await;
    let slow = json!({ "title": "Slow pages", "severity": "sev1", "status": "investigating", "services": ["Shop"],
        "public": true, "startedAt": format(now_ms()), "commander": "asha@acme.com" });
    let id = w.seed("incidents", slow).await;
    w.seed(
        "incidents",
        json!({ "title": "Private", "severity": "sev3", "status": "investigating" }),
    )
    .await;
    let step = json!({ "status": "identified", "message": "A slow database" });
    w.ok(
        &w.dev,
        POST,
        &format!("/incidents/{id}/updates"),
        Some(step),
    )
    .await;
    // Only owners and admins publish.
    assert_eq!(
        w.status(&w.dev, POST, "/status/link", None).await,
        StatusCode::FORBIDDEN
    );
    let path = w.published().await;
    let (s, v) = w.h.get(&path).await;
    assert_eq!(s, StatusCode::OK);
    let page = &v["page"];
    assert_eq!(page["title"], "Service status");
    assert_eq!(page["overall"], "partial");
    assert_eq!(page["services"].as_array().unwrap().len(), 1);
    assert_eq!(page["services"][0]["state"], "degraded");
    assert_eq!(page["services"][0]["uptime"], 100.0);
    assert_eq!(page["open"].as_array().unwrap().len(), 1);
    assert_eq!(page["open"][0]["updates"][0]["message"], "A slow database");
    let all = v.to_string();
    for inside in [
        "asha@acme.com",
        "dev@acme.com",
        "secret note",
        "shop.example.com",
        "Hidden",
        "Private",
    ] {
        assert!(!all.contains(inside), "{inside} must stay inside");
    }
    // A new address replaces the old one, and the page can go away.
    let words = json!({ "title": "", "intro": "x".repeat(401), "acceptReports": true });
    let (s, v) = w
        .call(&w.owner, PUT, "/settings/status-page", Some(words))
        .await;
    assert_eq!(s, REFUSED);
    assert!(v["fields"]["title"].is_string() && v["fields"]["intro"].is_string());
    let words = json!({ "title": "Acme status", "intro": "Hello", "acceptReports": false });
    w.ok(&w.owner, PUT, "/settings/status-page", Some(words))
        .await;
    let moved = w.published().await;
    assert_ne!(w.h.get(&path).await.0, StatusCode::OK);
    assert_eq!(w.h.get(&moved).await.1["page"]["title"], "Acme status");
    assert_eq!(
        w.status(&w.dev, DELETE, "/status/link", None).await,
        StatusCode::FORBIDDEN
    );
    w.ok(&w.owner, DELETE, "/status/link", None).await;
    assert_ne!(w.h.get(&moved).await.0, StatusCode::OK);
    assert_eq!(
        w.ok(&w.dev, GET, "/status", None).await["link"],
        Value::Null
    );
}

#[tokio::test]
async fn visitors_report_problems() {
    let (w, _) = online().await;
    let path = w.published().await;
    let send = |body: Value| w.h.call(POST, &path, Some(body), None);
    for (body, field) in [
        (json!({ "summary": "" }), "summary"),
        (json!({ "summary": "x", "email": "nope" }), "email"),
        (
            json!({ "summary": "x", "details": "y".repeat(4001) }),
            "details",
        ),
        (
            json!({ "summary": "x", "service": "y".repeat(81) }),
            "service",
        ),
    ] {
        let (s, v) = send(body).await;
        assert_eq!(s, REFUSED);
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let kept = || async {
        w.h.records
            .all(ORG, "status-reports", &Map::new())
            .await
            .unwrap()
    };
    let robot = json!({ "summary": "Buy", "website": "https://spam.example" });
    assert_eq!(send(robot).await.0, StatusCode::OK);
    assert!(kept().await.is_empty());
    let good = json!({ "summary": "Cart is empty", "email": "a@b.com", "service": "Shop" });
    assert_eq!(send(good.clone()).await.0, StatusCode::OK);
    let one = kept().await.remove(0);
    assert_eq!(one.values["status"], "open");
    assert_eq!(one.values["reportedBy"], "a@b.com");
    let words = json!({ "title": "Status", "intro": "", "acceptReports": false });
    w.ok(&w.owner, PUT, "/settings/status-page", Some(words))
        .await;
    assert_eq!(send(good).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn an_incident_has_a_timeline() {
    let (w, _) = online().await;
    let id = w
        .seed(
            "incidents",
            json!({ "title": "Slow", "severity": "sev3", "status": "investigating" }),
        )
        .await;
    let updates = format!("/incidents/{id}/updates");
    let say = |status: &str, message: &str| Some(json!({ "status": status, "message": message }));
    for bad in [say("odd", "x"), say("identified", " ")] {
        assert_eq!(w.status(&w.dev, POST, &updates, bad).await, REFUSED);
    }
    let v = w
        .ok(&w.dev, POST, &updates, say("identified", "A slow databse"))
        .await;
    let first = format!("{updates}/{}", v["updates"][0]["id"].as_str().unwrap());
    let words = Some(json!({ "message": "A slow database" }));
    let v = w.ok(&w.dev, PUT, &first, words.clone()).await;
    assert_eq!(v["updates"][0]["message"], "A slow database");
    assert_eq!(v["updates"][0]["edited"], true);
    // Resolving notes the time, reopening clears it.
    let v = w.ok(&w.dev, POST, &updates, say("resolved", "Fixed")).await;
    assert!(v["incident"]["values"]["resolvedAt"].is_string());
    let v = w
        .ok(&w.dev, POST, &updates, say("monitoring", "Again"))
        .await;
    assert_eq!(v["incident"]["values"]["resolvedAt"], Value::Null);
    let v = w.ok(&w.dev, DELETE, &first, None).await;
    assert_eq!(v["updates"].as_array().unwrap().len(), 2);
    assert_eq!(
        w.status(&w.dev, DELETE, &first, None).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.status(&w.dev, PUT, &first, words).await,
        StatusCode::NOT_FOUND
    );
    let v = w.ok(&w.dev, GET, &updates, None).await;
    assert_eq!(v["incident"]["id"], json!(id));
    // Resolved with the plain form, it knows when too.
    let done = json!({ "title": "Old", "severity": "sev3", "status": "resolved" });
    let (_, v) = w.add("incidents", done).await;
    assert!(v["values"]["resolvedAt"].is_string(), "{v}");
}

fn report(org: &str, fingerprint: &str, at: i64, more: Value) -> Envelope {
    let mut values = json!({ "fingerprint": fingerprint, "errorName": "TypeError", "message": "x is undefined",
        "app": "shop", "page": "/cart", "environment": "production", "release": "1.4.0", "count": 2,
        "firstSeenAt": format(at), "lastSeenAt": format(at), "stack": "at cart.js:1", "logId": "log1" });
    let more = more.as_object().cloned().unwrap_or_default();
    values.as_object_mut().unwrap().extend(more);
    let data = json!({ "id": "r", "title": "x", "values": values });
    Envelope::new(
        "logs.error-reports.created",
        "logs",
        org,
        "logs@system",
        0,
        data,
    )
}

#[tokio::test]
async fn equal_errors_are_one_row_that_people_work_on() {
    let (w, _) = online().await;
    let now = now_ms();
    w.h.send(report(ORG, "f1", now - DAY_MS, json!({}))).await;
    w.h.send(report(
        ORG,
        "f1",
        now,
        json!({ "count": 3, "release": "1.5.0", "message": "x is null" }),
    ))
    .await;
    w.h.send(report(
        ORG,
        "f2",
        now,
        json!({ "errorName": "", "message": "Payment failed", "release": null }),
    ))
    .await;
    w.h.send(report(ORG, "", now, json!({ "fingerprint": null })))
        .await;
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "olga@acme.com",
        "owner",
        &["tech"],
        1,
    ))
    .await;
    w.h.send(report("other", "f1", now, json!({}))).await;
    let list = format!("/api/o/{ORG}/m/error-groups?sort=title&dir=desc");
    let (_, v) = w.h.call(GET, &list, None, Some(&w.dev)).await;
    assert_eq!(v["total"], 2);
    let g = &v["items"][0];
    let x = &g["values"];
    assert_eq!(x["title"], "TypeError: x is undefined");
    assert_eq!(x["count"].as_f64(), Some(5.0));
    assert_eq!(x["message"], "x is null");
    assert_eq!(
        (&x["firstRelease"], &x["lastRelease"]),
        (&json!("1.4.0"), &json!("1.5.0"))
    );
    let path = format!("/errors/{}", g["id"].as_str().unwrap());
    let v = w.ok(&w.dev, GET, &path, None).await;
    let days = v["days"].as_array().unwrap();
    assert_eq!(
        (&days[29]["count"], &days[28]["count"], days.len()),
        (&json!(3), &json!(2), 30)
    );
    let v = w.ok(&w.dev, GET, "/errors/summary", None).await;
    assert_eq!((&v["open"], &v["newToday"]), (&json!(2), &json!(1)));
    assert_eq!((&v["today"], &v["cameBack"]), (&json!(5), &json!(0)));
    // Another organization's people cannot open it, and the plain API cannot write it.
    let other = format!("/api/o/other/tech{path}");
    assert_eq!(
        w.h.call(GET, &other, None, Some(&w.owner)).await.0,
        StatusCode::NOT_FOUND
    );
    let (s, _) = w
        .add("error-groups", json!({ "title": "x", "fingerprint": "y" }))
        .await;
    assert!(!s.is_success());
    // Words for a coding assistant, about one or about all.
    let one = format!("/errors/fix-prompt?id={}", g["id"].as_str().unwrap());
    let v = w.ok(&w.dev, GET, &one, None).await;
    let text = v["text"].as_str().unwrap();
    assert!(
        text.contains("Fix this error")
            && text.contains("First seen in release: 1.4.0")
            && text.contains("Release: 1.5.0"),
        "{text}"
    );
    let v = w.ok(&w.dev, GET, "/errors/fix-prompt", None).await;
    assert_eq!((&v["errors"], &v["open"]), (&json!(2), &json!(2)));
    assert!(v["text"].as_str().unwrap().contains("## 2. Payment failed"));
    // Triage.
    for bad in [json!({ "status": "gone" }), json!({ "assignee": "nobody" })] {
        assert_eq!(w.status(&w.dev, PUT, &path, Some(bad)).await, REFUSED);
    }
    let done = json!({ "status": "resolved", "assignee": "dev@acme.com" });
    let v = w.ok(&w.dev, PUT, &path, Some(done)).await;
    assert_eq!(v["error"]["values"]["resolvedBy"], "dev@acme.com");
    let old = Some(json!({ "status": "open", "version": 1 }));
    assert_eq!(
        w.status(&w.dev, PUT, &path, old).await,
        StatusCode::CONFLICT
    );
    // An old report does not reopen it; a new one does.
    w.h.send(report(ORG, "f1", now - HOUR_MS, json!({}))).await;
    let v = w.ok(&w.dev, GET, &path, None).await;
    assert_eq!(v["error"]["values"]["status"], "resolved");
    w.h.send(report(ORG, "f1", now_ms() + 1000, json!({})))
        .await;
    let v = w.ok(&w.dev, GET, &path, None).await;
    assert_eq!(v["error"]["values"]["status"], "open");
    assert_eq!(v["error"]["values"]["regressions"].as_f64(), Some(1.0));
    assert_eq!(v["error"]["values"]["assignee"], "dev@acme.com");
    // An issue and a bug, once each.
    let v = w.ok(&w.dev, POST, &format!("{path}/issue"), None).await;
    assert_eq!(v["error"]["values"]["issue"], v["issue"]["id"]);
    let words = v["issue"]["values"]["description"].as_str().unwrap();
    assert!(words.contains("at cart.js:1"));
    w.ok(&w.dev, POST, &format!("{path}/bug"), None).await;
    assert_eq!(w.told("tech.bug-requests.created").await, 1);
    for what in ["issue", "bug"] {
        assert_eq!(
            w.status(&w.dev, POST, &format!("{path}/{what}"), None)
                .await,
            REFUSED
        );
    }
}

const SHIP: &str = "/api/tech/v1/releases";
const FLAGS: &str = "/api/tech/v1/flags";

impl World {
    pub async fn key(&self, usage: &str) -> (String, String) {
        let new = Some(json!({ "name": "CI", "use": usage }));
        let v = self.ok(&self.owner, POST, "/keys", new).await;
        let word = |k: &str| v[k].as_str().unwrap().to_owned();
        (word("id"), word("key"))
    }

    pub async fn with_key(&self, path: &str, key: &str, body: Value) -> (StatusCode, Value) {
        let auth = format!("Bearer {key}");
        let headers = [
            ("authorization", auth.as_str()),
            ("x-real-ip", "203.0.113.9"),
        ];
        self.h
            .call_with(POST, path, Some(body), None, &headers)
            .await
    }
}

#[tokio::test]
async fn a_deploy_reports_what_it_shipped() {
    let (w, _) = online().await;
    let (_, ci) = w.key("releases").await;
    let (_, app) = w.key("flags").await;
    // A key opens one thing only, and every wrong key hears the same.
    for wrong in [app.as_str(), "dtk_x_y", "nope", ""] {
        let (s, _) = w.with_key(SHIP, wrong, json!({ "release": "1.4.0" })).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
    }
    let yesterday = day_of(now_ms() - DAY_MS);
    let first = json!({ "release": "1.4.0", "notes": "First", "releaseDate": yesterday });
    let (s, v) = w.with_key(SHIP, &ci, first).await;
    assert_eq!((s, &v["new"]), (StatusCode::CREATED, &json!(true)), "{v}");
    let again = json!({ "release": "1.4.0", "name": "Autumn" });
    let (s, v) = w.with_key(SHIP, &ci, again).await;
    assert_eq!((s, &v["new"]), (StatusCode::OK, &json!(false)));
    assert_eq!(
        w.with_key(SHIP, &ci, json!({ "release": "banana" }))
            .await
            .0,
        REFUSED
    );
    // A deploy tells when it starts and how it ends.
    let tells = async |more: Value| {
        let (s, v) = w.with_key(SHIP, &ci, more).await;
        assert!(s.is_success(), "{v}");
        let id = v["id"].as_str().unwrap().to_owned();
        let r = w.h.records.get(ORG, "releases", &id).await.unwrap();
        json!(r.unwrap().values)
    };
    let run = "https://ci.example.com/runs/7";
    let began = tells(json!({ "release": "1.5.0", "environment": "staging", "status": "started", "services": ["api", "website"], "runUrl": run })).await;
    assert_eq!(
        (&began["status"], &began["runUrl"]),
        (&json!("in-progress"), &json!(run))
    );
    assert!(began["startedAt"].is_string() && began["finishedAt"].is_null());
    let ended = tells(json!({ "release": "1.5.0", "environment": "staging", "status": "healthy", "smokeTest": "passed" })).await;
    assert_eq!(
        (&ended["status"], &ended["smokeTest"]),
        (&json!("released"), &json!("passed"))
    );
    assert!(ended["finishedAt"].is_string() && ended["startedAt"] == began["startedAt"]);
    let again =
        tells(json!({ "release": "1.5.0", "environment": "staging", "status": "started" })).await;
    assert!(again["finishedAt"].is_null() && again["smokeTest"].is_null());
    let failed =
        tells(json!({ "release": "1.5.0", "environment": "staging", "status": "failed" })).await;
    assert_eq!(failed["status"], "failed");
    // What the release changed.
    w.h.send(report(ORG, "f1", now_ms(), json!({ "count": 9 })))
        .await;
    let v = w.ok(&w.dev, GET, "/releases/compare", None).await;
    assert_eq!(v["items"].as_array().unwrap().len(), 2);
    let r = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["release"] == "1.4.0")
        .unwrap();
    assert_eq!(
        (&r["release"], &r["name"]),
        (&json!("1.4.0"), &json!("Autumn"))
    );
    assert_eq!(r["releaseDate"], json!(today()));
    assert_eq!(
        (&r["before"], &r["after"], &r["worse"]),
        (&json!(0.0), &json!(9.0), &json!(true))
    );
    assert_eq!(r["began"][0]["title"], "TypeError: x is undefined");
}

#[tokio::test]
async fn an_app_reads_its_flags_with_a_key() {
    let (w, _) = online().await;
    let new = |name: &str, usage: &str| Some(json!({ "name": name, "use": usage }));
    assert_eq!(
        w.status(&w.dev, POST, "/keys", new("CI", "flags")).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.status(&w.owner, POST, "/keys", new("CI", "all")).await,
        REFUSED
    );
    assert_eq!(
        w.status(&w.owner, POST, "/keys", new(" ", "flags")).await,
        REFUSED
    );
    let (id, key) = w.key("flags").await;
    let cart = json!({ "key": "new-cart", "name": "New cart", "enabled": true, "rolloutPercent": 0, "includeEmails": "vip@example.com" });
    w.seed("feature-flags", cart).await;
    for (who, on) in [
        (json!({}), false),
        (json!({ "email": "vip@example.com" }), true),
    ] {
        let (_, v) = w.with_key(FLAGS, &key, who).await;
        assert_eq!(v, json!({ "flags": { "new-cart": on } }));
    }
    // Nobody sees the key again, and a revoked one is shut.
    let v = w.ok(&w.dev, GET, "/keys", None).await;
    assert_eq!(v["canManage"], false);
    assert!(v["items"][0]["lastUsedAt"].is_string());
    let all = v.to_string();
    assert!(!all.contains(&key) && !all.contains("hash"));
    let path = format!("/keys/{id}");
    for (who, says) in [
        (&w.dev, StatusCode::FORBIDDEN),
        (&w.owner, StatusCode::NO_CONTENT),
        (&w.owner, StatusCode::NOT_FOUND),
    ] {
        assert_eq!(w.status(who, DELETE, &path, None).await, says);
    }
    assert_eq!(
        w.with_key(FLAGS, &key, json!({})).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn domains_are_asked_about() {
    let (w, net) = online().await;
    let typed = json!({ "domain": "example.com", "status": "active", "expiresOn": "2020-01-01" });
    let id = w.seed("domains", typed).await;
    say(&net, "/example.com/", 200, "hi");
    let ends = day_of(now_ms() + 400 * DAY_MS);
    let registry = json!({ "events": [{ "eventAction": "expiration", "eventDate": format!("{ends}T00:00:00Z") }],
        "status": ["client transfer prohibited"], "links": [{ "rel": "related", "href": "https://names.example/d/example.com" }] });
    let theirs = json!({ "entities": [{ "roles": ["registrant"], "vcardArray": ["vcard", [["fn", {}, "text", "Acme Ltd"]]] }] });
    say(
        &net,
        "/names.example/d/example.com",
        200,
        &theirs.to_string(),
    );
    say(
        &net,
        "/rdap.org/domain/example.com",
        302,
        "https://registry.example/example.com",
    );
    say(
        &net,
        "/registry.example/example.com",
        200,
        &registry.to_string(),
    );
    let v = w.ok(&w.dev, GET, "/expiry", None).await;
    assert_eq!(v["domains"][0]["level"], "expired");
    assert_eq!(v["domains"][0]["live"], Value::Null);
    assert_eq!(
        w.ok(&w.dev, POST, "/domains/check", None).await["checked"],
        1
    );
    let v = w.ok(&w.dev, GET, "/expiry", None).await;
    let d = &v["domains"][0];
    assert_eq!((&d["id"], &d["level"]), (&json!(id), &json!("healthy")));
    assert_eq!(
        (&d["expiresOn"], &d["typed"]),
        (&json!(ends), &json!("2020-01-01"))
    );
    assert_eq!(d["live"]["status"], 200);
    assert_eq!(d["live"]["certificate"], Value::Null);
    assert_eq!(d["live"]["registryDaysLeft"], 400);
    let more = &d["live"]["registration"];
    assert_eq!(
        (&more["locked"], &more["contacts"][0]["name"]),
        (&json!(true), &json!("Acme Ltd"))
    );
    assert_eq!(
        w.status(&w.dev, POST, "/domains/check", None).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    let nowhere = crate::probe::Net {
        base: Some("http://127.0.0.1:1".into()),
    };
    crate::domains::sweep(&w.h.records, &nowhere).await.unwrap();
    let v = w.ok(&w.dev, GET, "/expiry", None).await;
    assert_eq!(
        v["domains"][0]["live"]["registryError"],
        "It could not be reached."
    );
}

#[tokio::test]
async fn flags_are_protected_and_imports_are_previewed() {
    let (w, _) = online().await;
    let login = json!({ "key": "login", "name": "Login", "enabled": true, "protected": true });
    assert_eq!(
        w.status(&w.dev, POST, "/flags", Some(login.clone())).await,
        StatusCode::FORBIDDEN
    );
    let v = w.ok(&w.owner, POST, "/flags", Some(login)).await;
    let path = format!("/flags/{}", v["flag"]["id"].as_str().unwrap());
    let off = Some(json!({ "enabled": false, "version": 1 }));
    let toggle = format!("{path}/toggle");
    assert_eq!(
        w.status(&w.dev, POST, &toggle, off.clone()).await,
        StatusCode::FORBIDDEN
    );
    let rename = Some(json!({ "name": "x", "version": 1 }));
    assert_eq!(
        w.status(&w.dev, PUT, &path, rename).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.status(&w.owner, DELETE, &path, None).await,
        StatusCode::CONFLICT
    );
    w.ok(&w.owner, POST, &toggle, off).await;
    let file = json!({ "flags": [
        { "key": "login", "name": "Sign in", "enabled": false },
        { "key": "cart", "name": "Cart", "enabled": true, "parentKey": "login" },
    ] });
    let preview = "/flags/import?preview=true";
    let v = w.ok(&w.dev, POST, preview, Some(file.clone())).await;
    let plan = json!([
        { "key": "login", "name": "Sign in", "does": "update", "changes": ["name"] },
        { "key": "cart", "name": "Cart", "does": "create", "changes": [] },
    ]);
    assert_eq!(v["plan"], plan);
    let import = "/flags/import";
    assert_eq!(
        w.status(&w.dev, POST, import, Some(file.clone())).await,
        StatusCode::FORBIDDEN
    );
    let v = w.ok(&w.owner, POST, import, Some(file.clone())).await;
    assert_eq!((&v["created"], &v["updated"]), (&json!(1), &json!(1)));
    let v = w.ok(&w.dev, POST, preview, Some(file)).await;
    let plan = v["plan"].as_array().unwrap();
    assert!(plan.iter().all(|p| p["does"] == "nothing"), "{v}");
    let open = json!({ "name": "Login", "protected": false, "version": 3 });
    w.ok(&w.owner, PUT, &path, Some(open)).await;
}

#[tokio::test]
async fn failures_of_one_page_are_for_the_platform_team() {
    let (w, _) = online().await;
    for (message, hours) in [("boom", 1), ("boom", 2), ("bang", 3), ("old", 50)] {
        let at = format(now_ms() - hours * HOUR_MS);
        let row = json!({ "message": message, "level": "error", "page": "/cart", "operation": "addItem", "occurredAt": at });
        w.seed("runtime-errors", row).await;
    }
    for path in ["/runtime/failures?page=/cart", "/portals"] {
        assert_eq!(
            w.status(&w.owner, GET, path, None).await,
            StatusCode::FORBIDDEN
        );
    }
    let v = w
        .ok(&w.root, GET, "/runtime/failures?page=/cart&hours=24", None)
        .await;
    assert_eq!(v["total"], 3);
    assert_eq!(
        (&v["messages"][0]["message"], &v["messages"][0]["failures"]),
        (&json!("boom"), &json!(2))
    );
    assert_eq!(v["latest"][0]["values"]["message"], "boom");
    let v = w
        .ok(
            &w.root,
            GET,
            "/runtime/failures?operation=addItem&hours=100",
            None,
        )
        .await;
    assert_eq!(v["total"], 4);
    assert_eq!(
        w.status(&w.root, GET, "/runtime/failures", None).await,
        REFUSED
    );
}

#[tokio::test]
async fn assistants_use_the_same_functions() {
    let (w, net) = online().await;
    say(&net, "/api.example.com/", 200, "hi");
    let id = w
        .monitor(json!({ "name": "API", "url": "https://api.example.com/" }))
        .await;
    w.h.send(report(ORG, "f1", now_ms(), json!({}))).await;
    w.seed(
        "domains",
        json!({ "domain": "example.com", "status": "active" }),
    )
    .await;
    let slow = json!({ "title": "Slow", "severity": "sev3", "status": "investigating" });
    let incident = w.seed("incidents", slow).await;
    let groups =
        w.h.records
            .all(ORG, "error-groups", &Map::new())
            .await
            .unwrap();
    let error = &groups[0].id;
    // Arguments with the organization, and a reason for what writes.
    let with = |more: Value| {
        let mut v = json!({ "org": ORG });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().cloned().unwrap());
        v
    };
    let why = |more: Value| {
        let mut v = with(more);
        v["reason"] = json!("the user asked for it");
        v
    };
    let none = || with(json!({}));
    // The organization lets every member use AI apps.
    let everyone = json!({ "keys": [], "connections": [], "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
    let open = Envelope::new(
        "mcp.access.snapshot",
        "mcp",
        "platform",
        "system",
        0,
        everyone,
    );
    w.h.send(open).await;
    let mut mcp = w.h.mcp_as(ORG, "dev@acme.com", true).await;
    let v = mcp
        .call("check_monitor", why(json!({ "id": id })))
        .await
        .unwrap();
    assert_eq!(v["monitor"]["state"]["up"], true);
    let v = mcp.call("monitors_now", none()).await.unwrap();
    assert_eq!(v["items"][0]["state"]["status"], 200);
    assert_eq!(
        mcp.call("status_page", none()).await.unwrap()["link"],
        Value::Null
    );
    let step = why(json!({ "id": incident, "status": "resolved", "message": "Fixed" }));
    let v = mcp.call("post_incident_update", step).await.unwrap();
    assert_eq!(v["incident"]["values"]["status"], "resolved");
    assert_eq!(mcp.call("errors_summary", none()).await.unwrap()["open"], 1);
    let v = mcp
        .call("error_details", with(json!({ "id": error })))
        .await
        .unwrap();
    assert!(v["days"].is_array());
    let ignore = why(json!({ "id": error, "status": "ignored" }));
    assert_eq!(
        mcp.call("triage_error", ignore).await.unwrap()["values"]["status"],
        "ignored"
    );
    let v = mcp
        .call("create_issue_from_error", why(json!({ "id": error })))
        .await
        .unwrap();
    assert!(v["issue"]["id"].is_string());
    let v = mcp
        .call("create_bug_from_error", why(json!({ "id": error })))
        .await
        .unwrap();
    assert!(v["error"]["values"]["bugAt"].is_string());
    assert_eq!(
        mcp.call("releases_compared", none()).await.unwrap()["items"],
        json!([])
    );
    assert_eq!(
        mcp.call("check_domains", why(json!({}))).await.unwrap()["checked"],
        1
    );
    let v = mcp.call("domains_expiry", none()).await.unwrap();
    assert_eq!(v["domains"][0]["live"]["registryError"], "It answered 404.");
    assert_eq!(v["certificates"], json!([]));
    assert_eq!(
        mcp.call("check_flags", none()).await.unwrap()["decisions"],
        json!([])
    );
    // Keys and the public page are the owners' and admins'.
    let key = why(json!({ "name": "CI", "use": "releases", "confirm": true }));
    assert!(mcp.call("create_api_key", key.clone()).await.is_err());
    assert!(mcp.call("api_keys", none()).await.is_err());
    let mut mcp = w.h.mcp_as(ORG, "olga@acme.com", true).await;
    let made = mcp.call("create_api_key", key).await.unwrap();
    assert!(made["key"].as_str().unwrap().starts_with("dtk_"));
    let v = mcp.call("api_keys", none()).await.unwrap();
    assert_eq!(v["items"].as_array().unwrap().len(), 1);
    let gone = |sure: bool| why(json!({ "id": made["id"], "confirm": sure }));
    assert!(mcp.call("revoke_api_key", gone(false)).await.is_err());
    assert!(mcp.call("revoke_api_key", gone(true)).await.is_ok());
    let v = mcp
        .call("publish_status_page", why(json!({ "confirm": true })))
        .await
        .unwrap();
    assert!(v["link"]["url"].as_str().unwrap().contains("/s/"));
}

#[tokio::test]
async fn outsiders_open_nothing() {
    let (w, _) = online().await;
    let outsider = sso("eve@else.com", false);
    for path in [
        "/status",
        "/monitors",
        "/errors/summary",
        "/keys",
        "/releases/compare",
        "/portals",
    ] {
        assert_eq!(
            w.status(&outsider, GET, path, None).await,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
}
