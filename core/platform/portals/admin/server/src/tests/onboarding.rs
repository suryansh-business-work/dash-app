//! Partners joining: the settings, the queue of what people outside sent, the review and what other portals hear.

use super::*;

const SEES: [&str; 3] = [
    "/partner-settings",
    "/partner-cases",
    "/partner-cases/figures",
];

impl World {
    /// What the Client portal tells of a request; `n` orders the news.
    async fn told(&self, org: &str, id: &str, n: u32, values: Value) {
        let mut v = json!({ "number": "P-0001", "title": "Rao Foods", "kind": "application", "status": "open", "email": "gita@rao.test",
            "name": "Gita Rao", "company": "Rao Foods", "phone": "+91 98", "about": "supplier", "answers": "[{\"label\":\"Years\",\"value\":\"4\"}]",
            "files": [{ "id": "f1", "name": "a.pdf", "mime": "application/pdf", "size": 3 }] });
        v.as_object_mut()
            .unwrap()
            .extend(values.as_object().unwrap().clone());
        let kind = if n == 0 {
            "client.partner-cases.created"
        } else {
            "client.partner-cases.updated"
        };
        let mut ev = Envelope::new(
            kind,
            "client",
            org,
            "gita@rao.test",
            0,
            json!({ "id": id, "values": v }),
        );
        ev.occurred_at = format!("2026-12-01T10:{n:02}:00.000Z");
        self.h.send(ev).await;
    }

    async fn acts(&self, who: &str, id: &str, body: Value) -> (StatusCode, Value) {
        self.call(
            who,
            Method::POST,
            &format!("/partner-cases/{id}"),
            Some(body),
        )
        .await
    }

    async fn reads(&self, id: &str) -> Value {
        let (s, v) = self
            .call(
                &self.owner,
                Method::GET,
                &format!("/partner-cases/{id}"),
                None,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    /// The snapshots of `kind`, oldest first.
    async fn snapshots(&self, kind: &str) -> Vec<Value> {
        self.h.told(kind).await
    }
}

fn settings() -> Value {
    json!({
        "open": true, "area": true, "word": "Supplier", "words": "Suppliers", "title": "Supply Acme", "intro": " Hello ", "consent": "Keep my details.",
        "questions": [{ "label": "Years in business", "type": "number", "required": true }, { "label": "Years in business", "type": "select", "options": ["A", " B ", ""] }],
        "filesHint": "", "papers": [{ "label": "Tax paper", "required": true }],
        "checklist": [{ "label": "Called them", "required": true }, { "label": "Visited", "required": false }], "reapplyDays": 10, "answerDays": 3, "version": 0,
    })
}

#[tokio::test]
async fn todays_meetings_come_from_bookings() {
    let w = world_with(true).await;
    let now = mongodb::bson::DateTime::now().timestamp_millis();
    let at = |ms: i64| portal_engine::values::stamp(mongodb::bson::DateTime::from_millis(now + ms));
    let told = |org: &str, id: &str, kind: &str, n: u32, values: Value| {
        let kind = format!("bookings.bookings.{kind}");
        let data = json!({ "id": id, "values": values });
        let mut ev = Envelope::new(&kind, "bookings", org, "system", 0, data);
        ev.occurred_at = format!("2026-12-01T10:{n:02}:00.000Z");
        w.h.send(ev)
    };
    let booked = |what: &str, starts: String, status: &str| json!({ "what": what, "name": "Asha", "startsAt": starts, "status": status });
    for (org, id, v) in [
        (ORG, "m1", booked("Onboarding call", at(0), "confirmed")),
        (ORG, "m2", booked("Haircut", at(0), "confirmed")),
        (ORG, "gone", booked("Onboarding call", at(0), "cancelled")),
        (
            ORG,
            "far",
            booked("Onboarding call", at(3 * 86_400_000), "confirmed"),
        ),
        (
            ORG,
            "bad",
            booked("Onboarding call", "soon".into(), "confirmed"),
        ),
        (
            "other",
            "theirs",
            booked("Onboarding call", at(0), "confirmed"),
        ),
    ] {
        told(org, id, "created", 1, v).await;
    }
    let seen = async |tz: &str| {
        let path = format!("/partner-cases/figures?tz={tz}");
        w.call(&w.owner, Method::GET, &path, None).await
    };
    // The same moment is today in every time zone.
    for tz in ["", "Asia/Kolkata", "America/Los_Angeles"] {
        let (s, v) = seen(tz).await;
        assert_eq!(
            (s, &v["meetings"]["total"]),
            (StatusCode::OK, &json!(2)),
            "{v}"
        );
    }
    assert_eq!(seen("Mars%20base").await.0, StatusCode::BAD_REQUEST);
    // Moved to another day, then older news of it: it stays moved. Taken out of Bookings: it goes.
    told(
        ORG,
        "m1",
        "updated",
        5,
        booked("Onboarding call", at(3 * 86_400_000), "confirmed"),
    )
    .await;
    told(
        ORG,
        "m1",
        "updated",
        2,
        booked("Onboarding call", at(0), "confirmed"),
    )
    .await;
    told(
        ORG,
        "far",
        "updated",
        5,
        booked("Onboarding call", at(0), "pending"),
    )
    .await;
    told(ORG, "m2", "deleted", 5, json!({})).await;
    let (_, v) = seen("").await;
    let want =
        json!([{ "at": at(0), "what": "Onboarding call", "name": "Asha", "status": "pending" }]);
    assert_eq!(
        v["meetings"],
        json!({ "total": 1, "left": 0, "items": want })
    );
    // The settings say which bookings count.
    let mut s = settings();
    for (word, total) in [(" onboarding ", 1), ("workshop", 0)] {
        s["meetings"] = json!(word);
        let (code, kept) = w
            .call(&w.owner, Method::PUT, "/partner-settings", Some(s.clone()))
            .await;
        assert_eq!(code, StatusCode::OK, "{kept}");
        s["version"] = kept["version"].clone();
        assert_eq!(seen("").await.1["meetings"]["total"], total, "{word}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn the_settings_are_checked_and_told_without_how_the_team_works() {
    let w = world_with(true).await;
    let (s, v) = w
        .call(&w.owner, Method::GET, "/partner-settings", None)
        .await;
    assert_eq!(
        (s, &v["open"], &v["area"], &v["version"]),
        (StatusCode::OK, &json!(false), &json!(false), &json!(0))
    );
    assert!(
        v["page"].as_str().unwrap().ends_with("/apply/acme")
            && !v["kinds"].as_array().unwrap().is_empty()
    );
    let save = |who: &str, body: Value| {
        let who = who.to_owned();
        let w = &w;
        async move {
            w.call(&who, Method::PUT, "/partner-settings", Some(body))
                .await
        }
    };
    for (change, field) in [
        (json!({ "word": " " }), "word"),
        (json!({ "consent": "" }), "consent"),
        (json!({ "intro": "x".repeat(2001) }), "intro"),
        (
            json!({ "questions": [{ "label": "", "type": "text" }] }),
            "questions.0.label",
        ),
        (
            json!({ "questions": [{ "label": "x", "type": "colour", "help": "x".repeat(301) }] }),
            "questions.0.type",
        ),
        (
            json!({ "questions": [{ "label": "x", "type": "select", "options": ["one"] }] }),
            "questions.0.options",
        ),
        (
            json!({ "papers": vec![json!({ "label": "x" }); 21] }),
            "papers",
        ),
        (json!({ "reapplyDays": 366 }), "reapplyDays"),
        (json!({ "answerDays": 0 }), "answerDays"),
    ] {
        let mut body = settings();
        body.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let (s, v) = save(&w.owner, body).await;
        assert_eq!(
            (s, v["fields"][field].is_string()),
            (StatusCode::UNPROCESSABLE_ENTITY, true),
            "{field}: {v}"
        );
    }
    assert_eq!(save(&w.member, settings()).await.0, StatusCode::FORBIDDEN);
    let (s, v) = save(&w.admin, settings()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["questions"][0]["key"], &v["questions"][1]["key"]),
        (&json!("years-in-business"), &json!("years-in-business-2"))
    );
    assert_eq!(
        (&v["questions"][1]["options"], &v["intro"]),
        (&json!(["A", "B"]), &json!("Hello"))
    );
    assert_eq!(
        save(&w.owner, settings()).await.0,
        StatusCode::CONFLICT,
        "somebody saved meanwhile"
    );
    let mut next = v.clone();
    next["questions"] = json!([{ "label": "Years in business", "type": "text" }, { "key": "years-in-business", "label": "For how long?", "type": "number" }]);
    let (s, v) = save(&w.owner, next).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["questions"][0]["key"], &v["questions"][1]["key"]),
        (&json!("years-in-business-2"), &json!("years-in-business")),
        "a key stays"
    );
    let told = w.snapshots("admin.partner-forms.snapshot").await;
    assert_eq!(
        (told.len(), &told[1]["word"], told[1]["kinds"].is_array()),
        (2, &json!("Supplier"), true)
    );
    assert!(told[1].get("checklist").is_none() && told[1].get("answerDays").is_none());
    w.h.drop().await;
}

#[tokio::test]
async fn only_managers_of_the_organization_see_the_queue() {
    let w = world_with(true).await;
    w.told(ORG, "c1", 0, json!({})).await;
    w.told("globex", "c2", 0, json!({ "title": "Theirs" }))
        .await;
    for path in SEES.iter().copied().chain(["/partner-cases/c1"]) {
        assert_eq!(
            w.call(&w.member, Method::GET, path, None).await.0,
            StatusCode::FORBIDDEN,
            "{path}"
        );
        let out = sso("gita@rao.test", false);
        assert_eq!(
            w.call(&out, Method::GET, path, None).await.0,
            StatusCode::FORBIDDEN,
            "the applicant: {path}"
        );
        assert_eq!(
            w.call(&w.owner, Method::GET, path, None).await.0,
            StatusCode::OK,
            "{path}"
        );
    }
    assert_eq!(
        w.acts(&w.member, "c1", json!({ "action": "take" })).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.call(&w.owner, Method::GET, "/partner-cases/c2", None)
            .await
            .0,
        StatusCode::NOT_FOUND,
        "another organization's"
    );
    assert_eq!(
        w.acts(&w.owner, "c2", json!({ "action": "take" })).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, v) = w
        .call(
            &w.owner,
            Method::GET,
            "/partner-cases?state=todo&kind=application&q=rao",
            None,
        )
        .await;
    assert_eq!(
        (&v["total"], &v["items"][0]["id"], &v["todo"]["application"]),
        (&json!(1), &json!("c1"), &json!(1))
    );
    for none in [
        "?q=theirs",
        "?q=.*",
        "?state=done",
        "?kind=support",
        "?state=waiting",
        "?page=2",
    ] {
        let (_, v) = w
            .call(
                &w.owner,
                Method::GET,
                &format!("/partner-cases{none}"),
                None,
            )
            .await;
        assert_eq!(v["items"], json!([]), "{none}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn an_application_is_reviewed_and_makes_a_partner_who_may_sign_in() {
    let w = world_with(true).await;
    w.call(&w.owner, Method::PUT, "/partner-settings", Some(settings()))
        .await;
    w.told(ORG, "c1", 0, json!({})).await;
    let v = w.reads("c1").await;
    assert_eq!(
        (
            &v["checklist"][0]["key"],
            &v["answers"][0]["value"],
            &v["files"][0]["id"]
        ),
        (&json!("called-them"), &json!("4"), &json!("f1"))
    );
    assert!(
        v["filesAt"]
            .as_str()
            .unwrap()
            .ends_with("/api/o/acme/files/")
    );
    assert_eq!(v["aboutLabel"], "Supplier");
    let (_, v) = w
        .acts(
            &w.admin,
            "c1",
            json!({ "action": "take", "version": v["version"] }),
        )
        .await;
    assert_eq!(
        (&v["owner"], &v["status"]),
        (&json!("admin@acme.com"), &json!("in-review"))
    );
    assert_eq!(
        w.acts(
            &w.owner,
            "c1",
            json!({ "action": "note", "text": "x", "version": 1 })
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    w.acts(
        &w.owner,
        "c1",
        json!({ "action": "note", "text": "Good food" }),
    )
    .await;
    let (s, v) = w
        .acts(&w.owner, "c1", json!({ "action": "ask", "text": " " }))
        .await;
    assert_eq!(
        (s, v["fields"]["text"].is_string()),
        (StatusCode::UNPROCESSABLE_ENTITY, true)
    );
    let (_, v) = w
        .acts(
            &w.owner,
            "c1",
            json!({ "action": "ask", "text": "How many people?" }),
        )
        .await;
    assert_eq!(v["status"], "waiting");

    // The person answers; news older than that changes nothing.
    let thread = r#"[{"from":"team","by":"","text":"How many people?","at":"2099-01-01T00:00:00.000Z"},{"from":"them","by":"gita@rao.test","text":"Twelve","at":"2099-01-01T00:00:01.000Z"}]"#;
    w.told(
        ORG,
        "c1",
        5,
        json!({ "status": "in-review", "thread": thread }),
    )
    .await;
    w.told(ORG, "c1", 2, json!({ "status": "withdrawn" })).await;
    let v = w.reads("c1").await;
    let said: Vec<&str> = v["thread"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        (v["status"].as_str(), said),
        (Some("in-review"), vec!["How many people?", "Twelve"])
    );

    let (s, v) = w.acts(&w.owner, "c1", json!({ "action": "approve" })).await;
    assert_eq!(
        (s, &v["error"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("Not checked yet: Called them.")
        )
    );
    assert_eq!(
        w.acts(
            &w.owner,
            "c1",
            json!({ "action": "check", "key": "nothing", "done": true })
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    for done in [true, false, true] {
        w.acts(
            &w.owner,
            "c1",
            json!({ "action": "check", "key": "called-them", "done": done }),
        )
        .await;
    }
    // The name is taken: pick that partner, or the case stays as it was.
    let (other, _) = w.seed("partners", "owner@acme.com", json!({ "name": "rao foods", "type": ["agency"], "status": "paused", "email": "info@rao.test" })).await;
    let (s, v) = w
        .acts(
            &w.owner,
            "c1",
            json!({ "action": "approve", "text": "Welcome" }),
        )
        .await;
    assert_eq!(
        (s, v["fields"]["partner"].is_string()),
        (StatusCode::UNPROCESSABLE_ENTITY, true),
        "{v}"
    );
    let v = w.reads("c1").await;
    assert_eq!(
        (&v["status"], &v["matches"][0]["id"]),
        (&json!("in-review"), &json!(other))
    );
    assert!(w.h.told("admin.partner-joined.created").await.is_empty());
    let (s, v) = w
        .acts(
            &w.owner,
            "c1",
            json!({ "action": "approve", "text": "Welcome", "partner": "gone" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let (s, v) = w
        .acts(
            &w.owner,
            "c1",
            json!({ "action": "approve", "text": "Welcome", "partner": other }),
        )
        .await;
    assert_eq!(
        (s, &v["status"], &v["partner"]),
        (StatusCode::OK, &json!("approved"), &json!(other)),
        "{v}"
    );
    let partner =
        w.h.records
            .get(ORG, "partners", &other)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(
        (&partner.values["type"], &partner.values["status"]),
        (&json!(["agency", "supplier"]), &json!("active"))
    );
    assert!(
        partner.values["people"]
            .as_str()
            .unwrap()
            .contains("gita@rao.test")
    );
    let joined = w.h.told("admin.partner-joined.created").await;
    assert_eq!(
        (joined.len(), &joined[0]["email"], &joined[0]["application"]),
        (1, &json!("gita@rao.test"), &json!("P-0001"))
    );
    let answers = w.h.told("admin.partner-answers.created").await;
    assert_eq!(
        answers.last().unwrap(),
        &json!({ "case": "c1", "status": "approved", "text": "Welcome", "partner": other, "by": "owner@acme.com" })
    );
    assert_eq!(
        answers.len(),
        3,
        "taken, asked and approved; checks and notes stay here"
    );
    let (s, v) = w
        .acts(&w.owner, "c1", json!({ "action": "decline", "text": "No" }))
        .await;
    assert_eq!(
        (s, &v["error"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("This is decided already.")
        )
    );
    w.told(
        ORG,
        "c1",
        9,
        json!({ "status": "withdrawn", "thread": thread }),
    )
    .await;
    let v = w.reads("c1").await;
    assert_eq!(v["status"], "approved", "a decision stands");
    let did: Vec<&str> = v["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["did"].as_str().unwrap())
        .collect();
    assert_eq!(
        did,
        [
            "sent", "take", "note", "ask", "wrote", "check", "uncheck", "check", "approve"
        ]
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_new_partner_is_told_about_until_it_ends() {
    let w = world_with(true).await;
    w.told(ORG, "c1", 0, json!({ "company": "", "about": "unknown" }))
        .await;
    let (s, v) = w.acts(&w.owner, "c1", json!({ "action": "approve" })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let id = v["partner"].as_str().unwrap().to_owned();
    let p =
        w.h.records
            .get(ORG, "partners", &id)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(
        (&p.values["name"], &p.values["status"], &p.values["email"]),
        (
            &json!("Gita Rao"),
            &json!("active"),
            &json!("gita@rao.test")
        )
    );
    let news = |kind: &str| {
        Envelope::new(
            &format!("admin.partners.{kind}"),
            "admin",
            ORG,
            "owner@acme.com",
            0,
            json!({ "id": id }),
        )
    };
    w.h.send(news("created")).await;
    let told = w.snapshots("admin.partner-accounts.snapshot").await;
    assert_eq!(
        (&told[0]["partner"], &told[0]["active"], &told[0]["emails"]),
        (&json!(id), &json!(true), &json!(["gita@rao.test"]))
    );
    let by = Actor::person("owner@acme.com");
    w.h.records
        .set_deleted(ORG, "partners", &id, true, Some(p.version), &by)
        .await
        .unwrap();
    w.h.send(news("deleted")).await;
    let told = w.snapshots("admin.partner-accounts.snapshot").await;
    assert_eq!(
        (&told[1]["active"], &told[1]["emails"]),
        (&json!(false), &json!([]))
    );

    // Client starts: it hears everything again. Nothing is said of an organization without settings.
    w.seed(
        "partners",
        "owner@acme.com",
        json!({ "name": "Zed", "type": ["agency"], "status": "paused", "email": "zoe@zed.test" }),
    )
    .await;
    let starts = || Envelope::new(setup::SNAPSHOT_REQUEST, "client", "", "", 0, json!({}));
    w.h.send(starts()).await;
    assert!(w.snapshots("admin.partner-forms.snapshot").await.is_empty());
    w.call(&w.owner, Method::PUT, "/partner-settings", Some(settings()))
        .await;
    w.h.send(starts()).await;
    assert_eq!(w.snapshots("admin.partner-forms.snapshot").await.len(), 2);
    let told = w.snapshots("admin.partner-accounts.snapshot").await;
    assert_eq!(
        (told.len(), &told[2]["active"]),
        (3, &json!(false)),
        "a paused partner may not sign in"
    );
    w.h.send(Envelope::new(
        "admin.option-lists.updated",
        "admin",
        ORG,
        "owner@acme.com",
        0,
        json!({ "list": "partner-types" }),
    ))
    .await;
    assert_eq!(w.snapshots("admin.partner-forms.snapshot").await.len(), 3);

    // The sign-in portal starts and asks with its own event.
    w.h.send(Envelope::new(
        "superadmin.partners.requested",
        "superadmin",
        "",
        "",
        0,
        json!({}),
    ))
    .await;
    assert_eq!(
        w.snapshots("admin.partner-accounts.snapshot").await.len(),
        told.len() + 1
    );
    w.h.drop().await;
}

#[tokio::test]
async fn partners_ask_for_more_and_nobody_answers_themselves() {
    let w = world_with(true).await;
    let (p, _) = w.seed("partners", "owner@acme.com", json!({ "name": "Rao", "type": ["supplier"], "status": "active", "email": "gita@rao.test",
        "people": "[{\"name\":\"Adam\",\"email\":\"admin@acme.com\"}]" })).await;
    let of = |kind: &str, more: Value| {
        let mut v = json!({ "kind": kind, "partner": p, "title": kind });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    w.told(ORG, "s1", 0, of("service", json!({ "about": "agency" })))
        .await;
    w.told(ORG, "d1", 0, of("document", json!({ "about": "tax" })))
        .await;
    w.told(ORG, "q1", 0, of("support", json!({}))).await;
    w.told(
        ORG,
        "q2",
        0,
        of(
            "support",
            json!({ "email": "owner@acme.com", "partner": "" }),
        ),
    )
    .await;
    assert_eq!(
        w.acts(&w.admin, "s1", json!({ "action": "approve" }))
            .await
            .0,
        StatusCode::FORBIDDEN,
        "works for this partner"
    );
    assert_eq!(
        w.acts(&w.owner, "q2", json!({ "action": "reply", "text": "x" }))
            .await
            .0,
        StatusCode::FORBIDDEN,
        "asked it"
    );
    assert_eq!(w.reads("q2").await["mine"], true);
    for (id, action) in [
        ("s1", "close"),
        ("q1", "approve"),
        ("q1", "decline"),
        ("d1", "dance"),
    ] {
        let (s, v) = w
            .acts(&w.owner, id, json!({ "action": action, "text": "x" }))
            .await;
        assert_eq!(
            (s, v["fields"]["action"].is_string()),
            (StatusCode::UNPROCESSABLE_ENTITY, true),
            "{id} {action}"
        );
    }
    let (s, v) = w.acts(&w.owner, "s1", json!({ "action": "approve" })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let kinds = w.h.records.get(ORG, "partners", &p).await.unwrap().unwrap();
    assert_eq!(kinds.values["type"], json!(["supplier", "agency"]));
    assert_eq!(
        w.acts(&w.owner, "d1", json!({ "action": "decline" }))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a no has a reason"
    );
    let (_, v) = w
        .acts(
            &w.owner,
            "d1",
            json!({ "action": "decline", "text": "Not readable" }),
        )
        .await;
    assert_eq!(
        (&v["status"], &v["reason"]),
        (&json!("declined"), &json!("Not readable"))
    );
    assert_eq!(
        w.acts(
            &w.owner,
            "q1",
            json!({ "action": "reply", "text": "x".repeat(4001) })
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    w.acts(
        &w.owner,
        "q1",
        json!({ "action": "reply", "text": "On Friday" }),
    )
    .await;
    let (_, v) = w.acts(&w.owner, "q1", json!({ "action": "close" })).await;
    assert_eq!(
        (&v["status"], v["before"].as_array().unwrap().len()),
        (&json!("closed"), 2)
    );
    let thread = r#"[{"from":"them","by":"gita@rao.test","text":"Still nothing","at":"2099-01-01T00:00:01.000Z"}]"#;
    w.told(ORG, "q1", 3, of("support", json!({ "thread": thread })))
        .await;
    assert_eq!(w.reads("q1").await["status"], "open");
    w.told(
        ORG,
        "q1",
        4,
        of(
            "support",
            json!({ "thread": thread, "status": "withdrawn" }),
        ),
    )
    .await;
    assert_eq!(w.reads("q1").await["status"], "withdrawn");
    assert!(w.h.told("admin.partner-joined.created").await.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn the_figures_count_what_came_and_the_tools_hide_phones_and_files() {
    let w = world_with(true).await;
    w.opens_mcp().await;
    for (id, org) in [("c1", ORG), ("c2", ORG), ("c3", ORG), ("c4", "globex")] {
        w.told(
            org,
            id,
            0,
            json!({ "title": id, "company": id, "email": format!("{id}@x.test") }),
        )
        .await;
    }
    w.told(ORG, "q1", 0, json!({ "kind": "support" })).await;
    // Two days ago by the clock, whatever day it is.
    let ago = json!({ "$date": { "$numberLong": (mongodb::bson::DateTime::now().timestamp_millis() - 2 * 86_400_000).to_string() } });
    let set = json!({ "$set": { "createdAt": ago, "since": ago } });
    let [all, set] =
        [json!({}), set].map(|v| serde_json::from_value::<mongodb::bson::Document>(v).unwrap());
    w.h.records
        .db
        .collection::<mongodb::bson::Document>("_partner_cases")
        .update_many(all, set)
        .await
        .unwrap();
    let mut mcp = w.h.mcp_as(ORG, "owner@acme.com", true).await;
    let v = mcp
        .call("get_partner_request", json!({ "id": "c1" }))
        .await
        .unwrap();
    assert!(v.to_string().contains("c1@x.test"));
    assert!(
        !v.to_string().contains("+91 98") && !v.to_string().contains("a.pdf"),
        "{v}"
    );
    let v = mcp
        .call("list_partner_requests", json!({ "state": "todo" }))
        .await
        .unwrap();
    assert_eq!(v["total"], 4, "not the other organization's");
    assert!(
        mcp.call("get_partner_request", json!({ "id": "c4" }))
            .await
            .is_err()
    );
    let act = |action: &str| json!({ "id": "c3", "action": action, "text": "Seen", "reason": "asked to" });
    mcp.call("answer_partner_request", act("note"))
        .await
        .unwrap();
    assert!(
        mcp.call("answer_partner_request", act("approve"))
            .await
            .is_err()
    );
    let no = json!({ "id": "q1", "approve": false, "text": "x", "reason": "asked to" });
    assert!(
        mcp.call("decide_partner_request", no)
            .await
            .unwrap_err()
            .contains("confirm")
    );
    let v = mcp.call("get_partner_settings", json!({})).await.unwrap();
    let mut next = v.clone();
    for (k, x) in [
        ("title", json!("Join us")),
        ("reason", json!("asked to")),
        ("confirm", json!(true)),
    ] {
        next[k] = x;
    }
    let v = mcp.call("set_partner_settings", next).await.unwrap();
    assert_eq!((&v["title"], &v["version"]), (&json!("Join us"), &json!(1)));
    let v = mcp
        .call("get_partner_onboarding_figures", json!({}))
        .await
        .unwrap();
    assert_eq!(v["days"], 30);
    let mut member = w.h.mcp_as(ORG, "member@acme.com", true).await;
    assert!(
        member
            .call("list_partner_requests", json!({}))
            .await
            .is_err(),
        "a plain member has no say"
    );
    w.acts(&w.owner, "c1", json!({ "action": "approve" })).await;
    w.acts(&w.owner, "c2", json!({ "action": "decline", "text": "No" }))
        .await;
    let (_, v) = w
        .call(&w.owner, Method::GET, "/partner-cases/figures?days=7", None)
        .await;
    assert_eq!(
        (
            &v["came"],
            &v["approvedPercent"],
            &v["hoursToDecide"],
            &v["late"]
        ),
        (&json!(3), &json!(50.0), &json!(48.0), &json!(0)),
        "{v}"
    );
    assert_eq!(
        (&v["kinds"], v["byDay"].as_array().unwrap().len()),
        (&json!([{ "label": "Supplier", "count": 3 }]), 7)
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_application_is_told_once_when_it_is_sent() {
    let w = world_with(true).await;
    let applied = || w.h.told("admin.partner-applications.created");
    w.told(ORG, "c1", 0, json!({})).await;
    // The same news again, a change of it and a request that is no application do not tell again.
    w.told(ORG, "c1", 0, json!({})).await;
    w.told(ORG, "c1", 1, json!({ "status": "open" })).await;
    w.told(
        ORG,
        "c2",
        0,
        json!({ "kind": "support", "number": "P-0002" }),
    )
    .await;
    let told = applied().await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        (
            &told[0]["application"],
            &told[0]["name"],
            &told[0]["contactName"]
        ),
        (&json!("P-0001"), &json!("Rao Foods"), &json!("Gita Rao"))
    );
    assert_eq!(
        (&told[0]["email"], &told[0]["kind"]),
        (&json!("gita@rao.test"), &json!("supplier"))
    );
    assert!(told[0]["submittedAt"].is_string());
    // Another organization's application is its own event.
    w.told("globex", "c3", 0, json!({})).await;
    assert_eq!(applied().await.len(), 2);
    w.h.drop().await;
}
