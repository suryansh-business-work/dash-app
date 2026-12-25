//! Account deletions and the sign-in log end to end.

use crate::clock::{DAY_MS, HOUR_MS, format, now_ms, parse, today};
use crate::status_tests::{GET, POST, PUT, REFUSED, online};
use crate::tests::{ORG, World};
use axum::http::StatusCode;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::records::RecordView;
use portal_engine::schedule::due_now;
use portal_engine::testing::sso;
use serde_json::{Map, Value, json};

const CLASH: StatusCode = StatusCode::CONFLICT;
const CLOSED: StatusCode = StatusCode::FORBIDDEN;
const APP: &str = "/api/tech/v1/sign-ins";

impl World {
    async fn rules(&self, section: &str, values: Value) {
        let path = format!("/settings/{section}");
        self.ok(&self.owner, PUT, &path, Some(values)).await;
    }

    /// A deletion request of `email`; the path of its own page.
    async fn leaving(&self, email: &str) -> String {
        let asked = Some(json!({ "email": email }));
        let v = self.ok(&self.dev, POST, "/deletions", asked).await;
        format!("/deletions/{}", v["request"]["id"].as_str().unwrap())
    }

    pub async fn rows(&self, module: &str) -> Vec<RecordView> {
        self.h.records.all(ORG, module, &Map::new()).await.unwrap()
    }

    /// Runs one schedule now.
    pub async fn runs(&self, name: &str) {
        due_now(&self.h.records, name).await.unwrap();
        self.h.run_schedules().await;
    }
}

/// `base` with the fields of `more` over it.
pub fn plus(base: Value, more: &Value) -> Value {
    let mut all = base;
    for (k, v) in more.as_object().unwrap() {
        all[k] = v.clone();
    }
    all
}

/// The arguments of an assistant's write.
pub fn why(more: Value) -> Value {
    plus(
        more,
        &json!({ "org": ORG, "reason": "the user asked for it" }),
    )
}

fn lines(v: &Value, list: &str) -> Vec<String> {
    let all = v[list].as_array().unwrap().iter();
    all.map(|l| l["what"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn a_person_is_removed_from_every_place_before_the_request_closes() {
    let (w, _) = online().await;
    let wishes = |auto: bool, places: Value| json!({ "retentionDays": 30, "places": places, "autoComplete": auto });
    let path = "/settings/deletions";
    let nowhere = Some(wishes(true, json!([])));
    let (s, v) = w.call(&w.owner, PUT, path, nowhere).await;
    assert_eq!(s, REFUSED);
    assert!(v["fields"]["places"].is_string());
    w.rules("deletions", wishes(false, json!(["Shop", "Mail list"])))
        .await;
    // What Tech knows about the person, whatever the case of the letters, and about somebody else.
    for email in ["Ana@Example.com", "other@example.com"] {
        let log = json!({ "email": email, "method": "password", "outcome": "passed", "exceptionStatus": "none" });
        w.seed("login-verifications", log).await;
        let report = json!({ "summary": "Broken", "status": "open", "severity": "low", "reportedBy": email });
        w.seed("status-reports", report).await;
    }
    let issue = json!({ "title": "Slow", "type": "bug", "priority": "low", "status": "to-do", "reportedBy": "ana@example.com" });
    w.seed("issues", issue).await;
    let flag = json!({ "key": "new", "name": "New", "includeEmails": "ana@example.com\nother@example.com" });
    w.seed("feature-flags", flag).await;
    let path = w.leaving("ana@example.com").await;
    let v = w.ok(&w.dev, GET, &path, None).await;
    assert_eq!(v["canManage"], false);
    assert_eq!(v["request"]["daysRemaining"], 30);
    let traces = v["traces"].as_array().unwrap();
    assert_eq!(traces.len(), 7);
    let desk = json!({ "what": "notes of the IT desk", "count": 0 });
    assert_eq!(traces[6], desk);
    let traces = &traces[..4];
    assert!(traces.iter().all(|t| t["count"] == 1), "{traces:?}");
    let shop = json!({ "name": "Shop", "done": false, "by": null, "at": null });
    assert_eq!(v["places"][0], shop);
    // Members see it, owners and admins do it.
    let tick = |place: &str, done: bool| Some(json!({ "place": place, "done": done }));
    let (places, finish) = (format!("{path}/places"), format!("{path}/complete"));
    let no = w.status(&w.dev, POST, &places, tick("Shop", true)).await;
    assert_eq!(no, CLOSED);
    let (s, v) = w.call(&w.owner, POST, &places, tick("Cellar", true)).await;
    assert_eq!(s, REFUSED);
    assert!(v["fields"]["place"].is_string());
    for (place, done) in [("Shop", true), ("Mail list", true), ("Mail list", false)] {
        w.ok(&w.owner, POST, &places, tick(place, done)).await;
    }
    let (s, v) = w.call(&w.owner, POST, &finish, Some(json!({}))).await;
    assert_eq!(s, CLASH);
    assert!(v["error"].as_str().unwrap().ends_with("open: Mail list."));
    w.ok(&w.owner, POST, &places, tick("Mail list", true)).await;
    let long = Some(json!({ "purgeLog": "x".repeat(8001) }));
    let (s, v) = w.call(&w.owner, POST, &finish, long).await;
    assert_eq!(s, REFUSED);
    assert!(v["fields"]["purgeLog"].is_string());
    let words = Some(json!({ "note": "Done", "purgeLog": "Paper files" }));
    let v = w.ok(&w.owner, POST, &finish, words).await;
    let log = v["request"]["values"]["purgeLog"].as_str().unwrap();
    for part in [
        "Tech: 1 sign-ins",
        "Tech: 1 feature flags",
        "Shop: ticked by olga@acme.com",
        "Paper files",
    ] {
        assert!(log.contains(part), "{part}: {log}");
    }
    // Only the other person is left.
    let left = w.rows("login-verifications").await;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].values["email"], "other@example.com");
    let reports = w.rows("status-reports").await;
    assert_eq!(reports[0].values["reportedBy"], Value::Null);
    assert_eq!(reports[1].values["reportedBy"], "other@example.com");
    let issues = w.rows("issues").await;
    assert_eq!(issues[0].values["reportedBy"], Value::Null);
    let flags = w.rows("feature-flags").await;
    assert_eq!(flags[0].values["includeEmails"], "other@example.com");
    let said = lines(&w.ok(&w.dev, GET, &path, None).await, "history");
    assert_eq!(said[0], "Deleted. Done");
    assert_eq!(said[2], "Not removed from Mail list after all");
    assert_eq!(said.len(), 6);
    let late = w.status(&w.owner, POST, &places, tick("Shop", false)).await;
    assert_eq!(late, CLASH);
}

#[tokio::test]
async fn a_request_is_moved_or_called_off() {
    let (w, _) = online().await;
    let path = w.leaving("bob@example.com").await;
    let schedule = format!("{path}/schedule");
    let to = |date: &str, reason: &str| Some(json!({ "date": date, "reason": reason }));
    let day = add_days(&today(), 5);
    let no = w.status(&w.dev, PUT, &schedule, to(&day, "x")).await;
    assert_eq!(no, CLOSED);
    for (date, reason, field) in [
        ("2020-01-01", "x", "date"),
        ("soon", "x", "date"),
        (day.as_str(), " ", "reason"),
    ] {
        let (s, v) = w.call(&w.owner, PUT, &schedule, to(date, reason)).await;
        assert_eq!(s, REFUSED);
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let v = w
        .ok(&w.owner, PUT, &schedule, to(&day, "An open order"))
        .await;
    assert_eq!(v["request"]["daysRemaining"], 5);
    assert!(lines(&v, "history")[0].ends_with("An open order"));
    let cancel = format!("{path}/cancel");
    let stay = Some(json!({ "note": "They stay" }));
    let v = w.ok(&w.dev, POST, &cancel, stay.clone()).await;
    assert_eq!(v["request"]["values"]["status"], "cancelled");
    assert_eq!(w.status(&w.dev, POST, &cancel, stay).await, CLASH);
    // They may ask again later.
    w.leaving("bob@example.com").await;
    let nobody = w.status(&w.dev, GET, "/deletions/nope", None).await;
    assert_eq!(nobody, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_due_request_closes_by_itself_when_the_organization_wants_that() {
    let (w, _) = online().await;
    let path = w.leaving("cleo@example.com").await;
    let due = Some(json!({ "date": today(), "reason": "Now" }));
    w.ok(&w.owner, PUT, &format!("{path}/schedule"), due).await;
    // Said once, not every hour.
    w.runs("tech.deletions").await;
    w.runs("tech.deletions").await;
    let v = w.ok(&w.owner, GET, &path, None).await;
    assert_eq!(v["request"]["daysRemaining"], 0);
    let said = lines(&v, "history");
    assert_eq!(said[0], "The waiting time is over");
    assert_eq!(said.len(), 3);
    let wish = json!({ "retentionDays": 30, "places": ["Shop"], "autoComplete": true });
    w.rules("deletions", wish).await;
    w.runs("tech.deletions").await;
    let v = w.ok(&w.owner, GET, &path, None).await;
    // The shop is not cleared yet.
    assert_eq!(v["request"]["values"]["status"], "pending");
    let tick = Some(json!({ "place": "Shop", "done": true }));
    w.ok(&w.owner, POST, &format!("{path}/places"), tick).await;
    w.runs("tech.deletions").await;
    let v = w.ok(&w.owner, GET, &path, None).await;
    assert_eq!(v["request"]["values"]["status"], "completed");
    assert_eq!(v["request"]["values"]["decidedBy"], "deletions@tech");
}

fn attempt(email: &str, more: &Value) -> Value {
    let usual = json!({ "email": email, "outcome": "passed", "app": "Shop", "ip": "203.0.113.7", "device": "Phone",
        "latitude": 26.85, "longitude": 80.95, "accuracy": 30.0, "location": "Lucknow" });
    plus(usual, more)
}

#[tokio::test]
async fn an_app_reports_sign_ins_and_hears_about_exceptions() {
    let (w, _) = online().await;
    let (_, key) = w.key("sign-ins").await;
    let (_, other) = w.key("flags").await;
    let send = |body: Value| w.with_key(APP, &key, body);
    let good = attempt("Ana@Example.com", &json!({}));
    let (s, _) = w.with_key(APP, &other, good.clone()).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, v) = send(good).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["allowed"], false);
    assert_eq!(v["exception"], "none");
    for (more, field) in [
        (json!({ "email": "nope" }), "email"),
        (json!({ "outcome": "maybe" }), "outcome"),
        (json!({ "ip": "here" }), "ip"),
        (json!({ "latitude": 91.0 }), "latitude"),
        (
            json!({ "attemptedAt": "2999-01-01T00:00:00Z" }),
            "attemptedAt",
        ),
        (
            json!({ "exceptionReason": "x".repeat(1001) }),
            "exceptionReason",
        ),
    ] {
        let (s, v) = send(attempt("ana@example.com", &more)).await;
        assert_eq!(s, REFUSED, "{field}: {v}");
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    // A failed check, then the person asks to be let in.
    let failed = json!({ "outcome": "failed", "method": "location", "locationError": "Too far" });
    let (_, v) = send(attempt("ana@example.com", &failed)).await;
    let id = v["id"].as_str().unwrap().to_owned();
    let ask = format!("{APP}/{id}/exception");
    let reason = json!({ "reason": "I am travelling" });
    let (s, v) = w.with_key(&ask, &key, reason.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["exception"], "pending");
    assert_eq!(w.with_key(&ask, &key, reason.clone()).await.0, CLASH);
    // Asking again while one waits only logs the attempt.
    let again = plus(failed, &json!({ "exceptionReason": "Please" }));
    let (_, v) = send(attempt("ana@example.com", &again)).await;
    assert_eq!(v["exception"], "pending");
    let second = format!("{APP}/{}/exception", v["id"].as_str().unwrap());
    assert_eq!(w.with_key(&second, &key, reason).await.0, CLASH);
    // Members see only their own requests; an approval counts for the hours of the settings.
    let v = w.ok(&w.dev, GET, "/verifications", None).await;
    assert_eq!(v["items"], json!([]));
    let v = w.ok(&w.owner, GET, "/verifications", None).await;
    assert_eq!(v["items"].as_array().unwrap().len(), 1);
    assert_eq!(v["items"][0]["over"], false);
    let hours = json!({ "keepDays": 30, "logDays": 30, "exceptionHours": 2 });
    w.rules("sign-ins", hours).await;
    let decide = |id: &Value| format!("/verifications/{}/decide", id.as_str().unwrap());
    let yes = Some(json!({ "approve": true, "note": "Safe trip" }));
    w.ok(&w.owner, POST, &decide(&json!(id)), yes).await;
    let check = || async {
        let who = json!({ "email": "ANA@example.com" });
        w.with_key(&format!("{APP}/check"), &key, who).await.1
    };
    let v = check().await;
    assert_eq!(v["allowed"], true);
    assert_eq!(v["note"], "Safe trip");
    let until = parse(v["validUntil"].as_str().unwrap()).unwrap();
    assert!((until - now_ms() - 2 * HOUR_MS).abs() < 120_000);
    let over = doc! { "$set": { "values.validUntil": format(now_ms() - 1000) } };
    let log = w.h.records.coll("login-verifications");
    log.update_one(doc! { "_id": &id }, over).await.unwrap();
    assert_eq!(check().await["exception"], "none");
    let v = w.ok(&w.owner, GET, "/verifications", None).await;
    assert_eq!(v["items"][0]["over"], true);
    // The next one is refused, and the app can say why.
    let (_, v) = send(attempt("ana@example.com", &again)).await;
    let no = Some(json!({ "approve": false, "note": "Use the office" }));
    w.ok(&w.owner, POST, &decide(&v["id"]), no).await;
    let v = check().await;
    assert_eq!(v["exception"], "rejected");
    assert_eq!(v["note"], "Use the office");
}

#[tokio::test]
async fn the_log_shows_whole_addresses_to_managers_only_and_forgets() {
    let (w, _) = online().await;
    let (_, key) = w.key("sign-ins").await;
    let mut ids = Vec::new();
    for (email, ip) in [
        ("ana@example.com", "203.0.113.7"),
        ("ana@example.com", "198.51.100.20"),
        ("bob@example.com", "2001:db8::7"),
    ] {
        let one = attempt(email, &json!({ "ip": ip }));
        let (_, v) = w.with_key(APP, &key, one).await;
        ids.push(v["id"].as_str().unwrap().to_owned());
    }
    let first = format!("/sign-ins/{}", ids[0]);
    for path in ["/sign-ins", "/sign-ins/seen", &first] {
        assert_eq!(w.status(&w.dev, GET, path, None).await, CLOSED, "{path}");
    }
    let v = w.ok(&w.owner, GET, "/sign-ins", None).await;
    assert!(
        !v.to_string().contains("203.0.113.7"),
        "the list is shortened"
    );
    assert_eq!(v["stats"]["today"], 3);
    assert_eq!(v["stats"]["people"], 2);
    assert_eq!(v["keepDays"], 180);
    let (now, before) = (today(), add_days(&today(), -1));
    for (q, n) in [
        ("q=203.0.113.7".to_owned(), 1),
        ("q=203.0.113.8".to_owned(), 0),
        ("q=BOB".to_owned(), 1),
        ("q=.*".to_owned(), 0),
        ("outcome=passed&method=password".to_owned(), 3),
        ("outcome=failed".to_owned(), 0),
        (format!("from={now}&to={}", add_days(&now, 1)), 3),
        (format!("to={before}"), 0),
        ("page=2".to_owned(), 3),
    ] {
        let path = format!("/sign-ins?{q}");
        let v = w.ok(&w.owner, GET, &path, None).await;
        assert_eq!(v["total"], n, "{q}");
    }
    // Every look is a line, the same look once.
    w.ok(&w.owner, GET, &first, None).await;
    let v = w.ok(&w.owner, GET, &first, None).await;
    assert_eq!(v["ip"], "203.0.113.7");
    assert_eq!(v["latitude"], 26.85);
    assert_eq!(v["others"].as_array().unwrap().len(), 1);
    assert_eq!(v["seen"][0]["by"], "olga@acme.com");
    let v = w.ok(&w.owner, GET, "/sign-ins/seen", None).await;
    let said = lines(&v, "items");
    assert_eq!(said, ["Looked at one sign-in", "Opened the list"]);
    // Old ones go with what is kept about them.
    let keep = json!({ "keepDays": 30, "logDays": 30, "exceptionHours": 24 });
    w.rules("sign-ins", keep).await;
    let old = now_ms() - 32 * DAY_MS;
    let db = &w.h.records.db;
    let log = w.h.records.coll("login-verifications");
    let long_ago = doc! { "$set": { "values.attemptedAt": format(old) } };
    let one = doc! { "_id": &ids[0] };
    log.update_one(one, long_ago).await.unwrap();
    let trail = db.collection::<Document>("tech_trail");
    let seen = doc! { "$set": { "at": DateTime::from_millis(old) } };
    trail.update_many(doc! {}, seen).await.unwrap();
    w.runs("tech.sign-ins").await;
    assert_eq!(w.rows("login-verifications").await.len(), 2);
    let kept = db.collection::<Document>("tech_sign_in_details");
    assert_eq!(kept.count_documents(doc! {}).await.unwrap(), 2);
    let v = w.ok(&w.owner, GET, "/sign-ins/seen", None).await;
    assert_eq!(v["items"], json!([]));
}

#[tokio::test]
async fn assistants_work_with_people_like_the_pages_do() {
    let (w, _) = online().await;
    let (_, key) = w.key("sign-ins").await;
    let failed = json!({ "outcome": "failed", "exceptionReason": "Lost my phone" });
    w.with_key(APP, &key, attempt("ana@example.com", &failed))
        .await;
    let wish = json!({ "retentionDays": 30, "places": ["Shop"], "autoComplete": false });
    w.rules("deletions", wish).await;
    let read = |more: Value| plus(more, &json!({ "org": ORG }));
    let mut mcp = w.h.mcp_as(ORG, "olga@acme.com", true).await;
    let mut ids = Vec::new();
    for email in ["zoe@example.com", "yan@example.com", "xia@example.com"] {
        let asked = why(json!({ "email": email, "channel": "support" }));
        let v = mcp.call("record_deletion_request", asked).await.unwrap();
        ids.push(v["request"]["id"].clone());
    }
    let id = &ids[0];
    let all = mcp.call("deletion_requests", read(json!({})));
    assert_eq!(all.await.unwrap()["items"][0]["daysRemaining"], 30);
    let day = why(json!({ "id": id, "date": today(), "why": "Asked to" }));
    mcp.call("move_deletion_request", day).await.unwrap();
    let place = why(json!({ "id": id, "place": "Shop", "done": true }));
    mcp.call("tick_deletion_place", place).await.unwrap();
    let one = mcp.call("deletion_request", read(json!({ "id": id })));
    assert_eq!(one.await.unwrap()["places"][0]["done"], true);
    let finish = |sure: bool| why(json!({ "id": id, "confirm": sure }));
    let tool = "complete_deletion_request";
    assert!(mcp.call(tool, finish(false)).await.is_err());
    mcp.call(tool, finish(true)).await.unwrap();
    for (tool, id, status) in [
        ("cancel_deletion_request", &ids[1], "cancelled"),
        ("reject_deletion_request", &ids[2], "rejected"),
    ] {
        let close = why(json!({ "id": id, "note": "Because" }));
        let v = mcp.call(tool, close).await.unwrap();
        assert_eq!(v["request"]["values"]["status"], status);
    }
    let v = mcp.call("sign_in_log", read(json!({ "q": "ana" })));
    let one = v.await.unwrap()["items"][0]["id"].clone();
    let v = mcp.call("sign_in_details", read(json!({ "id": one })));
    assert_eq!(v.await.unwrap()["ip"], "203.0.113.7");
    let v = mcp.call("sign_in_exceptions", read(json!({})));
    assert_eq!(v.await.unwrap()["items"].as_array().unwrap().len(), 1);
    let yes = why(json!({ "id": one, "approve": true, "confirm": true }));
    let v = mcp.call("decide_sign_in_exception", yes).await.unwrap();
    assert_eq!(v["request"]["values"]["exceptionStatus"], "approved");
}

#[tokio::test]
async fn people_pages_are_closed_to_outsiders() {
    let (w, _) = online().await;
    let outsider = sso("eve@else.com", false);
    let one = w.leaving("ana@example.com").await;
    for path in [
        one.as_str(),
        "/deletions",
        "/sign-ins",
        "/verifications",
        "/reports/summary",
        "/dns/live",
    ] {
        let s = w.status(&outsider, GET, path, None).await;
        assert_eq!(s, CLOSED, "{path}");
    }
}
