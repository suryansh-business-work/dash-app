//! Goals, trainings, reviews, documents, candidates and attendance on the HR desk (see `tests.rs`).

use crate::store::today;
use crate::tests::{ORG, World, transit, world};
use axum::body::{Body, to_bytes};
use axum::http::{Method, StatusCode};
use mongodb::bson::DateTime;
use portal_engine::calendar::add_days;
use portal_engine::events::Envelope;
use portal_engine::records::Actor;
use serde_json::{Map, Value, json};

const OK: StatusCode = StatusCode::OK;
const MADE: StatusCode = StatusCode::CREATED;
const WRONG: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

/// `values` with `more` on top.
fn with(mut values: Value, more: &Value) -> Value {
    let extra = more.as_object().unwrap().clone();
    values.as_object_mut().unwrap().extend(extra);
    values
}

fn empty(v: &Map<String, Value>, key: &str) -> bool {
    v.get(key).is_none_or(Value::is_null)
}

impl World {
    /// A record made on the module's own page.
    pub async fn make(&self, who: &str, module: &str, values: Value) -> (StatusCode, Value) {
        let path = format!("/api/o/{ORG}/m/{module}");
        let body = Some(json!({ "values": values }));
        self.h.call(Method::POST, &path, body, Some(who)).await
    }

    pub async fn made(&self, module: &str, values: Value) -> String {
        let (s, v) = self.make(&self.hr, module, values).await;
        assert_eq!(s, MADE, "{v}");
        v["id"].as_str().unwrap().to_owned()
    }

    /// Every case is refused with a message on its field.
    async fn refused(&self, module: &str, cases: Vec<(&str, Value)>) {
        for (key, values) in cases {
            let (s, bad) = self.make(&self.hr, module, values).await;
            assert_eq!(s, WRONG, "{key}: {bad}");
            assert!(bad["fields"][key].is_string(), "{key}: {bad}");
        }
    }

    async fn marks(&self) -> Vec<Map<String, Value>> {
        let all = self.h.records.all(ORG, "attendance", &Map::new()).await;
        all.unwrap().into_iter().map(|m| m.values).collect()
    }

    /// The same event twice, as a queue may deliver it.
    async fn twice(&self, kind: &str, values: Value) {
        let source = kind.split('.').next().unwrap();
        let changed: Vec<&String> = values.as_object().unwrap().keys().collect();
        let data = json!({ "id": "x1", "title": "Mark", "values": values, "changed": changed });
        for _ in 0..2 {
            let ev = Envelope::new(kind, source, ORG, "asha@acme.com", 0, data.clone());
            self.h.send(ev).await;
        }
    }
}

#[tokio::test]
async fn goals_add_up_to_a_hundred_and_only_hr_writes_them() {
    let w = world().await;
    w.hire("Asha Rao", "asha@acme.com", false).await;
    let goal = |weight: i64, more: Value| {
        with(
            json!({ "title": "Ship", "employee": "Asha@Acme.com", "weight": weight, "status": "active" }),
            &more,
        )
    };
    let first = w.made("goals", goal(70, json!({}))).await;
    assert_eq!(w.values("goals", &first).await["employee"], "asha@acme.com");
    let (s, bad) = w.make(&w.hr, "goals", goal(40, json!({}))).await;
    assert_eq!(s, WRONG);
    let why = bad["fields"]["weight"].as_str().unwrap();
    assert!(why.ends_with("30 is left"), "{why}");
    // A draft does not count yet; the goal itself is not counted twice.
    let second = w
        .made("goals", goal(40, json!({ "status": "draft" })))
        .await;
    let active = json!({ "status": "active" });
    let (s, _) = w.change("goals", &second, active.clone()).await;
    assert_eq!(s, WRONG);
    let (s, v) = w.change("goals", &first, json!({ "weight": 60 })).await;
    assert_eq!(s, OK, "{v}");
    let (s, v) = w.change("goals", &second, active).await;
    assert_eq!(s, OK, "{v}");
    let backwards = json!({ "startDate": "2026-02-01", "dueDate": "2026-01-01" });
    let cases = vec![
        ("progress", goal(0, json!({ "progress": 101 }))),
        ("weight", goal(0, json!({ "weight": -1 }))),
        ("employee", goal(0, json!({ "employee": "ghost@acme.com" }))),
        ("dueDate", goal(0, backwards)),
    ];
    w.refused("goals", cases).await;
    let mine = json!({ "title": "Mine", "employee": "asha@acme.com", "status": "draft" });
    let (s, _) = w.make(&w.member, "goals", mine).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.h.drop().await;
}

#[tokio::test]
async fn a_target_holds_several_goals_and_takes_the_report_on_each() {
    let w = world().await;
    let target = |goals: &str| json!({ "title": "December", "employee": "asha@acme.com", "month": "2026-12", "status": "assigned", "goals": goals });
    let many = "x: 1\n".repeat(2);
    let long: String = (0..21).map(|n| format!("g{n}: 1\n")).collect();
    let cases = ["Calls", "Calls: many", ": 5", "Calls: 0", &many, &long];
    let cases = cases.iter().map(|g| ("goals", target(g))).collect();
    w.refused("targets", cases).await;
    let id = w
        .made("targets", target("New customers: 10\n\nCalls: 200.5 calls"))
        .await;
    let (s, v) = w
        .change("targets", &id, json!({ "month": "2026-11" }))
        .await;
    assert_eq!(s, OK, "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn trainings_keep_their_days_and_documents_their_order() {
    let w = world().await;
    w.hire("Asha Rao", "asha@acme.com", false).await;
    let day = today(&w.h.records, ORG).await;
    let course = json!({ "title": "Fire safety", "employee": "asha@acme.com", "status": "assigned", "completedOn": "2020-01-01" });
    let id = w.made("trainings", course).await;
    let v = w.values("trainings", &id).await;
    assert_eq!(v["assignedOn"], json!(day));
    assert!(empty(&v, "completedOn"), "not done yet");
    w.change("trainings", &id, json!({ "status": "completed" }))
        .await;
    assert_eq!(w.values("trainings", &id).await["completedOn"], json!(day));
    let (s, bad) = w
        .change("trainings", &id, json!({ "dueDate": "2020-01-01" }))
        .await;
    assert_eq!(s, WRONG);
    assert!(bad["fields"]["dueDate"].is_string());

    let doc = |area: &str, more: Value| {
        with(
            json!({ "title": "Laptop", "employee": "asha@acme.com", "area": area, "shared": true }),
            &more,
        )
    };
    let laptop = w.made("documents", doc("equipment", json!({}))).await;
    assert_eq!(
        w.values("documents", &laptop).await["issuedOn"],
        json!(day),
        "handed over today"
    );
    let early = json!({ "issuedOn": day, "returnedOn": "2020-01-01" });
    let ended = json!({ "issuedOn": day, "expiresOn": "2020-01-01" });
    let cases = vec![
        (
            "returnedOn",
            doc("benefit", json!({ "issuedOn": day, "returnedOn": day })),
        ),
        ("returnedOn", doc("equipment", early)),
        ("expiresOn", doc("document", ended)),
    ];
    w.refused("documents", cases).await;
    w.h.drop().await;
}

#[tokio::test]
async fn nobody_rates_their_own_review_or_a_candidate_outside_the_scale() {
    let w = world().await;
    w.hire("Hari Rao", "hr@acme.com", false).await;
    let review = json!({ "employee": "Hari Rao", "employeeEmail": "HR@acme.com", "cycle": "2026", "status": "manager-review" });
    let id = w.made("reviews", review).await;
    let (s, v) = w.change("reviews", &id, json!({ "score": 9 })).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    let other =
        json!({ "employee": "Someone", "cycle": "2026", "status": "not-started", "score": 11 });
    w.refused("reviews", vec![("score", other)]).await;
    let (s, v) = w
        .change("reviews", &id, json!({ "dueDate": "2026-12-31" }))
        .await;
    assert_eq!(s, OK, "{v}");
    let cv = json!({ "name": "Ravi", "role": "Engineer", "stage": "applied", "rating": 6 });
    w.refused("candidates", vec![("rating", cv)]).await;
    w.h.drop().await;
}

#[tokio::test]
async fn a_candidate_keeps_a_history_and_is_hired_once() {
    let w = world().await;
    let cv = json!({ "name": "Ravi Kumar", "role": "Engineer", "stage": "applied", "stageLog": "[\"made up\"]" });
    let id = w.made("candidates", cv).await;
    let step =
        json!({ "stage": "interview", "stageNote": "Strong portfolio", "employeeRecord": null });
    let (s, v) = w.change("candidates", &id, step).await;
    assert_eq!(s, OK, "{v}");
    let v = w.values("candidates", &id).await;
    assert!(empty(&v, "stageNote") && empty(&v, "employeeRecord"));
    let log: Vec<Value> = serde_json::from_str(v["stageLog"].as_str().unwrap()).unwrap();
    assert_eq!(log.len(), 2, "{log:?}");
    let moved = log.iter().find(|e| e["to"] == "interview").unwrap();
    assert_eq!(moved["from"], "applied");
    assert_eq!(moved["note"], "Strong portfolio");
    assert_eq!(moved["by"], "hr@acme.com");

    let hire = json!({ "name": "Ravi Kumar", "email": "ravi@acme.com", "jobTitle": "Engineer", "employmentType": "full-time",
        "joinDate": "2026-01-05", "candidateId": id });
    let (s, made) = w.post("/hire", hire.clone()).await;
    assert_eq!(s, MADE, "{made}");
    let v = w.values("candidates", &id).await;
    assert_eq!(v["stage"], "hired");
    assert_eq!(v["employeeRecord"], made["employee"]["id"]);
    let again = with(hire, &json!({ "email": "ravi2@acme.com" }));
    let (s, v) = w.post("/hire", again.clone()).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["error"], "This candidate is already hired");
    let nobody = with(again, &json!({ "candidateId": "nope" }));
    let (s, _) = w.post("/hire", nobody).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn a_day_has_one_mark_and_hr_has_the_last_word() {
    let w = world().await;
    w.hire("Asha Rao", "asha@acme.com", false).await;
    let day = today(&w.h.records, ORG).await;
    // The time tracker saw her work: present, with the first time.
    let seen = |at: &str| json!({ "employeeEmail": "asha@acme.com", "day": day, "at": format!("{day}T{at}:00Z") });
    w.twice("tracker.attendance.created", seen("09:00")).await;
    w.twice("tracker.attendance.updated", seen("08:00")).await;
    let m = w.marks().await;
    assert_eq!(m.len(), 1, "{m:?}");
    assert_eq!(m[0]["status"], "present");
    assert_eq!(m[0]["markedFrom"], "tracker");
    assert!(m[0]["firstIn"].as_str().unwrap().contains("T08:00"));
    // Her own mark on the Employee portal says more; the copy of a mark (without markedAt) says nothing.
    let mine = |status: &str| json!({ "employee": "asha@acme.com", "day": day, "status": status, "markedAt": "2026-01-01T00:00:00Z" });
    w.twice("employee.attendance.created", mine("remote")).await;
    let copy = json!({ "employee": "asha@acme.com", "day": day, "status": "absent" });
    w.twice("employee.attendance.updated", copy).await;
    assert_eq!(w.marks().await[0]["status"], "remote");
    let people = json!(["asha@acme.com", "ghost@acme.com"]);
    let body =
        json!({ "employees": people, "day": day, "status": "half-day", "note": "Left at noon" });
    let (s, v) = w.post("/attendance", body).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(v, json!({ "marked": 1, "unknown": ["ghost@acme.com"] }));
    w.twice("employee.attendance.updated", mine("present"))
        .await;
    // Nobody on record, no day: nothing happens.
    let ghost = json!({ "employee": "ghost@acme.com", "day": day });
    w.twice("tracker.attendance.created", ghost).await;
    let dayless = json!({ "employee": "asha@acme.com" });
    w.twice("tracker.attendance.created", dayless).await;
    let m = w.marks().await;
    assert_eq!(m.len(), 1);
    assert_eq!(m[0]["status"], "half-day");
    assert_eq!(m[0]["markedFrom"], "hr");

    let sheet = w.get("/attendance").await;
    let mark = &sheet["rows"][0]["marks"][day.as_str()];
    assert_eq!(mark["status"], "half-day", "{sheet}");
    let (s, _) = w
        .call(&w.hr, Method::GET, "/attendance?month=2026-13", None)
        .await;
    assert_eq!(s, WRONG);
    let (s, _) = w.call(&w.member, Method::GET, "/attendance", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let tomorrow = add_days(&day, 1);
    let wrong = json!({ "employees": [], "day": tomorrow, "status": "flying" });
    let (s, bad) = w.post("/attendance", wrong).await;
    assert_eq!(s, WRONG);
    for key in ["employees", "day", "status"] {
        assert!(bad["fields"][key].is_string(), "{bad}");
    }
    // The module's own page keeps the same rules.
    let on = |d: &str| json!({ "employee": "asha@acme.com", "day": d, "status": "present", "markedFrom": "tracker" });
    w.refused("attendance", vec![("day", on(&tomorrow))]).await;
    let id = w.made("attendance", on(&add_days(&day, -1))).await;
    let v = w.values("attendance", &id).await;
    assert_eq!(v["markedFrom"], "hr");
    assert_eq!(v["employeeName"], "Asha Rao");
    w.h.drop().await;
}

#[tokio::test]
async fn a_document_opens_with_a_fresh_grant_for_its_own_person() {
    let w = world().await;
    w.hire("Asha Rao", "asha@acme.com", false).await;
    let pdf = b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n";
    let path = format!("/api/o/{ORG}/files");
    let (s, file) = w.h.upload(&path, "contract.pdf", pdf, Some(&w.hr)).await;
    assert_eq!(s, MADE, "{file}");
    let paper = |more: Value| {
        with(
            json!({ "title": "Contract", "employee": "asha@acme.com", "area": "document", "shared": true, "file": file }),
            &more,
        )
    };
    let id = w.made("documents", paper(json!({}))).await;
    let hidden = w.made("documents", paper(json!({ "shared": false }))).await;
    let bare = w.made("documents", paper(json!({ "file": null }))).await;
    let now = DateTime::now().timestamp_millis() / 1000;
    let open = async |id: &str, email: &str, until: i64| {
        let text = json!({ "org": ORG, "id": id, "email": email, "until": until }).to_string();
        let grant = transit().seal_text(&text, crate::papers::PLACE).unwrap();
        let path = format!("/api/papers/{grant}");
        let res = w.h.raw(Method::GET, &path, Body::empty(), None, None).await;
        let status = res.status();
        (status, to_bytes(res.into_body(), 1 << 20).await.unwrap())
    };
    let (s, bytes) = open(&id, "asha@acme.com", now + 60).await;
    assert_eq!((s, bytes.as_ref()), (OK, pdf.as_slice()));
    for (why, id, email, until) in [
        ("too late", &id, "asha@acme.com", now - 1),
        ("someone else's", &id, "ravi@acme.com", now + 60),
        ("not shared", &hidden, "asha@acme.com", now + 60),
        ("no file", &bare, "asha@acme.com", now + 60),
    ] {
        let (s, _) = open(id, email, until).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{why}");
    }
    let (s, _) = w.h.get("/api/papers/made-up").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn the_desk_shows_days_to_celebrate_and_open_people_work() {
    let w = world().await;
    let day = today(&w.h.records, ORG).await;
    // A leap day may not exist in the other years.
    let date = Some(add_days(&day, 10))
        .filter(|d| !d.ends_with("02-29"))
        .unwrap_or_else(|| add_days(&day, 9));
    let back = |years: i64| {
        let y: i64 = date[..4].parse().unwrap();
        format!("{}{}", y - years, &date[4..])
    };
    let asha = w.hire("Asha Rao", "asha@acme.com", false).await;
    let ravi = w.hire("Ravi Kumar", "ravi@acme.com", false).await;
    let by = Actor::person("hr@acme.com");
    for (id, patch) in [
        (
            &asha,
            json!({ "dateOfBirth": back(30), "joinDate": back(2) }),
        ),
        (&ravi, json!({ "joinDate": date })),
    ] {
        let records = &w.h.records;
        let rec = records.get(ORG, "employees", id).await.unwrap().unwrap();
        let v = with(json!(rec.values), &patch);
        let v = v.as_object().unwrap();
        let saved = records.update(ORG, "employees", id, v, rec.version, &by);
        saved.await.unwrap();
    }
    let late = json!({ "title": "Late", "employee": "asha@acme.com", "status": "assigned",
        "assignedOn": add_days(&day, -9), "dueDate": add_days(&day, -1) });
    w.made("trainings", late).await;
    let review = json!({ "employee": "Asha Rao", "cycle": "This year", "status": "not-started" });
    w.made("reviews", review).await;
    let visa = json!({ "title": "Visa", "employee": "asha@acme.com", "area": "document", "expiresOn": add_days(&day, 5) });
    w.made("documents", visa).await;
    let here = json!({ "employees": ["asha@acme.com"], "day": day, "status": "remote" });
    w.post("/attendance", here).await;
    let o = w.get("/overview").await;
    let names = |key: &str| -> Vec<(Value, Value)> {
        let rows = o[key].as_array().unwrap();
        rows.iter()
            .map(|r| (r["name"].clone(), r["years"].clone()))
            .collect()
    };
    assert_eq!(names("birthdays"), [(json!("Asha Rao"), json!(30))]);
    // Ravi's first day is no anniversary.
    assert_eq!(names("anniversaries"), [(json!("Asha Rao"), json!(2))]);
    let work = &o["work"];
    assert_eq!(work["trainingsLate"], 1);
    assert_eq!(work["reviewsOpen"], 1);
    assert_eq!(work["reviewsLate"], 0);
    assert_eq!(work["ending"][0]["title"], "Visa");
    let marks = work["attendance"]["marks"].as_array().unwrap();
    let remote = marks.iter().find(|m| m["value"] == "remote").unwrap();
    assert_eq!(remote["count"], 1);
    assert_eq!(work["attendance"]["unmarked"], 1, "{work}");

    let mut mcp = w.h.mcp_as(ORG, "hr@acme.com", true).await;
    let o = mcp.call("get_hr_overview", json!({})).await.unwrap();
    assert!(
        o.get("birthdays").is_none(),
        "dates of birth stay on the page"
    );
    assert_eq!(o["work"]["trainingsLate"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn what_an_applicant_wrote_on_the_website_is_on_the_candidate() {
    let w = world().await;
    let values = json!({ "name": "Asha", "email": "asha@x.co", "role": "Tester", "resumeUrl": "", "coverNote": "I like tests",
        "resumeFileUrl": "https://website.test/api/o/acme/files/f1", "portfolioUrl": "https://asha.test",
        "experience": "4 years", "noticePeriod": "One month", "expectedPay": "12 lakh a year" });
    let data =
        json!({ "id": "a1", "title": "Asha", "source": null, "changed": [], "values": values });
    w.h.send(Envelope::new(
        "website.applications.created",
        "website",
        ORG,
        "asha@x.co",
        0,
        data,
    ))
    .await;
    let all =
        w.h.records
            .all(ORG, "candidates", &Map::new())
            .await
            .unwrap();
    let got = &all[0].values;
    for key in [
        "coverNote",
        "resumeFileUrl",
        "portfolioUrl",
        "experience",
        "noticePeriod",
        "expectedPay",
    ] {
        assert_eq!(got[key], values[key], "{key}");
    }
    assert_eq!(got["stage"], "applied");
    w.h.drop().await;
}
