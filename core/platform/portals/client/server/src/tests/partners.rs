//! People outside the organization: applying with a proven address, being decided on, and the partner's own side, where
//! another partner, another organization, a member and an owner see nothing.

use super::DEFINITION;
use crate::Client;
use crate::partners::{codes, hear, letters, now};
use axum::body::Body;
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0000000000000000";

pub struct Site {
    pub h: Harness,
}

pub fn admin_says(kind: &str, org: &str, values: Value) -> Envelope {
    if kind.ends_with(".snapshot") {
        return Envelope::new(
            kind,
            "admin",
            "",
            "",
            0,
            json!({ "org": org, "values": values }),
        );
    }
    Envelope::new(
        kind,
        "admin",
        org,
        "olga@acme.com",
        0,
        json!({ "id": "x", "values": values }),
    )
}

pub fn form() -> Value {
    json!({
        "open": true, "area": true, "word": "Supplier", "words": "Suppliers", "title": "Supply Acme", "intro": "Hello",
        "consent": "You may keep my details.", "kinds": [{ "value": "supplier", "label": "Supplier" }, { "value": "agency", "label": "Agency" }],
        "questions": [{ "key": "years", "label": "Years in business", "type": "number", "required": true }],
        "filesHint": "Your brochure", "papers": [{ "key": "tax", "label": "Tax paper", "required": true }], "reapplyDays": 30,
    })
}

impl Site {
    pub async fn new() -> Self {
        let h = Harness::with_ext(DEFINITION, true, true, Some(Arc::new(Client::new()))).await;
        for org in ["acme", "globex"] {
            h.send(org_event(
                org,
                1,
                if org == "acme" { "Acme" } else { "Globex" },
            ))
            .await;
            h.send(admin_says("admin.partner-forms.snapshot", org, form()))
                .await;
        }
        h.send(member_event(
            "acme",
            "olga@acme.com",
            "owner",
            &["client"],
            1,
        ))
        .await;
        h.send(member_event(
            "acme",
            "max@acme.com",
            "member",
            &["client"],
            1,
        ))
        .await;
        Self { h }
    }

    pub async fn partner(&self, org: &str, id: &str, active: bool, emails: &[&str]) {
        let v = json!({ "partner": id, "name": format!("{id} Ltd"), "kinds": ["supplier"], "active": active, "emails": emails });
        self.h
            .send(admin_says("admin.partner-accounts.snapshot", org, v))
            .await;
    }

    pub async fn apply(
        &self,
        method: Method,
        path: &str,
        key: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let headers = [(codes::KEY, key)];
        self.h
            .call_with(method, &format!("/api/apply/{path}"), body, None, &headers)
            .await
    }

    pub async fn post(&self, path: &str, key: &str, body: Value) -> (StatusCode, Value) {
        self.apply(Method::POST, path, key, Some(body)).await
    }

    /// The code in the newest email.
    async fn code(&self) -> String {
        let mail = self.h.told(letters::MAILS).await.pop().expect("a mail");
        assert_eq!(
            (&mail["kind"], &mail["secret"]),
            (&json!("code"), &json!(true))
        );
        let subject = mail["subject"].as_str().unwrap();
        subject.chars().filter(char::is_ascii_digit).collect()
    }

    /// A key for `email`, proven with its code.
    pub async fn key(&self, org: &str, email: &str) -> String {
        let (s, v) = self
            .post(&format!("{org}/code"), "", json!({ "email": email }))
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let code = self.code().await;
        let typed = json!({ "ticket": v["ticket"], "code": code });
        let (s, v) = self.post(&format!("{org}/key"), "", typed).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["key"].as_str().unwrap().to_owned()
    }

    pub async fn mine(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let cookie = sso(who, false);
        self.h
            .call(method, &format!("/api/partner{path}"), body, Some(&cookie))
            .await
    }

    pub async fn bytes(
        &self,
        path: &str,
        key: &str,
        who: &str,
        bytes: Vec<u8>,
    ) -> (StatusCode, Value) {
        let net = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}{path}", net.local_addr().unwrap());
        let served = tokio::spawn(axum::serve(net, self.h.app.clone()).into_future());
        let mut req = reqwest::Client::new()
            .post(at)
            .header("x-portal-request", "1")
            .body(bytes);
        if who.is_empty() {
            req = req.header(codes::KEY, key);
        } else {
            req = req.header("cookie", format!("dashapp_sso={}", sso(who, false)));
        }
        let res = req.send().await.unwrap();
        let (status, all) = (res.status(), res.bytes().await.unwrap());
        served.abort();
        (status, serde_json::from_slice(&all).unwrap_or(Value::Null))
    }
}

pub fn application() -> Value {
    json!({ "kind": "supplier", "name": "Gita Rao", "company": "Rao Foods", "phone": "+91 98", "answers": { "years": "4" }, "files": [], "consent": true })
}

#[tokio::test]
async fn the_page_says_what_the_organization_asks_and_nothing_about_others() {
    let w = Site::new().await;
    let (s, v) = w.h.get("/api/apply/acme").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (&v["org"], &v["word"], &v["questions"][0]["key"]),
        (&json!("Acme"), &json!("Supplier"), &json!("years"))
    );
    assert_eq!(w.h.get("/api/apply/nobody").await.0, StatusCode::NOT_FOUND);
    let mut closed = form();
    closed["open"] = json!(false);
    w.h.send(admin_says("admin.partner-forms.snapshot", "acme", closed))
        .await;
    let (_, v) = w.h.get("/api/apply/acme").await;
    assert_eq!((&v["open"], v.get("questions")), (&json!(false), None));
    let key = w.key("acme", "gita@rao.test").await;
    let (s, v) = w.post("acme/mine", &key, application()).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["error"].as_str().unwrap().contains("closed"));
    w.h.drop().await;
}

#[tokio::test]
async fn a_code_is_hashed_tried_five_times_and_never_tells_who_is_known() {
    let w = Site::new().await;
    let (s, v) = w.post("acme/code", "", json!({ "email": "nope" })).await;
    assert_eq!(
        (s, v["fields"]["email"].is_string()),
        (StatusCode::UNPROCESSABLE_ENTITY, true)
    );
    let (_, new) = w
        .post("acme/code", "", json!({ "email": "Gita@Rao.test" }))
        .await;
    let code = w.code().await;
    assert_eq!(code.len(), 6);
    let row =
        w.h.records
            .db
            .collection::<Document>(codes::CODES)
            .find_one(doc! {})
            .await
            .unwrap()
            .unwrap();
    assert!(
        !row.to_string().contains(&code)
            && !row.to_string().contains(new["ticket"].as_str().unwrap())
    );
    let wrong = if code == "000000" { "111111" } else { "000000" };
    for _ in 0..5 {
        let (s, v) = w
            .post(
                "acme/key",
                "",
                json!({ "ticket": new["ticket"], "code": wrong }),
            )
            .await;
        assert_eq!(
            (s, &v["fields"]["code"]),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                &json!("This is not the code we sent.")
            )
        );
    }
    let (s, v) = w
        .post(
            "acme/key",
            "",
            json!({ "ticket": new["ticket"], "code": code }),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the right code after five wrong ones: {v}"
    );

    // A code of one organization opens nothing in another, and works once.
    let (_, t) = w
        .post("acme/code", "", json!({ "email": "gita@rao.test" }))
        .await;
    let typed = json!({ "ticket": t["ticket"], "code": w.code().await });
    assert_eq!(
        w.post("globex/key", "", typed.clone()).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (_, v) = w.post("acme/key", "", typed.clone()).await;
    let key = v["key"].as_str().unwrap().to_owned();
    assert_eq!(
        w.post("acme/key", "", typed).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        w.apply(Method::GET, "globex/mine", &key, None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.apply(Method::GET, "acme/mine", "made-up", None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.apply(Method::GET, "acme/mine", &key, None).await.0,
        StatusCode::OK
    );

    // The same answer for an address somebody applied with; a robot gets one too, but no mail goes out.
    assert_eq!(
        w.post("acme/mine", &key, application()).await.0,
        StatusCode::OK
    );
    let (s, known) = w
        .post("acme/code", "", json!({ "email": "gita@rao.test" }))
        .await;
    assert_eq!(
        (s, known.as_object().unwrap().len()),
        (StatusCode::OK, new.as_object().unwrap().len())
    );
    let before = w.h.told(letters::MAILS).await.len();
    let (s, _) = w
        .post(
            "acme/code",
            "",
            json!({ "email": "bot@x.test", "website": "http://x" }),
        )
        .await;
    assert_eq!(
        (s, w.h.told(letters::MAILS).await.len()),
        (StatusCode::OK, before)
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_address_gets_five_codes_an_hour_and_a_caller_six_a_minute() {
    let w = Site::new().await;
    let codes = w.h.records.db.collection::<Document>(codes::CODES);
    for n in 0..5 {
        let row = doc! { "_id": format!("c{n}"), "orgId": "acme", "email": "gita@rao.test", "at": DateTime::from_millis(now()), "until": DateTime::from_millis(now() + 60_000) };
        codes.insert_one(row).await.unwrap();
    }
    let (s, _) = w
        .post("acme/code", "", json!({ "email": "gita@rao.test" }))
        .await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    let from = [("x-real-ip", "9.9.9.9")];
    let mut last = StatusCode::OK;
    for n in 0..7 {
        let body = json!({ "email": format!("p{n}@x.test") });
        last =
            w.h.call_with(
                Method::POST,
                "/api/apply/acme/code",
                Some(body),
                None,
                &from,
            )
            .await
            .0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    w.h.drop().await;
}

#[tokio::test]
async fn an_application_is_checked_sent_once_answered_and_decided() {
    let w = Site::new().await;
    let key = w.key("acme", "gita@rao.test").await;
    for (change, field) in [
        (json!({ "name": " " }), "name"),
        (json!({ "kind": "host" }), "kind"),
        (json!({ "answers": {} }), "answers.years"),
        (json!({ "consent": false }), "consent"),
        (json!({ "files": ["nothing"] }), "files"),
    ] {
        let mut body = application();
        body.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let (s, v) = w.post("acme/mine", &key, body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    assert_eq!(
        w.post("acme/mine/withdraw", &key, json!({})).await.0,
        StatusCode::NOT_FOUND
    );

    // A file in two pieces; somebody else cannot add it to theirs.
    let mut big = PNG.to_vec();
    big.resize(200_000, 7);
    let (first, rest) = big.split_at(150_000);
    let at = |q: &str| format!("/api/apply/acme/files?{q}");
    let (_, v) = w
        .bytes(&at("name=a.png&size=200000"), &key, "", first.to_vec())
        .await;
    assert_eq!(v["next"], 150_000);
    let more = format!("upload={}&at=150000", v["upload"].as_str().unwrap());
    let other = w.key("acme", "eve@x.test").await;
    assert_eq!(
        w.bytes(&at(&more), &other, "", rest.to_vec()).await.0,
        StatusCode::NOT_FOUND
    );
    let (s, file) = w.bytes(&at(&more), &key, "", rest.to_vec()).await;
    assert_eq!(
        (s, &file["size"], &file["mime"]),
        (StatusCode::OK, &json!(200_000), &json!("image/png"))
    );
    for (q, bytes) in [
        ("name=a.png&size=0", b"x".to_vec()),
        ("name=a.png&size=99999999", b"x".to_vec()),
        ("name=a.sh&size=2", b"ls".to_vec()),
    ] {
        assert_eq!(
            w.bytes(&at(q), &key, "", bytes).await.0,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{q}"
        );
    }
    assert_eq!(
        w.bytes(&at("name=a.png&size=1"), &key, "", b"xx".to_vec())
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        w.bytes(&at("name=a.png&size=9"), "", "", b"xx".to_vec())
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let mut body = application();
    body["files"] = json!([file["id"]]);
    assert_eq!(
        w.post("acme/mine", &other, body.clone()).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let (s, made) = w.post("acme/mine", &key, body.clone()).await;
    assert_eq!(s, StatusCode::OK, "{made}");
    assert_eq!(
        (&made["number"], &made["title"], &made["status"]),
        (&json!("P-0001"), &json!("Rao Foods"), &json!("open"))
    );
    assert_eq!(
        made["answers"],
        json!([{ "label": "Years in business", "value": "4" }])
    );
    assert_eq!(
        w.post("acme/mine", &key, body).await.0,
        StatusCode::UNPROCESSABLE_ENTITY,
        "once"
    );
    let told = w.h.told("client.partner-cases.created").await;
    assert_eq!(
        (told.len(), &told[0]["email"]),
        (1, &json!("gita@rao.test"))
    );
    // Nobody else sees it, also not a member of the organization or a file by its id.
    let (_, v) = w.apply(Method::GET, "acme/mine", &other, None).await;
    assert_eq!((v["case"].is_null(), v["blocked"].is_null()), (true, true));
    let max = sso("max@acme.com", false);
    let file_at = format!("/api/o/acme/files/{}", file["id"].as_str().unwrap());
    assert_eq!(
        w.h.call(Method::GET, &file_at, None, Some(&max)).await.0,
        StatusCode::NOT_FOUND
    );
    let eve = sso("eve@x.test", false);
    assert_eq!(
        w.h.call(Method::GET, &file_at, None, Some(&eve)).await.0,
        StatusCode::FORBIDDEN
    );
    let olga = sso("olga@acme.com", false);
    assert_eq!(
        w.h.raw(Method::GET, &file_at, Body::empty(), None, Some(&olga))
            .await
            .status(),
        StatusCode::OK,
        "a reviewer"
    );

    let case = made["id"].as_str().unwrap();
    let says = |v: Value| admin_says("admin.partner-answers.created", "acme", v);
    w.h.send(says(json!({ "case": case, "status": "in-review" })))
        .await;
    w.h.send(says(json!({ "case": case, "status": "waiting", "text": "How many people?", "by": "olga@acme.com" }))).await;
    let mails = w.h.told(letters::MAILS).await;
    assert!(
        mails.last().unwrap()["body"]
            .as_str()
            .unwrap()
            .contains("How many people?")
    );
    assert_eq!(
        mails.iter().filter(|m| m["kind"] == "answer").count(),
        1,
        "taking it up tells nobody"
    );
    let (_, v) = w.apply(Method::GET, "acme/mine", &key, None).await;
    assert_eq!(
        (&v["case"]["status"], &v["case"]["thread"][0]["by"]),
        (&json!("waiting"), &json!(""))
    );
    assert!(
        !v.to_string().contains("olga@"),
        "who in the team wrote is not said"
    );
    assert_eq!(
        w.post("acme/mine/reply", &key, json!({ "text": " " }))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (_, v) = w
        .post("acme/mine/reply", &key, json!({ "text": "Twelve" }))
        .await;
    assert_eq!(
        (&v["status"], &v["thread"][1]["text"]),
        (&json!("in-review"), &json!("Twelve"))
    );
    // The same id in another organization is nothing.
    w.h.send(admin_says(
        "admin.partner-answers.created",
        "globex",
        json!({ "case": case, "status": "approved" }),
    ))
    .await;
    w.h.send(says(
        json!({ "case": case, "status": "declined", "text": "Not now" }),
    ))
    .await;
    let (_, v) = w.apply(Method::GET, "acme/mine", &key, None).await;
    assert_eq!(v["case"]["status"], "declined");
    assert!(
        v["blocked"]
            .as_str()
            .unwrap()
            .starts_with("You can apply again from")
    );
    assert_eq!(
        w.post("acme/mine/reply", &key, json!({ "text": "Why?" }))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        w.post("acme/mine/withdraw", &key, json!({})).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let mut soon = form();
    soon["reapplyDays"] = json!(0);
    w.h.send(admin_says("admin.partner-forms.snapshot", "acme", soon))
        .await;
    assert_eq!(
        w.post("acme/mine", &key, application()).await.0,
        StatusCode::OK,
        "again after a no"
    );
    let (_, v) = w.post("acme/mine/withdraw", &key, json!({})).await;
    assert_eq!(v["status"], "withdrawn");
    w.h.drop().await;
}

#[tokio::test]
async fn a_partner_sees_its_own_side_and_nobody_elses() {
    let w = Site::new().await;
    w.partner("acme", "rao", true, &["Gita@rao.test", "ravi@rao.test"])
        .await;
    w.partner("acme", "zed", true, &["zoe@zed.test"]).await;
    w.partner("acme", "old", false, &["old@old.test"]).await;
    w.partner("globex", "rao", true, &["gil@globex.test"]).await;
    let (_, v) = w.mine("gita@rao.test", Method::GET, "", None).await;
    assert_eq!(
        v["partners"],
        json!([{ "org": "acme", "orgName": "Acme", "partner": "rao", "name": "rao Ltd" }])
    );
    let (_, v) = w.mine("old@old.test", Method::GET, "", None).await;
    assert_eq!(v["partners"], json!([]));
    let (s, v) = w.h.get("/api/partner").await;
    assert_eq!(
        (s, v["login"].is_string()),
        (StatusCode::UNAUTHORIZED, true)
    );

    let pdf = b"%PDF-1.7 tax".to_vec();
    let files = "/api/partner/acme/rao/files?name=tax.pdf&size=12";
    let (s, file) = w.bytes(files, "", "gita@rao.test", pdf.clone()).await;
    assert_eq!(s, StatusCode::OK, "{file}");
    let paper = json!({ "kind": "document", "about": "tax", "files": [file["id"]] });
    let (s, v) = w
        .mine(
            "ravi@rao.test",
            Method::POST,
            "/acme/rao/cases",
            Some(paper.clone()),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a file is of who sent it: {v}"
    );
    let (s, case) = w
        .mine(
            "gita@rao.test",
            Method::POST,
            "/acme/rao/cases",
            Some(paper.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{case}");
    let (s, _) = w
        .mine(
            "gita@rao.test",
            Method::POST,
            "/acme/rao/cases",
            Some(paper),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "one at a time");
    let at = format!("/acme/rao/cases/{}", case["id"].as_str().unwrap());
    let file_at = format!("{at}/files/{}", file["id"].as_str().unwrap());
    let get = |who: &str, path: String| {
        let cookie = sso(who, false);
        let h = &w.h;
        async move {
            h.raw(
                Method::GET,
                &format!("/api/partner{path}"),
                Body::empty(),
                None,
                Some(&cookie),
            )
            .await
            .status()
        }
    };
    assert_eq!(
        get("ravi@rao.test", file_at.clone()).await,
        StatusCode::OK,
        "a colleague"
    );
    assert_eq!(
        get("ravi@rao.test", format!("{at}/files/other")).await,
        StatusCode::NOT_FOUND
    );

    // Another partner, the same partner id in another organization, a former partner, a member and an owner of the
    // organization, and the platform team: nothing, on every route.
    let paths = [
        "",
        "/cases",
        "/reading",
        "/money",
        "/statement?from=2026-01-01&to=2026-12-31",
    ];
    for who in [
        "zoe@zed.test",
        "gil@globex.test",
        "old@old.test",
        "max@acme.com",
        "olga@acme.com",
        "gita@rao.test",
    ] {
        let target = if who == "gita@rao.test" {
            "/globex/rao"
        } else {
            "/acme/rao"
        };
        for path in paths {
            assert_eq!(
                get(who, format!("{target}{path}")).await,
                StatusCode::NOT_FOUND,
                "{who} {path}"
            );
        }
        for path in [&at, &file_at] {
            let path = path.replace("/acme/rao", target);
            assert_eq!(get(who, path).await, StatusCode::NOT_FOUND, "{who}");
        }
        for (path, body) in [
            (
                target.to_owned() + "/cases",
                json!({ "kind": "support", "title": "x", "text": "y" }),
            ),
            (at.replace("/acme/rao", target), json!({ "text": "x" })),
            (at.replace("/acme/rao", target) + "/withdraw", json!({})),
        ] {
            assert_eq!(
                w.mine(who, Method::POST, &path, Some(body)).await.0,
                StatusCode::NOT_FOUND,
                "{who} {path}"
            );
        }
        let files = files.replace("/acme/rao", target);
        assert_eq!(
            w.bytes(&files, "", who, pdf.clone()).await.0,
            StatusCode::NOT_FOUND,
            "{who}"
        );
    }
    // A partner cannot reach another's request through its own address, and is no member of the organization.
    assert_eq!(
        get("zoe@zed.test", at.replace("/rao/", "/zed/")).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get("zoe@zed.test", file_at.replace("/rao/", "/zed/")).await,
        StatusCode::NOT_FOUND
    );
    let gita = sso("gita@rao.test", false);
    for path in [
        "client/nav",
        "m/partner-cases",
        "staff",
        "client/screens/dashboard",
    ] {
        assert_eq!(
            w.h.call(
                Method::GET,
                &format!("/api/o/acme/{path}"),
                None,
                Some(&gita)
            )
            .await
            .0,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }

    // Approved, the paper counts; a partner that ends is out at once.
    let yes = json!({ "case": case["id"], "status": "approved", "text": "Thanks" });
    w.h.send(admin_says("admin.partner-answers.created", "acme", yes))
        .await;
    let (_, v) = w
        .mine("gita@rao.test", Method::GET, "/acme/rao", None)
        .await;
    assert_eq!(
        (&v["papers"][0]["status"], &v["recent"][0]["status"]),
        (&json!("approved"), &json!("approved"))
    );
    w.partner("acme", "rao", false, &[]).await;
    assert_eq!(
        w.mine("gita@rao.test", Method::GET, "/acme/rao", None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_partner_asks_for_help_and_for_more_and_takes_back() {
    let w = Site::new().await;
    w.partner("acme", "rao", true, &["gita@rao.test"]).await;
    let post =
        |path: &'static str, body: Value| w.mine("gita@rao.test", Method::POST, path, Some(body));
    for (body, field) in [
        (json!({ "kind": "support", "text": "y" }), "title"),
        (json!({ "kind": "support", "title": "x" }), "text"),
        (json!({ "kind": "service", "about": "supplier" }), "about"),
        (json!({ "kind": "service", "about": "host" }), "about"),
        (json!({ "kind": "document", "about": "tax" }), "files"),
        (json!({ "kind": "document", "about": "other" }), "about"),
        (json!({ "kind": "application" }), "kind"),
    ] {
        let (s, v) = post("/acme/rao/cases", body).await;
        assert_eq!(
            (s, v["fields"][field].is_string()),
            (StatusCode::UNPROCESSABLE_ENTITY, true),
            "{field}: {v}"
        );
    }
    let (_, help) = post(
        "/acme/rao/cases",
        json!({ "kind": "support", "title": "Late payment", "text": "When?" }),
    )
    .await;
    let (_, more) = post(
        "/acme/rao/cases",
        json!({ "kind": "service", "about": "agency", "text": "" }),
    )
    .await;
    assert_eq!(
        (&help["thread"][0]["text"], &more["title"]),
        (&json!("When?"), &json!("Agency"))
    );
    let (_, v) = w
        .mine(
            "gita@rao.test",
            Method::GET,
            "/acme/rao/cases?kind=service",
            None,
        )
        .await;
    assert_eq!(v["items"].as_array().unwrap().len(), 1);
    let at = format!("/acme/rao/cases/{}", help["id"].as_str().unwrap());
    w.h.send(admin_says(
        "admin.partner-answers.created",
        "acme",
        json!({ "case": help["id"], "status": "closed", "text": "Friday" }),
    ))
    .await;
    let (_, v) = w.mine("gita@rao.test", Method::GET, &at, None).await;
    assert_eq!(v["status"], "closed");
    assert_eq!(
        w.mine(
            "gita@rao.test",
            Method::POST,
            &format!("{at}/withdraw"),
            Some(json!({}))
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (_, v) = w
        .mine(
            "gita@rao.test",
            Method::POST,
            &at,
            Some(json!({ "text": "Still nothing" })),
        )
        .await;
    assert_eq!(v["status"], "open", "writing again opens it");
    let back = format!("/acme/rao/cases/{}/withdraw", more["id"].as_str().unwrap());
    let (_, v) = w
        .mine("gita@rao.test", Method::POST, &back, Some(json!({})))
        .await;
    assert_eq!(v["status"], "withdrawn");
    let (_, v) = w
        .mine("gita@rao.test", Method::GET, "/acme/rao", None)
        .await;
    assert_eq!(
        (&v["open"], &v["waiting"], &v["papers"][0]["status"]),
        (&json!(1), &json!(0), &json!("missing"))
    );
    w.h.drop().await;
}

pub fn record(kind: &str, org: &str, id: &str, values: Value) -> Envelope {
    let source = kind.split('.').next().unwrap();
    Envelope::new(
        kind,
        source,
        org,
        "olga@acme.com",
        0,
        json!({ "id": id, "values": values }),
    )
}

#[tokio::test]
async fn money_and_reading_come_from_the_other_portals_for_this_partner_alone() {
    let w = Site::new().await;
    w.partner("acme", "rao", true, &["gita@rao.test"]).await;
    let pay = |email: &str, amount: f64, status: &str| {
        json!({ "payeeEmail": email, "description": "March", "amountRequested": amount, "approvedAmount": null, "status": status,
            "paidAt": "2026-03-31T10:00:00Z", "payoutReference": "UTR1", "approvalReason": "secret", "notes": "secret" })
    };
    w.h.send(record(
        "finance.payouts.created",
        "acme",
        "p1",
        pay("Gita@rao.test", 100.1, "pending"),
    ))
    .await;
    w.h.send(record(
        "finance.payouts.updated",
        "acme",
        "p1",
        pay("gita@rao.test", 100.1, "paid"),
    ))
    .await;
    w.h.send(record(
        "finance.payouts.created",
        "acme",
        "p2",
        pay("zoe@zed.test", 5000.0, "paid"),
    ))
    .await;
    w.h.send(record(
        "finance.payouts.created",
        "globex",
        "p3",
        pay("gita@rao.test", 7000.0, "paid"),
    ))
    .await;
    let draw = json!({ "payeeEmail": "gita@rao.test", "amountRequested": 50, "approvedAmount": 40.2, "status": "processing", "accountNumber": "•••• 9012" });
    w.h.send(record(
        "finance.withdrawals.created",
        "acme",
        "w1",
        draw.clone(),
    ))
    .await;
    w.h.send(record(
        "finance.withdrawals.created",
        "acme",
        "w2",
        pay("gita@rao.test", 9.0, "failed"),
    ))
    .await;
    w.h.send(record(
        "finance.withdrawals.created",
        "acme",
        "w3",
        draw.clone(),
    ))
    .await;
    w.h.send(record("finance.withdrawals.deleted", "acme", "w3", draw))
        .await;
    let mut late = record(
        "finance.payouts.updated",
        "acme",
        "p1",
        pay("gita@rao.test", 1.0, "pending"),
    );
    late.occurred_at = "2020-01-01T00:00:00Z".into();
    w.h.send(late).await;
    let (_, v) = w
        .mine("gita@rao.test", Method::GET, "/acme/rao/money", None)
        .await;
    assert_eq!(
        (&v["paid"], &v["coming"], &v["waiting"]),
        (&json!(100.1), &json!(40.2), &json!(0.0))
    );
    assert_eq!(v["items"].as_array().unwrap().len(), 3);
    let text = portal_engine::testing::said(&v);
    assert!(!text.contains("secret") && !text.contains("9012"));
    let cookie = sso("gita@rao.test", false);
    let at = "/api/partner/acme/rao/statement";
    let pdf =
        w.h.raw(
            Method::GET,
            &format!("{at}?from=2026-03-01&to=2026-03-31"),
            Body::empty(),
            None,
            Some(&cookie),
        )
        .await;
    assert_eq!(
        (pdf.status(), &pdf.headers()["content-type"]),
        (
            StatusCode::OK,
            &axum::http::HeaderValue::from_static("application/pdf")
        )
    );
    for bad in ["?from=2026-03-01", "?from=2026-03-31&to=2026-03-01"] {
        assert_eq!(
            w.mine(
                "gita@rao.test",
                Method::GET,
                &format!("/acme/rao/statement{bad}"),
                None
            )
            .await
            .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    for (kind, org, id, v) in [
        (
            "legal.policies.updated",
            "acme",
            "a",
            json!({ "title": "Returns", "content": "# Ten days", "status": "published" }),
        ),
        (
            "legal.policies.updated",
            "acme",
            "b",
            json!({ "title": "Draft", "status": "draft" }),
        ),
        (
            "legal.policies.updated",
            "acme",
            "staff",
            json!({ "title": "Travel", "status": "published", "audience": "staff" }),
        ),
        (
            "legal.policies.updated",
            "globex",
            "c",
            json!({ "title": "Theirs", "status": "published" }),
        ),
        (
            "support.faqs.created",
            "acme",
            "d",
            json!({ "question": "When?", "answer": "Fridays", "topic": "Money", "active": true }),
        ),
        (
            "support.faqs.created",
            "acme",
            "e",
            json!({ "question": "Staff?", "answer": "x", "active": true, "audience": "staff" }),
        ),
    ] {
        w.h.send(record(kind, org, id, v)).await;
    }
    let (_, v) = w
        .mine("gita@rao.test", Method::GET, "/acme/rao/reading", None)
        .await;
    assert_eq!(
        (
            v["policies"].as_array().unwrap().len(),
            &v["policies"][0]["title"]
        ),
        (1, &json!("Returns"))
    );
    assert_eq!(
        (v["faqs"].as_array().unwrap().len(), &v["faqs"][0]["text"]),
        (1, &json!("Fridays"))
    );
    assert_eq!(v["faqs"][0]["topic"], "Money");

    let videos = async || {
        let home = w.mine("gita@rao.test", Method::GET, "/acme/rao", None);
        home.await.1["videos"].clone()
    };
    assert_eq!(videos().await, Value::Null);
    let offers = |extras: Value| {
        let kind = "support.settings.updated";
        w.h.send(record(kind, "acme", "s", json!({ "helpExtras": extras })))
    };
    offers(json!(["chat", "learnings"])).await;
    let link = videos().await;
    assert!(
        link.as_str().unwrap().ends_with("/help/acme?tab=learnings"),
        "{link}"
    );
    let (_, v) = w
        .mine("gita@rao.test", Method::GET, "/acme/rao/reading", None)
        .await;
    assert_eq!(v["faqs"].as_array().unwrap().len(), 1);
    offers(json!(["chat"])).await;
    assert_eq!(videos().await, Value::Null);

    // The organization closes the partners' side.
    let mut off = form();
    off["area"] = json!(false);
    w.h.send(admin_says("admin.partner-forms.snapshot", "acme", off))
        .await;
    assert_eq!(
        w.mine("gita@rao.test", Method::GET, "/acme/rao/money", None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.mine("gita@rao.test", Method::GET, "", None).await.1["partners"],
        json!([])
    );
    assert!(!hear::BINDINGS.is_empty());
    w.h.drop().await;
}
