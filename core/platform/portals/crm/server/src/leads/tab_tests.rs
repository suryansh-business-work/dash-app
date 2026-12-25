//! The reminders calendar and the lead page's further tabs end to end against MongoDB (`TEST_MONGODB_URI`):
//! reminders, Logos & Images, Ask AI, social chats and form responses (from other portals' events), surveys with
//! their public page, website pages (against a local site), cleanup when a lead is deleted, and the MCP tools.

use super::support::Crew;
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

pub(super) use super::support::ORG;
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

pub(super) type World = Crew;

pub(super) trait Lead {
    async fn lead(&self, extra: Value) -> String;
}

impl Lead for World {
    async fn lead(&self, extra: Value) -> String {
        self.create(
            json!({
                "name": "Blue Cafe",
                "category": "Cafe",
                "city": "Lucknow",
                "leadType": "business",
                "contacts": [{ "name": "Asha", "role": "Owner", "phone": "+91 98765 43210", "whatsapp": "", "email": "asha@blue.in" }],
                "profile": { "handle": "@bluecafe" },
            }),
            extra,
        )
        .await
    }
}

pub(super) async fn world(events: bool) -> World {
    Crew::new(events, false).await
}

/// A small website on 127.0.0.1: a sitemap index, pages, an image, a missing page and an off-site link.
async fn site() -> String {
    use axum::response::IntoResponse;
    use axum::routing::get;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let b = base.clone();
    let app = axum::Router::new()
        .route(
            "/sitemap.xml",
            get(move || {
                let b = b.clone();
                async move { format!("<sitemapindex><sitemap><loc>{b}/pages.xml</loc></sitemap></sitemapindex>") }
            }),
        )
        .route(
            "/pages.xml",
            get({
                let b = base.clone();
                move || {
                    let b = b.clone();
                    async move {
                        format!("<urlset><url><loc>{b}/</loc></url><url><loc>{b}/menu</loc></url><url><loc>{b}/gone</loc></url><url><loc>https://elsewhere.example/x</loc></url></urlset>")
                    }
                }
            }),
        )
        .route("/", get(|| async { axum::response::Html("<html><head><title>Blue Cafe</title></head><body><p>Fresh tea &amp; coffee</p></body></html>") }))
        .route("/menu", get(|| async { axum::response::Html("<title>Menu</title><script>x()</script><h1>Menu</h1><p>Tea 20</p>") }))
        .route("/gone", get(|| async { (StatusCode::NOT_FOUND, "nope").into_response() }))
        .route("/logo.png", get(|| async { ([("content-type", "image/png")], PNG.to_vec()).into_response() }));
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    base
}

#[tokio::test]
async fn reminders_calendar_with_follow_ups_and_rules() {
    let w = world(false).await;
    let id = w.lead(json!({ "nextFollowUp": "2026-12-20" })).await;
    let (s, v) = w
        .call(
            &w.member,
            Method::POST,
            "/reminders",
            Some(json!({ "title": " ", "dueAt": "2026-12-18T10:00:00+05:30" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert_eq!(v["fields"]["title"], "Title is required");
    let (_, v) = w
        .call(
            &w.member,
            Method::POST,
            "/reminders",
            Some(json!({ "title": "Call" })),
        )
        .await;
    assert_eq!(v["fields"]["dueAt"], "Due date is required");
    let r = w
        .ok(&w.member, Method::POST, "/reminders", Some(json!({ "title": "Call Asha", "dueAt": "2026-12-18T10:00:00+05:30", "notes": "Menu", "lead": id })))
        .await;
    assert_eq!(r["status"], "pending");
    assert_eq!(r["dueAt"], "2026-12-18T04:30:00Z");
    assert_eq!(r["leadName"], "Blue Cafe");
    assert_eq!(r["entityType"], "business");
    let rid = r["id"].as_str().unwrap().to_owned();
    let general = w
        .ok(
            &w.member,
            Method::POST,
            "/reminders",
            Some(json!({ "title": "Plan week", "dueAt": "2026-12-19T09:00:00Z" })),
        )
        .await;
    assert_eq!(general["entityType"], "general");

    let cal = w
        .ok(
            &w.member,
            Method::GET,
            "/calendar?from=2026-12-01&to=2026-12-31",
            None,
        )
        .await;
    let items = cal["items"].as_array().unwrap();
    assert_eq!(items.len(), 3, "{cal}");
    assert_eq!(items[0]["title"], "Call Asha");
    assert_eq!(items[2]["kind"], "followup");
    assert_eq!(items[2]["lead"], id);
    let general_only = w
        .ok(
            &w.member,
            Method::GET,
            "/calendar?from=2026-12-01&to=2026-12-31&entityType=general",
            None,
        )
        .await;
    assert_eq!(general_only["items"].as_array().unwrap().len(), 1);
    let partner = w
        .ok(
            &w.member,
            Method::GET,
            "/calendar?from=2026-12-01&to=2026-12-31&entityType=partner",
            None,
        )
        .await;
    assert_eq!(partner["items"].as_array().unwrap().len(), 0);

    let done = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/reminders/{rid}/toggle"),
            None,
        )
        .await;
    assert_eq!(done["status"], "done");
    let only_done = w
        .ok(
            &w.member,
            Method::GET,
            "/calendar?from=2026-12-01&to=2026-12-31&status=done",
            None,
        )
        .await;
    assert_eq!(
        only_done["items"].as_array().unwrap().len(),
        1,
        "follow-ups are not done reminders"
    );
    let changed = w
        .ok(
            &w.member,
            Method::PUT,
            &format!("/reminders/{rid}"),
            Some(json!({ "title": "Call Asha again", "status": "pending" })),
        )
        .await;
    assert_eq!(changed["title"], "Call Asha again");
    assert_eq!(changed["status"], "pending");
    let mine = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/reminders?lead={id}"),
            None,
        )
        .await;
    assert_eq!(mine["items"].as_array().unwrap().len(), 1);
    w.ok(
        &w.member,
        Method::DELETE,
        &format!("/reminders/{rid}"),
        None,
    )
    .await;
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/reminders/{rid}/toggle"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn logos_and_images_upload_add_by_link_rename_move_and_go_with_the_lead() {
    let w = world(false).await;
    let base = site().await;
    let id = w.lead(json!({})).await;
    let (s, v) =
        w.h.upload(
            &format!("/api/o/{ORG}/media/leads/{id}/upload?group=logo&name=Main"),
            "main.png",
            PNG,
            Some(&w.member),
        )
        .await;
    assert!(s.is_success(), "{s} {v}");
    let added = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/media"),
            Some(json!({ "group": "image", "url": format!("{base}/logo.png") })),
        )
        .await;
    assert_eq!(added["name"], "logo.png");
    let item = added["id"].as_str().unwrap().to_owned();
    let (s, v) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/media"),
            Some(json!({ "group": "image", "url": format!("{base}/menu") })),
        )
        .await;
    assert!(!s.is_success(), "a page is not an image: {v}");
    let (s, v) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/leads/{id}/media/{item}"),
            Some(json!({ "name": "x".repeat(121) })),
        )
        .await;
    assert!(!s.is_success());
    assert_eq!(v["fields"]["name"], "Keep the name under 120 characters");
    w.ok(
        &w.member,
        Method::PUT,
        &format!("/leads/{id}/media/{item}"),
        Some(json!({ "name": "Shopfront", "group": "logo" })),
    )
    .await;
    let list = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/media"), None)
        .await;
    let logos = &list["groups"][0];
    assert_eq!(logos["id"], "logo");
    assert_eq!(logos["max"], 10);
    assert_eq!(logos["items"].as_array().unwrap().len(), 2);
    assert_eq!(list["groups"][1]["max"], 50);
    let view = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/view"), None)
        .await;
    assert_eq!(view["counts"]["media"], 2);

    // Website pages too, then the lead goes and takes both with it.
    w.h.records.coll("leads");
    let lead = w.h.records.get(ORG, "leads", &id).await.unwrap().unwrap();
    let (s, _) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("/leads/{id}/form?version={}", lead.version),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    use mongodb::bson::{Document, doc};
    let left =
        w.h.records
            .db
            .collection::<Document>("_media")
            .count_documents(doc! { "orgId": ORG, "record": &id })
            .await
            .unwrap();
    assert_eq!(left, 0);
    w.h.drop().await;
}

#[tokio::test]
async fn website_pages_scrape_the_sitemap_fetch_content_and_feed_the_context() {
    let w = world(false).await;
    let base = site().await;
    let none = w
        .lead(json!({ "name": "No Site", "contacts": [{ "name": "Ravi", "phone": "+91 91234 56780", "email": "ravi@nosite.in" }] }))
        .await;
    let (s, v) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/leads/{none}/website-pages"),
            Some(json!({ "limit": 5 })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        v["error"],
        "This lead has no website on record. Add one via Edit first."
    );

    let id = w.lead(json!({ "website": format!("{base}/") })).await;
    let out = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/website-pages"),
            Some(json!({ "limit": 500 })),
        )
        .await;
    assert_eq!(out["discovered"], 3, "{out}");
    assert_eq!(out["saved"], 3);
    let again = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/website-pages"),
            Some(json!({ "limit": 2 })),
        )
        .await;
    assert_eq!(again["saved"], 0);
    let list = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/leads/{id}/website-pages"),
            None,
        )
        .await;
    assert_eq!(
        list["limit"],
        json!({ "min": 1, "max": 200, "initial": 20 })
    );
    let pages = list["pages"].as_array().unwrap().clone();
    assert!(
        pages
            .iter()
            .all(|p| p["status"] == "DISCOVERED" && p["url"].as_str().unwrap().starts_with(&base))
    );
    let by = |suffix: &str| {
        pages
            .iter()
            .find(|p| p["url"].as_str().unwrap().ends_with(suffix))
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let menu = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/website-pages/{}/fetch", by("/menu")),
            None,
        )
        .await;
    assert_eq!(menu["status"], "FETCHED");
    assert_eq!(menu["title"], "Menu");
    assert_eq!(menu["contentText"], "Menu Menu Tea 20");
    let gone = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/website-pages/{}/fetch", by("/gone")),
            None,
        )
        .await;
    assert_eq!(gone["status"], "ERROR");
    assert_eq!(gone["error"], "HTTP 404");
    let (_, stats) = crate::leads::ai::context(&w.h.records, ORG, &id)
        .await
        .unwrap();
    let web = stats["stats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "website")
        .unwrap()
        .clone();
    assert_eq!(web["rows"], 1);
    w.ok(
        &w.member,
        Method::DELETE,
        &format!("/website-pages/{}", by("/gone")),
        None,
    )
    .await;
    let (s, _) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("/website-pages/{}", by("/gone")),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let view = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/view"), None)
        .await;
    assert_eq!(view["counts"]["websitePages"], 2);
    w.h.drop().await;
}

#[tokio::test]
async fn a_first_email_is_written_in_tones_reworded_and_sent() {
    let w = world(true).await;
    let id = w.lead(json!({})).await;
    let path = format!("/leads/{id}/cold-emails");
    let empty = w.ok(&w.member, Method::GET, &path, None).await;
    assert_eq!(
        (&empty["items"], empty["tones"].as_array().unwrap().len()),
        (&json!([]), 6)
    );
    let ask = json!({ "offer": "Menu photos", "brief": "Ask for a call", "tones": ["friendly", "direct"] });
    for (key, value) in [
        ("offer", json!(" ")),
        ("brief", json!("x".repeat(2001))),
        ("tones", json!(["rude"])),
    ] {
        let mut wrong = ask.clone();
        wrong[key] = value;
        let (s, v) = w.call(&w.member, Method::POST, &path, Some(wrong)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][key].is_string(), "{v}");
    }

    // A tone that was not asked for, or a version without words, is left out.
    let answer = json!({ "versions": [
        { "tone": "Friendly", "subject": "Hello Blue Cafe", "body": "Hi Asha" },
        { "tone": "direct", "subject": "Photos", "body": " " },
        { "tone": "bold", "subject": "Wow", "body": "Best photos" },
    ] })
    .to_string();
    let written = w.call(&w.member, Method::POST, &path, Some(ask.clone()));
    let ((s, out), _) = tokio::join!(written, w.h.ai_reply(ORG, Ok(&answer), 50));
    assert_eq!(s, StatusCode::OK, "{out}");
    let items = out["items"].as_array().unwrap();
    assert_eq!(
        (items.len(), &items[0]["tone"], &items[0]["offer"]),
        (1, &json!("friendly"), &json!("Menu photos"))
    );
    let draft = format!("{path}/{}", items[0]["id"].as_str().unwrap());
    let nothing = w.call(&w.member, Method::POST, &path, Some(ask));
    let ((s, _), _) = tokio::join!(nothing, w.h.ai_reply(ORG, Ok(r#"{ "versions": [] }"#), 50));
    assert_eq!(s, StatusCode::BAD_GATEWAY);

    let words = json!({ "subject": "Hello", "body": "Hi Asha, 2 photos?" });
    let saved = w.ok(&w.member, Method::PUT, &draft, Some(words)).await;
    assert_eq!(saved["body"], "Hi Asha, 2 photos?");
    let again = format!("{draft}/rewrite");
    let wish = Some(json!({ "wish": "Shorter" }));
    let change = w.call(&w.member, Method::POST, &again, wish.clone());
    let shorter = r#"{ "subject": "", "body": "2 photos?" }"#;
    let ((s, v), _) = tokio::join!(change, w.h.ai_reply(ORG, Ok(shorter), 20));
    assert_eq!(
        (s, &v["subject"], &v["body"]),
        (StatusCode::OK, &json!("Hello"), &json!("2 photos?")),
        "{v}"
    );

    // Sent from the compose window: marked so, and no longer changed by the AI.
    let email = json!({ "to": "asha@blue.in", "mode": "text", "subject": "Hello", "body": "2 photos?", "draft": saved["id"] });
    w.ok(
        &w.member,
        Method::POST,
        &format!("/leads/{id}/email"),
        Some(email),
    )
    .await;
    let list = w.ok(&w.member, Method::GET, &path, None).await;
    assert!(list["items"][0]["sentAt"].is_string(), "{list}");
    let (s, _) = w.call(&w.member, Method::POST, &again, wish).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.ok(&w.member, Method::DELETE, &draft, None).await;
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            &draft,
            Some(json!({ "subject": "a", "body": "b" })),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn ask_ai_answers_from_the_context_keeps_the_thread_and_tracks_proposals() {
    let w = world(true).await;
    let id = w.lead(json!({})).await;
    w.ok(
        &w.member,
        Method::POST,
        &format!("/leads/{id}/notes"),
        Some(json!({ "summary": "Visit", "bodyHtml": "<p>Wants a tasting menu</p>" })),
    )
    .await;
    let r = w
        .ok(
            &w.member,
            Method::POST,
            "/reminders",
            Some(json!({ "title": "Call Asha", "dueAt": "2026-12-18T10:00:00Z", "lead": id })),
        )
        .await;
    let rid = r["id"].as_str().unwrap().to_owned();
    let ctx = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/leads/{id}/ai/context"),
            None,
        )
        .await;
    assert_eq!(ctx["leadName"], "Blue Cafe");
    assert!(ctx["tokens"].as_u64().unwrap() > 0);
    let rows = |k: &str| {
        ctx["stats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["key"] == k)
            .unwrap()["rows"]
            .clone()
    };
    assert_eq!(rows("notes"), 1);
    assert_eq!(rows("reminders"), 1);

    let (s, v) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/ai"),
            Some(json!({ "message": "  " })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "A message is required");
    let (_, v) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/ai"),
            Some(json!({ "message": "x".repeat(4001) })),
        )
        .await;
    assert_eq!(v["error"], "Keep the message under 4000 characters");

    let path = format!("/leads/{id}/ai");
    let ask = w.call(
        &w.member,
        Method::POST,
        &path,
        Some(json!({ "message": "What next?" })),
    );
    let answer = json!({ "reply": "Send the tasting menu.", "actions": [
        { "type": "EMAIL_DRAFT", "to": "asha@blue.in", "subject": "Tasting menu", "body": "Hi Asha" },
        { "type": "CREATE_REMINDER", "title": "Follow up", "dueAt": "not a date" },
        { "type": "UPDATE_REMINDER", "reminderId": rid, "status": "done" },
        { "type": "UPDATE_REMINDER", "reminderId": "someone-elses" , "title": "x" },
    ] })
    .to_string();
    let reply = w.h.ai_reply(ORG, Ok(&answer), 50);
    let ((s, out), _) = tokio::join!(ask, reply);
    assert_eq!(s, StatusCode::OK, "{out}");
    let actions = out["message"]["actions"].as_array().unwrap();
    assert_eq!(actions.len(), 2, "invalid proposals are dropped: {out}");
    assert_eq!(actions[0]["type"], "EMAIL_DRAFT");
    assert_eq!(
        actions[1]["payload"],
        json!({ "reminderId": rid, "status": "done" })
    );
    let mid = out["message"]["id"].as_str().unwrap().to_owned();
    let aid = actions[0]["id"].as_str().unwrap().to_owned();
    let done = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/ai/{mid}/actions/{aid}"),
            Some(json!({ "status": "DONE", "resultMessage": "Sent." })),
        )
        .await;
    assert_eq!(done["status"], "DONE");
    let thread = w.ok(&w.member, Method::GET, &path, None).await;
    assert_eq!(thread["messages"].as_array().unwrap().len(), 2);
    assert_eq!(
        thread["messages"][1]["actions"][0]["resultMessage"],
        "Sent."
    );
    let theirs = w.ok(&w.owner, Method::GET, &path, None).await;
    assert_eq!(
        theirs["messages"].as_array().unwrap().len(),
        0,
        "a thread is per person"
    );
    w.ok(&w.member, Method::DELETE, &path, None).await;
    let cleared = w.ok(&w.member, Method::GET, &path, None).await;
    assert_eq!(cleared["messages"].as_array().unwrap().len(), 0);
    w.h.drop().await;
}

fn inbox(id: &str, values: Value) -> Envelope {
    Envelope::new(
        "marketing.inbox.created",
        "marketing",
        ORG,
        "system",
        0,
        json!({ "id": id, "title": "", "values": values }),
    )
}

#[tokio::test]
async fn the_ai_scores_and_labels_a_leads_social_chats() {
    let w = world(true).await;
    let id = w.lead(json!({})).await;
    w.h.send(inbox("i1", json!({ "kind": "dm", "network": "instagram", "account": "a1", "author": "Asha", "authorHandle": "@BlueCafe", "message": "Can we book 40 seats Sunday?", "sentiment": "positive", "receivedAt": "2026-12-10T10:00:00Z" }))).await;
    let t = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/social"), None)
        .await;
    let tid = t["threads"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(t["threads"][0]["aiStatus"], "PENDING");
    let path = format!("/leads/{id}/social/score");
    let score = w.call(&w.member, Method::POST, &path, Some(json!({})));
    let answer = json!({ "results": [
        { "id": tid, "score": 91.6, "label": "HOT_LEAD", "reason": "Wants to book 40 seats.", "sentiment": "POSITIVE", "flagged": false, "severity": "HIGH" },
        { "id": "unknown", "score": 10, "label": "SPAM" },
    ] })
    .to_string();
    let reply = w.h.ai_reply(ORG, Ok(&answer), 40);
    let ((s, out), _) = tokio::join!(score, reply);
    assert_eq!(s, StatusCode::OK, "{out}");
    assert_eq!(out["scored"], 1);
    let th = &out["threads"][0];
    assert_eq!(
        (th["score"].as_i64(), th["label"].as_str()),
        (Some(92), Some("HOT_LEAD"))
    );
    assert_eq!(th["aiStatus"], "DONE");
    assert!(
        th["aiSeverity"].is_null(),
        "severity only goes with flagged"
    );
    // Nothing new: the next pass asks nothing.
    let again = w
        .ok(
            &w.member,
            Method::POST,
            &path,
            Some(json!({ "force": false })),
        )
        .await;
    assert_eq!(again["scored"], 0);
    // A newer message makes the chat wait again, keeping its last label.
    w.h.send(inbox("i2", json!({ "kind": "dm", "network": "instagram", "account": "a1", "author": "Asha", "authorHandle": "@BlueCafe", "message": "Hello?", "receivedAt": "2026-12-12T10:00:00Z" }))).await;
    let t = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/social"), None)
        .await;
    assert_eq!(t["threads"][0]["aiStatus"], "PENDING");
    assert_eq!(t["threads"][0]["label"], "HOT_LEAD");
    w.h.drop().await;
}

#[test]
fn a_verdict_needs_a_score_and_a_known_label() {
    use crate::leads::social::{RawScore, verdict_of};
    assert!(
        verdict_of(&RawScore {
            score: None,
            label: "HOT_LEAD".into(),
            ..RawScore::default()
        })
        .is_none()
    );
    assert!(
        verdict_of(&RawScore {
            score: Some(5.0),
            label: "MAYBE".into(),
            ..RawScore::default()
        })
        .is_none()
    );
    let v = verdict_of(&RawScore {
        score: Some(140.0),
        label: "COMPLAINT".into(),
        flagged: true,
        severity: Some("HIGH".into()),
        sentiment: "ODD".into(),
        ..RawScore::default()
    })
    .unwrap();
    assert_eq!(
        (
            v["score"].as_i64(),
            v["severity"].as_str(),
            v["sentiment"].as_str()
        ),
        (Some(100), Some("HIGH"), Some("NEUTRAL"))
    );
}

#[tokio::test]
async fn social_chats_and_form_responses_mirror_other_portals_and_match_the_lead() {
    let w = world(false).await;
    let id = w.lead(json!({})).await;
    w.h.send(inbox("i1", json!({ "kind": "dm", "network": "instagram", "account": "a1", "author": "Asha", "authorHandle": "@BlueCafe", "message": "Price for 40?", "sentiment": "positive", "status": "replied", "reply": "500 a seat", "repliedBy": "sam@acme.com", "repliedAt": "2026-12-10T11:00:00Z", "receivedAt": "2026-12-10T10:00:00Z" }))).await;
    w.h.send(inbox("i2", json!({ "kind": "dm", "network": "facebook", "account": "a2", "author": "Someone", "authorHandle": "x1", "message": "call me on 98765 43210", "sentiment": "negative", "receivedAt": "2026-12-11T10:00:00Z" }))).await;
    w.h.send(inbox("i3", json!({ "kind": "dm", "network": "x", "account": "a3", "author": "Other", "authorHandle": "nobody", "message": "hello", "receivedAt": "2026-12-11T10:00:00Z" }))).await;
    w.h.send(inbox("i4", json!({ "kind": "comment", "network": "instagram", "account": "a1", "author": "Asha", "authorHandle": "bluecafe", "message": "nice post" }))).await;
    let t = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/social"), None)
        .await;
    let threads = t["threads"].as_array().unwrap();
    assert_eq!(threads.len(), 2, "{t}");
    assert_eq!(threads[0]["network"], "facebook");
    assert_eq!(threads[0]["label"], "COMPLAINT");
    assert_eq!(threads[0]["matchedOn"], json!(["PHONE"]));
    assert_eq!(threads[1]["label"], "INTERESTED");
    assert_eq!(threads[1]["matchedOn"], json!(["HANDLE"]));
    assert!(threads[1]["score"].is_null());
    let tid = threads[1]["id"].as_str().unwrap();
    let one = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/leads/{id}/social/{tid}"),
            None,
        )
        .await;
    assert_eq!(one["messages"].as_array().unwrap().len(), 2);
    assert_eq!(one["messages"][1]["fromUs"], true);
    w.h.send(Envelope::new(
        "marketing.inbox.deleted",
        "marketing",
        ORG,
        "system",
        0,
        json!({ "id": "i2" }),
    ))
    .await;
    let t = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/social"), None)
        .await;
    assert_eq!(t["threads"].as_array().unwrap().len(), 1);

    w.h.send(Envelope::new("website.submissions.created", "website", ORG, "system", 0, json!({ "id": "s1", "values": { "name": "Asha", "email": "Asha@Blue.in", "subject": "Catering", "message": "40 lunches", "formType": "contact" } }))).await;
    w.h.send(Envelope::new(
        "website.submissions.created",
        "website",
        ORG,
        "system",
        0,
        json!({ "id": "s2", "values": { "name": "B", "email": "b@else.in", "message": "hi" } }),
    ))
    .await;
    let f = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/leads/{id}/form-responses"),
            None,
        )
        .await;
    assert_eq!(f["responses"].as_array().unwrap().len(), 1, "{f}");
    assert_eq!(f["responses"][0]["subject"], "Catering");
    let view = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/view"), None)
        .await;
    assert_eq!(view["counts"]["chats"], 1);
    assert_eq!(view["counts"]["formResponses"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn surveys_fill_manually_send_a_one_use_link_revoke_and_delete() {
    let w = world(true).await;
    let id = w.lead(json!({})).await;
    let questions = json!([
        { "type": "TEXT", "label": "Your name", "required": true },
        { "type": "SECTION", "label": "Space" },
        { "type": "MCQ", "label": "Seats", "required": true, "options": ["10", "20"] },
        { "type": "MCQ", "label": "Days", "multi": true, "options": ["Sat", "Sun"] },
    ]);
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/surveys",
            Some(json!({ "title": "Venue fit", "category": "business", "questions": questions })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "members do not change surveys");
    let sv = w
        .ok(
            &w.owner,
            Method::POST,
            "/surveys",
            Some(json!({ "title": "Venue fit", "category": "business", "questions": questions })),
        )
        .await;
    assert_eq!(sv["sections"].as_array().unwrap().len(), 2);
    let sid = sv["id"].as_str().unwrap().to_owned();
    w.ok(&w.owner, Method::POST, "/surveys", Some(json!({ "title": "Creators", "category": "creator", "questions": [{ "type": "TEXT", "label": "Handle" }] }))).await;
    let ls = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/leads/{id}/surveys"),
            None,
        )
        .await;
    assert_eq!(
        ls["surveys"].as_array().unwrap().len(),
        1,
        "only surveys for the lead's type"
    );
    assert_eq!(ls["suggested"], sid);

    let (s, v) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/surveys"),
            Some(json!({ "survey": sid, "answers": { "q1": "Asha" } })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "Please answer Seats");
    let manual = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/surveys"),
            Some(json!({ "survey": sid, "answers": { "q1": "Asha", "q3": "20", "q4": ["Sun"] } })),
        )
        .await;
    assert_eq!(manual["source"], "MANUAL");
    assert_eq!(manual["status"], "filled");

    let link = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/surveys/link"),
            Some(json!({ "survey": sid })),
        )
        .await;
    let url = link["url"].as_str().unwrap();
    let token = url.rsplit("/s/").next().unwrap().to_owned();
    assert_eq!(link["entry"]["status"], "pending");
    let (s, page) =
        w.h.call(Method::GET, &format!("/api/t/{token}"), None, None)
            .await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(page["org"]["name"], "Acme");
    assert_eq!(page["page"]["title"], "Venue fit");
    assert_eq!(page["page"]["submitted"], false);
    let (s, v) =
        w.h.call(
            Method::POST,
            &format!("/api/t/{token}"),
            Some(json!({ "answers": { "q1": "Asha", "q3": "99" } })),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (s, v) =
        w.h.call(
            Method::POST,
            &format!("/api/t/{token}"),
            Some(json!({ "answers": { "q1": "Asha", "q3": "10" } })),
            None,
        )
        .await;
    assert!(s.is_success(), "{s} {v}");
    let told = w.h.told("crm.survey-answers.created").await;
    assert_eq!(told.len(), 1, "an answer through a link is told once");
    assert_eq!(
        (&told[0]["kind"], &told[0]["survey"]),
        (&json!("link"), &json!("Venue fit"))
    );
    let (s, v) =
        w.h.call(Method::GET, &format!("/api/t/{token}"), None, None)
            .await;
    assert_eq!(s, StatusCode::GONE);
    assert_eq!(v["status"], "used");

    let second = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/leads/{id}/surveys/link"),
            Some(json!({ "survey": sid })),
        )
        .await;
    let entry = second["entry"]["id"].as_str().unwrap().to_owned();
    let token2 = second["url"]
        .as_str()
        .unwrap()
        .rsplit("/s/")
        .next()
        .unwrap()
        .to_owned();
    let revoked = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/survey-entries/{entry}/revoke"),
            None,
        )
        .await;
    assert_eq!(revoked["status"], "revoked");
    let (s, _) =
        w.h.call(Method::GET, &format!("/api/t/{token2}"), None, None)
            .await;
    assert_eq!(s, StatusCode::GONE);

    let ls = w
        .ok(
            &w.member,
            Method::GET,
            &format!("/leads/{id}/surveys"),
            None,
        )
        .await;
    let entries = ls["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 3);
    let filled_link = entries
        .iter()
        .find(|e| e["source"] == "LINK" && e["status"] == "filled")
        .unwrap();
    assert_eq!(filled_link["answers"], json!({ "q1": "Asha", "q3": "10" }));
    w.ok(
        &w.member,
        Method::DELETE,
        &format!("/survey-entries/{entry}"),
        None,
    )
    .await;
    let view = w
        .ok(&w.member, Method::GET, &format!("/leads/{id}/view"), None)
        .await;
    assert_eq!(view["counts"]["surveys"], 2);
    w.ok(&w.owner, Method::DELETE, &format!("/surveys/{sid}"), None)
        .await;
    w.h.drop().await;
}

#[tokio::test]
async fn the_tab_mcp_tools_read_write_and_confirm() {
    let w = world(false).await;
    let base = site().await;
    let id = w
        .lead(json!({ "website": format!("{base}/"), "nextFollowUp": "2026-12-20" }))
        .await;
    let mut mcp = w.h.mcp().await;
    let names: Vec<String> = mcp
        .tools()
        .await
        .into_iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    for n in [
        "crm_calendar",
        "crm_list_reminders",
        "crm_create_reminder",
        "crm_update_reminder",
        "crm_toggle_reminder",
        "crm_delete_reminder",
        "crm_list_lead_media",
        "crm_add_lead_media",
        "crm_update_lead_media",
        "crm_delete_lead_media",
        "crm_lead_context",
        "crm_lead_ai_thread",
        "crm_ask_lead_ai",
        "crm_set_lead_ai_action_status",
        "crm_clear_lead_ai",
        "crm_lead_social_threads",
        "crm_lead_social_thread",
        "crm_lead_form_responses",
        "crm_list_surveys",
        "crm_save_survey",
        "crm_list_lead_surveys",
        "crm_save_survey_response",
        "crm_create_survey_link",
        "crm_revoke_survey_link",
        "crm_delete_survey_entry",
        "crm_list_website_pages",
        "crm_scrape_website",
        "crm_fetch_page_content",
        "crm_delete_website_page",
    ] {
        assert!(names.contains(&n.to_owned()), "{n} missing");
    }
    let r = mcp
        .call("crm_create_reminder", json!({ "org": ORG, "reason": "Asked to", "title": "Call", "dueAt": "2026-12-18T10:00:00Z", "lead": id }))
        .await
        .unwrap();
    let rid = r["id"].as_str().unwrap().to_owned();
    let t = mcp
        .call(
            "crm_toggle_reminder",
            json!({ "org": ORG, "reason": "Done", "id": rid }),
        )
        .await
        .unwrap();
    assert_eq!(t["status"], "done");
    let cal = mcp
        .call(
            "crm_calendar",
            json!({ "org": ORG, "from": "2026-12-01", "to": "2026-12-31" }),
        )
        .await
        .unwrap();
    assert_eq!(cal["items"].as_array().unwrap().len(), 2);
    assert!(
        mcp.call(
            "crm_delete_reminder",
            json!({ "org": ORG, "reason": "Wrong", "id": rid })
        )
        .await
        .is_err()
    );
    mcp.call(
        "crm_delete_reminder",
        json!({ "org": ORG, "reason": "Wrong", "confirm": true, "id": rid }),
    )
    .await
    .unwrap();

    let m = mcp
        .call("crm_add_lead_media", json!({ "org": ORG, "reason": "Logo", "lead": id, "group": "logo", "url": format!("{base}/logo.png"), "name": "Logo" }))
        .await
        .unwrap();
    let mid = m["id"].as_str().unwrap().to_owned();
    mcp.call(
        "crm_update_lead_media",
        json!({ "org": ORG, "reason": "Rename", "lead": id, "id": mid, "name": "Main logo" }),
    )
    .await
    .unwrap();
    let ml = mcp
        .call("crm_list_lead_media", json!({ "org": ORG, "lead": id }))
        .await
        .unwrap();
    assert_eq!(ml["groups"][0]["items"][0]["name"], "Main logo");
    assert!(
        mcp.call(
            "crm_delete_lead_media",
            json!({ "org": ORG, "reason": "Old", "lead": id, "id": mid })
        )
        .await
        .is_err()
    );
    mcp.call(
        "crm_delete_lead_media",
        json!({ "org": ORG, "reason": "Old", "confirm": true, "lead": id, "id": mid }),
    )
    .await
    .unwrap();

    let ctx = mcp
        .call("crm_lead_context", json!({ "org": ORG, "lead": id }))
        .await
        .unwrap();
    assert!(ctx["context"].as_str().unwrap().contains("Blue Cafe"));
    let scraped = mcp
        .call(
            "crm_scrape_website",
            json!({ "org": ORG, "reason": "Research", "lead": id, "limit": 1 }),
        )
        .await
        .unwrap();
    assert_eq!(scraped["discovered"], 1);
    let pages = mcp
        .call("crm_list_website_pages", json!({ "org": ORG, "lead": id }))
        .await
        .unwrap();
    let pid = pages["pages"][0]["id"].as_str().unwrap().to_owned();
    let fetched = mcp
        .call(
            "crm_fetch_page_content",
            json!({ "org": ORG, "reason": "Read", "id": pid }),
        )
        .await
        .unwrap();
    assert_eq!(fetched["status"], "FETCHED");
    assert!(
        mcp.call(
            "crm_delete_website_page",
            json!({ "org": ORG, "reason": "Not needed", "id": pid })
        )
        .await
        .is_err()
    );
    mcp.call(
        "crm_delete_website_page",
        json!({ "org": ORG, "reason": "Not needed", "confirm": true, "id": pid }),
    )
    .await
    .unwrap();

    let sv = mcp
        .call("crm_save_survey", json!({ "org": ORG, "reason": "Need one", "title": "Fit", "questions": [{ "type": "TEXT", "label": "Name", "required": true }] }))
        .await
        .unwrap();
    let sid = sv["id"].as_str().unwrap().to_owned();
    assert_eq!(
        mcp.call("crm_list_surveys", json!({ "org": ORG }))
            .await
            .unwrap()["surveys"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let saved = mcp
        .call("crm_save_survey_response", json!({ "org": ORG, "reason": "Phone call", "lead": id, "survey": sid, "answers": { "q1": "Asha" } }))
        .await
        .unwrap();
    assert_eq!(saved["status"], "filled");
    assert!(
        mcp.call(
            "crm_create_survey_link",
            json!({ "org": ORG, "reason": "Send", "lead": id, "survey": sid })
        )
        .await
        .is_err()
    );
    let link = mcp
        .call(
            "crm_create_survey_link",
            json!({ "org": ORG, "reason": "Send", "confirm": true, "lead": id, "survey": sid }),
        )
        .await
        .unwrap();
    let eid = link["entry"]["id"].as_str().unwrap().to_owned();
    mcp.call(
        "crm_revoke_survey_link",
        json!({ "org": ORG, "reason": "Wrong person", "id": eid }),
    )
    .await
    .unwrap();
    mcp.call(
        "crm_delete_survey_entry",
        json!({ "org": ORG, "reason": "Clean", "confirm": true, "id": eid }),
    )
    .await
    .unwrap();
    let ls = mcp
        .call("crm_list_lead_surveys", json!({ "org": ORG, "lead": id }))
        .await
        .unwrap();
    assert_eq!(ls["entries"].as_array().unwrap().len(), 1);
    let social = mcp
        .call("crm_lead_social_threads", json!({ "org": ORG, "lead": id }))
        .await
        .unwrap();
    assert_eq!(social["threads"], json!([]));
    let forms = mcp
        .call("crm_lead_form_responses", json!({ "org": ORG, "lead": id }))
        .await
        .unwrap();
    assert_eq!(forms["responses"], json!([]));
    let th = mcp
        .call("crm_lead_ai_thread", json!({ "org": ORG, "lead": id }))
        .await
        .unwrap();
    assert_eq!(th["messages"], json!([]));
    assert!(
        mcp.call(
            "crm_clear_lead_ai",
            json!({ "org": ORG, "reason": "Fresh", "lead": id })
        )
        .await
        .is_err()
    );
    w.h.drop().await;
}

#[tokio::test]
async fn addresses_on_a_website_are_found_and_kept() {
    use axum::response::Html;
    use axum::routing::get;
    let w = world(false).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let site = axum::Router::new()
        .route(
            "/robots.txt",
            get(|| async { "User-agent: *\nDisallow: /team" }),
        )
        .route(
            "/",
            get(|| async {
                Html(r#"<a href="/contact">C</a><a href="/team">T</a> hello@green.test"#)
            }),
        )
        .route(
            "/contact",
            get(|| async {
                Html(r#"<a href="mailto:sales@green.test">Sales</a> hello@green.test"#)
            }),
        )
        .route("/team", get(|| async { Html("boss@green.test") }));
    tokio::spawn(async move { axum::serve(listener, site).await });
    let id = w.lead(json!({ "website": base })).await;
    let path = format!("/leads/{id}/website-emails");
    let found = w.ok(&w.member, Method::GET, &path, None).await;
    assert_eq!((&found["pages"], &found["closed"]), (&json!(2), &json!(1)));
    assert_eq!(
        found["emails"],
        json!([
            { "email": "hello@green.test", "page": format!("{base}/"), "known": false },
            { "email": "sales@green.test", "page": format!("{base}/contact"), "known": false },
        ])
    );
    let pick = |e: &str| Some(json!({ "emails": [e] }));
    let (s, _) = w.call(&w.member, Method::PUT, &path, pick("not one")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    w.ok(&w.member, Method::PUT, &path, pick("Sales@green.test"))
        .await;
    let again = w.ok(&w.member, Method::GET, &path, None).await;
    assert_eq!(again["emails"][1]["known"], true);

    let body = json!({ "values": { "name": "Green", "status": "prospect", "website": base } });
    let made =
        w.h.records
            .create(
                ORG,
                "companies",
                body["values"].as_object().unwrap(),
                None,
                &portal_engine::records::Actor::person("sam@acme.com"),
            )
            .await
            .unwrap();
    let path = format!("/companies/{}/website-emails", made.id);
    let both = json!({ "emails": ["hello@green.test", "sales@green.test"] });
    w.ok(&w.member, Method::PUT, &path, Some(both)).await;
    let again = w.ok(&w.member, Method::GET, &path, None).await;
    assert!(
        again["emails"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["known"] == true)
    );
    let (s, _) = w
        .call(&w.member, Method::GET, "/deals/x/website-emails", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let nowhere = w
        .lead(json!({ "name": "Two", "contacts": [{ "name": "R", "phone": "+91 91234 56780" }] }))
        .await;
    let (s, _) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/leads/{nowhere}/website-emails"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}
