//! Emails made of blocks, end to end against MongoDB.

use crate::desk_tests::id;
use crate::tests::{ORG, world};
use axum::http::{Method, StatusCode};
use portal_engine::testing::sso;
use serde_json::{Value, json};

fn blocks(text: &str) -> Value {
    json!({ "color": "#0a7d4f", "background": "", "blocks": [
        { "type": "heading", "text": text },
        { "type": "button", "label": "Open", "url": "{{link}}", "align": "center" },
    ] })
}

/// The save of a record with something changed.
fn put(r: &Value, change: Value) -> Value {
    let mut values = r["values"].clone();
    for (k, v) in change.as_object().unwrap() {
        values[k] = v.clone();
    }
    json!({ "values": values, "version": r["version"] })
}

#[tokio::test]
async fn previews_blocks_and_answers_their_html() {
    let (w, general, _) = world().await;
    let look = |design: Value| json!({ "design": design, "subject": "Hi", "fragment": general, "vars": { "link": "https://acme.com/x", "company": "Acme" } });
    let (s, r) = w.post("/email/render", look(blocks("Hello"))).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let shown = r["html"].as_str().unwrap();
    assert!(shown.starts_with("<header>Acme</header>"), "{shown}");
    assert!(shown.contains("href=\"https://acme.com/x\""), "{shown}");
    // The template's own HTML keeps its variables and has no header.
    let body = r["body"].as_str().unwrap();
    assert!(
        body.starts_with("<table") && body.contains("href=\"{{link}}\""),
        "{body}"
    );

    let (s, r) = w.post("/email/render", look(blocks(" "))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r["error"], "Block 1 (Heading): needs a text");
    // Plain HTML does not answer it twice.
    let (_, r) = w.post("/email/render", json!({ "body": "<p>x</p>" })).await;
    assert!(r.get("body").is_none());

    let path = format!("/api/o/{ORG}/email/render");
    let other = sso("ravi@other.com", false);
    let (s, _) =
        w.h.call(Method::POST, &path, Some(look(blocks("x"))), Some(&other))
            .await;
    assert!(
        s == StatusCode::FORBIDDEN || s == StatusCode::NOT_FOUND,
        "{s}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_html_follows_the_blocks_until_someone_changes_it() {
    let (w, _, _) = world().await;
    let base = |design: &Value| json!({ "name": "shipped", "channel": "email", "category": "transactional", "subject": "Shipped", "body": "x", "design": design, "status": "approved", "active": true });
    let (s, made) = w
        .post(
            "/m/templates",
            json!({ "values": base(&json!(blocks("Shipped").to_string())) }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    assert!(made["values"]["body"].as_str().unwrap().contains("Shipped"));

    let path = format!("/m/templates/{}", id(&made));
    // Another subject keeps the blocks; other blocks write other HTML.
    let (s, r) = w
        .call(
            Method::PUT,
            &path,
            Some(put(&made, json!({ "subject": "On its way" }))),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["values"]["design"], made["values"]["design"]);
    let (_, r) = w
        .call(
            Method::PUT,
            &path,
            Some(put(&r, json!({ "design": blocks("It left").to_string() }))),
        )
        .await;
    assert!(
        r["values"]["body"].as_str().unwrap().contains("It left"),
        "{r}"
    );
    // HTML written by hand ends the blocks.
    let (_, r) = w
        .call(
            Method::PUT,
            &path,
            Some(put(&r, json!({ "body": "<p>Mine</p>" }))),
        )
        .await;
    assert_eq!(r["values"]["body"], "<p>Mine</p>");
    assert!(r["values"].get("design").is_none_or(Value::is_null), "{r}");

    for (change, why) in [
        (json!({ "design": "{broken" }), "could not be read"),
        (json!({ "design": "{\"blocks\":[]}" }), "at least one block"),
        (
            json!({ "design": blocks("x").to_string(), "channel": "sms" }),
            "Only an email",
        ),
    ] {
        let (s, e) = w.call(Method::PUT, &path, Some(put(&r, change))).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
        assert!(e["error"].as_str().unwrap().contains(why), "{e}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_ready_made_template_goes_back_to_its_html() {
    let (w, _, _) = world().await;
    let (s, _) = w.post("/library", json!({ "names": [] })).await;
    assert!(s.is_success());
    let (_, all) = w.get("/library").await;
    let items = all["items"].as_array().unwrap();
    let one = items
        .iter()
        .find(|i| i["channel"] == "email" && i["name"] != "welcome")
        .unwrap();
    let path = format!("/m/templates/{}", one["id"].as_str().unwrap());
    let (_, r) = w.get(&path).await;
    let original = r["values"]["body"].clone();
    let mut values = r["values"].clone();
    values["design"] = json!(blocks("Mine").to_string());
    let (s, r) = w
        .call(
            Method::PUT,
            &path,
            Some(json!({ "values": values, "version": r["version"] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_ne!(r["values"]["body"], original);
    let back = format!("/library/templates/{}/reset", one["id"].as_str().unwrap());
    let (s, r) = w.post(&back, json!({})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["values"]["body"], original);
    assert!(r["values"].get("design").is_none_or(Value::is_null), "{r}");
    w.h.drop().await;
}

#[tokio::test]
async fn an_ai_app_designs_a_template() {
    let (w, _, welcome) = world().await;
    let mut mcp = w.h.mcp().await;
    let shown = mcp
        .call(
            "preview_email",
            json!({ "org": ORG, "design": blocks("Hello {{first}}"), "vars": { "first": "Asha" } }),
        )
        .await
        .unwrap();
    assert!(
        shown["html"].as_str().unwrap().contains("Hello Asha"),
        "{shown}"
    );
    let args = |design: Value, template: &str| json!({ "org": ORG, "template_id": template, "design": design, "subject": "Welcome {{first}}", "reason": "The team asked for it" });
    let done = mcp
        .call(
            "design_email_template",
            args(blocks("Hello {{first}}"), &welcome),
        )
        .await
        .unwrap();
    let values = &done["template"]["values"];
    assert!(values["body"].as_str().unwrap().contains("Hello {{first}}"));
    assert_eq!(values["subject"], "Welcome {{first}}");
    // The samples known stay, what is new joins them.
    let vars: Value = serde_json::from_str(values["variables"].as_str().unwrap()).unwrap();
    let keys: Vec<&str> = vars
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["name", "company", "first", "link"]);
    assert_eq!(vars[0]["sample"], "Sample");
    assert!(
        mcp.call(
            "design_email_template",
            args(json!({ "blocks": [] }), &welcome)
        )
        .await
        .is_err()
    );
    assert!(
        mcp.call("design_email_template", args(blocks("x"), "nope"))
            .await
            .is_err()
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_email_written_in_mjml_is_saved_and_previewed_as_html() {
    let (w, general, _) = world().await;
    let mail = |text: &str| {
        format!(
            "<mjml><mj-body><mj-section><mj-column><mj-text>{text}</mj-text></mj-column></mj-section></mj-body></mjml>"
        )
    };
    let look = |mjml: &str| json!({ "mjml": mjml, "subject": "Hi", "fragment": general, "vars": { "name": "Asha", "company": "Acme" } });
    let (s, r) = w.post("/email/render", look(&mail("Hello {{name}}"))).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let shown = r["html"].as_str().unwrap();
    let (open, head) = (
        shown.find("<body").unwrap(),
        shown.find("<header>Acme</header>").unwrap(),
    );
    assert!(open < head && shown.contains("Hello Asha"), "{shown}");
    assert!(r["body"].as_str().unwrap().contains("Hello {{name}}"));
    let odd = look(
        "<mjml><mj-body><mj-section padding=\"1px\" padding=\"2px\"></mj-section></mj-body></mjml>",
    );
    let (_, r) = w.post("/email/render", odd).await;
    assert!(
        r["warnings"][0].as_str().unwrap().starts_with("MJML: "),
        "{r}"
    );
    let (s, r) = w.post("/email/render", look("<mjml><mj-body>")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r["error"].as_str().unwrap().contains("could not be read"));

    let values = json!({ "name": "news", "channel": "email", "category": "transactional", "subject": "News", "body": "x",
        "mjml": mail("One"), "status": "approved", "active": true });
    let (s, made) = w.post("/m/templates", json!({ "values": values })).await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let body = made["values"]["body"].as_str().unwrap();
    assert!(body.contains("One") && body.contains("</body>"), "{body}");
    w.h.drop().await;
}

#[tokio::test]
async fn an_email_template_goes_back_to_an_earlier_version() {
    let (w, _, welcome) = world().await;
    let path = format!("/m/templates/{welcome}");
    let versions = format!("/email/templates/{welcome}/versions");
    let (_, first) = w.get(&path).await;
    let (_, none) = w.get(&versions).await;
    assert_eq!(none["items"], json!([]));

    // Saves while someone types are one sitting; another person starts a new one.
    let text = |body: &str| json!({ "body": body });
    let (_, r) = w
        .call(Method::PUT, &path, Some(put(&first, text("<p>One</p>"))))
        .await;
    let (_, r) = w
        .call(Method::PUT, &path, Some(put(&r, text("<p>Two</p>"))))
        .await;
    let (s, r) = w
        .boss(Method::PUT, &path, Some(put(&r, text("<p>Three</p>"))))
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    // Switching it off changes no text.
    let (s, r) = w
        .call(
            Method::PUT,
            &path,
            Some(put(&r, json!({ "active": false }))),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let (_, v) = w.get(&versions).await;
    let bodies: Vec<&Value> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| &i["body"])
        .collect();
    assert_eq!(
        bodies,
        [&json!("<p>Two</p>"), &first["values"]["body"]],
        "{v}"
    );

    let mut mcp = w.h.mcp().await;
    let oldest = &v["items"][1]["version"];
    let args = |version: &Value| json!({ "org": ORG, "template_id": welcome, "version": version, "reason": "The team asked for it" });
    let done = mcp
        .call("restore_email_template_version", args(oldest))
        .await
        .unwrap();
    assert_eq!(done["template"]["values"]["body"], first["values"]["body"]);
    assert_eq!(done["template"]["values"]["active"], false);
    let all = mcp
        .call(
            "list_email_template_versions",
            json!({ "org": ORG, "template_id": welcome }),
        )
        .await
        .unwrap();
    assert_eq!(all["items"][0]["body"], "<p>Three</p>");
    let gone = mcp
        .call("restore_email_template_version", args(&json!(999)))
        .await;
    assert!(gone.is_err());
    let (s, _) = w.get("/email/templates/nope/versions").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}
