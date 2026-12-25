//! The public forms end to end: the emails they queue, files in pieces, what is held back, the trap, the sum, one
//! application per person and job, and the unsubscribe link of the welcome email.

use crate::forms::SHOP_SIGNUP;
use crate::tests::{ADMIN, ORG, World, world};
use crate::tests_sites::tool;
use crate::uploads;
use axum::body::{Body, to_bytes};
use axum::http::{Method, StatusCode, header};
use portal_engine::events::Envelope;
use serde_json::{Map, Value, json};

const OK: StatusCode = StatusCode::OK;
const CREATED: StatusCode = StatusCode::CREATED;
const REFUSED: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const MISSING: StatusCode = StatusCode::NOT_FOUND;

impl World {
    /// A public POST from its own address, so one test does not meet the limits of another.
    async fn visitor(&self, ip: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let path = format!("/api/public/o/{ORG}{path}");
        self.h
            .call_with(Method::POST, &path, Some(body), None, &[("x-real-ip", ip)])
            .await
    }

    async fn list(&self, module: &str) -> Vec<Value> {
        let (st, b) = self
            .call(&self.admin, Method::GET, &format!("/m/{module}"), None)
            .await;
        assert_eq!(st, OK, "{b}");
        b["items"].as_array().unwrap().clone()
    }

    /// The emails of one kind, with their text (which the API never lists).
    async fn mails(&self, kind: &str) -> Vec<Value> {
        let mut filter = serde_json::Map::new();
        filter.insert("kind".into(), json!(kind));
        let all = self.h.records.all(ORG, "notices", &filter).await.unwrap();
        all.into_iter().map(|n| Value::from(n.values)).collect()
    }

    async fn settings(&self, values: Value) -> (StatusCode, Value) {
        let body = Some(json!({ "values": values }));
        self.call(&self.member, Method::PUT, "/forms/settings", body)
            .await
    }

    async fn job(&self) -> String {
        let values = json!({
            "title": "QA Tester", "slug": "qa-tester", "department": "Engineering", "summary": "Own quality.",
            "description": "Test things.", "employmentType": "full-time", "workMode": "remote", "location": "Pune",
            "published": true,
        });
        self.seed("jobs", values).await
    }

    /// Sends `bytes` the way a browser does; the upload's token.
    async fn upload(&self, name: &str, bytes: &[u8]) -> String {
        let new = json!({ "name": name, "size": bytes.len() });
        let (st, b) = self.visitor("203.0.113.9", "/files", new).await;
        assert_eq!(st, CREATED, "{b}");
        let token = b["upload"].as_str().unwrap().to_owned();
        let size = usize::try_from(b["partBytes"].as_u64().unwrap()).unwrap();
        for (n, piece) in bytes.chunks(size).enumerate() {
            let path = format!("/api/public/o/{ORG}/files/{token}/{n}");
            let body = Body::from(piece.to_vec());
            let bin = Some("application/octet-stream");
            let res = self.h.raw(Method::POST, &path, body, bin, None).await;
            assert_eq!(res.status(), OK);
        }
        token
    }
}

const PDF: &[u8] = b"%PDF-1.7 hello";

#[tokio::test]
async fn an_application_is_kept_once_and_everyone_hears_of_it() {
    let w = world().await;
    let hr = json!({ "name": "default", "hrEmail": "hr@acme.com", "hrName": "Meera", "requireResume": true });
    w.seed("career-settings", hr).await;
    w.job().await;
    let apply = "/jobs/qa-tester/apply";
    let mut asha = json!({ "name": "Asha  Rao", "email": "Asha@x.co", "coverNote": "I <3 tests",
        "experience": " 4  years", "noticePeriod": "One month", "expectedPay": "x".repeat(121) });
    let (st, b) = w
        .visitor("203.0.113.1", "/jobs/qa-tester/apply", asha.clone())
        .await;
    assert_eq!(st, REFUSED, "{b}");
    assert!(b["fields"]["expectedPay"].is_string());
    asha["expectedPay"] = json!("12 lakh a year");
    let (st, b) = w.visitor("203.0.113.1", apply, asha.clone()).await;
    assert_eq!(
        (st, b["error"].as_str()),
        (REFUSED, Some("A resume is required for this role."))
    );
    asha["resumeFile"] = json!(w.upload("cv.png", b"\x89PNG\r\n\x1a\nxx").await);
    let (st, b) = w.visitor("203.0.113.1", apply, asha.clone()).await;
    assert_eq!(st, REFUSED, "{b}");
    assert!(b["fields"]["resumeFile"].is_string());
    asha["resumeFile"] = json!(w.upload("cv.pdf", PDF).await);
    let (st, b) = w.visitor("203.0.113.1", apply, asha.clone()).await;
    assert_eq!(st, CREATED, "{b}");
    let id = b["id"].as_str().unwrap().to_owned();
    let kept = w.record("applications", &id).await;
    assert_eq!(kept["values"]["name"], "Asha Rao");
    assert_eq!(kept["values"]["resume"]["name"], "cv.pdf");
    let file = kept["values"]["resume"]["id"].as_str().unwrap();
    let link = kept["values"]["resumeFileUrl"].as_str().unwrap();
    assert!(
        link.ends_with(&format!("/api/o/{ORG}/files/{file}")),
        "{link}"
    );
    assert_eq!(kept["values"]["experience"], "4 years");
    assert_eq!(kept["values"]["expectedPay"], "12 lakh a year");

    let (st, b) = w.visitor("203.0.113.1", apply, asha.clone()).await;
    assert_eq!(
        (st, b["error"].as_str()),
        (
            StatusCode::CONFLICT,
            Some("You have already applied for this role.")
        )
    );

    let got = w.mails("applicant").await;
    assert_eq!(
        (got.len(), got[0]["email"].as_str()),
        (1, Some("asha@x.co"))
    );
    assert_eq!(got[0]["subject"], "We have your application for QA Tester");
    let told = w.mails("hr-alert").await;
    assert_eq!(
        (told[0]["email"].as_str(), told[0]["status"].as_str()),
        (Some("hr@acme.com"), Some("queued"))
    );
    let text = told[0]["message"].as_str().unwrap();
    assert!(text.contains("I &lt;3 tests") && text.contains("Hello Meera"));
    assert!(text.contains(&format!("/o/{ORG}/applications?application={id}")));

    // The applicant hears about a new status only when asked, in HR's words or the standard ones.
    let path = format!("/careers/applications/{id}/status");
    let set = |body: Value| w.call(&w.member, Method::POST, &path, Some(body));
    let (st, b) = set(json!({ "status": "shortlisted" })).await;
    assert_eq!(
        (st, b["values"]["status"].as_str()),
        (OK, Some("shortlisted"))
    );
    assert!(w.mails("application-status").await.is_empty());
    let version = b["version"].clone();
    let (st, _) = set(json!({ "status": "hired", "tell": true, "version": 1 })).await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (st, b) = set(json!({ "status": "hired", "tell": true, "version": version })).await;
    assert_eq!(st, OK, "{b}");
    let (st, _) = set(json!({ "status": "rejected", "tell": true, "message": "Not now." })).await;
    assert_eq!(st, OK);
    let (st, _) = set(json!({ "status": "gone", "tell": true })).await;
    assert_eq!(st, REFUSED);
    let long = "x".repeat(4001);
    let (st, _) = set(json!({ "status": "new", "tell": true, "message": long })).await;
    assert_eq!(st, REFUSED);
    let news = w.mails("application-status").await;
    assert_eq!(news.len(), 2);
    let all = format!("{}{}", news[0]["message"], news[1]["message"]);
    assert!(all.contains("you have been chosen for QA Tester") && all.contains("Not now."));

    // Both emails can be switched off.
    let off = json!({ "values": { "hrEmail": "hr@acme.com", "notifyHr": false, "confirmApplicants": false } });
    let (st, b) = w
        .call(&w.member, Method::PUT, "/careers/settings", Some(off))
        .await;
    assert_eq!(st, OK, "{b}");
    let lee = json!({ "name": "Lee", "email": "lee@x.co", "resumeUrl": "https://cv.example/lee" });
    assert_eq!(w.visitor("203.0.113.2", apply, lee).await.0, CREATED);
    assert_eq!(w.mails("applicant").await.len(), 1);
    assert_eq!(w.mails("hr-alert").await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_welcome_email_carries_its_own_way_out() {
    let w = world().await;
    let fan = json!({ "email": "Fan@x.co", "name": "Fan http://evil.example" });
    let (st, _) = w.visitor("203.0.113.3", "/newsletter", fan.clone()).await;
    assert_eq!(st, OK);
    w.visitor("203.0.113.3", "/newsletter", fan.clone()).await;
    let mails = w.mails("welcome").await;
    assert_eq!(mails.len(), 1, "a second sign-up sends nothing");
    assert_eq!(mails[0]["category"], "marketing");
    let text = mails[0]["message"].as_str().unwrap();
    assert!(text.contains(">Hello<") && !text.contains("evil"), "{text}");
    let at = text.find("/api/public/").unwrap();
    let link: String = text[at..].chars().take_while(|c| *c != '"').collect();

    let h = &w.h;
    let read = |method: Method, path: String| async move {
        let res = h.raw(method, &path, Body::empty(), None, None).await;
        let st = res.status();
        let b = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (st, String::from_utf8(b.to_vec()).unwrap())
    };
    let (st, html) = read(Method::GET, link.clone()).await;
    assert_eq!(st, OK);
    assert!(html.contains("Stop sending our newsletter to fan@x.co?") && html.contains("<form"));
    let status = || async { w.list("subscribers").await[0]["values"]["status"].clone() };
    assert_eq!(
        status().await,
        "subscribed",
        "opening the link changes nothing"
    );
    let (st, html) = read(Method::POST, link.clone()).await;
    assert_eq!(st, OK);
    assert!(html.contains("You are unsubscribed."));
    assert_eq!(status().await, "unsubscribed");
    let (_, html) = read(Method::GET, link.clone()).await;
    assert!(!html.contains("<form"));
    for method in [Method::GET, Method::POST] {
        let (st, _) = read(method, format!("{link}x")).await;
        assert_eq!(st, MISSING);
    }

    // Signing up again the same day subscribes, without filling the inbox.
    w.visitor("203.0.113.3", "/newsletter", fan).await;
    assert_eq!(status().await, "subscribed");
    assert_eq!(w.mails("welcome").await.len(), 1);
    w.settings(json!({ "welcome": false })).await;
    let other = json!({ "email": "other@x.co" });
    w.visitor("203.0.113.3", "/newsletter", other).await;
    assert_eq!(w.mails("welcome").await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_message_is_answered_the_team_is_told_and_robots_are_not_kept() {
    let w = world().await;
    let (st, b) = w
        .call(&w.member, Method::GET, "/forms/settings", None)
        .await;
    assert_eq!(
        (st, b["settings"]["autoReply"].as_bool()),
        (OK, Some(false))
    );
    assert!(b["version"].is_null());
    let (st, b) = w.settings(json!({ "alertEmails": ["nope"] })).await;
    assert_eq!(st, REFUSED);
    assert!(b["fields"]["alertEmails"].is_string());
    let on = json!({ "alertEmails": ["Team@acme.com"], "autoReply": true, "replyText": "Dear {name},\n\nsoon." });
    let (st, b) = w.settings(on).await;
    assert_eq!((st, b["version"].as_i64()), (OK, Some(1)), "{b}");
    let stale = json!({ "values": { "autoReply": false }, "version": 9 });
    let (st, _) = w
        .call(&w.member, Method::PUT, "/forms/settings", Some(stale))
        .await;
    assert_eq!(st, StatusCode::CONFLICT);

    let hi =
        json!({ "name": "Lee", "email": "lee@x.co", "subject": "Price", "message": "How much?" });
    let (st, b) = w.visitor("203.0.113.4", "/contact", hi.clone()).await;
    assert_eq!(st, CREATED, "{b}");
    let answer = &w.mails("auto-reply").await[0];
    assert_eq!(answer["email"], "lee@x.co");
    assert!(answer["message"].as_str().unwrap().contains("Dear Lee,"));
    let alert = &w.mails("form-alert").await[0];
    assert_eq!(alert["email"], "team@acme.com");
    assert!(alert["message"].as_str().unwrap().contains("How much?"));

    let mut robot = hi.clone();
    robot["website"] = json!("http://spam.example");
    let (st, b) = w.visitor("203.0.113.5", "/contact", robot).await;
    assert_eq!((st, b["ok"].as_bool()), (CREATED, Some(true)));
    let bot = json!({ "email": "bot@x.co", "website": "x" });
    w.visitor("203.0.113.5", "/newsletter", bot).await;
    let bot = json!({ "name": "Bot", "email": "bot@x.co", "website": "x" });
    let (st, _) = w.visitor("203.0.113.5", "/jobs/none/apply", bot).await;
    assert_eq!(st, CREATED);
    assert_eq!(w.list("submissions").await.len(), 1);
    assert!(w.list("subscribers").await.is_empty());

    let links = "http://a.example ".repeat(6);
    for (field, value) in [
        ("message", json!(links)),
        ("email", json!("nope")),
        ("name", json!(" ")),
        ("files", json!(["a", "b", "c", "d", "e", "f"])),
    ] {
        let mut bad = hi.clone();
        bad[field] = value;
        let ip = format!("203.0.113.1{}", field.len());
        let (st, b) = w.visitor(&ip, "/contact", bad).await;
        assert_eq!(st, REFUSED, "{b}");
        assert!(b["fields"][field].is_string(), "{b}");
    }

    // The small sum: one try for each.
    let (_, b) = w.public(Method::GET, "/challenge", None).await;
    assert_eq!(
        (b["ask"].as_bool(), b["files"].as_bool()),
        (Some(false), Some(true))
    );
    w.settings(json!({ "askQuestion": true })).await;
    let (_, b) = w.public(Method::GET, "/challenge", None).await;
    let sum: i64 = b["question"]
        .as_str()
        .unwrap()
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse::<i64>().ok())
        .sum();
    let mut asked = hi.clone();
    let (st, b2) = w.visitor("203.0.113.6", "/contact", asked.clone()).await;
    assert_eq!(st, REFUSED);
    assert!(b2["fields"]["answer"].is_string());
    asked["challenge"] = b["challenge"].clone();
    asked["answer"] = json!(format!(" {sum} "));
    let (st, b) = w.visitor("203.0.113.6", "/contact", asked.clone()).await;
    assert_eq!(st, CREATED, "{b}");
    let (st, _) = w.visitor("203.0.113.6", "/contact", asked).await;
    assert_eq!(st, REFUSED, "a sum is used once");
    w.h.drop().await;
}

#[tokio::test]
async fn files_come_in_pieces_and_strange_ones_are_held_back() {
    let w = world().await;
    let mut big = b"%PDF-1.7 ".to_vec();
    big.resize(uploads::PART_BYTES * 2 + 7, b'x');
    let exe = b"MZ not a document";
    let files = [
        w.upload("plan.pdf", &big).await,
        w.upload("run.exe", exe).await,
    ];
    let msg = json!({ "name": "Lee", "email": "lee@x.co", "message": "See files", "files": files });
    let (st, b) = w.visitor("203.0.113.7", "/contact", msg.clone()).await;
    assert_eq!(
        (st, b["held"][0].as_str()),
        (CREATED, Some("run.exe")),
        "{b}"
    );
    let id = b["id"].as_str().unwrap().to_owned();
    let s = w.record("submissions", &id).await;
    let kept = s["values"]["attachments"].as_array().unwrap().clone();
    assert_eq!(
        (kept.len(), kept[0]["size"].as_u64()),
        (1, Some(big.len() as u64))
    );
    let (st, _) = w.visitor("203.0.113.7", "/contact", msg).await;
    assert_eq!(st, MISSING, "an upload is used once");

    let (st, b) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/submissions/{id}/held"),
            None,
        )
        .await;
    assert_eq!((st, b["canOpen"].as_bool()), (OK, Some(false)));
    let file = &b["files"][0];
    assert_eq!(
        (file["name"].as_str(), file["size"].as_u64()),
        (Some("run.exe"), Some(17))
    );
    let path = format!("/held/{}?submission={id}", file["id"].as_str().unwrap());
    let (st, _) = w.call(&w.member, Method::GET, &path, None).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let url = format!("/api/o/{ORG}{path}");
    let res =
        w.h.raw(Method::GET, &url, Body::empty(), None, Some(&w.admin))
            .await;
    assert_eq!(res.status(), OK);
    assert_eq!(
        res.headers()[header::CONTENT_TYPE],
        "application/octet-stream"
    );
    let how = res.headers()[header::CONTENT_DISPOSITION].to_str().unwrap();
    assert!(how.starts_with("attachment"), "{how}");
    assert_eq!(&to_bytes(res.into_body(), 99).await.unwrap()[..], exe);
    let (st, _) = w.call(&w.admin, Method::DELETE, &path, None).await;
    assert_eq!(st, OK);
    let (st, _) = w.call(&w.admin, Method::DELETE, &path, None).await;
    assert_eq!(st, MISSING);

    // Held files end by themselves.
    let sent = uploads::Sent {
        name: "a.zip".into(),
        bytes: b"PK".to_vec(),
    };
    let records = &w.h.records;
    uploads::hold(records, ORG, &id, &sent, "Not known")
        .await
        .unwrap();
    uploads::sweep(records).await.unwrap();
    let left = uploads::held_of(records, ORG, &id).await.unwrap();
    assert_eq!(left["files"].as_array().unwrap().len(), 1);
    uploads::drop_before(records, i64::MAX / 2).await.unwrap();
    let left = uploads::held_of(records, ORG, &id).await.unwrap();
    assert!(left["files"].as_array().unwrap().is_empty());

    for size in [0, uploads::MAX_BYTES + 1] {
        let new = json!({ "name": "a.pdf", "size": size });
        let (st, _) = w.visitor("203.0.113.8", "/files", new).await;
        assert_eq!(st, REFUSED);
    }
    let new = json!({ "name": "a.pdf", "size": 50 });
    let (_, b) = w.visitor("203.0.113.8", "/files", new).await;
    let half = b["upload"].as_str().unwrap().to_owned();
    // Nothing, a piece past its end, or more than the size it was announced with.
    for (n, bytes, answer) in [
        ("-1", 10, REFUSED),
        ("99", 10, REFUSED),
        ("1", 10, REFUSED),
        ("0", 0, REFUSED),
        ("0", 51, REFUSED),
        ("0", 10, OK),
    ] {
        let path = format!("/api/public/o/{ORG}/files/{half}/{n}");
        let body = Body::from(vec![b'x'; bytes]);
        let res = w.h.raw(Method::POST, &path, body, None, None).await;
        assert_eq!(res.status(), answer, "{n} {bytes}");
    }
    let msg = json!({ "name": "Lee", "email": "lee@x.co", "files": [half] });
    let (st, b) = w.visitor("203.0.113.8", "/contact", msg.clone()).await;
    assert_eq!(st, REFUSED, "{b}");
    w.settings(json!({ "allowFiles": false })).await;
    let (st, b) = w.visitor("203.0.113.8", "/contact", msg).await;
    assert_eq!(st, REFUSED);
    assert!(b["fields"]["files"].is_string());
    w.h.drop().await;
}

#[tokio::test]
async fn a_job_has_a_picture_numbers_and_an_address_and_can_go() {
    let w = world().await;
    let id = w.job().await;
    let values = w.record("jobs", &id).await["values"].clone();
    let path = format!("/careers/jobs/{id}");
    let put = |body: Value| w.call(&w.member, Method::PUT, &path, Some(body));
    let (st, b) = put(json!({ "values": values, "imageUrl": "javascript:x" })).await;
    assert_eq!(st, REFUSED);
    assert!(b["fields"]["imageUrl"].is_string());
    let url = "https://acme.com/team.png";
    let (st, b) = put(json!({ "values": values, "imageUrl": url })).await;
    assert_eq!((st, b["imageUrl"].as_str()), (OK, Some(url)), "{b}");
    let (_, b) = put(json!({ "values": values })).await;
    assert_eq!(b["imageUrl"], url, "a save without it keeps the picture");
    let (st, _) = put(json!({ "values": values, "version": 1 })).await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (_, b) = w.public(Method::GET, "/jobs/qa-tester", None).await;
    assert_eq!(b["imageUrl"], url);
    let (_, b) = w.public(Method::GET, "/jobs", None).await;
    assert_eq!(b["items"][0]["imageUrl"], url);

    let (_, b) = w.call(&w.member, Method::GET, "/careers/jobs", None).await;
    assert!(b["careersUrl"].is_null());
    let site = json!({ "name": "Acme", "key": "acme", "active": true, "domains": ["acme.com"],
        "collections": ["careers"], "careersPath": "/work" });
    w.seed("sites", site).await;
    let (_, b) = w.call(&w.member, Method::GET, "/careers/jobs", None).await;
    assert_eq!(b["careersUrl"], "https://acme.com/work");
    assert_eq!(b["rows"][0]["imageUrl"], url);

    for first in [true, false] {
        let seen = json!({ "first": first });
        w.visitor("203.0.113.1", "/jobs/qa-tester/view", seen).await;
    }
    for email in ["a@x.co", "b@x.co"] {
        let a = json!({ "name": "Asha", "email": email });
        let (st, b) = w.visitor("203.0.113.1", "/jobs/qa-tester/apply", a).await;
        assert_eq!(st, CREATED, "{b}");
    }
    let other = json!({ "name": "Mo", "email": "A@x.co", "role": "Other" });
    w.seed("applications", other).await;
    let (st, b) = w
        .call(&w.member, Method::GET, &format!("{path}/stats"), None)
        .await;
    assert_eq!(st, OK, "{b}");
    assert_eq!(b["views"].as_f64(), Some(2.0));
    assert_eq!(b["uniqueViews"].as_f64(), Some(1.0));
    assert_eq!(b["byStatus"]["new"], 2);
    let days = b["days"].as_array().unwrap();
    assert_eq!(days.len(), 30);
    assert_eq!(
        (
            days[29]["views"].as_i64(),
            days[29]["applications"].as_i64()
        ),
        (Some(2), Some(2))
    );
    let totals = "/careers/applications/totals";
    let (_, b) = w.call(&w.member, Method::GET, totals, None).await;
    assert_eq!(
        (b["applications"].as_i64(), b["applicants"].as_i64()),
        (Some(3), Some(2))
    );
    let one = format!("{totals}?job={id}");
    let (_, b) = w.call(&w.member, Method::GET, &one, None).await;
    assert_eq!(b["applications"], 2);

    let (_, b) = put(json!({ "values": values, "imageUrl": "" })).await;
    assert!(b["imageUrl"].is_null());
    let stale = format!("{path}?version=1");
    let (st, _) = w.call(&w.member, Method::DELETE, &stale, None).await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (st, _) = w.call(&w.member, Method::DELETE, &path, None).await;
    assert_eq!(st, OK);
    let (st, _) = w.call(&w.member, Method::DELETE, &path, None).await;
    assert_eq!(st, MISSING);
    let (st, _) = w.public(Method::GET, "/jobs/qa-tester", None).await;
    assert_eq!(st, MISSING);
    assert_eq!(w.list("applications").await.len(), 3);
    w.h.drop().await;
}

#[tokio::test]
async fn the_tools_change_statuses_and_form_settings() {
    let w = world().await;
    let values = json!({ "name": "Asha", "email": "a@x.co", "role": "QA Tester", "status": "new" });
    let id = w.seed("applications", values).await;
    let s = json!({ "name": "Ana", "email": "ana@x.com", "formType": "contact", "status": "new" });
    let submission = w.seed("submissions", s).await;
    let mut c = w.h.mcp_as(ORG, ADMIN, true).await;
    let write = |mut v: Value| {
        v["reason"] = json!("test");
        v["confirm"] = json!(true);
        v
    };
    let told = write(json!({ "application": id, "status": "hired", "tellApplicant": true }));
    let out = tool(&mut c, "set_application_status", told).await;
    assert_eq!(out["values"]["status"], "hired");
    assert_eq!(w.mails("application-status").await.len(), 1);
    let set = write(json!({ "autoReply": true, "alertEmails": ["t@acme.com"] }));
    tool(&mut c, "save_form_settings", set).await;
    let out = tool(&mut c, "get_form_settings", json!({})).await;
    assert_eq!(out["settings"]["alertEmails"][0], "t@acme.com");
    let held = json!({ "submission": submission });
    let out = tool(&mut c, "list_held_files", held).await;
    assert!(out["files"].is_array());
    let job = write(
        json!({ "values": { "title": "Cook", "department": "Kitchen", "summary": "Cook.", "description": "Cook well.",
        "employmentType": "full-time", "workMode": "on-site", "location": "Pune" } }),
    );
    let made = tool(&mut c, "save_job", job).await;
    assert_eq!(made["job"]["values"]["slug"], "cook");
    let job = made["job"]["id"].clone();
    let change = write(json!({ "job": job, "values": { "location": "Goa" } }));
    let saved = tool(&mut c, "save_job", change).await;
    assert_eq!(saved["job"]["values"]["location"], "Goa");
    assert_eq!(saved["job"]["values"]["title"], "Cook");
    let out = tool(&mut c, "job_stats", json!({ "job": job })).await;
    assert_eq!(out["applications"], 0);
    let out = tool(&mut c, "application_totals", json!({})).await;
    assert_eq!(out["byStatus"]["hired"], 1);
    tool(&mut c, "delete_job", write(json!({ "job": job }))).await;
    w.h.drop().await;
}

#[tokio::test]
async fn the_team_answers_deletes_and_subscribes_through_its_own_routes() {
    let w = world().await;
    let sent = json!({ "name": "Ana", "email": "ana@x.com", "formType": "contact", "status": "new", "message": "Hi" });
    let s = w.seed("submissions", sent).await;
    let sub = format!("/submissions/{s}");
    let send = |method: Method, path: String, body: Value| {
        let w = &w;
        async move { w.call(&w.member, method, &path, Some(body)).await }
    };

    // The generic records API does not write what the forms made.
    let values = json!({ "values": { "status": "spam" }, "version": 1 });
    let (st, _) = send(Method::PUT, format!("/m{sub}"), values).await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    let given = json!({ "values": { "status": "resolved", "note": "Called", "message": "Changed" }, "version": 1 });
    let (st, b) = send(Method::PUT, sub.clone(), given.clone()).await;
    assert_eq!(st, OK, "{b}");
    assert_eq!(b["values"]["status"], "resolved");
    assert_eq!(b["values"]["message"], "Hi", "what the visitor wrote stays");
    let (st, b) = send(Method::PUT, sub.clone(), given).await;
    assert_eq!(st, StatusCode::CONFLICT, "{b}");
    let stranger = json!({ "values": { "assignee": "who@else.com" } });
    let (st, b) = send(Method::PUT, sub.clone(), stranger).await;
    assert_eq!(st, REFUSED);
    assert!(b["fields"]["assignee"].is_string(), "{b}");
    let (st, _) = send(Method::DELETE, format!("{sub}?version=1"), json!({})).await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (st, _) = send(Method::DELETE, format!("{sub}?version=2"), json!({})).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _) = send(Method::DELETE, sub, json!({})).await;
    assert_eq!(st, MISSING);

    let a = json!({ "name": "Asha", "email": "a@x.co", "role": "QA Tester", "status": "new" });
    let a = w.seed("applications", a).await;
    let path = format!("/careers/applications/{a}");
    let (st, _) = send(Method::DELETE, format!("{path}?version=1"), json!({})).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _) = send(Method::DELETE, path, json!({})).await;
    assert_eq!(st, MISSING);

    let new = json!({ "email": "Fan@X.co", "name": " Fan  Club " });
    let (st, fan) = send(Method::POST, "/subscribers".into(), new.clone()).await;
    assert_eq!(st, CREATED, "{fan}");
    let v = &fan["values"];
    assert_eq!(
        json!([v["email"], v["name"], v["signupSource"], v["status"]]),
        json!(["fan@x.co", "Fan Club", "admin", "subscribed"])
    );
    let (st, b) = send(Method::POST, "/subscribers".into(), new).await;
    assert!(st.is_client_error(), "an address is there once: {b}");
    let path = format!("/subscribers/{}/status", fan["id"].as_str().unwrap());
    let off = json!({ "subscribed": false, "version": 1 });
    let (st, b) = send(Method::POST, path.clone(), off.clone()).await;
    assert_eq!(st, OK, "{b}");
    assert!(b["values"]["unsubscribedAt"].is_string(), "{b}");
    let (st, _) = send(Method::POST, path.clone(), off).await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (_, b) = send(Method::POST, path, json!({ "subscribed": true })).await;
    assert_eq!(b["values"]["status"], "subscribed");
    assert!(b["values"]["unsubscribedAt"].is_null());
    w.h.drop().await;
}

#[tokio::test]
async fn the_tools_answer_and_clear_what_people_sent() {
    let w = world().await;
    let s = json!({ "name": "Ana", "email": "ana@x.com", "formType": "contact", "status": "new", "note": "Old" });
    let s = w.seed("submissions", s).await;
    let a = json!({ "name": "Asha", "email": "a@x.co", "role": "QA Tester", "status": "new" });
    let a = w.seed("applications", a).await;
    let mut c = w.h.mcp_as(ORG, ADMIN, true).await;
    let write = |mut v: Value| {
        v["reason"] = json!("test");
        v["confirm"] = json!(true);
        v
    };
    let answer = json!({ "submission": s, "status": "archived", "note": "", "reason": "test" });
    let out = tool(&mut c, "answer_submission", answer).await;
    assert_eq!(out["values"]["status"], "archived");
    assert!(out["values"]["note"].is_null(), "{out}");
    tool(
        &mut c,
        "delete_submission",
        write(json!({ "submission": s })),
    )
    .await;
    tool(
        &mut c,
        "delete_application",
        write(json!({ "application": a })),
    )
    .await;
    assert!(w.list("submissions").await.is_empty());
    assert!(w.list("applications").await.is_empty());
    let fan = json!({ "email": "fan@x.co", "reason": "test" });
    let fan = tool(&mut c, "add_subscriber", fan).await;
    let off = json!({ "subscriber": fan["id"], "subscribed": false, "reason": "test" });
    let off = tool(&mut c, "set_subscribed", off).await;
    assert_eq!(off["values"]["status"], "unsubscribed");
    w.h.drop().await;
}

#[tokio::test]
async fn a_sign_up_in_the_shop_joins_the_newsletter_once() {
    let w = world().await;
    let tell = |email: &str| {
        let data = json!({ "id": email, "title": "", "changed": [], "source": null, "values": { "email": email } });
        w.h.send(Envelope::new(
            SHOP_SIGNUP,
            "ecomm",
            ORG,
            "shop@ecomm",
            0,
            data,
        ))
    };
    for email in ["fan@x.co", "fan@x.co", "no address"] {
        tell(email).await;
    }
    let everyone = Map::new();
    let all = w.h.records.all(ORG, "subscribers", &everyone);
    let all = all.await.unwrap();
    assert_eq!(all.len(), 1);
    let v = &all[0].values;
    assert_eq!(
        (&v["email"], &v["signupSource"], &v["status"]),
        (&json!("fan@x.co"), &json!("shop"), &json!("subscribed"))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_visitor_hears_the_answer_and_the_date() {
    let w = world().await;
    let msg = json!({ "name": "Asha", "email": "asha@x.co", "subject": "A cake", "message": "For Sunday?" });
    let (st, b) = w.visitor("203.0.113.40", "/contact", msg).await;
    assert_eq!(st, CREATED, "{b}");
    let list = w.list("submissions").await;
    let id = list[0]["id"].as_str().unwrap().to_owned();
    let path = format!("/submissions/{id}/reply");
    let reply = |body: Value| w.call(&w.member, Method::POST, &path, Some(body));
    let (st, b) = reply(json!({ "text": " " })).await;
    assert_eq!(st, REFUSED);
    assert!(b["fields"]["text"].is_string());

    let first = json!({ "text": "Yes, gladly.\n\nWe bring it.", "date": "2099-01-04", "time": "10:30", "version": 1 });
    let (st, b) = reply(first.clone()).await;
    assert_eq!(st, OK, "{b}");
    let v = &b["values"];
    assert_eq!(v["status"], "in-progress");
    assert_eq!(v["answerDate"], "2099-01-04");
    assert_eq!(v["answeredBy"], crate::tests::MEMBER);
    // A second click sends nothing.
    assert_eq!(reply(first).await.0, StatusCode::CONFLICT);
    let sent = w.mails("visitor-answer").await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["email"], "asha@x.co");
    assert_eq!(sent[0]["subject"], "Re: A cake");
    let text = sent[0]["message"].as_str().unwrap();
    for part in ["Yes, gladly.", "4 Jan 2099", "10:30", "For Sunday?"] {
        assert!(text.contains(part), "{part}: {text}");
    }

    // Another day, then only words: the date is gone and nothing is left to do.
    let sure =
        json!({ "submission": id, "date": "2099-01-05", "reason": "Moved", "confirm": true });
    let mut meera = w.h.mcp_as(ORG, ADMIN, true).await;
    let r = tool(&mut meera, "reply_to_submission", sure).await;
    assert_eq!(r["values"]["answer"], Value::Null);
    let (_, b) = reply(json!({ "text": "Done." })).await;
    assert_eq!(b["values"]["status"], "resolved");
    assert_eq!(b["values"]["answerDate"], Value::Null);
    let sent = w.mails("visitor-answer").await;
    assert_eq!(sent.len(), 3);
    let moved = |m: &&Value| m["message"].as_str().unwrap().contains("has changed");
    assert_eq!(sent.iter().filter(moved).count(), 1);

    let spam = json!({ "values": { "status": "spam" } });
    w.call(
        &w.member,
        Method::PUT,
        &format!("/submissions/{id}"),
        Some(spam),
    )
    .await;
    assert_eq!(reply(json!({ "text": "Hi" })).await.0, REFUSED);
    let (st, _) = w
        .call(
            &w.member,
            Method::POST,
            "/submissions/none/reply",
            Some(json!({ "text": "Hi" })),
        )
        .await;
    assert_eq!(st, MISSING);
    let nobody = json!({ "name": "Lee", "email": "lee@x.co", "formType": "contact" });
    let id = w.seed("submissions", nobody).await;
    let day = json!({ "date": "2099-01-04" });
    let (st, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/submissions/{id}/reply"),
            Some(day),
        )
        .await;
    assert_eq!(st, OK);
    let sent = w.mails("visitor-answer").await;
    let last = sent.iter().find(|m| m["email"] == "lee@x.co").unwrap();
    assert_eq!(last["subject"], "About your request");
    w.h.drop().await;
}
