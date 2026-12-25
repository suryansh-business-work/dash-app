//! Goals, reviews, trainings, records, attendance, checklists, announcements, requests and a manager's team (see
//! `tests.rs`). Asha and Ravi report to Meera; what HR and Communications do arrives as their events.

use crate::reminders::remind;
use crate::store::today;
use crate::tests::{ORG, World, world};
use axum::body::Body;
use axum::http::{Method, StatusCode};
use portal_engine::calendar::add_days;
use portal_engine::events::Envelope;
use portal_engine::testing::sso;
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const MADE: StatusCode = StatusCode::CREATED;
const GONE: StatusCode = StatusCode::NOT_FOUND;
const CLASH: StatusCode = StatusCode::CONFLICT;
const WRONG: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const ASHA: &str = "asha@acme.com";
const RAVI: &str = "ravi@acme.com";
const MEERA: &str = "meera@acme.com";

impl World {
    pub async fn day(&self) -> String {
        today(&self.h.records, ORG).await
    }

    pub async fn post(&self, who: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(who, Method::POST, path, Some(body)).await
    }

    pub async fn see(&self, who: &str, path: &str) -> Value {
        let (s, v) = self.call(who, Method::GET, path, None).await;
        assert_eq!(s, OK, "{path}: {v}");
        v
    }

    /// An event about record `id` of another portal, sent twice as a queue may do.
    pub async fn hears(&self, kind: &str, id: &str, changed: &[&str], values: Value) {
        self.hears_from(kind, "hr@acme.com", id, changed, values)
            .await;
    }

    pub async fn hears_from(
        &self,
        kind: &str,
        by: &str,
        id: &str,
        changed: &[&str],
        values: Value,
    ) {
        let portal = kind.split('.').next().unwrap();
        let data = json!({ "id": id, "title": values["title"], "changed": changed, "source": null, "values": values });
        let ev = Envelope::new(kind, portal, ORG, by, 0, data);
        self.h.send(ev.clone()).await;
        self.h.send(ev).await;
    }

    /// The fields that a refused form names.
    pub async fn refused(&self, who: &str, path: &str, body: Value, fields: &[&str]) {
        let (s, v) = self.post(who, path, body).await;
        assert_eq!(s, WRONG, "{path}: {v}");
        for f in fields {
            assert!(v["fields"][f].is_string(), "{f}: {v}");
        }
    }

    pub async fn says(&self, who: &str, part: &str) -> usize {
        let all = self.told(who).await;
        all.iter().filter(|s| s.contains(part)).count()
    }
}

fn goal(status: &str) -> Value {
    json!({ "title": "Ship the app", "employee": ASHA, "status": status, "weight": 40, "dueDate": "2999-06-30" })
}

#[tokio::test]
async fn goals_are_reported_by_their_owner_and_noted_by_their_manager() {
    let w = world().await;
    // A draft stays HR's own until it starts.
    w.hears("hr.goals.created", "g1", &[], goal("draft")).await;
    assert_eq!(
        w.see(&w.asha, "/me/records/goals").await["items"],
        json!([])
    );
    assert_eq!(w.says(ASHA, "goal").await, 0);
    w.hears("hr.goals.updated", "g1", &["status"], goal("active"))
        .await;
    assert_eq!(w.says(ASHA, "New goal: Ship the app").await, 1);
    let id = w.only("goals", "employee", ASHA).await.id;
    let path = format!("/me/goals/{id}/progress");
    w.refused(&w.asha, &path, json!({ "progress": 120 }), &["progress"])
        .await;
    let half = json!({ "progress": 50, "note": " Half way " });
    let (s, _) = w.post(&w.ravi, &path, half.clone()).await;
    assert_eq!(s, GONE, "someone else's goal");
    let (s, v) = w.post(&w.asha, &path, half).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["goal"]["values"]["progressNote"], "Half way");
    assert!(v["goal"]["values"]["progressAt"].is_string());

    let note = format!("/me/team/goals/{id}/note");
    let (s, _) = w.post(&w.ravi, &note, json!({ "note": "Hm" })).await;
    assert_eq!(s, GONE, "only the own manager");
    w.refused(&w.meera, &note, json!({ "note": " " }), &["note"])
        .await;
    let (s, v) = w
        .post(&w.meera, &note, json!({ "note": "Good pace" }))
        .await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["goal"]["values"]["managerBy"], "Meera Iyer");
    assert_eq!(w.says(ASHA, "A note on your goal").await, 1);

    let (s, v) = w.post(&w.asha, &path, json!({ "done": true })).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["goal"]["values"]["status"], "completed");
    assert_eq!(v["goal"]["values"]["progress"].as_f64(), Some(100.0));
    assert_eq!(w.says(MEERA, "Asha Rao reached a goal").await, 1);
    let (s, _) = w.post(&w.asha, &path, json!({ "progress": 10 })).await;
    assert_eq!(s, CLASH, "a closed goal");
    w.hears("hr.goals.deleted", "g1", &[], goal("active")).await;
    assert_eq!(
        w.see(&w.asha, "/me/records/goals").await["items"],
        json!([])
    );
    w.h.drop().await;
}

fn review(status: &str) -> Value {
    json!({ "title": "Asha Rao", "cycle": "First half", "employeeEmail": ASHA, "status": status, "rating": "below",
        "managerAssessment": "HR's early words", "dueDate": "2999-06-30" })
}

#[tokio::test]
async fn a_review_goes_from_the_person_to_their_manager_and_back() {
    let w = world().await;
    w.hears("hr.reviews.created", "r1", &[], review("not-started"))
        .await;
    w.hears(
        "hr.reviews.updated",
        "r1",
        &["status"],
        review("self-review"),
    )
    .await;
    assert_eq!(w.says(ASHA, "Write your part of the review").await, 1);
    let r = w.only("reviews", "employee", ASHA).await;
    let hidden = |v: &Value| v.get("rating").is_none_or(Value::is_null);
    assert!(hidden(&json!(r.values)), "not before it is finished");
    let own = format!("/me/reviews/{}/self", r.id);
    let team = format!("/me/team/reviews/{}", r.id);
    let verdict = json!({ "rating": "exceeds", "score": 9, "assessment": "Carried the whole launch.", "actionPlan": "Lead the next one" });
    let (s, v) = w.post(&w.meera, &team, verdict.clone()).await;
    assert_eq!(s, CLASH, "{v}");
    w.refused(
        &w.asha,
        &own,
        json!({ "assessment": "Fine" }),
        &["assessment"],
    )
    .await;
    let words = json!({ "assessment": "I shipped the app and helped two new people." });
    let (s, v) = w.post(&w.asha, &own, words.clone()).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["review"]["values"]["status"], "manager-review");
    let (s, _) = w.post(&w.asha, &own, words.clone()).await;
    assert_eq!(s, OK, "it may be corrected until the manager writes");
    assert_eq!(w.says(MEERA, "Review of Asha Rao waits for you").await, 1);
    let t = w.see(&w.meera, "/me/team/overview").await;
    assert_eq!(t["waiting"]["reviews"][0]["id"], json!(r.id));

    for who in [&w.ravi, &w.asha] {
        let (s, _) = w.post(who, &team, verdict.clone()).await;
        assert_eq!(s, GONE);
    }
    let bad = json!({ "rating": "great", "score": 11, "assessment": "" });
    w.refused(&w.meera, &team, bad, &["rating", "score", "assessment"])
        .await;
    let (s, v) = w.post(&w.meera, &team, verdict.clone()).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["review"]["values"]["status"], "completed");
    assert_eq!(v["review"]["values"]["reviewer"], "Meera Iyer");
    // HR's copy comes back finished: the person hears it once.
    w.hears("hr.reviews.updated", "r1", &["status"], review("completed"))
        .await;
    assert_eq!(w.says(ASHA, "Your review is finished").await, 1);
    for (who, path, body) in [(&w.asha, &own, words), (&w.meera, &team, verdict)] {
        assert_eq!(w.post(who, path, body).await.0, CLASH);
    }
    w.h.drop().await;
}

#[tokio::test]
async fn trainings_are_started_and_finished_with_a_certificate() {
    let w = world().await;
    let course = json!({ "title": "Fire safety", "employee": ASHA, "status": "assigned", "mandatory": true });
    w.hears("hr.trainings.created", "t1", &[], course).await;
    assert_eq!(w.says(ASHA, "New training: Fire safety").await, 1);
    let id = w.only("trainings", "employee", ASHA).await.id;
    let path = format!("/me/trainings/{id}/status");
    let bad = json!({ "status": "assigned", "certificate": "my desk" });
    w.refused(&w.asha, &path, bad, &["status", "certificate"])
        .await;
    let (s, v) = w
        .post(&w.asha, &path, json!({ "status": "in-progress" }))
        .await;
    assert_eq!(s, OK, "{v}");
    let home = w.see(&w.asha, "/me/home").await;
    assert_eq!(home["toDo"][0]["kind"], "training");
    let done = json!({ "status": "completed", "certificate": "https://school.example/c/1", "note": "Easy" });
    let (_, v) = w.post(&w.asha, &path, done).await;
    assert_eq!(v["training"]["values"]["completedOn"], json!(w.day().await));
    w.refused(
        &w.asha,
        &path,
        json!({ "status": "in-progress" }),
        &["status"],
    )
    .await;
    assert_eq!(w.see(&w.asha, "/me/home").await["toDo"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn a_record_opens_its_file_on_hr_until_hr_takes_it_back() {
    let w = world().await;
    let paper = |shared: bool| json!({ "title": "Contract", "employee": ASHA, "area": "document", "shared": shared, "reference": "C-1" });
    w.hears("hr.documents.created", "d0", &[], paper(false))
        .await;
    assert_eq!(
        w.see(&w.asha, "/me/records/documents").await["items"],
        json!([])
    );
    w.hears("hr.documents.created", "d1", &[], paper(true))
        .await;
    assert_eq!(w.says(ASHA, "New on your records: Contract").await, 1);
    let d = w.only("documents", "employee", ASHA).await;
    let path = format!("/me/documents/{}/file", d.id);
    let (s, _) = w.call(&w.asha, Method::GET, &path, None).await;
    assert_eq!(s, GONE, "no file yet");
    let mut values = d.values.clone();
    let there = "https://hr.dashapp.cloud/api/o/acme/files/f1";
    values.insert("fileLink".into(), json!(there));
    let by = portal_engine::records::Actor::person("hr@events");
    let records = &w.h.records;
    let saved = records.update(ORG, "documents", &d.id, &values, d.version, &by);
    saved.await.unwrap();
    let full = format!("/api/o/{ORG}{path}");
    let get = async |who: &str| {
        w.h.raw(Method::GET, &full, Body::empty(), None, Some(who))
            .await
    };
    assert_eq!(get(&w.ravi).await.status(), GONE);
    let res = get(&w.asha).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    let to = res.headers()["location"].to_str().unwrap();
    let (_, grant) = to.split_once("/api/papers/").expect(to);
    let transit = crate::tests::test_employee().transit;
    let grant = transit.open_text(grant, crate::papers::PLACE).unwrap();
    let grant: Value = serde_json::from_str(&grant).unwrap();
    assert_eq!(grant["id"], "d1");
    assert_eq!(grant["email"], ASHA);
    w.hears("hr.documents.updated", "d1", &["shared"], paper(false))
        .await;
    assert_eq!(get(&w.asha).await.status(), GONE);
    w.h.drop().await;
}

#[tokio::test]
async fn a_day_is_marked_once_and_hrs_mark_stays() {
    let w = world().await;
    let day = w.day().await;
    w.refused(
        &w.asha,
        "/me/attendance",
        json!({ "status": "sleeping" }),
        &["status"],
    )
    .await;
    let (s, v) = w
        .post(&w.asha, "/me/attendance", json!({ "status": "remote" }))
        .await;
    assert_eq!(s, OK, "{v}");
    let (s, _) = w
        .post(&w.asha, "/me/attendance", json!({ "status": "present" }))
        .await;
    assert_eq!(s, OK, "she may correct it");
    let mark = |status: &str, from: &str| json!({ "employee": ASHA, "day": day, "status": status, "markedFrom": from, "hours": 6.5 });
    w.hears(
        "hr.attendance.created",
        "a1",
        &[],
        mark("present", "employee"),
    )
    .await;
    let m = w.only("attendance", "employee", ASHA).await;
    assert_eq!(m.values["hours"].as_f64(), Some(6.5), "one record a day");
    let team = w.see(&w.meera, "/me/team/overview").await;
    let asha = &team["members"][0];
    assert_eq!(
        (asha["name"].as_str(), asha["attendance"].as_str()),
        (Some("Asha Rao"), Some("present"))
    );
    w.hears("hr.attendance.updated", "a1", &[], mark("half-day", "hr"))
        .await;
    let (s, _) = w
        .post(&w.asha, "/me/attendance", json!({ "status": "present" }))
        .await;
    assert_eq!(s, CLASH);
    let month = w.see(&w.asha, "/me/attendance").await;
    assert_eq!(month["now"]["values"]["status"], "half-day");
    assert_eq!(month["marks"].as_array().unwrap().len(), 1);
    assert!(!month["choices"].as_array().unwrap().is_empty());
    let (s, _) = w
        .call(&w.asha, Method::GET, "/me/attendance?month=x", None)
        .await;
    assert_eq!(s, WRONG);
    w.hears("hr.attendance.deleted", "a1", &[], mark("half-day", "hr"))
        .await;
    assert!(
        w.see(&w.asha, "/me/attendance").await["now"].is_null(),
        "HR took the mark away"
    );
    w.h.drop().await;
}

/// HR's checklist of Asha with one step for each who does it, all due on `due`.
fn list(purpose: &str, due: &str) -> Value {
    let step = |key: &str, owner: &str| json!({ "key": key, "label": format!("Step of {owner}"), "owner": owner, "due": due, "done": false });
    let items = json!([
        step("s1", "employee"),
        step("s2", "manager"),
        step("s3", "hr")
    ]);
    json!({ "title": "Our list", "purpose": purpose, "employee": ASHA, "employeeName": "Asha Rao", "baseDate": due,
        "status": "open", "items": items.to_string() })
}

#[tokio::test]
async fn checklist_steps_are_ticked_by_whoever_does_them() {
    let w = world().await;
    let day = w.day().await;
    w.hears("hr.checklists.created", "c1", &[], list("joining", &day))
        .await;
    for who in [ASHA, MEERA] {
        assert_eq!(w.says(who, "Checklist for Asha Rao").await, 1, "{who}");
    }
    let page = w.see(&w.asha, "/me/checklists").await;
    let id = page["items"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(page["items"][0]["total"], 3);
    let boss = w.see(&w.meera, "/me/checklists").await;
    assert_eq!(boss["team"][0]["key"], "s2");
    let step = |key: &str| format!("/me/checklists/{id}/steps/{key}");
    let yes = json!({ "done": true, "note": "Read it" });
    for (who, key) in [
        (&w.asha, "s2"),
        (&w.asha, "s3"),
        (&w.meera, "s1"),
        (&w.ravi, "s1"),
    ] {
        let (s, _) = w.post(who, &step(key), yes.clone()).await;
        assert_eq!(s, GONE, "{key}");
    }
    let (s, v) = w.post(&w.asha, &step("s1"), yes.clone()).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["items"][0]["done"], 1);
    let rec = w.only("checklists", "employee", ASHA).await;
    let tick: Value = serde_json::from_str(rec.values["tick"].as_str().unwrap()).unwrap();
    assert_eq!(
        tick,
        json!({ "key": "s1", "done": true, "note": "Read it" })
    );
    let (s, v) = w.post(&w.meera, &step("s2"), yes.clone()).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["team"], json!([]));
    let (s, _) = w.post(&w.asha, &step("s1"), json!({ "done": false })).await;
    assert_eq!(s, OK, "taken back");
    // HR's answer is how it stands.
    w.hears("hr.checklists.updated", "c1", &[], list("joining", &day))
        .await;
    let page = w.see(&w.asha, "/me/checklists").await;
    assert_eq!(page["items"][0]["done"], 0);
    w.hears("hr.checklists.deleted", "c1", &[], list("joining", &day))
        .await;
    assert_eq!(w.see(&w.asha, "/me/checklists").await["items"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn the_last_exit_step_waits_for_the_equipment() {
    let w = world().await;
    let day = w.day().await;
    let last = add_days(&day, 10);
    let mut p = w.only("profiles", "email", ASHA).await;
    p.values.insert("exitDate".into(), json!(last));
    let by = portal_engine::records::Actor::person("hr@events");
    let records = &w.h.records;
    let saved = records.update(ORG, "profiles", &p.id, &p.values, p.version, &by);
    saved.await.unwrap();
    let mut leaving = list("leaving", &last);
    let only = json!([{ "key": "s1", "label": "Give it back", "owner": "employee", "due": last, "done": false }]);
    leaving["items"] = json!(only.to_string());
    w.hears("hr.checklists.created", "c1", &[], leaving).await;
    let laptop = |back: Value| json!({ "title": "Laptop 14", "employee": ASHA, "area": "equipment", "shared": true, "returnedOn": back });
    w.hears("hr.documents.created", "d1", &[], laptop(Value::Null))
        .await;
    let page = w.see(&w.asha, "/me/checklists").await;
    assert_eq!(page["leaving"]["daysLeft"], 10, "{page}");
    assert_eq!(page["held"], json!(["Laptop 14"]));
    let id = page["items"][0]["id"].as_str().unwrap();
    let path = format!("/me/checklists/{id}/steps/s1");
    let yes = json!({ "done": true });
    let (s, v) = w.post(&w.asha, &path, yes.clone()).await;
    assert_eq!(s, CLASH);
    assert!(v["error"].as_str().unwrap().contains("Laptop 14"));
    w.hears(
        "hr.documents.updated",
        "d1",
        &["returnedOn"],
        laptop(json!(day)),
    )
    .await;
    let (s, v) = w.post(&w.asha, &path, yes).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["items"][0]["status"], "done");
    w.h.drop().await;
}

#[tokio::test]
async fn announcements_reach_those_they_are_for_on_their_day() {
    let w = world().await;
    let day = w.day().await;
    let news = |title: &str, audience: &str, status: &str, on: Value| json!({ "title": title, "body": "Read me", "audience": audience, "status": status, "publishDate": on, "pinned": title == "Pinned" });
    let made = "communications.announcements.created";
    let before = add_days(&day, -1);
    for (id, v) in [
        (
            "n1",
            news("Office moves", "everyone", "published", json!(day)),
        ),
        (
            "n2",
            news("Pinned", "employees", "published", json!(before)),
        ),
        (
            "n3",
            news("For managers", "managers", "published", Value::Null),
        ),
        (
            "n4",
            news("For customers", "customers", "published", json!(day)),
        ),
        ("n5", news("Only a draft", "everyone", "draft", json!(day))),
        (
            "n6",
            news("Later", "everyone", "published", json!(add_days(&day, 5))),
        ),
        (
            "n7",
            news("Old", "everyone", "published", json!(add_days(&day, -60))),
        ),
    ] {
        w.hears(made, id, &[], v).await;
    }
    let titles = async |who: &str| -> Vec<String> {
        let page = w.see(who, "/me/announcements").await;
        let all = page["items"].as_array().unwrap().clone();
        all.iter()
            .map(|n| n["title"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(titles(&w.asha).await, ["Pinned", "Office moves", "Old"]);
    assert!(titles(&w.meera).await.contains(&"For managers".to_owned()));
    for (who, title, times) in [
        (ASHA, "Office moves", 1),
        (ASHA, "For managers", 0),
        (MEERA, "For managers", 1),
        (ASHA, "Later", 0),
        (ASHA, "Old", 0),
    ] {
        assert_eq!(w.says(who, title).await, times, "{who} {title}");
    }
    assert_eq!(
        w.see(&w.asha, "/me/home").await["news"][0]["title"],
        "Pinned"
    );
    let archived = news("Office moves", "everyone", "archived", json!(day));
    w.hears(
        "communications.announcements.updated",
        "n1",
        &["status"],
        archived.clone(),
    )
    .await;
    w.hears("communications.announcements.deleted", "n2", &[], archived)
        .await;
    assert_eq!(titles(&w.asha).await, ["Old"]);
    w.h.drop().await;
}

#[tokio::test]
async fn an_announcement_shows_until_its_last_day() {
    let w = world().await;
    let day = w.day().await;
    let before = add_days(&day, -1);
    let news = |title: &str, until: &str| json!({ "title": title, "body": "Read", "audience": "everyone", "status": "published", "publishDate": before, "category": "policy", "expiresOn": until });
    let made = "communications.announcements.created";
    w.hears(made, "e1", &[], news("Gone", &before)).await;
    w.hears(made, "e2", &[], news("Last day", &day)).await;
    w.hears(made, "e3", &[], news("Open ended", "")).await;
    let page = w.see(&w.asha, "/me/announcements").await;
    let titles: Vec<&str> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Last day", "Open ended"]);
    assert_eq!(page["items"][0]["category"], "Policy");
    assert_eq!(page["items"][0]["until"], json!(day));
    assert_eq!(
        w.says(ASHA, "Gone").await,
        0,
        "nobody is told of what is over"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_announcement_of_hr_reaches_a_department_or_chosen_people() {
    let w = world().await;
    let news = |title: &str, more: Value| {
        let mut v = json!({ "title": title, "body": "Read", "status": "published", "publishDate": "2026-01-01", "category": "general" });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    let asha = w.only("profiles", "email", ASHA).await;
    w.set("profiles", &asha, json!({ "department": "Engineering" }))
        .await;
    let made = "hr.announcements.created";
    let tech = json!({ "audience": "department", "department": "engineering" });
    let none = json!({ "audience": "department", "department": "" });
    let hers = json!({ "audience": "people", "to": ["Asha@acme.com"] });
    for (id, v) in [
        ("h1", news("For the desk", tech)),
        ("h2", news("For nobody", none)),
        ("h3", news("For her", hers)),
        ("h4", news("For all", json!({ "audience": "employees" }))),
    ] {
        w.hears(made, id, &[], v).await;
    }
    let titles = async |who: &str| -> Vec<String> {
        let page = w.see(who, "/me/announcements").await;
        let all = page["items"].as_array().unwrap().clone();
        let title = |n: &Value| n["title"].as_str().unwrap().to_owned();
        all.iter().map(title).collect()
    };
    assert_eq!(
        titles(&w.asha).await,
        ["For the desk", "For her", "For all"]
    );
    assert_eq!(titles(&w.ravi).await, ["For all"]);
    // HR alone speaks of its own announcements.
    let data = json!({ "id": "h4", "values": {} });
    let forged = Envelope::new("hr.announcements.deleted", "crm", ORG, RAVI, 0, data);
    w.h.send(forged).await;
    assert_eq!(titles(&w.ravi).await, ["For all"]);
    w.hears("hr.announcements.deleted", "h4", &[], json!({}))
        .await;
    assert!(titles(&w.ravi).await.is_empty());
    w.h.drop().await;
}

/// Asha's request for a monitor, made on the Requests page; its id.
async fn asked(w: &World) -> String {
    let values = json!({ "title": "A second monitor", "type": "it", "priority": "low", "status": "done", "employee": ASHA,
        "managerDecision": "approved", "decisionNote": "Mine" });
    let (s, v) = w
        .post(&w.asha, "/m/requests", json!({ "values": values }))
        .await;
    assert_eq!(s, MADE, "{v}");
    assert_eq!(v["values"]["status"], "open");
    assert!(v["values"]["managerDecision"].is_null());
    let id = v["id"].as_str().unwrap().to_owned();
    w.hears_from(
        "employee.requests.created",
        ASHA,
        &id,
        &[],
        v["values"].clone(),
    )
    .await;
    id
}

#[tokio::test]
async fn a_request_is_answered_by_the_manager_and_closed_by_the_desk() {
    let w = world().await;
    let boss = w.boss().await;
    let id = asked(&w).await;
    for who in [MEERA, "boss@acme.com"] {
        assert_eq!(w.says(who, "Asha Rao asks: A second monitor").await, 1);
    }
    let path = format!("/me/team/requests/{id}/decision");
    let yes = json!({ "decision": "approved", "note": "Needed for design work" });
    for who in [&w.ravi, &w.asha] {
        let (s, _) = w.post(who, &path, yes.clone()).await;
        assert_eq!(s, GONE);
    }
    w.refused(
        &w.meera,
        &path,
        json!({ "decision": "declined" }),
        &["note"],
    )
    .await;
    assert_eq!(w.see(&w.meera, "/me/home").await["approvals"], 1);
    let (s, v) = w.post(&w.meera, &path, yes).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["request"]["values"]["status"], "open", "the desk closes");
    assert_eq!(w.says(ASHA, "Your manager approved your request").await, 1);
    assert_eq!(w.see(&w.meera, "/me/home").await["approvals"], 0);

    let put = async |who: &str, patch: Value| {
        let r = w.only("requests", "title", "A second monitor").await;
        let mut values = r.values;
        values.extend(patch.as_object().unwrap().clone());
        let body = json!({ "values": values, "version": r.version });
        let path = format!("/m/requests/{id}");
        w.call(who, Method::PUT, &path, Some(body)).await
    };
    // Asking for something else needs the manager again, and she cannot close her own request.
    let (s, v) = put(&w.asha, json!({ "details": "32 inches", "status": "done" })).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["values"]["status"], "open");
    assert!(v["values"]["managerDecision"].is_null());
    let (s, v) = put(&boss, json!({ "status": "declined" })).await;
    assert_eq!(s, WRONG);
    assert!(v["fields"]["decisionNote"].is_string());
    let (s, _) = put(&boss, json!({ "status": "withdrawn" })).await;
    assert_eq!(s, WRONG);
    let (s, v) = put(&boss, json!({ "status": "in-progress" })).await;
    assert_eq!(s, OK, "{v}");
    let (s, _) = put(&w.asha, json!({ "details": "No, 40" })).await;
    assert_eq!(s, CLASH);
    let now = v["values"].clone();
    let changed = "employee.requests.updated";
    w.hears_from(changed, "boss@acme.com", &id, &["status"], now)
        .await;
    assert_eq!(w.says(ASHA, "Your request is being handled").await, 1);
    let back = format!("/me/requests/{id}/withdraw");
    let (s, _) = w.post(&w.ravi, &back, json!({})).await;
    assert_eq!(s, GONE);
    let (s, v) = w.post(&w.asha, &back, json!({})).await;
    assert_eq!(s, OK, "{v}");
    let (s, _) = w.post(&w.asha, &back, json!({})).await;
    assert_eq!(s, WRONG);
    let (s, _) = put(&boss, json!({ "status": "done" })).await;
    assert_eq!(s, CLASH);
    let (s, _) = w
        .post(&w.meera, &path, json!({ "decision": "approved" }))
        .await;
    assert_eq!(s, WRONG);
    w.h.drop().await;
}

#[tokio::test]
async fn a_manager_answers_an_expense_claim_before_finance_does() {
    let w = world().await;
    let upload = format!("/api/o/{ORG}/files?module=expense-claims&field=bill");
    let pdf = b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF";
    let (s, file) = w.h.upload(&upload, "bill.pdf", pdf, Some(&w.asha)).await;
    assert!(s.is_success(), "{file}");
    let bill = if file["file"].is_object() {
        &file["file"]
    } else {
        &file
    };
    let values = json!({ "description": "Train", "amount": 800, "category": "travel", "date": "2026-12-01", "employee": ASHA,
        "status": "submitted", "bill": bill, "managerDecision": "approved", "managerBy": "Me" });
    let (s, v) = w
        .post(&w.asha, "/m/expense-claims", json!({ "values": values }))
        .await;
    assert_eq!(s, MADE, "{v}");
    assert!(
        v["values"]["managerDecision"].is_null(),
        "only a manager answers"
    );
    let id = v["id"].as_str().unwrap().to_owned();
    let made = "employee.expense-claims.created";
    w.hears_from(made, ASHA, &id, &[], v["values"].clone())
        .await;
    assert_eq!(w.says(MEERA, "Asha Rao claims an expense: Train").await, 1);

    let team = w.see(&w.meera, "/me/team/overview").await;
    assert_eq!(team["waiting"]["expenses"][0]["id"], json!(id));
    assert_eq!(w.see(&w.meera, "/me/home").await["approvals"], 1);
    let path = format!("/me/team/expenses/{id}/decision");
    let paper = format!("/me/team/expenses/{id}/bill");
    let yes = json!({ "decision": "approved", "note": "To the client" });
    for who in [&w.ravi, &w.asha] {
        assert_eq!(w.post(who, &path, yes.clone()).await.0, GONE);
        assert_eq!(w.call(who, Method::GET, &paper, None).await.0, GONE);
    }
    assert_eq!(w.call(&w.meera, Method::GET, &paper, None).await.0, OK);
    let no = json!({ "decision": "declined" });
    w.refused(&w.meera, &path, no, &["note"]).await;
    let (s, v) = w.post(&w.meera, &path, yes).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(
        v["claim"]["values"]["status"], "submitted",
        "Finance decides"
    );
    let told = "Your manager approved your expense claim: Train";
    assert_eq!(w.says(ASHA, told).await, 1);
    assert_eq!(w.see(&w.meera, "/me/home").await["approvals"], 0);

    // Another amount needs another answer.
    let r = w.only("expense-claims", "description", "Train").await;
    let mut values = r.values;
    values.insert("amount".into(), json!(900));
    values.insert("bill".into(), Value::Null);
    let body = json!({ "values": values, "version": r.version });
    let record = format!("/m/expense-claims/{id}");
    let (s, v) = w.call(&w.asha, Method::PUT, &record, Some(body)).await;
    assert_eq!(s, OK, "{v}");
    assert!(v["values"]["managerDecision"].is_null());
    assert_eq!(w.call(&w.meera, Method::GET, &paper, None).await.0, GONE);
    let back = format!("/me/expense-claims/{id}/withdraw");
    assert_eq!(w.post(&w.asha, &back, json!({})).await.0, OK);
    let no = json!({ "decision": "declined", "note": "Late" });
    assert_eq!(w.post(&w.meera, &path, no).await.0, CLASH);
    w.h.drop().await;
}

#[tokio::test]
async fn a_colleague_stands_in_for_a_manager_who_is_away() {
    let w = world().await;
    let day = w.day().await;
    let until = add_days(&day, 5);
    w.seed(
        "profiles",
        json!({ "name": "Kabir Shah", "email": "kabir@acme.com", "status": "active" }),
    )
    .await;
    w.h.send(portal_engine::testing::member_event(
        ORG,
        "kabir@acme.com",
        "member",
        &["employee"],
        1,
    ))
    .await;
    let kabir = sso("kabir@acme.com", false);
    let hand = |to: &str, from: &str, to_day: &str| json!({ "toEmail": to, "startDate": from, "endDate": to_day });
    let path = "/me/delegations";
    let good = hand("kabir@acme.com", &day, &until);
    let (s, _) = w.post(&w.asha, path, good.clone()).await;
    assert_eq!(s, WRONG, "nobody reports to her");
    let yesterday = add_days(&day, -1);
    w.refused(
        &w.meera,
        path,
        hand(MEERA, &yesterday, "x"),
        &["toEmail", "startDate", "endDate"],
    )
    .await;
    for (key, body) in [
        ("toEmail", hand("ghost@acme.com", &day, &until)),
        ("endDate", hand("kabir@acme.com", &until, &day)),
        (
            "endDate",
            hand("kabir@acme.com", &day, &add_days(&day, 400)),
        ),
    ] {
        w.refused(&w.meera, path, body, &[key]).await;
    }
    let (s, v) = w.post(&w.meera, path, good.clone()).await;
    assert_eq!(s, MADE, "{v}");
    let id = v["handOver"]["id"].as_str().unwrap().to_owned();
    assert_eq!(w.post(&w.meera, path, good).await.0, CLASH, "one at a time");
    assert_eq!(
        w.says("kabir@acme.com", "Meera Iyer handed over approvals")
            .await,
        1
    );

    // Kabir hears of the request and answers it; the reviews and goals stay Meera's.
    let request = asked(&w).await;
    assert_eq!(w.says("kabir@acme.com", "Asha Rao asks").await, 1);
    w.hears(
        "hr.goals.created",
        "g1",
        &[],
        json!({ "title": "Ship", "employee": ASHA, "status": "active" }),
    )
    .await;
    let seen = w.see(&kabir, "/me/team/overview").await;
    assert_eq!(seen["standsInFor"], json!([MEERA]));
    assert_eq!(seen["members"].as_array().unwrap().len(), 2);
    assert_eq!(seen["members"][0]["direct"], false);
    assert_eq!(seen["goals"], json!([]));
    let answer = format!("/me/team/requests/{request}/decision");
    let yes = json!({ "decision": "approved" });
    let (s, v) = w.post(&kabir, &answer, yes.clone()).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v["request"]["values"]["managerBy"], "Kabir Shah");

    let mine = w.see(&w.meera, path).await;
    assert_eq!(mine["items"][0]["state"], "running");
    assert_eq!(mine["reports"], 2);
    let end = format!("{path}/{id}/end");
    assert_eq!(w.post(&kabir, &end, json!({})).await.0, GONE);
    assert_eq!(w.post(&w.meera, &end, json!({})).await.0, OK);
    assert_eq!(w.post(&w.meera, &end, json!({})).await.0, WRONG);
    assert_eq!(w.post(&kabir, &answer, yes).await.0, GONE, "over");
    let mine = w.see(&w.meera, path).await;
    assert_eq!(mine["items"][0]["state"], "over");
    w.h.drop().await;
}

#[tokio::test]
async fn reminders_come_once_for_a_day_and_once_when_it_passed() {
    let w = world().await;
    w.boss().await;
    let day = w.day().await;
    let in_two = add_days(&day, 2);
    let late = add_days(&day, -2);
    let course = |title: &str, due: &str| json!({ "title": title, "employee": ASHA, "status": "assigned", "dueDate": due });
    w.seed("trainings", course("Soon", &in_two)).await;
    w.seed("trainings", course("Late", &late)).await;
    w.seed("trainings", course("Far", &add_days(&day, 30)))
        .await;
    w.seed("trainings", course("Forgotten", &add_days(&day, -90)))
        .await;
    let gone = json!({ "title": "Nobody's", "employee": "left@acme.com", "status": "assigned", "dueDate": in_two });
    w.seed("trainings", gone).await;
    w.seed(
        "reviews",
        json!({ "title": "Half year", "employee": RAVI, "status": "self-review", "dueDate": in_two }),
    )
    .await;
    w.seed("documents", json!({ "title": "Visa", "employee": ASHA, "area": "document", "expiresOn": add_days(&day, 20) }))
        .await;
    w.seed("checklists", list("joining", &day)).await;
    let mut p = w.only("profiles", "email", RAVI).await;
    p.values.insert("probationEndDate".into(), json!(in_two));
    let by = portal_engine::records::Actor::person("hr@events");
    let records = &w.h.records;
    let saved = records.update(ORG, "profiles", &p.id, &p.values, p.version, &by);
    saved.await.unwrap();
    for _ in 0..2 {
        remind(records, ORG).await.unwrap();
    }
    for (who, part, times) in [
        (ASHA, "Training: Soon", 1),
        (ASHA, "Training: Late", 1),
        (ASHA, "Training: Far", 0),
        (ASHA, "Training: Forgotten", 0),
        ("left@acme.com", "Training", 0),
        (RAVI, "Your part of the review: Half year", 1),
        (ASHA, "Visa ends on", 1),
        ("boss@acme.com", "Visa of Asha Rao ends on", 1),
        (ASHA, "Step of employee", 1),
        (MEERA, "Step of manager", 1),
        ("boss@acme.com", "Step of hr", 1),
        (MEERA, "Probation of Ravi Kumar", 1),
        ("boss@acme.com", "Probation of Ravi Kumar", 1),
        (RAVI, "Probation", 0),
    ] {
        assert_eq!(w.says(who, part).await, times, "{who}: {part}");
    }
    let n = w.only("notices", "subject", "Training: Soon").await;
    assert_eq!(n.values["status"], "none", "not for an email");
    w.h.drop().await;
}

#[tokio::test]
async fn the_tools_act_for_the_person_and_keep_private_words() {
    let w = world().await;
    let day = w.day().await;
    w.hears("hr.goals.created", "g1", &[], goal("active")).await;
    w.hears("hr.reviews.created", "r1", &[], review("self-review"))
        .await;
    w.hears(
        "hr.trainings.created",
        "t1",
        &[],
        json!({ "title": "Fire safety", "employee": ASHA, "status": "assigned" }),
    )
    .await;
    w.hears(
        "hr.documents.created",
        "d1",
        &[],
        json!({ "title": "Policy", "employee": ASHA, "area": "benefit", "reference": "P-77" }),
    )
    .await;
    w.hears("hr.checklists.created", "c1", &[], list("joining", &day))
        .await;
    w.ai_for_everyone().await;
    let mut asha = w.h.mcp_as(ORG, ASHA, true).await;
    let mut meera = w.h.mcp_as(ORG, MEERA, true).await;
    let why = "They asked me to";
    let mine = asha.call("list_my_goals", json!({})).await.unwrap();
    let id = |kind: &str| mine[kind][0]["id"].clone();
    let (goal, review, training) = (id("goals"), id("reviews"), id("trainings"));
    let step = asha.call("list_my_checklists", json!({})).await.unwrap()["items"][0]["id"].clone();
    for (tool, args) in [
        (
            "report_my_goal",
            json!({ "id": goal, "progress": 30, "reason": why }),
        ),
        (
            "report_my_training",
            json!({ "id": training, "status": "completed", "reason": why }),
        ),
        (
            "send_my_self_assessment",
            json!({ "id": review, "assessment": "Secret words of mine", "reason": why }),
        ),
        (
            "mark_my_attendance",
            json!({ "status": "present", "reason": why }),
        ),
        (
            "tick_my_step",
            json!({ "checklistId": step, "step": "s1", "done": true, "reason": why }),
        ),
        (
            "send_request",
            json!({ "title": "A badge", "kind": "admin", "reason": why }),
        ),
    ] {
        let out = asha.call(tool, args).await;
        let out = out.unwrap_or_else(|e| panic!("{tool}: {e}"));
        assert!(!out.to_string().contains("Secret words"), "{tool}");
    }
    let records = asha.call("list_my_records", json!({})).await.unwrap();
    assert!(!records.to_string().contains("P-77"), "{records}");
    for tool in ["list_announcements", "get_my_attendance"] {
        asha.call(tool, json!({})).await.unwrap();
    }
    let sent = asha.call("list_my_requests", json!({})).await.unwrap();
    let request = sent["requests"][0]["id"].clone();

    let team = meera.call("get_my_team", json!({})).await.unwrap();
    assert!(!team.to_string().contains("Secret words"));
    assert_eq!(team["waiting"]["requests"][0]["id"], request);
    let note = json!({ "id": goal, "note": "Keep going", "reason": why });
    meera.call("note_team_goal", note).await.unwrap();
    let verdict = json!({ "id": review, "rating": "meets", "assessment": "Solid work all year", "reason": why });
    let answer = json!({ "id": request, "decision": "approved", "reason": why });
    let hand = json!({ "toEmail": RAVI, "startDate": day, "endDate": day, "reason": why });
    for (tool, args) in [
        ("finish_team_review", verdict),
        ("decide_team_request", answer),
        ("hand_over_approvals", hand),
    ] {
        let asked = meera.call(tool, args.clone()).await;
        assert!(asked.is_err(), "{tool} asks first");
        let mut sure = args;
        sure["confirm"] = json!(true);
        let done = meera.call(tool, sure).await;
        done.unwrap_or_else(|e| panic!("{tool}: {e}"));
    }
    let hands = meera.call("list_my_hand_overs", json!({})).await.unwrap();
    let end = json!({ "id": hands["items"][0]["id"], "reason": why });
    meera.call("end_hand_over", end).await.unwrap();
    let back = json!({ "id": request, "reason": why, "confirm": true });
    asha.call("withdraw_my_request", back).await.unwrap();
    w.h.drop().await;
}
