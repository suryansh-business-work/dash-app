//! The portal end to end against MongoDB (`TEST_MONGODB_URI`): portals tell their texts, people and AI translate them,
//! and the approved ones go back by event.

use crate::Localization;
use crate::catalog::id_of;
use axum::http::{Method, StatusCode};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../portal.json");

struct World {
    h: Harness,
    owner: String,
    member: String,
    /// The owner of another organization.
    stranger: String,
}

/// CRM and HR told their texts; nothing is set up.
async fn world() -> World {
    let ext = Arc::new(Localization::default());
    let h = Harness::with_ext(DEFINITION, true, true, Some(ext)).await;
    for org in ["acme", "other"] {
        h.send(org_event(org, 1, org)).await;
    }
    for (org, email, role) in [
        ("acme", "olga@acme.com", "owner"),
        ("acme", "max@acme.com", "member"),
        ("other", "sam@other.com", "owner"),
    ] {
        h.send(member_event(org, email, role, &["localization"], 1))
            .await;
    }
    let w = World {
        h,
        owner: sso("olga@acme.com", false),
        member: sso("max@acme.com", false),
        stranger: sso("sam@other.com", false),
    };
    w.told("crm", "CRM", "a", json!([
        { "text": "Leads", "uses": [{ "place": "leads", "kind": "module" }, { "place": "", "kind": "menu" }] },
        { "text": "Add a lead", "uses": [{ "place": "leads", "kind": "screen" }] },
        { "text": "New", "uses": [{ "place": "leads.stage", "kind": "option" }] },
        { "text": "{{count}} leads", "one": "{{count}} lead", "uses": [{ "place": "", "kind": "screen" }] },
        { "text": "Deleted {{name}}", "uses": [{ "place": "", "kind": "message" }] },
    ])).await;
    w.told(
        "hr",
        "HR",
        "a",
        json!([
            { "text": "New", "uses": [{ "place": "people.status", "kind": "option" }] },
            { "text": "Payslip", "uses": [{ "place": "", "kind": "screen" }] },
        ]),
    )
    .await;
    w
}

impl World {
    async fn told(&self, portal: &str, name: &str, hash: &str, texts: Value) {
        let data = json!({ "title": name, "portal": portal, "hash": hash, "texts": texts });
        let kind = format!("{portal}.screen-texts.snapshot");
        self.h
            .send(Envelope::new(&kind, portal, "", "", 0, data))
            .await;
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Value,
        who: &str,
    ) -> (StatusCode, Value) {
        let body = (method != Method::GET).then_some(body);
        let path = format!("/api/o/acme/l10n/{path}");
        self.h.call(method, &path, body, Some(who)).await
    }

    async fn get(&self, path: &str) -> Value {
        let (s, b) = self.call(Method::GET, path, Value::Null, &self.owner).await;
        assert_eq!(s, StatusCode::OK, "{path}: {b}");
        b
    }

    /// As the owner; it has to work.
    async fn send(&self, method: Method, path: &str, body: Value) -> Value {
        let (s, b) = self.call(method, path, body, &self.owner).await;
        assert!(s.is_success(), "{path}: {s} {b}");
        b
    }

    /// English and Hindi, on.
    async fn hindi(&self) {
        self.send(Method::PUT, "languages", languages(0, "hi", &json!({})))
            .await;
    }

    async fn translate(&self, text: &str, value: Value, approve: bool) -> Value {
        let path = format!("texts/{}/hi", id_of(text));
        self.send(
            Method::PUT,
            &path,
            json!({ "value": value, "approve": approve }),
        )
        .await
    }

    /// The newest event under `key`.
    async fn event(&self, key: &str) -> Option<Value> {
        self.events(key).await.pop()
    }

    async fn events(&self, key: &str) -> Vec<Value> {
        let rows: Vec<Document> = self
            .h
            .records
            .db
            .collection::<Document>(OUTBOX)
            .find(doc! { "routingKey": key })
            .sort(doc! { "createdAt": 1 })
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        rows.iter()
            .map(|d| serde_json::from_str(d.get_str("body").unwrap()).unwrap())
            .collect()
    }

    async fn state(&self, text: &str) -> Value {
        let page = self.get("texts?language=hi&pageSize=100&portal=crm").await;
        let rows = page["items"].as_array().unwrap();
        rows.iter().find(|r| r["text"] == text).unwrap()["state"].clone()
    }
}

fn languages(version: i64, default: &str, more: &Value) -> Value {
    let mut body = json!({
        "version": version, "default": default,
        "languages": [
            { "code": "en", "name": "English", "nativeName": "English", "on": true },
            { "code": "hi", "name": "Hindi", "nativeName": "हिन्दी", "on": true },
        ],
    });
    let more = more.as_object().unwrap().clone();
    body.as_object_mut().unwrap().extend(more);
    body
}

#[tokio::test]
async fn an_organization_sets_its_languages() {
    let w = world().await;
    assert!(
        w.event("localization.text-requests.created")
            .await
            .is_some()
    );
    let first = w.get("languages").await;
    assert_eq!(
        (&first["default"], &first["version"]),
        (&json!("en"), &json!(0))
    );
    assert_eq!(first["languages"][0]["code"], "en");
    assert!(first["known"].as_array().unwrap().len() > 60);
    let names: Vec<&str> = first["portals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Every portal", "CRM", "HR"]);

    let bad = |body: Value| {
        let w = &w;
        async move { w.call(Method::PUT, "languages", body, &w.owner).await }
    };
    for (body, why) in [
        (languages(0, "fr", &json!({})), "switched on"),
        (
            languages(0, "en", &json!({ "languages": [] })),
            "English stays",
        ),
        (
            languages(0, "en", &json!({ "portals": ["shop"] })),
            "no portal",
        ),
        (
            languages(
                0,
                "en",
                &json!({ "languages": [{ "code": "Hindi", "name": "Hindi", "nativeName": "", "on": true }] }),
            ),
            "not a language code",
        ),
        (
            languages(
                0,
                "en",
                &json!({ "languages": [{ "code": "hi", "name": " ", "nativeName": "", "on": true }] }),
            ),
            "a name of",
        ),
        (
            languages(
                0,
                "en",
                &json!({ "languages": [
            { "code": "hi", "name": "Hindi", "nativeName": "", "on": true }, { "code": "hi", "name": "Hindi", "nativeName": "", "on": true },
        ] }),
            ),
            "twice",
        ),
    ] {
        let (s, b) = bad(body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{why}");
        assert!(b["fields"].to_string().contains(why), "{why}: {b}");
    }
    let many: Vec<Value> = (0..41)
        .map(|_| json!({ "code": "hi", "name": "x", "nativeName": "", "on": true }))
        .collect();
    assert_eq!(
        bad(languages(0, "en", &json!({ "languages": many })))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let (s, _) = w
        .call(
            Method::PUT,
            "languages",
            languages(0, "hi", &json!({})),
            &w.member,
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.hindi().await;
    let told = w.event("localization.languages.snapshot").await.unwrap();
    assert_eq!(told["orgId"], "acme");
    assert_eq!(
        (&told["data"]["default"], &told["data"]["version"]),
        (&json!("hi"), &json!(1))
    );
    assert_eq!(told["data"]["languages"][1]["nativeName"], "हिन्दी");
    // Two people at once.
    assert_eq!(
        bad(languages(0, "en", &json!({}))).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        bad(languages(7, "en", &json!({}))).await.0,
        StatusCode::CONFLICT
    );

    // Both members read in the default, until one chose another.
    let now = w.get("languages").await;
    assert_eq!(now["languages"][1]["people"], 2);
    let chosen = json!({ "email": "Max@acme.com", "language": "en", "at": "2026-12-01T00:00:00Z" });
    w.h.send(Envelope::new(
        "crm.person-languages.updated",
        "crm",
        "",
        "",
        0,
        chosen,
    ))
    .await;
    let now = w.get("languages").await;
    assert_eq!(
        (
            &now["languages"][0]["people"],
            &now["languages"][1]["people"]
        ),
        (&json!(1), &json!(1))
    );
    assert_eq!(now["languages"][1]["coverage"]["approved"], 0);
}

#[tokio::test]
async fn a_text_is_translated_reviewed_and_published() {
    let w = world().await;
    assert_eq!(
        w.call(Method::POST, "publish", json!({}), &w.owner).await.0,
        StatusCode::BAD_REQUEST
    );
    w.hindi().await;
    let page = w.get("texts?language=hi&portal=crm").await;
    assert_eq!(
        (&page["total"], &page["counts"]["missing"]),
        (&json!(5), &json!(5))
    );
    let leads = id_of("Leads");
    let path = format!("texts/{leads}/hi");

    // A member's translation waits; only owners and admins approve.
    let (s, b) = w
        .call(Method::PUT, &path, json!({ "value": " लीड्स " }), &w.member)
        .await;
    assert_eq!(
        (s, &b["translation"]["state"]),
        (StatusCode::OK, &json!("review"))
    );
    assert_eq!(b["translation"]["value"], "लीड्स");
    let no = json!({ "value": "लीड्स", "approve": true });
    assert_eq!(
        w.call(Method::PUT, &path, no, &w.member).await.0,
        StatusCode::FORBIDDEN
    );
    let all = json!({ "language": "hi", "ids": [leads], "approve": true });
    assert_eq!(
        w.call(Method::POST, "texts/review", all.clone(), &w.member)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(w.send(Method::POST, "publish", json!({})).await["texts"], 0);
    assert_eq!(w.event("localization.texts-crm.snapshot").await, None);
    assert_eq!(
        w.send(Method::POST, "texts/review", all).await["changed"],
        1
    );
    assert_eq!(w.state("Leads").await, "approved");
    assert_eq!(w.get("languages").await["unpublished"], true);

    // The schedule publishes it to CRM, not to HR, and keeps a release.
    w.translate(
        "{{count}} leads",
        json!({ "one": "एक लीड", "other": "{{count}} लीड्स" }),
        true,
    )
    .await;
    assert!(
        w.h.run_schedules()
            .await
            .contains(&"publish-approved".to_owned())
    );
    let told = w.event("localization.texts-crm.snapshot").await.unwrap();
    assert_eq!(told["data"]["texts"]["Leads"], "लीड्स");
    assert_eq!(told["data"]["texts"]["{{count}} leads"]["one"], "एक लीड");
    assert_eq!(
        (&told["data"]["locale"], &told["data"]["version"]),
        (&json!("hi"), &json!(1))
    );
    assert_eq!(w.event("localization.texts-hr.snapshot").await, None);
    let releases =
        w.h.records
            .all("acme", "releases", &serde_json::Map::new())
            .await
            .unwrap();
    assert_eq!(releases[0].values["texts"], 2);
    assert_eq!(
        (&releases[0].values["how"], &releases[0].values["portals"]),
        (&json!("automatic"), &json!(1))
    );

    // While a newer one waits for review, people keep reading the approved one.
    w.translate("Leads", json!("संभावित ग्राहक"), false).await;
    w.translate("Add a lead", json!("लीड जोड़ें"), true).await;
    assert_eq!(
        w.send(Method::POST, "publish", json!({ "note": "First words" }))
            .await["texts"],
        1
    );
    let told = w.event("localization.texts-crm.snapshot").await.unwrap();
    assert_eq!(
        (&told["data"]["texts"]["Leads"], &told["data"]["version"]),
        (&json!("लीड्स"), &json!(2))
    );
    // Sent back: the approved one is there again. One that never was approved is missing again.
    w.translate("Deleted {{name}}", json!("{{name}} हटाया"), false)
        .await;
    let back = json!({ "language": "hi", "allOf": "crm" });
    assert_eq!(
        w.send(Method::POST, "texts/review", back).await["changed"],
        2
    );
    let one = w.get(&format!("texts/{leads}")).await;
    assert_eq!(
        (
            &one["translations"][0]["value"],
            &one["translations"][0]["state"]
        ),
        (&json!("लीड्स"), &json!("approved"))
    );
    assert_eq!(w.state("Deleted {{name}}").await, "missing");

    // Removed: the portal reads English again.
    let (s, _) = w.call(Method::DELETE, &path, json!({}), &w.member).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    w.send(Method::DELETE, &path, json!({})).await;
    assert_eq!(
        w.call(Method::DELETE, &path, json!({}), &w.owner).await.0,
        StatusCode::NOT_FOUND
    );
    w.send(Method::POST, "publish", json!({})).await;
    let told = w.event("localization.texts-crm.snapshot").await.unwrap();
    assert_eq!(told["data"]["texts"].get("Leads"), None);

    let history = w.get(&format!("texts/{leads}/history?language=hi")).await;
    let actions: Vec<&str> = history["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        actions,
        ["removed", "sent back", "saved", "approved", "saved"]
    );
    assert_eq!(history["items"][2]["was"], "लीड्स");
    assert_eq!(
        w.call(
            Method::POST,
            "publish",
            json!({ "note": "x".repeat(501) }),
            &w.owner
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn a_translation_follows_the_rules() {
    let w = world().await;
    w.hindi().await;
    let path = format!("texts/{}/hi", id_of("Deleted {{name}}"));
    let refused = async |path: &str, body: Value| w.call(Method::PUT, path, body, &w.owner).await;
    let (s, b) = refused(&path, json!({ "value": "हटाया" })).await;
    assert_eq!(
        (s, &b["fields"]["value"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("Keep {{name}} in the translation.")
        )
    );
    let (s, _) = refused(&path, json!({ "value": "<b>{{name}}</b>" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        refused(&path, json!({ "value": "{{name}}", "place": "hr" }))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        refused("texts/nothing/hi", json!({ "value": "x" })).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        refused(&path.replace("/hi", "/fr"), json!({ "value": "x" }))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    for bad in [
        "texts?language=fr",
        "texts?language=hi&pageSize=7",
        "texts/nothing",
        "export?language=hi&format=pdf",
    ] {
        assert!(
            w.call(Method::GET, bad, Value::Null, &w.owner)
                .await
                .0
                .is_client_error(),
            "{bad}"
        );
    }

    // Two people at once: the second sees the first one's.
    w.translate("Deleted {{name}}", json!("{{name}} हटाया"), false)
        .await;
    let (s, b) = refused(&path, json!({ "value": "x {{name}}", "version": 9 })).await;
    assert_eq!(
        (s, &b["current"]["value"]),
        (StatusCode::CONFLICT, &json!("{{name}} हटाया"))
    );
    let again = w
        .translate("Deleted {{name}}", json!("{{name}} हटाया"), false)
        .await;
    assert_eq!(again["translation"]["version"], 1, "nothing changed");

    // The glossary: its rules are checked, and a translation that does not follow it is told so.
    let word = async |body: Value| {
        w.h.call(
            Method::POST,
            "/api/o/acme/m/glossary",
            Some(json!({ "values": body })),
            Some(&w.owner),
        )
        .await
    };
    let (s, b) = word(json!({ "term": "Lead", "rule": "translate" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(b["fields"]["language"], "Say for which language.");
    assert_eq!(
        word(
            json!({ "term": "leads", "rule": "translate", "language": "hi", "translation": "लीड्स" })
        )
        .await
        .0,
        StatusCode::CREATED
    );
    assert_eq!(
        word(json!({ "term": "Payslip", "rule": "keep" })).await.0,
        StatusCode::CREATED
    );
    let b = w.translate("Leads", json!("ग्राहक"), false).await;
    assert_eq!(
        b["warnings"][0],
        "The glossary translates \"leads\" as \"लीड्स\"."
    );
    let b = w.translate("Payslip", json!("वेतन पर्ची"), false).await;
    assert_eq!(b["warnings"][0], "\"Payslip\" should stay as it is.");
    assert_eq!(
        w.get(&format!("texts/{}", id_of("Payslip"))).await["glossary"][0]["keep"],
        true
    );

    // Another organization sees nothing of it.
    let (s, _) = w
        .call(Method::GET, "texts?language=en", Value::Null, &w.stranger)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let path = format!("/api/o/other/l10n/texts/{}", id_of("Leads"));
    let (_, b) = w.h.call(Method::GET, &path, None, Some(&w.stranger)).await;
    assert_eq!(b["translations"], json!([]));
}

#[tokio::test]
async fn a_place_can_read_differently() {
    let w = world().await;
    w.hindi().await;
    let path = format!("texts/{}/hi", id_of("New"));
    for (place, value) in [
        ("", "नया"),
        ("crm", "ताज़ा"),
        ("hr/people.status", "नई नियुक्ति"),
    ] {
        w.send(
            Method::PUT,
            &path,
            json!({ "value": value, "place": place, "approve": true }),
        )
        .await;
    }
    w.send(Method::POST, "publish", json!({})).await;
    let crm = w.event("localization.texts-crm.snapshot").await.unwrap();
    assert_eq!(crm["data"]["texts"]["New"], "ताज़ा");
    let hr = w.event("localization.texts-hr.snapshot").await.unwrap();
    assert_eq!(hr["data"]["texts"]["New"], "नया");
    assert_eq!(hr["data"]["places"]["people.status"]["New"], "नई नियुक्ति");
    let page = w.get("texts?language=hi&portal=hr&q=new").await;
    assert_eq!(
        (&page["items"][0]["places"], &page["items"][0]["kinds"]),
        (&json!(2), &json!(["option"]))
    );
    let one = w.get(&format!("texts/{}", id_of("New"))).await;
    assert_eq!(one["places"][1]["portalName"], "HR");
    w.send(Method::DELETE, &format!("{path}?place=crm"), json!({}))
        .await;

    // Only CRM is translated from now on: HR reads English again.
    w.send(
        Method::PUT,
        "languages",
        languages(1, "hi", &json!({ "portals": ["crm"] })),
    )
    .await;
    w.send(Method::POST, "publish", json!({})).await;
    let hr = w.event("localization.texts-hr.snapshot").await.unwrap();
    assert_eq!(
        (&hr["data"]["texts"], &hr["data"]["version"]),
        (&json!({}), &json!(2))
    );
    let crm = w.event("localization.texts-crm.snapshot").await.unwrap();
    assert_eq!(crm["data"]["texts"]["New"], "नया");
    let now = w.get("languages").await;
    assert_eq!(
        (&now["portals"][1]["on"], &now["portals"][2]["on"]),
        (&json!(true), &json!(false))
    );
}

#[tokio::test]
async fn the_organization_uses_its_own_words() {
    let w = world().await;
    w.hindi().await;
    w.translate("Leads", json!("लीड्स"), true).await;
    let words = json!({ "from": "lead", "to": "enquiry", "portal": "crm" });
    let (s, b) = w
        .call(Method::POST, "rename/preview", words.clone(), &w.member)
        .await;
    assert_eq!((s, &b["toMany"]), (StatusCode::OK, &json!("enquiries")));
    let then: Vec<&str> = b["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["then"].as_str().unwrap())
        .collect();
    assert_eq!(then, ["Add an enquiry", "Enquiries", "{{count}} enquiries"]);
    assert_eq!(
        w.call(Method::POST, "rename", words.clone(), &w.member)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.call(Method::POST, "rename", json!({ "from": "lead" }), &w.owner)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let only = json!({ "from": "lead", "to": "enquiry", "ids": [id_of("Leads")] });
    assert_eq!(w.send(Method::POST, "rename", only).await["changed"], 1);
    // The Hindi text was for the other word.
    assert_eq!(w.state("Leads").await, "outdated");
    assert_eq!(w.send(Method::POST, "rename", words).await["changed"], 2);
    w.send(Method::POST, "publish", json!({})).await;
    let english = w.events("localization.texts-crm.snapshot").await;
    let english = english
        .iter()
        .find(|e| e["data"]["locale"] == "en")
        .unwrap();
    assert_eq!(english["data"]["texts"]["Leads"], "Enquiries");
    assert_eq!(
        english["data"]["texts"]["{{count}} leads"],
        json!({ "one": "{{count}} enquiry", "other": "{{count}} enquiries" })
    );

    // It still fits.
    let fits = json!({ "language": "hi", "ids": [id_of("Leads")], "approve": true });
    assert_eq!(
        w.send(Method::POST, "texts/review", fits).await["changed"],
        1
    );
    assert_eq!(w.state("Leads").await, "approved");
    let page = w
        .get("texts?language=hi&portal=crm&q=enquiries&kind=module")
        .await;
    assert_eq!(
        (&page["total"], &page["items"][0]["wording"]),
        (&json!(1), &json!("Enquiries"))
    );
}

#[tokio::test]
async fn ai_translates_what_is_missing() {
    let w = world().await;
    let order = json!({ "language": "hi", "portal": "crm" });
    assert_eq!(
        w.call(Method::POST, "translate", order.clone(), &w.owner)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    w.hindi().await;
    w.translate("Leads", json!("लीड्स"), true).await;
    let word = json!({ "values": { "term": "New", "rule": "keep" } });
    w.h.call(
        Method::POST,
        "/api/o/acme/m/glossary",
        Some(word),
        Some(&w.owner),
    )
    .await;

    let (s, job) = w
        .call(Method::POST, "translate", order.clone(), &w.member)
        .await;
    assert_eq!(
        (s, &job["total"], &job["label"]),
        (
            StatusCode::CREATED,
            &json!(4),
            &json!("Translate into Hindi")
        )
    );
    assert_eq!(
        w.call(Method::POST, "translate", order.clone(), &w.owner)
            .await
            .0,
        StatusCode::BAD_REQUEST,
        "one at a time"
    );
    // The texts go in the order of their ids.
    let mut texts = ["Add a lead", "New", "{{count}} leads", "Deleted {{name}}"];
    texts.sort_by_key(|t| id_of(t));
    let answers: Vec<Value> = texts
        .iter()
        .enumerate()
        .filter_map(|(i, t)| match *t {
            "Add a lead" => Some(json!({ "n": i + 1, "text": "लीड जोड़ें" })),
            "New" => Some(json!({ "n": i + 1, "text": "नया" })),
            "{{count}} leads" => {
                Some(json!({ "n": i + 1, "forms": { "one": "एक लीड", "other": "{{count}} लीड्स" } }))
            }
            _ => None,
        })
        .collect();
    let answer = json!({ "translations": answers }).to_string();
    let (_, _) = futures::join!(w.h.run_jobs(), w.h.ai_reply("acme", Ok(&answer), 100));
    w.h.run_jobs().await;
    let (_, job) =
        w.h.call(
            Method::GET,
            &format!("/api/o/acme/jobs/{}", job["id"].as_str().unwrap()),
            None,
            Some(&w.owner),
        )
        .await;
    assert_eq!(
        (&job["status"], &job["succeeded"], &job["failed"]),
        (&json!("completed"), &json!(2), &json!(2)),
        "{job}"
    );
    let why = job["failures"].to_string();
    assert!(
        why.contains("left this one out") && why.contains("should stay as it is"),
        "{why}"
    );
    assert_eq!(w.state("Add a lead").await, "review");
    let page = w.get("texts?language=hi&portal=crm&state=review").await;
    assert_eq!(
        (&page["total"], &page["items"][0]["translation"]["origin"]),
        (&json!(2), &json!("ai"))
    );

    // Chosen texts are translated again; a refused AI call fails the job with the reason.
    let again = json!({ "language": "hi", "ids": [id_of("Leads")] });
    let job = w.send(Method::POST, "translate", again).await;
    futures::join!(
        w.h.run_jobs(),
        w.h.ai_reply("acme", Err("No model is connected."), 0)
    );
    let (_, job) =
        w.h.call(
            Method::GET,
            &format!("/api/o/acme/jobs/{}", job["id"].as_str().unwrap()),
            None,
            Some(&w.owner),
        )
        .await;
    assert_eq!(job["status"], "failed");
    for bad in [
        json!({ "language": "en" }),
        json!({ "language": "hi", "ids": vec!["x"; 501] }),
        json!({ "language": "hi", "ids": ["x"] }),
    ] {
        assert_eq!(
            w.call(Method::POST, "translate", bad, &w.owner).await.0,
            StatusCode::BAD_REQUEST
        );
    }
}

#[tokio::test]
async fn new_texts_are_translated_by_themselves() {
    let w = world().await;
    let jobs = async || {
        let (_, b) =
            w.h.call(Method::GET, "/api/o/acme/jobs", None, Some(&w.owner))
                .await;
        b["total"].as_i64().unwrap()
    };
    let due = async || {
        portal_engine::schedule::due_now(&w.h.records, "translate-new")
            .await
            .unwrap();
        w.h.run_schedules().await;
    };
    w.hindi().await;
    due().await;
    assert_eq!(jobs().await, 0);
    w.send(
        Method::PUT,
        "languages",
        languages(1, "hi", &json!({ "autoTranslate": true })),
    )
    .await;
    due().await;
    assert_eq!(jobs().await, 1);
    let (_, b) =
        w.h.call(Method::GET, "/api/o/acme/jobs", None, Some(&w.owner))
            .await;
    let path = format!(
        "/api/o/acme/jobs/{}/cancel",
        b["items"][0]["id"].as_str().unwrap()
    );
    w.h.call(Method::POST, &path, None, Some(&w.owner)).await;
    // The same texts are not tried twice; a new one is.
    due().await;
    assert_eq!(jobs().await, 1);
    w.told(
        "hr",
        "HR",
        "b",
        json!([{ "text": "Holiday", "uses": [{ "place": "", "kind": "screen" }] }]),
    )
    .await;
    due().await;
    assert_eq!(jobs().await, 2);
}

#[tokio::test]
async fn texts_go_out_and_come_back_as_files() {
    let w = world().await;
    w.hindi().await;
    w.translate("Leads", json!("लीड्स"), true).await;
    w.translate(
        "{{count}} leads",
        json!({ "one": "एक लीड", "other": "{{count}} लीड्स" }),
        false,
    )
    .await;
    let file = async |path: &str| {
        let path = format!("/api/o/acme/l10n/{path}");
        let res =
            w.h.raw(
                Method::GET,
                &path,
                axum::body::Body::empty(),
                None,
                Some(&w.member),
            )
            .await;
        let name = res.headers()["content-disposition"]
            .to_str()
            .unwrap()
            .to_owned();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        (name, bytes)
    };
    let (name, csv) = file("export?language=hi&portal=crm&format=csv").await;
    assert!(name.contains("texts-hi.csv"));
    let sheet = portal_engine::sheets::read(&csv, "texts-hi.csv").unwrap();
    assert_eq!(
        (sheet.rows.len(), sheet.headers[5].as_str()),
        (5, "translation")
    );
    let counted = sheet
        .rows
        .iter()
        .find(|r| r[2] == "{{count}} leads")
        .unwrap();
    assert_eq!(
        (
            counted[5].as_str(),
            counted[7].as_str(),
            counted[11].as_str()
        ),
        ("{{count}} लीड्स", "एक लीड", "review")
    );
    let (_, body) = file("export?language=hi&portal=crm&state=approved&format=json").await;
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        body["texts"],
        json!([{ "id": id_of("Leads"), "english": "Leads", "one": null, "value": "लीड्स", "state": "approved" }])
    );

    let rows = json!({ "language": "hi", "rows": [
        { "id": id_of("Leads"), "value": "लीड्स" },
        { "english": "Add a lead", "value": "लीड जोड़ें" },
        { "english": "Deleted {{name}}", "value": "हटाया" },
        { "english": "Nobody says this", "value": "x" },
    ] });
    let (s, b) = w
        .call(Method::POST, "import", rows.clone(), &w.member)
        .await;
    assert_eq!(
        (s, &b["saved"], &b["same"]),
        (StatusCode::OK, &json!(1), &json!(1))
    );
    assert_eq!(
        b["failed"],
        json!([
            { "row": 2, "error": "Keep {{name}} in the translation." }, { "row": 3, "error": "No portal shows this text." },
        ])
    );
    assert_eq!(w.state("Add a lead").await, "review");
    let mut approved = rows;
    approved["approve"] = json!(true);
    assert_eq!(
        w.call(Method::POST, "import", approved.clone(), &w.member)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(w.send(Method::POST, "import", approved).await["saved"], 1);
    assert_eq!(w.state("Add a lead").await, "approved");
    let row = json!({ "id": "x", "value": "y" });
    for (bad, want) in [
        (
            json!({ "language": "hi", "rows": vec![row; 501] }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "language": "fr", "rows": [] }),
            StatusCode::NOT_FOUND,
        ),
    ] {
        assert_eq!(w.call(Method::POST, "import", bad, &w.owner).await.0, want);
    }
    let none = json!({ "language": "hi", "approve": true });
    assert_eq!(
        w.call(Method::POST, "texts/review", none, &w.owner).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn a_portal_that_starts_gets_what_was_published() {
    let w = world().await;
    w.hindi().await;
    w.translate("Leads", json!("लीड्स"), true).await;
    w.send(Method::POST, "publish", json!({})).await;
    w.translate("Leads", json!("ग्राहक"), true).await;
    let chosen = json!({ "email": "max@acme.com", "language": "hi", "at": "2026-12-01T00:00:00Z" });
    w.h.send(Envelope::new(
        "crm.person-languages.updated",
        "crm",
        "",
        "",
        0,
        chosen,
    ))
    .await;
    // What was sent has left the outbox since.
    let outbox = w.h.records.db.collection::<Document>(OUTBOX);
    outbox.delete_many(doc! {}).await.unwrap();

    let ask = Envelope::new(
        "platform.snapshot.requested",
        "crm",
        "",
        "",
        0,
        json!({ "portal": "crm" }),
    );
    w.h.send(ask.clone()).await;
    w.h.send(ask).await;
    let texts = w.events("localization.texts-crm.snapshot").await;
    assert_eq!(
        (texts.len(), &texts[0]["data"]["texts"]["Leads"]),
        (1, &json!("लीड्स")),
        "what waits is not told"
    );
    assert_eq!(texts[0]["id"], "texts-acme-crm-hi-1");
    assert_eq!(w.events("localization.languages.snapshot").await.len(), 1);
    let people = w.events("localization.people.snapshot").await;
    assert_eq!(people[0]["data"]["people"][0]["language"], "hi");

    // Hindi switched off: a portal that starts does not get it.
    outbox.delete_many(doc! {}).await.unwrap();
    let mut off = languages(1, "en", &json!({}));
    off["languages"][1]["on"] = json!(false);
    w.send(Method::PUT, "languages", off).await;
    w.h.send(Envelope::new(
        "platform.snapshot.requested",
        "crm",
        "",
        "",
        0,
        json!({ "portal": "crm" }),
    ))
    .await;
    assert_eq!(w.event("localization.texts-crm.snapshot").await, None);
}

#[tokio::test]
async fn the_catalog_follows_the_portals_and_the_lists_of_the_organization() {
    let w = world().await;
    w.hindi().await;
    let list = json!({ "title": "Sources", "list": "sources", "savedAt": "2026-12-01", "options": [{ "value": "fair", "label": "Trade fair" }, { "value": "x", "label": "42" }] });
    w.h.send(Envelope::new(
        "crm.option-lists.updated",
        "crm",
        "acme",
        "",
        0,
        list,
    ))
    .await;
    let found = w.get("texts?language=hi&q=trade").await;
    assert_eq!(
        (&found["total"], &found["items"][0]["text"]),
        (&json!(1), &json!("Trade fair"))
    );
    w.translate("Trade fair", json!("मेला"), true).await;
    w.send(Method::POST, "publish", json!({})).await;
    let crm = w.event("localization.texts-crm.snapshot").await.unwrap();
    assert_eq!(crm["data"]["texts"]["Trade fair"], "मेला");
    let (_, b) =
        w.h.call(
            Method::GET,
            &format!("/api/o/other/l10n/texts/{}", id_of("Trade fair")),
            None,
            Some(&w.stranger),
        )
        .await;
    assert_eq!(b["error"], "This text is no longer used.");

    // A newer version of CRM without "Leads"; an older word that comes late changes nothing.
    let mut late = Envelope::new(
        "crm.screen-texts.snapshot",
        "crm",
        "",
        "",
        0,
        json!({ "title": "CRM", "hash": "0", "texts": [] }),
    );
    late.occurred_at = "2020-01-01T00:00:00Z".into();
    w.h.send(late).await;
    assert_eq!(w.get("texts?language=hi&portal=crm").await["total"], 5);
    w.told(
        "crm",
        "CRM",
        "b",
        json!([{ "text": "Prospects", "uses": [{ "place": "", "kind": "menu" }] }]),
    )
    .await;
    let page = w.get("texts?language=hi&portal=crm").await;
    assert_eq!(
        (&page["total"], &page["items"][0]["text"]),
        (&json!(1), &json!("Prospects"))
    );
}

#[tokio::test]
async fn an_ai_app_does_the_same() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let org = |v: Value| {
        let mut v = v;
        v["org"] = json!("acme");
        v
    };
    let write = |v: Value| {
        let mut v = org(v);
        v["reason"] = json!("Testing the languages.");
        v["confirm"] = json!(true);
        v
    };
    let add = json!({ "languages": [{ "code": "en", "on": true }, { "code": "hi", "on": true }, { "code": "xx", "name": "Own", "nativeName": "Owno", "on": false }], "default": "en" });
    let b = mcp.call("save_languages", write(add)).await.unwrap();
    assert_eq!(
        (&b["languages"][1]["nativeName"], &b["languages"][2]["name"]),
        (&json!("हिन्दी"), &json!("Own"))
    );
    let b = mcp
        .call(
            "list_texts",
            org(json!({ "language": "hi", "portal": "hr" })),
        )
        .await
        .unwrap();
    assert_eq!(b["total"], 2);
    let leads = id_of("Leads");
    let mut save = write(json!({ "text": leads, "language": "hi", "value": "लीड्स" }));
    save.as_object_mut().unwrap().remove("confirm");
    let b = mcp.call("save_translation", save).await.unwrap();
    assert_eq!(b["translation"]["state"], "review");
    let b = mcp
        .call(
            "review_translations",
            write(json!({ "language": "hi", "allOf": "all", "approve": true })),
        )
        .await
        .unwrap();
    assert_eq!(b["changed"], 1);
    let b = mcp
        .call(
            "preview_rename",
            org(json!({ "from": "Lead", "to": "Enquiry" })),
        )
        .await
        .unwrap();
    assert!(b["items"].as_array().unwrap().len() >= 3);
    mcp.call(
        "rename_word",
        write(json!({ "from": "Lead", "to": "Enquiry", "portal": "crm" })),
    )
    .await
    .unwrap();
    let b = mcp
        .call("get_text", org(json!({ "text": leads })))
        .await
        .unwrap();
    assert_eq!(
        (&b["wording"], b["history"].as_array().unwrap().len()),
        (&json!("Enquiries"), 3)
    );
    let b = mcp
        .call("publish_translations", write(json!({ "note": "By AI" })))
        .await
        .unwrap();
    assert_eq!(b["languages"], json!(["en", "hi"]));
    let b = mcp.call("list_languages", org(json!({}))).await.unwrap();
    assert_eq!(b["languages"][1]["coverage"]["outdated"], 1);
    let mut order = write(json!({ "language": "hi", "portal": "hr" }));
    order.as_object_mut().unwrap().remove("confirm");
    let b = mcp.call("translate_texts", order).await.unwrap();
    assert_eq!(b["total"], 2);

    // A member's app may suggest, not approve.
    let everyone = json!({ "keys": [], "connections": [], "settings": [{ "org": "acme", "who": "everyone", "version": 1 }] });
    let allow = Envelope::new(portal_engine::mcp_access::EVENT, "mcp", "", "", 0, everyone);
    w.h.send(allow).await;
    let mut mine = w.h.mcp_as("acme", "max@acme.com", true).await;
    let mut save = write(
        json!({ "text": id_of("Payslip"), "language": "hi", "value": "पर्ची", "approve": true }),
    );
    save.as_object_mut().unwrap().remove("confirm");
    assert!(mine.call("save_translation", save.clone()).await.is_err());
    save["approve"] = json!(false);
    let b = mine.call("save_translation", save).await.unwrap();
    assert_eq!(b["translation"]["state"], "review");
    assert!(
        mine.call("rename_word", write(json!({ "from": "a", "to": "b" })))
            .await
            .is_err()
    );
}

/// English that is reworded in code: an organization's own words and translations move along, everybody else reads the
/// new words, and nothing moves onto a text that means something else.
#[tokio::test]
async fn a_new_default_text_keeps_what_people_wrote() {
    let w = world().await;
    w.hindi().await;
    let screen = |text: &str| json!({ "text": text, "uses": [{ "place": "", "kind": "screen" }] });
    let field =
        |text: &str, at: &str| json!({ "text": text, "uses": [{ "place": at, "kind": "field" }] });
    let first = json!([
        field("Lead minder", "leads.owner"),
        field("Wanted by", "leads.due"),
        field("{{n}} open", "leads.open"),
        screen("Lead title")
    ]);
    w.told("crm", "CRM", "b", first).await;
    let own = |text: &str, language: &str| format!("texts/{}/{language}", id_of(text));
    let say = |value: &str| json!({ "value": value, "approve": true });
    w.send(Method::PUT, &own("Lead minder", "en"), say("Seller"))
        .await;
    w.translate("Lead minder", json!("विक्रेता"), true).await;
    w.translate("Wanted by", json!("देय"), true).await;
    w.translate("{{n}} open", json!("{{n}} खुले"), true).await;
    // The other organization wrote for the same text, and has its own row moved.
    let theirs = format!("/api/o/other/l10n/{}", own("Lead minder", "en"));
    let (s, b) =
        w.h.call(Method::PUT, &theirs, Some(say("Keeper")), Some(&w.stranger))
            .await;
    assert_eq!(s, StatusCode::OK, "{b}");

    let next = json!([
        field("Lead carer", "leads.owner"),
        field("Lead title", "leads.due"),
        field("Open ones", "leads.open"),
        screen("Lead title")
    ]);
    w.told("crm", "CRM", "c", next).await;
    let row = async |text: &str| w.get(&format!("texts/{}", id_of(text))).await.to_string();
    let moved = row("Lead carer").await;
    assert!(
        moved.contains("Seller") && moved.contains("विक्रेता"),
        "{moved}"
    );
    assert!(!moved.contains("Keeper"), "{moved}");
    // Written for "Seller", and that still stands.
    assert_eq!(w.state("Lead carer").await, "approved");
    let history = w
        .get(&format!(
            "texts/{}/history?language=en",
            id_of("Lead carer")
        ))
        .await;
    assert!(history.to_string().contains("Seller"), "{history}");
    let path = format!("/api/o/other/l10n/texts/{}", id_of("Lead carer"));
    let (_, b) = w.h.call(Method::GET, &path, None, Some(&w.stranger)).await;
    assert!(
        b.to_string().contains("Keeper") && !b.to_string().contains("Seller"),
        "{b}"
    );
    // "Lead title" was there before, and the placeholder is gone from the other one.
    assert_eq!(w.state("Lead title").await, "missing");
    assert_eq!(w.state("Open ones").await, "missing");

    // Without words of its own for it, the translation has to be checked again, and what was written since stays.
    w.translate("Open ones", json!("खुले"), true).await;
    let last = json!([
        field("Lead carer", "leads.owner"),
        field("Lead title", "leads.due"),
        field("Still open", "leads.open"),
        screen("Lead title")
    ]);
    w.told("crm", "CRM", "d", last).await;
    assert_eq!(w.state("Still open").await, "outdated");
    w.h.drop().await;
}
