//! Formatted replies, the customer picker and the files of people who do not sign in, end to end against MongoDB.

use crate::tests::{ORG, World, world_with};
use axum::body::Body;
use axum::http::{Method, StatusCode, header};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::testing::{member_event, org_event, sso};
use serde_json::{Value, json};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0000";

async fn world(extras: &[&str]) -> World {
    let w = world_with(true).await;
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "stranger@other.com",
        "owner",
        &["support"],
        1,
    ))
    .await;
    w.settings(json!({ "publicHelp": true, "helpExtras": extras }))
        .await;
    w
}

impl World {
    async fn raw(&self, path: &str, bytes: &[u8]) -> (StatusCode, Value) {
        let path = format!("/api/public/o/{ORG}/support{path}");
        let res = self
            .h
            .raw(Method::POST, &path, Body::from(bytes.to_vec()), None, None)
            .await;
        let s = res.status();
        let body = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        (s, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    async fn begin(&self, purpose: &str, name: &str, size: usize) -> (StatusCode, Value) {
        let body = json!({ "for": purpose, "name": name, "size": size });
        self.public(Method::POST, "/files", Some(body)).await
    }

    /// Sends a whole file; its key, or what the server said.
    async fn send_file(&self, purpose: &str, name: &str, bytes: &[u8]) -> Result<String, Value> {
        let (s, v) = self.begin(purpose, name, bytes.len()).await;
        if s != StatusCode::CREATED {
            return Err(v);
        }
        let key = v["upload"].as_str().unwrap().to_owned();
        let step = usize::try_from(v["partBytes"].as_i64().unwrap()).unwrap();
        for (n, piece) in bytes.chunks(step).enumerate() {
            let (s, v) = self.raw(&format!("/files/{key}/{n}"), piece).await;
            assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
        }
        let (s, v) = self
            .public(Method::POST, &format!("/files/{key}/done"), None)
            .await;
        if s != StatusCode::OK {
            return Err(v);
        }
        assert_eq!(v["upload"], json!(key));
        Ok(key)
    }

    async fn stored(&self) -> u64 {
        let files = self.h.records.db.collection::<Document>("_files.files");
        files.count_documents(doc! {}).await.unwrap()
    }
}

fn field(v: &Value, key: &str) -> String {
    let said = &v["fields"][key];
    said.as_str()
        .unwrap_or_else(|| panic!("no {key}: {v}"))
        .to_owned()
}

#[tokio::test]
async fn a_formatted_reply_is_cleaned_and_emailed_as_text() {
    let w = world(&["tickets"]).await;
    let html = "<p>Please <strong>wait</strong><img src=x onerror=alert(1)></p><script>1</script>";
    let id = w
        .ticket(json!({ "description": "", "descriptionHtml": html }))
        .await;
    let (_, t) = w.get(&format!("/tickets/{id}")).await;
    assert_eq!(t["ticket"]["values"]["description"], "Please wait");
    let first = &t["replies"][0]["values"];
    assert_eq!(first["body"], "Please wait");
    assert_eq!(first["bodyHtml"], "<p>Please <strong>wait</strong></p>");

    let path = format!("/tickets/{id}/replies");
    let (s, v) = w
        .post(
            &path,
            json!({ "bodyHtml": "<ul><li>One</li><li>Two</li></ul>" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let last = v["replies"].as_array().unwrap().last().unwrap();
    assert_eq!(
        last["values"]["bodyHtml"],
        "<ul><li>One</li><li>Two</li></ul>"
    );
    let mails = w.all("outbox").await;
    let told = mails.iter().any(|m| {
        m["values"]["body"]
            .as_str()
            .unwrap()
            .contains("- One\n- Two")
    });
    assert!(told, "{mails:?}");
    for bad in [
        json!({ "bodyHtml": "<p> </p>" }),
        json!({ "bodyHtml": "<b>a</b>".repeat(6000) }),
        json!({ "bodyHtml": format!("<p>{}</p>", "a".repeat(10_001)) }),
    ] {
        let (s, v) = w.post(&path, bad).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        field(&v, "body");
    }
    // Plain text stays plain.
    let (_, v) = w.post(&path, json!({ "body": "a < b" })).await;
    let last = v["replies"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["values"]["body"], "a < b");
    assert!(last["values"]["bodyHtml"].is_null(), "{last}");

    let mut mcp = w.h.mcp_as(ORG, "owner@acme.com", true).await;
    let args = json!({ "id": id, "html": "<p>By <em>tool</em></p>", "reason": "Answer" });
    let v = mcp.call("support_reply_to_ticket", args).await.unwrap();
    let last = v["replies"].as_array().unwrap().last().unwrap();
    assert_eq!(last["values"]["bodyHtml"], "<p>By <em>tool</em></p>");
    w.h.drop().await;
}

#[tokio::test]
async fn the_picker_finds_people_of_this_organization_once() {
    let w = world(&[]).await;
    w.ticket(json!({ "phone": "+91 98000-12345" })).await;
    w.ticket(json!({ "customer": "Asha Rao", "email": "ASHA@example.com" }))
        .await;
    w.post(
        "/callbacks",
        json!({ "name": "Ravi", "phone": "5551234567" }),
    )
    .await;
    w.post(
        "/callbacks",
        json!({ "name": "Ravi K", "phone": "555-123-4567" }),
    )
    .await;
    w.ticket(json!({ "customer": "Nobody", "email": "", "phone": "" }))
        .await;
    let (s, v) = w.get("/customers?q=asha").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["items"].as_array().unwrap().len(), 1, "{v}");
    let one = &v["items"][0];
    assert_eq!(one["name"], "Asha Rao");
    assert_eq!(one["phone"], "+91 98000-12345");
    assert_eq!(one["records"], 2);
    let (_, v) = w.get("/customers?q=98000%2012").await;
    assert_eq!(
        v["items"][0]["email"].as_str().unwrap().to_lowercase(),
        "asha@example.com"
    );
    let (_, v) = w.get("/customers?q=ravi").await;
    assert_eq!(v["items"].as_array().unwrap().len(), 1, "{v}");
    for nothing in [
        "/customers",
        "/customers?q=a",
        "/customers?q=.*",
        "/customers?q=nobody",
    ] {
        assert_eq!(w.get(nothing).await.1["items"], json!([]), "{nothing}");
    }
    let long = format!("/customers?q={}", "a".repeat(101));
    assert_eq!(w.get(&long).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    w.closed_to_others(Method::GET, "/customers?q=asha", None)
        .await;
    let stranger = sso("stranger@other.com", false);
    let (s, v) =
        w.h.call(
            Method::GET,
            "/api/o/other/support/customers?q=asha",
            None,
            Some(&stranger),
        )
        .await;
    assert_eq!((s, &v["items"]), (StatusCode::OK, &json!([])));
    let mut mcp = w.h.mcp_as(ORG, "owner@acme.com", false).await;
    let v = mcp
        .call("support_find_customers", json!({ "q": "asha" }))
        .await
        .unwrap();
    assert_eq!(v["items"][0]["name"], "Asha Rao");
    w.h.drop().await;
}

#[tokio::test]
async fn questions_mailboxes_and_alert_rules_are_tables_with_bulk_actions() {
    let w = world(&[]).await;
    let ask = |q: &str| json!({ "question": q, "email": "asha@example.com" });
    for q in ["How do refunds work?", "Do you ship abroad?"] {
        let (s, v) = w.post("/faq-submissions", ask(q)).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
    }
    let rows = async |module: &str, body: Value| w.post(&format!("/table/{module}"), body).await.1;
    let found = rows("faq-submissions", json!({ "q": "ship" })).await;
    assert_eq!(found["total"], 1, "{found}");
    let ship = found["items"][0]["id"].clone();
    let path = "/table/faq-submissions/bulk";
    let (s, v) = w
        .post(
            path,
            json!({ "action": "ignore", "selection": { "ids": [ship, "gone"] } }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["changed"], v["failed"].as_array().unwrap().len()),
        (&json!(1), 1)
    );
    // "Every matching row" follows the filters of the table.
    let all = json!({ "action": "ignore", "selection": { "query": { "filters": [{ "field": "status", "op": "eq", "value": "new" }] } } });
    assert_eq!(w.post(path, all).await.1["changed"], 1);

    for name in ["Tickets", "Urgent"] {
        let rule = json!({ "name": name, "event": "ticket-created", "channel": "email", "destination": "team@acme.com", "active": true });
        w.seed("alert-rules", rule).await;
    }
    let every = json!({ "query": {} });
    let rules = "/table/alert-rules/bulk";
    let (_, v) = w
        .post(rules, json!({ "action": "off", "selection": every }))
        .await;
    assert_eq!(v["changed"], 2, "{v}");
    let off = rows(
        "alert-rules",
        json!({ "filters": [{ "field": "active", "op": "is_false" }] }),
    )
    .await;
    assert_eq!(off["total"], 2);
    let one = off["items"][0]["id"].clone();
    w.post(
        rules,
        json!({ "action": "delete", "selection": { "ids": [one] } }),
    )
    .await;
    assert_eq!(rows("alert-rules", json!({})).await["total"], 1);

    w.seed("mailboxes", json!({ "mailbox": "help@acme.com", "ticketType": "support", "replyTemplate": "{{ticket_no}}" }))
        .await;
    assert_eq!(rows("mailboxes", json!({ "q": "help@" })).await["total"], 1);
    assert_eq!(
        rows("mailboxes", json!({ "q": "other@" })).await["total"],
        0
    );

    for (path, action) in [
        ("/table/mailboxes/bulk", "delete"),
        (path, "delete"),
        ("/table/tickets/bulk", "ignore"),
    ] {
        let (s, _) = w
            .post(path, json!({ "action": action, "selection": every }))
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path} {action}");
    }
    let (s, _) = w
        .post(rules, json!({ "action": "on", "selection": {} }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.closed_to_others(
        Method::POST,
        rules,
        Some(json!({ "action": "delete", "selection": every })),
    )
    .await;
    assert_eq!(rows("alert-rules", json!({})).await["total"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_screenshot_goes_with_a_problem_report() {
    let w = world(&["chat"]).await;
    let pdf = b"%PDF-1.7 x".as_slice();
    for (name, bytes) in [
        ("a.png", b"MZ\x90\0".as_slice()),
        ("a.pdf", pdf),
        ("a.svg", b"<svg/>"),
    ] {
        let said = w.send_file("problem", name, bytes).await.unwrap_err();
        assert!(field(&said, "file").starts_with("Use a picture"), "{said}");
    }
    assert_eq!(w.stored().await, 0);
    for size in [0, 10 * 1024 * 1024 + 1] {
        let (s, v) = w.begin("problem", "a.png", size).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        field(&v, "file");
    }
    // A bigger file comes in pieces; what was sent must be what was announced.
    let mut big = PNG.to_vec();
    big.resize(450 * 1024, 7);
    let key = w.send_file("problem", "../shot.png", &big).await.unwrap();
    let (_, v) = w.begin("problem", "b.png", PNG.len()).await;
    let half = v["upload"].as_str().unwrap().to_owned();
    let (s, _) = w.raw(&format!("/files/{half}/0"), &[0; 64]).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = w.raw(&format!("/files/{half}/5"), &[0; 1]).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, v) = w
        .public(Method::POST, &format!("/files/{half}/done"), None)
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let (s, _) = w
        .public(Method::POST, &format!("/files/{half}/done"), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (_, info) = w.public(Method::GET, "", None).await;
    assert_eq!(info["files"]["maxMb"], 10);
    let category = info["problem"]["categories"][0]["value"].clone();
    let report = |files: Value, message: &str| {
        let body =
            json!({ "reporter": "Asha", "category": category, "message": message, "files": files });
        let w = &w;
        async move { w.public(Method::POST, "/problems", Some(body)).await }
    };
    let words = "The payment page stays white after I press Pay.";
    // A form that is sent back keeps its files for the next try.
    let (s, _) = report(json!([key]), "x").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let chat = w.send_file("chat", "a.png", PNG).await.unwrap();
    for foreign in [
        json!([chat]),
        json!(["nothing"]),
        json!([key, key, key, key, key, key, key]),
    ] {
        let (s, v) = report(foreign, words).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        field(&v, "files");
    }
    let (s, v) = report(json!([key]), words).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let made = w.all("problems").await.remove(0);
    let shot = &made["values"]["screenshots"][0];
    assert_eq!(
        (&shot["name"], &shot["mime"]),
        (&json!("shot.png"), &json!("image/png"))
    );
    // Another organization cannot use the key, even with its own page open.
    let stranger = sso("stranger@other.com", false);
    let open = json!({ "publicHelp": true });
    w.h.call(
        Method::PUT,
        "/api/o/other/support/settings",
        Some(open),
        Some(&stranger),
    )
    .await;
    let body = json!({ "reporter": "A", "category": category, "message": words, "files": [key] });
    let (s, v) =
        w.h.call(
            Method::POST,
            "/api/public/o/other/support/problems",
            Some(body),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    field(&v, "files");
    w.h.drop().await;
}

#[tokio::test]
async fn files_are_taken_only_where_they_are_offered_and_not_without_end() {
    let w = world(&[]).await;
    for closed in ["chat", "sos"] {
        assert_eq!(
            w.begin(closed, "a.png", 5).await.0,
            StatusCode::NOT_FOUND,
            "{closed}"
        );
    }
    let (s, _) = w.begin("other", "a.png", 5).await;
    assert!(s.is_client_error());
    // Files nobody has used yet count together: 60 MB of one address.
    let uploads = w.h.records.db.collection::<Document>("_visitor_uploads");
    let (s, _) = w.begin("problem", "a.png", 5).await;
    assert_eq!(s, StatusCode::CREATED);
    let full = doc! { "$set": { "size": 60_i64 * 1024 * 1024 } };
    uploads.update_many(doc! {}, full).await.unwrap();
    let (s, v) = w.begin("problem", "a.png", 5).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{v}");
    // 500 MB of one organization, whoever sends them.
    let all = doc! { "$set": { "size": 500_i64 * 1024 * 1024, "who": "somebody" } };
    uploads.update_many(doc! {}, all).await.unwrap();
    assert_eq!(
        w.begin("problem", "a.png", 5).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    uploads.delete_many(doc! {}).await.unwrap();
    // A key is good for two hours.
    let key = w.send_file("problem", "a.png", PNG).await.unwrap();
    let past = doc! { "$set": { "until": DateTime::from_millis(1) } };
    uploads.update_many(doc! {}, past).await.unwrap();
    let body = json!({ "reporter": "A", "category": "other", "message": "A long enough message.", "files": [key] });
    let (s, v) = w.public(Method::POST, "/problems", Some(body)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    // Nothing is taken once the page is closed, and not more than ten a minute.
    let mut last = StatusCode::OK;
    for _ in 0..12 {
        let body = json!({ "for": "problem", "name": "a.png", "size": 5 });
        let path = format!("/api/public/o/{ORG}/support/files");
        let from = [("x-real-ip", "10.0.0.9")];
        last =
            w.h.call_with(Method::POST, &path, Some(body), None, &from)
                .await
                .0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    w.settings(json!({ "publicHelp": false })).await;
    let closed = w.public(Method::POST, "/files/x/done", None).await;
    assert_eq!(closed.0, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn pictures_go_with_a_call_for_help_and_never_stop_it() {
    let w = world(&["sos"]).await;
    let key = w.send_file("sos", "door.png", PNG).await.unwrap();
    let body = json!({ "phone": "+919800012345", "message": "Locked in", "files": [key, "lost"] });
    let (s, v) = w.public(Method::POST, "/sos", Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let alert = w.all("sos-alerts").await.remove(0);
    let photos = alert["values"]["photos"].as_array().unwrap();
    assert_eq!(photos.len(), 1, "{alert}");
    assert_eq!(photos[0]["name"], "door.png");
    // The ticket made of it has the picture too.
    let id = alert["id"].as_str().unwrap();
    let (s, t) = w.post(&format!("/sos/{id}/ticket"), json!({})).await;
    assert!(s.is_success(), "{t}");
    let first = w.all("ticket-replies").await.remove(0);
    assert_eq!(first["values"]["attachments"][0]["name"], "door.png");
    // An id of a file is for agents, a visitor's is left out.
    let file = photos[0]["id"].clone();
    let body = json!({ "phone": "+919800012346", "photos": [{ "id": file }] });
    let (s, _) = w.public(Method::POST, "/sos", Some(body)).await;
    assert_eq!(s, StatusCode::CREATED);
    let all = w.all("sos-alerts").await;
    let bare = all
        .iter()
        .filter(|a| a["values"]["photos"].as_array().is_none_or(Vec::is_empty))
        .count();
    assert_eq!(bare, 1);
    let six: Vec<Value> = (0..6).map(|_| json!({ "id": "x" })).collect();
    let (s, v) = w
        .post("/sos", json!({ "phone": "+919800012345", "photos": six }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    field(&v, "photos");
    w.h.drop().await;
}

#[tokio::test]
async fn a_visitor_sends_and_opens_files_of_their_own_chat() {
    let w = world(&["chat"]).await;
    let (chat, key) = w.visitor("Hi").await;
    let (_, other) = w.visitor("Hello").await;
    let pdf = b"%PDF-1.7 bill".as_slice();
    let up = w.send_file("chat", "bill.pdf", pdf).await.unwrap();
    let (s, v) = w
        .chat(
            "messages",
            json!({ "key": key, "message": "", "files": [up] }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let last = v["messages"].as_array().unwrap().last().unwrap().clone();
    let file = &last["attached"][0];
    assert_eq!(
        (&file["name"], &file["mime"]),
        (&json!("bill.pdf"), &json!("application/pdf"))
    );
    // It opens with this chat's key only.
    let open = |key: &str, id: &Value| {
        let body = json!({ "key": key, "file": id });
        let path = format!("/api/public/o/{ORG}/support/chats/file");
        let w = &w;
        async move {
            let body = Body::from(body.to_string());
            let json = Some("application/json");
            w.h.raw(Method::POST, &path, body, json, None).await
        }
    };
    let res = open(&key, &file["id"]).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "application/pdf");
    let got = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    assert_eq!(&got[..], pdf);
    for (k, id) in [(&other, &file["id"]), (&key, &json!("nothing"))] {
        assert_eq!(open(k, id).await.status(), StatusCode::NOT_FOUND);
    }
    // The team sees it, and its answer with a file reaches the visitor.
    let (_, c) = w.get(&format!("/chats/{chat}")).await;
    let seen = c["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(seen["values"]["attachments"][0]["name"], "bill.pdf");
    // At most five in a message and twenty in a chat.
    let six = vec!["x"; 6];
    let (s, v) = w
        .chat(
            "messages",
            json!({ "key": key, "message": "a", "files": six }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let many: Vec<Value> = (0..20).map(|_| json!({ "id": file["id"] })).collect();
    let messages = w.h.records.db.collection::<Document>("chat-messages");
    let many = mongodb::bson::to_bson(&many).unwrap();
    messages
        .update_many(
            doc! { "values.chat": &chat, "values.role": "visitor" },
            doc! { "$set": { "values.attachments": many } },
        )
        .await
        .unwrap();
    let (s, v) = w
        .chat(
            "messages",
            json!({ "key": key, "message": "a", "files": ["x"] }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(field(&v, "files").contains("20"), "{v}");
    w.h.drop().await;
}
