//! Partner pages end to end: the team's one click, the settings, and what a partner asks through the Client portal.

use crate::partner_pages::ask::{REQUEST, STATE};
use crate::partner_pages::setup::SNAPSHOT;
use crate::tests::{ADMIN, ORG, World, world_with};
use crate::tests_sites::tool;
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const CREATED: StatusCode = StatusCode::CREATED;
const REFUSED: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const CONFLICT: StatusCode = StatusCode::CONFLICT;
const KIRAN: &str = "kiran@partner.in";

impl World {
    async fn partner_told(&self, action: &str, id: &str, values: Value) {
        let data = json!({ "id": id, "values": values });
        let kind = format!("admin.partners.{action}");
        self.h
            .send(Envelope::new(&kind, "admin", ORG, "", 0, data))
            .await;
    }

    async fn click(&self, partner: &str) -> (StatusCode, Value) {
        let body = Some(json!({ "partner": partner }));
        self.call(&self.member, Method::POST, "/partner-pages", body)
            .await
    }

    async fn page_setup(&self, values: Value) -> (StatusCode, Value) {
        let body = Some(json!({ "values": values }));
        self.call(&self.admin, Method::PUT, "/partner-page-setup", body)
            .await
    }

    async fn rows(&self) -> Vec<Value> {
        let (st, b) = self
            .call(&self.member, Method::GET, "/partner-pages", None)
            .await;
        assert_eq!(st, OK, "{b}");
        b["items"].as_array().unwrap().clone()
    }

    /// A partner asks through the Client portal; the answer they get.
    async fn asks(&self, email: &str, action: &str, page: Value) -> Value {
        let values = json!({ "request": "r1", "action": action, "email": email, "name": "Kiran Foods", "page": page });
        let data = json!({ "values": values });
        self.h
            .send(Envelope::new(REQUEST, "client", ORG, email, 0, data))
            .await;
        self.h.told(STATE).await.pop().unwrap_or_default()
    }

    /// The page's own event comes back to this portal; what the partner is told then.
    async fn state_of(&self, page: &str) -> Value {
        let ev = Envelope::new(
            "website.pages.updated",
            "website",
            ORG,
            "",
            0,
            json!({ "id": page }),
        );
        self.h.send(ev).await;
        self.h.told(STATE).await.pop().unwrap_or_default()
    }

    /// What a visitor sees at a path; the status and the HTML.
    async fn seen(&self, path: &str) -> (StatusCode, String) {
        let url = format!("/sites/main/page?path={path}");
        let (st, b) = self.public(Method::GET, &url, None).await;
        (st, b["html"].as_str().unwrap_or_default().to_owned())
    }

    async fn mails_to(&self, to: &str) -> usize {
        let any = serde_json::Map::new();
        let all = self.h.records.all(ORG, "notices", &any).await.unwrap();
        all.iter().filter(|n| n.values["email"] == to).count()
    }
}

fn kiran() -> Value {
    json!({ "name": "Kiran Foods", "email": "Kiran@Partner.in", "type": ["supplier"], "status": "active",
        "phone": "+919800000000", "notes": "Slow to pay", "website": "https://kiran.in", "since": "2024-03-01", "commissionPercent": 12 })
}

#[tokio::test]
async fn one_click_makes_a_page_from_what_is_known() {
    let w = world_with(true).await;
    w.partner_told("created", "p1", kiran()).await;
    let (st, b) = w.click("p1").await;
    assert_eq!(st, REFUSED, "{b}");
    let site = w
        .seed(
            "sites",
            json!({ "name": "Main", "key": "main", "active": true }),
        )
        .await;
    let (st, b) = w.click("p1").await;
    assert_eq!(st, CREATED, "{b}");
    assert_eq!(b["status"], "draft");
    assert_eq!(b["path"], "/partners/kiran-foods");
    assert_eq!(
        w.seen("/partners/kiran-foods").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(w.click("p1").await.0, CONFLICT);
    assert_eq!(w.click("p9").await.0, StatusCode::NOT_FOUND);

    let id = b["page"].as_str().unwrap().to_owned();
    let doc = format!("/documents/pages/{id}");
    let (_, d) = w.call(&w.member, Method::GET, &doc, None).await;
    let html = d["draft"]["html"].as_str().unwrap();
    assert!(html.contains("Supplier partner of Acme since 1 Mar 2024."));
    assert!(html.contains("https://kiran.in"));
    for private in ["9800000000", "Slow", "partner.in"] {
        assert!(!html.contains(private), "{private}");
        assert!(!json!(w.rows().await).to_string().contains(private));
    }
    let blocks = d["draft"]["blocks"].as_str().unwrap();
    assert!(blocks.contains("\"type\":\"heading\""));

    // The settings: who changes them, what they take, and what they do.
    let (st, _) = w
        .call(
            &w.member,
            Method::PUT,
            "/partner-page-setup",
            Some(json!({ "values": {} })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let wrong =
        json!({ "site": "none", "path": "/", "start": "x", "partnerAsks": "x", "alertEmail": "x" });
    let (st, b) = w.page_setup(wrong).await;
    assert_eq!(st, REFUSED);
    assert_eq!(b["fields"].as_object().unwrap().len(), 5, "{b}");
    let (st, b) = w
        .page_setup(json!({ "site": site, "path": "/friends", "start": "published" }))
        .await;
    assert_eq!(st, OK, "{b}");
    let old = json!({ "values": {}, "version": 0 });
    let (st, _) = w
        .call(&w.admin, Method::PUT, "/partner-page-setup", Some(old))
        .await;
    assert_eq!(st, CONFLICT);
    let (_, b) = w
        .call(&w.member, Method::GET, "/partner-page-setup", None)
        .await;
    assert_eq!(
        (&b["canEdit"], &b["sites"][0]["name"]),
        (&json!(false), &json!("Main"))
    );
    assert_eq!(w.h.told(SNAPSHOT).await.len(), 1);

    // The same name gets an address of its own, and is live at once.
    w.seed(
        "pages",
        json!({ "title": "x", "site": site, "path": "/friends/kiran-foods" }),
    )
    .await;
    let mut two = kiran();
    two["email"] = json!("");
    two["website"] = json!("javascript:alert(1)");
    w.partner_told("created", "p2", two).await;
    let mut meera = w.h.mcp_as(ORG, ADMIN, true).await;
    let sure = json!({ "partner": "p2", "reason": "Asked to", "confirm": true });
    let made = tool(&mut meera, "make_partner_page", sure).await;
    assert_eq!(made["path"], "/friends/kiran-foods-2");
    assert_eq!(made["status"], "published");
    let (st, html) = w.seen("/friends/kiran-foods-2").await;
    assert_eq!(st, OK);
    assert!(!html.contains("javascript"));

    // Deleted: one more click makes it again.
    let del = format!("/m/pages/{id}?version=1");
    let (st, b) = w.call(&w.admin, Method::DELETE, &del, None).await;
    assert!(st.is_success(), "{b}");
    assert!(w.rows().await[0]["page"].is_null() || w.rows().await[1]["page"].is_null());
    assert_eq!(w.click("p1").await.0, CREATED);

    // Two clicks at once make one page.
    let mut three = kiran();
    three["name"] = json!("写真");
    three["email"] = json!("three@partner.in");
    w.partner_told("created", "p3", three).await;
    let (a, b) = tokio::join!(w.click("p3"), w.click("p3"));
    let made = [&a, &b].iter().filter(|r| r.0 == CREATED).count();
    assert_eq!(made, 1, "{a:?} {b:?}");
    let list = tool(&mut meera, "list_partner_pages", json!({})).await;
    let rows = list["items"].as_array().unwrap();
    let paths: Vec<&str> = rows
        .iter()
        .filter_map(|r| r["page"]["path"].as_str())
        .collect();
    assert!(paths.contains(&"/friends/partner"), "{paths:?}");
    w.partner_told("deleted", "p3", json!({})).await;
    assert_eq!(w.rows().await.len(), 3, "its page is still listed");
    let set = json!({ "alertEmail": "team@acme.com", "reason": "Asked to", "confirm": true });
    let set = tool(&mut meera, "save_partner_page_setup", set).await;
    assert_eq!(set["setup"]["path"], "/friends");
    let got = tool(&mut meera, "get_partner_page_setup", json!({})).await;
    assert_eq!(got["setup"]["alertEmail"], "team@acme.com");

    // More than one site: somebody has to choose.
    w.seed(
        "sites",
        json!({ "name": "Other", "key": "other", "active": true }),
    )
    .await;
    w.page_setup(json!({ "site": "" })).await;
    w.partner_told("created", "p4", json!({ "name": "Four" }))
        .await;
    let (st, b) = w.click("p4").await;
    assert_eq!(st, REFUSED, "{b}");
    w.h.drop().await;
}

#[tokio::test]
async fn a_partner_makes_a_page_through_the_client_portal() {
    let w = world_with(true).await;
    w.seed(
        "sites",
        json!({ "name": "Main", "key": "main", "active": true, "domains": ["acme.com"] }),
    )
    .await;
    let page = json!({ "headline": "Fresh bread", "about": "We bake.", "services": ["Bread", " "], "city": "Pune",
        "email": "hello@kiran.in", "phone": "+91 98765-43210" });
    let no = w.asks(KIRAN, "save", page.clone()).await;
    assert_eq!(no["problem"], "Partners cannot make a page here.");
    w.page_setup(json!({ "partnerAsks": "review", "alertEmail": "team@acme.com" }))
        .await;
    let wrong = json!({ "headline": "x".repeat(161), "services": ["x".repeat(81)], "website": "kiran", "email": "x",
        "phone": "call me", "pictureUrl": "http://kiran.in/a.png" });
    let no = w.asks(KIRAN, "save", wrong).await;
    assert_eq!(no["fields"].as_object().unwrap().len(), 6, "{no}");

    // It waits for the team, who hears of it once.
    for _ in 0..2 {
        let yes = w.asks(KIRAN, "save", page.clone()).await;
        assert_eq!(
            (&yes["ok"], &yes["request"]),
            (&json!(true), &json!("r1")),
            "{yes}"
        );
    }
    assert_eq!(w.mails_to("team@acme.com").await, 1);
    let rows = w.rows().await;
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (&rows[0]["asked"], &rows[0]["partner"]),
        (&json!(true), &Value::Null)
    );
    let id = rows[0]["page"]["page"].as_str().unwrap().to_owned();
    let state = w.state_of(&id).await;
    assert_eq!(
        (&state["status"], &state["url"]),
        (&json!("draft"), &Value::Null)
    );
    assert_eq!(state["page"]["phone"], "+919876543210");
    let no = w.asks(KIRAN, "hide", json!({})).await;
    assert_eq!(no["problem"], "Your page is not public.");

    let publish = format!("/documents/pages/{id}/publish");
    w.call(&w.member, Method::POST, &publish, None).await;
    let state = w.state_of(&id).await;
    assert_eq!(state["url"], "https://acme.com/partners/kiran-foods");
    assert!(
        w.seen("/partners/kiran-foods")
            .await
            .1
            .contains("Fresh bread")
    );

    // New words wait too; the old ones stay public.
    let mut next = page.clone();
    next["headline"] = json!("Fresher bread");
    w.asks(KIRAN, "save", next.clone()).await;
    assert!(
        w.seen("/partners/kiran-foods")
            .await
            .1
            .contains("Fresh bread")
    );
    assert_eq!(w.state_of(&id).await["changes"], true);
    assert_eq!(w.mails_to("team@acme.com").await, 2);

    // Once it may go live by itself, it does; also after the partner took it down.
    w.page_setup(json!({ "partnerAsks": "publish" })).await;
    w.asks(KIRAN, "save", next.clone()).await;
    assert!(
        w.seen("/partners/kiran-foods")
            .await
            .1
            .contains("Fresher bread")
    );
    assert_eq!(w.asks(KIRAN, "hide", json!({})).await["ok"], true);
    assert_eq!(
        w.seen("/partners/kiran-foods").await.0,
        StatusCode::NOT_FOUND
    );
    let state = w.state_of(&id).await;
    assert_eq!(
        (&state["status"], &state["note"]),
        (&json!("hidden"), &json!("The partner took it down"))
    );
    w.asks(KIRAN, "save", next.clone()).await;
    assert_eq!(w.seen("/partners/kiran-foods").await.0, OK);

    // What the team takes down stays down until the team looks.
    let version = w.record("pages", &id).await["version"].clone();
    let mut values = w.record("pages", &id).await["values"].clone();
    values["status"] = json!("draft");
    values["hiddenReason"] = json!("Wrong prices");
    let body = json!({ "values": values, "version": version });
    let (st, b) = w
        .call(&w.admin, Method::PUT, &format!("/m/pages/{id}"), Some(body))
        .await;
    assert_eq!(st, OK, "{b}");
    w.asks(KIRAN, "save", page.clone()).await;
    assert_eq!(
        w.seen("/partners/kiran-foods").await.0,
        StatusCode::NOT_FOUND
    );

    // Nor does a partner overwrite what the team designed.
    let doc = format!("/documents/pages/{id}");
    let (_, d) = w.call(&w.admin, Method::GET, &doc, None).await;
    let mine = json!({ "html": "<h1>Ours</h1>", "baseUpdatedAt": d["updatedAt"] });
    let (st, b) = w
        .call(&w.admin, Method::PUT, &format!("{doc}/draft"), Some(mine))
        .await;
    assert_eq!(st, OK, "{b}");
    let no = w.asks(KIRAN, "save", page.clone()).await;
    assert!(
        no["problem"]
            .as_str()
            .unwrap()
            .contains("The team has worked")
    );
    assert_eq!(w.state_of(&id).await["canChange"], false);

    // Someone else has no page, and what cannot be read is dropped.
    let no = w.asks("other@partner.in", "delete", json!({})).await;
    assert_eq!(no["problem"], "You have no page here.");
    assert_eq!(w.asks(KIRAN, "sell", json!({})).await["ok"], false);
    let before = w.h.told(STATE).await.len();
    w.asks("nobody", "save", json!({})).await;
    assert_eq!(w.h.told(STATE).await.len(), before);
    let none = Envelope::new(REQUEST, "client", ORG, "", 0, json!({}));
    w.h.send(none).await;

    assert_eq!(w.asks(KIRAN, "delete", json!({})).await["ok"], true);
    assert_eq!(w.state_of(&id).await["status"], "deleted");
    assert!(w.rows().await.is_empty());

    // The Client portal starts again and hears the settings.
    let told = w.h.told(SNAPSHOT).await.len();
    let hello = Envelope::new(
        "platform.snapshot.requested",
        "client",
        "",
        "",
        0,
        json!({}),
    );
    w.h.send(hello).await;
    let again = w.h.told(SNAPSHOT).await;
    assert_eq!(
        (again.len(), &again[told]["partnerAsks"]),
        (told + 1, &json!("publish"))
    );
    let left = w.h.records.db.collection::<Document>("_partner_pages");
    assert_eq!(left.count_documents(doc! {}).await.unwrap(), 1);
    w.h.drop().await;
}
