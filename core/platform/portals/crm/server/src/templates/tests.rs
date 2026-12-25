//! Email templates and their settings end to end against MongoDB (`TEST_MONGODB_URI`): the list, create, edit,
//! images, attachments, test sends, the AI writer, the theme, the brand library, the prompts, the public images
//! and the MCP tools.

use super::{mjml, service};
use crate::Crm;
use axum::body::Body;
use axum::http::{Method, StatusCode};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../../portal.json");
const ORG: &str = "acme";
const PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89";

struct World {
    h: Harness,
    owner: String,
    member: String,
}

impl World {
    async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.h
            .call(method, &format!("/api/o/{ORG}/crm{path}"), body, Some(who))
            .await
    }

    /// A PNG stored for the organization, as an upload would store it.
    async fn png(&self, name: &str) -> String {
        portal_engine::files::store(
            &self.h.records.db,
            ORG,
            "owner@acme.com",
            name,
            "image/png",
            PNG,
        )
        .await
        .unwrap()
        .id
    }

    async fn raw(&self, path: &str) -> (StatusCode, Vec<u8>, String) {
        let res = self
            .h
            .raw(Method::GET, path, Body::empty(), None, None)
            .await;
        let status = res.status();
        let mime = res
            .headers()
            .get("content-type")
            .map(|v| v.to_str().unwrap_or_default().to_owned())
            .unwrap_or_default();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap()
            .to_vec();
        (status, bytes, mime)
    }
}

async fn world(events: bool) -> World {
    let h = Harness::with_ext(
        DEFINITION,
        true,
        events,
        Some(Arc::new(Crm::new("http://127.0.0.1:9/dns"))),
    )
    .await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, "owner@acme.com", "owner", &["crm"], 1))
        .await;
    h.send(member_event(ORG, "sam@acme.com", "member", &["crm"], 2))
        .await;
    World {
        h,
        owner: sso("owner@acme.com", false),
        member: sso("sam@acme.com", false),
    }
}

#[test]
fn the_starter_fits_a_message() {
    let ctx = service::Ctx {
        brand: mjml::Brand {
            logo_url: Some("https://crm.dashapp.cloud/api/crm-email/acme/logo".into()),
            name: "Acme".into(),
            footer_note: mjml::default_footer_note("Acme"),
        },
        ..service::Ctx::default()
    };
    let body = service::body_for(&ctx, &mjml::starter());
    assert!(body.contains("<html"), "{}", &body[..40.min(body.len())]);
    assert!(
        body.contains("{{ first_name }}"),
        "lead placeholders stay for broadcasts"
    );
}

#[tokio::test]
async fn templates_are_created_listed_edited_and_rendered() {
    let w = world(false).await;
    // Create: the slug comes from the name, the MJML from the starter.
    let (s, t) = w
        .call(
            &w.member,
            Method::POST,
            "/email-templates",
            Some(json!({ "name": "Diwali Offer", "subject": "Hi {{ first_name }}" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{t}");
    assert_eq!(t["slug"], "diwali-offer");
    assert_eq!(t["audience"], "any");
    assert!(t["mjml"].as_str().unwrap().contains("Your email heading"));
    assert_eq!(t["available"].as_array().unwrap().len(), 12);
    let id = t["id"].as_str().unwrap().to_owned();
    let rec =
        w.h.records
            .get(ORG, "email-templates", &id)
            .await
            .unwrap()
            .unwrap();
    assert!(
        rec.values["body"]
            .as_str()
            .unwrap()
            .contains("Your email heading"),
        "the body broadcasts send"
    );

    // The same slug again, and missing fields.
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            "/email-templates",
            Some(json!({ "name": "Other", "slug": "diwali-offer", "subject": "x" })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(e["error"], "A CRM template with that slug already exists.");
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            "/email-templates",
            Some(json!({ "name": "!!!" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["subject"], "Subject is required.");
    assert_eq!(e["fields"]["slug"], "Slug is required.");

    // A static one, then the list: search, filter, sort, page.
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/email-templates",
            Some(json!({ "name": "Welcome", "subject": "Welcome", "audience": "static" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, page) = w
        .call(&w.member, Method::POST, "/email-templates/table", Some(json!({ "search": "", "page": 1, "pageSize": 25, "sort": { "field": "name", "dir": "desc" }, "filters": [] })))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(page["total"], 2);
    assert_eq!(page["rows"][0]["name"], "Welcome");
    let (_, page) = w
        .call(&w.member, Method::POST, "/email-templates/table", Some(json!({ "search": "diwali", "page": 1, "pageSize": 25, "sort": null, "filters": [] })))
        .await;
    assert_eq!(page["total"], 1);
    let (_, page) = w
        .call(&w.member, Method::POST, "/email-templates/table", Some(json!({ "search": "", "page": 1, "pageSize": 1, "sort": null, "filters": [{ "field": "audience", "op": "in", "values": ["static"] }] })))
        .await;
    assert_eq!(page["total"], 1);
    assert_eq!(page["rows"][0]["slug"], "welcome");

    // Edit: MJML, variables, stale versions, bad input.
    let mjml_src = "<mjml><mj-body><mj-section><mj-column><mj-text>Hello {{ first_name }}, size {{ shoe }}</mj-text></mj-column></mj-section></mj-body></mjml>";
    let (s, t2) = w
        .call(&w.member, Method::PUT, &format!("/email-templates/{id}"), Some(json!({
            "version": t["version"], "mjml": mjml_src, "variables": [{ "key": "shoe", "description": "Shoe size", "sample": "9" }]
        })))
        .await;
    assert_eq!(s, StatusCode::OK, "{t2}");
    assert_eq!(t2["variables"][0]["key"], "shoe");
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/email-templates/{id}"),
            Some(json!({ "version": t["version"], "name": "Late" })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, e) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/email-templates/{id}"),
            Some(json!({ "variables": [{ "key": "brand_name" }] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    let (s, e) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/email-templates/{id}"),
            Some(json!({ "mjml": "x".repeat(10_001) })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e["fields"]["mjml"].as_str().unwrap().contains("too long"));
    let (s, _) = w
        .call(&w.member, Method::GET, "/email-templates/nope", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Render: header and footer, placeholders filled and found, problems listed.
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            "/email-templates/preview",
            Some(json!({ "mjml": mjml_src, "vars": { "first_name": "Asha <3" } })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let html = r["html"].as_str().unwrap();
    assert!(html.contains("Hello Asha &lt;3"));
    assert!(html.contains("{{ shoe }}"), "unfilled placeholders stay");
    assert!(
        html.contains("/api/crm-email/acme/logo"),
        "the organization's logo heads the email"
    );
    assert!(html.contains("Acme"));
    assert_eq!(r["detectedVariables"], json!(["first_name", "shoe"]));
    let (_, r) = w
        .call(
            &w.member,
            Method::POST,
            "/email-templates/preview",
            Some(json!({ "mjml": "<mjml><mj-body>" })),
        )
        .await;
    assert_eq!(r["html"], "");
    assert!(!r["errors"].as_array().unwrap().is_empty());

    let (s, v) = w
        .call(&w.member, Method::GET, "/email-templates/variables", None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["lead"][1]["key"], "first_name");
    let (_, st) = w
        .call(&w.member, Method::GET, "/email-templates/starter", None)
        .await;
    assert!(st["mjml"].as_str().unwrap().starts_with("<mjml>"));
    w.h.drop().await;
}

#[tokio::test]
async fn images_attachments_and_test_sends() {
    let w = world(false).await;
    let (_, t) = w
        .call(
            &w.member,
            Method::POST,
            "/email-templates",
            Some(json!({ "name": "Promo", "subject": "Hi {{ first_name }}" })),
        )
        .await;
    let id = t["id"].as_str().unwrap().to_owned();
    let file = w.png("hero.png").await;

    // Not public until a template holds it.
    let (s, _, _) = w.raw(&format!("/api/crm-email/{ORG}/files/{file}")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, t) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/email-templates/{id}/images"),
            Some(json!({ "fileId": file })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{t}");
    assert!(
        t["images"][0]["url"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/api/crm-email/{ORG}/files/{file}"))
    );
    let (s, bytes, mime) = w.raw(&format!("/api/crm-email/{ORG}/files/{file}")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(mime, "image/png");
    assert_eq!(bytes, PNG);
    let (s, _, _) = w.raw(&format!("/api/crm-email/other/files/{file}")).await;
    assert_eq!(
        s,
        StatusCode::NOT_FOUND,
        "another organization's link shows nothing"
    );
    let (s, _, mime) = w.raw(&format!("/api/crm-email/{ORG}/logo")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(mime, "image/png");

    // Attachments: add, keep, remove.
    let a = w.png("menu.png").await;
    let (s, t) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/email-templates/{id}"),
            Some(json!({ "addAttachments": [a] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{t}");
    assert_eq!(t["attachments"][0]["name"], "menu.png");

    // A test send lands in the outbox with the attachments and the values filled.
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/email-templates/{id}/send-test"),
            Some(json!({ "to": "nope" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["to"], "Enter a valid email.");
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/email-templates/{id}/send-test"),
            Some(json!({ "to": "Me@Acme.com", "vars": { "first_name": "Zoya" } })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["message"], "Test email queued to me@acme.com.");
    let msg =
        w.h.records
            .get(ORG, "broadcast-messages", r["id"].as_str().unwrap())
            .await
            .unwrap()
            .unwrap();
    assert_eq!(msg.values["subject"], "[Test] Hi Zoya");
    assert!(msg.values["body"].as_str().unwrap().contains("Hi Zoya,"));
    assert_eq!(msg.values["attachments"][0]["id"], json!(a));

    let (s, t) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/email-templates/{id}"),
            Some(json!({ "attachmentIds": [] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(t["attachments"], json!([]));
    let (s, t) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("/email-templates/{id}/images/{file}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(t["images"], json!([]));
    let (s, _, _) = w.raw(&format!("/api/crm-email/{ORG}/files/{file}")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn theme_brand_library_and_logo() {
    let w = world(false).await;
    let (s, v) = w
        .call(&w.member, Method::GET, "/email-settings", None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["isDefaultTheme"], true);
    assert_eq!(v["canManage"], false);
    assert_eq!(v["fonts"].as_array().unwrap().len(), 7);

    // Members cannot change the theme; managers get reasons for bad values.
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            "/email-settings/theme",
            Some(json!({ "primaryColor": "#000000" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, e) = w
        .call(
            &w.owner,
            Method::PUT,
            "/email-settings/theme",
            Some(json!({ "primaryColor": "blue", "buttonRadius": 99 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["buttonRadius"],
        "Use a whole number from 0 to 28."
    );
    let (s, t) = w
        .call(
            &w.owner,
            Method::PUT,
            "/email-settings/theme",
            Some(json!({ "primaryColor": "#0A0", "colorMode": "LIGHT" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{t}");
    assert_eq!(t["theme"]["primaryColor"], "#00aa00");

    // The theme reaches every render; the preview tries one unsaved.
    let (_, r) = w
        .call(
            &w.member,
            Method::POST,
            "/email-templates/preview",
            Some(json!({ "mjml": mjml::starter() })),
        )
        .await;
    let html = r["html"].as_str().unwrap();
    assert!(html.contains("#00aa00"));
    assert!(!html.contains("prefers-color-scheme: dark"), "light only");
    let (_, r) = w
        .call(
            &w.member,
            Method::POST,
            "/email-settings/theme/preview",
            Some(json!({ "theme": { "primaryColor": "#123456" } })),
        )
        .await;
    assert!(r["html"].as_str().unwrap().contains("#123456"));
    let (s, _) = w
        .call(&w.owner, Method::POST, "/email-settings/theme/reset", None)
        .await;
    assert_eq!(s, StatusCode::OK);
    let (_, v) = w.call(&w.owner, Method::GET, "/email-settings", None).await;
    assert_eq!(v["isDefaultTheme"], true);

    // The brand library: uploaded files and https links, PNG/JPEG/GIF only.
    let logo = w.png("logo.png").await;
    let (s, e) = w
        .call(
            &w.owner,
            Method::POST,
            "/email-settings/assets",
            Some(json!({ "items": [{ "kind": "banner", "url": "http://x.test/a.png" }] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["url"],
        "Images must be files served over https."
    );
    let (s, e) = w
        .call(
            &w.owner,
            Method::POST,
            "/email-settings/assets",
            Some(json!({ "items": [{ "kind": "image", "url": "https://x.test/a.svg" }] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    let (s, added) = w
        .call(
            &w.owner,
            Method::POST,
            "/email-settings/assets",
            Some(json!({ "items": [
            { "kind": "logo", "fileId": logo, "name": "  Main logo  " },
            { "kind": "banner", "url": "https://cdn.x.test/hero.jpg", "width": 1200, "height": 400 }
        ] })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{added}");
    let logo_asset = added["added"][0]["id"].as_str().unwrap().to_owned();
    let banner = added["added"][1]["id"].as_str().unwrap().to_owned();
    assert_eq!(added["added"][0]["name"], "Main logo");
    let (s, _, _) = w.raw(&format!("/api/crm-email/{ORG}/files/{logo}")).await;
    assert_eq!(s, StatusCode::OK, "a library file is public");

    // Only a logo can be the email logo; then it heads every email.
    let (s, e) = w
        .call(
            &w.owner,
            Method::PUT,
            "/email-settings/logo",
            Some(json!({ "id": banner })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"], "Only an uploaded logo can be the email logo.");
    let (s, _) = w
        .call(
            &w.owner,
            Method::PUT,
            "/email-settings/logo",
            Some(json!({ "id": logo_asset })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (_, r) = w
        .call(
            &w.member,
            Method::POST,
            "/email-templates/preview",
            Some(json!({ "mjml": mjml::starter() })),
        )
        .await;
    assert!(
        r["html"]
            .as_str()
            .unwrap()
            .contains(&format!("/api/crm-email/{ORG}/files/{logo}"))
    );

    // Rename, move shelves (a logo moved off the shelf stops being the email logo), remove.
    let (s, a) = w
        .call(
            &w.owner,
            Method::PUT,
            &format!("/email-settings/assets/{banner}"),
            Some(json!({ "name": "Hero", "kind": "image" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(a["kind"], "image");
    // Replace the linked banner with an uploaded file: same id, now served from the library.
    let hero = w.png("hero.png").await;
    let (s, a) = w
        .call(
            &w.owner,
            Method::PUT,
            &format!("/email-settings/assets/{banner}"),
            Some(json!({ "fileId": hero, "width": 600, "height": 200 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{a}");
    assert_eq!(a["id"], banner.as_str());
    assert_eq!(a["fileId"], hero.as_str());
    assert_eq!(a["width"], 600);
    assert!(
        a["url"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/files/{hero}"))
    );
    let (s, _, _) = w.raw(&format!("/api/crm-email/{ORG}/files/{hero}")).await;
    assert_eq!(s, StatusCode::OK);
    let svg = portal_engine::files::store(
        &w.h.records.db,
        ORG,
        "owner@acme.com",
        "x.svg",
        "image/svg+xml",
        b"<svg/>",
    )
    .await
    .unwrap()
    .id;
    let (s, _) = w
        .call(
            &w.owner,
            Method::PUT,
            &format!("/email-settings/assets/{banner}"),
            Some(json!({ "fileId": svg })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, _) = w
        .call(
            &w.owner,
            Method::PUT,
            &format!("/email-settings/assets/{logo_asset}"),
            Some(json!({ "kind": "banner" })),
        )
        .await;
    let (_, v) = w.call(&w.owner, Method::GET, "/email-settings", None).await;
    assert_eq!(v["emailLogo"], Value::Null);
    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/email-settings/assets/{banner}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (_, v) = w.call(&w.owner, Method::GET, "/email-settings", None).await;
    assert_eq!(v["assets"].as_array().unwrap().len(), 1);
    let (s, _) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/email-settings/assets/{banner}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn the_ai_writer_and_its_prompts() {
    let w = world(true).await;
    let (s, p) = w
        .call(&w.member, Method::GET, "/email-settings/prompts", None)
        .await;
    assert_eq!(s, StatusCode::OK);
    let prompts = p["prompts"].as_array().unwrap();
    assert_eq!(prompts.len(), 2);
    assert_eq!(prompts[0]["key"], "crm.email_mjml");
    assert_eq!(prompts[1]["required"], json!(["instruction"]));

    // Only the two CRM email prompts, by a manager, keeping {{instruction}}, within 8,000 characters.
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            "/email-settings/prompts/crm.email_mjml",
            Some(json!({ "content": "x", "version": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, e) = w
        .call(
            &w.owner,
            Method::PUT,
            "/email-settings/prompts/other.prompt",
            Some(json!({ "content": "x", "version": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(e["error"], "Only the CRM email prompts can be edited here.");
    let (s, _) = w
        .call(
            &w.owner,
            Method::PUT,
            "/email-settings/prompts/crm.email_mjml.user",
            Some(json!({ "content": "No placeholder", "version": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, e) = w
        .call(
            &w.owner,
            Method::PUT,
            "/email-settings/prompts/crm.email_mjml",
            Some(json!({ "content": "x".repeat(8001), "version": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["content"], "Use at most 8000 characters.");
    let (s, saved) = w
        .call(
            &w.owner,
            Method::PUT,
            "/email-settings/prompts/crm.email_mjml",
            Some(json!({ "content": "Write short emails.", "version": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["isDefault"], false);
    let (s, reset) = w
        .call(
            &w.owner,
            Method::POST,
            "/email-settings/prompts/crm.email_mjml/reset",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(reset["isDefault"], true);

    // The writer: a prompt is needed; the answer must be MJML.
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            "/email-templates/ai",
            Some(json!({ "prompt": "  " })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["prompt"], "Prompt is required.");
    let ask = w.call(
        &w.member,
        Method::POST,
        "/email-templates/ai",
        Some(json!({ "prompt": "A Diwali offer", "audience": "any" })),
    );
    let reply = w.h.ai_reply(ORG, Ok(r#"{"mjml":"<mjml><mj-body><mj-section><mj-column><mj-text>Diwali</mj-text></mj-column></mj-section></mj-body></mjml>"}"#), 50);
    let ((s, out), _) = tokio::join!(ask, reply);
    assert_eq!(s, StatusCode::OK, "{out}");
    assert!(out["mjml"].as_str().unwrap().contains("Diwali"));
    let ask = w.call(
        &w.member,
        Method::POST,
        "/email-templates/ai",
        Some(json!({ "prompt": "Anything" })),
    );
    let reply = w.h.ai_reply(ORG, Ok(r#"{"mjml":"not mjml"}"#), 5);
    let ((s, out), _) = tokio::join!(ask, reply);
    assert_eq!(s, StatusCode::BAD_GATEWAY, "{out}");
    w.h.drop().await;
}

#[tokio::test]
async fn mcp_tools_cover_templates_and_settings() {
    let w = world(false).await;
    let mut mcp = w.h.mcp().await;
    let names: Vec<String> = mcp
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    for n in [
        "get_email_template",
        "render_email_template",
        "get_email_starter_mjml",
        "create_email_template",
        "update_email_template",
        "send_test_email",
        "generate_email_mjml",
        "add_email_template_image",
        "remove_email_template_image",
        "list_email_template_videos",
        "remove_email_template_video",
        "get_email_settings",
        "preview_email_theme",
        "list_email_ai_prompts",
        "update_email_theme",
        "reset_email_theme",
        "add_email_brand_assets",
        "update_email_brand_asset",
        "remove_email_brand_asset",
        "set_email_logo",
        "update_email_ai_prompt",
        "reset_email_ai_prompt",
    ] {
        assert!(names.contains(&n.to_owned()), "missing {n}");
    }
    let t = mcp
        .call("create_email_template", json!({ "org": ORG, "reason": "Set up outreach", "name": "Intro", "subject": "Hello {{ name }}" }))
        .await
        .unwrap();
    let id = t["id"].as_str().unwrap().to_owned();
    assert_eq!(t["slug"], "intro");
    let r = mcp
        .call(
            "render_email_template",
            json!({ "org": ORG, "template_id": id, "vars": { "first_name": "Ravi" } }),
        )
        .await
        .unwrap();
    assert!(r["html"].as_str().unwrap().contains("Hi Ravi,"));
    let u = mcp
        .call("update_email_template", json!({ "org": ORG, "reason": "Rename", "template_id": id, "changes": { "name": "Intro v2" } }))
        .await
        .unwrap();
    assert_eq!(u["name"], "Intro v2");
    let file = w.png("x.png").await;
    let imgs = mcp
        .call(
            "add_email_template_image",
            json!({ "org": ORG, "reason": "Hero", "template_id": id, "file_id": file }),
        )
        .await
        .unwrap();
    assert_eq!(imgs.as_array().unwrap().len(), 1);
    let imgs = mcp
        .call(
            "remove_email_template_image",
            json!({ "org": ORG, "reason": "Unused", "template_id": id, "file_id": file }),
        )
        .await
        .unwrap();
    assert_eq!(imgs, json!([]));
    let sent = mcp
        .call(
            "send_test_email",
            json!({ "org": ORG, "reason": "Check it", "template_id": id, "to": "qa@acme.com" }),
        )
        .await
        .unwrap();
    assert_eq!(sent["ok"], true);

    let t = mcp
        .call(
            "update_email_theme",
            json!({ "org": ORG, "reason": "Brand colours", "theme": { "accentColor": "#ff0000" } }),
        )
        .await
        .unwrap();
    assert_eq!(t["theme"]["accentColor"], "#ff0000");
    let err = mcp
        .call(
            "reset_email_theme",
            json!({ "org": ORG, "reason": "Back to defaults" }),
        )
        .await;
    assert!(err.is_err(), "a confirmed tool refuses without confirm");
    let t = mcp
        .call(
            "reset_email_theme",
            json!({ "org": ORG, "reason": "Back to defaults", "confirm": true }),
        )
        .await
        .unwrap();
    assert_eq!(
        t["theme"]["accentColor"],
        service::Ctx::default().theme.accent_color
    );
    let p = mcp
        .call(
            "preview_email_theme",
            json!({ "org": ORG, "theme": { "primaryColor": "#abcdef" } }),
        )
        .await
        .unwrap();
    assert!(p["html"].as_str().unwrap().contains("#abcdef"));

    let added = mcp
        .call("add_email_brand_assets", json!({ "org": ORG, "reason": "Logo", "items": [{ "kind": "logo", "fileId": w.png("l.png").await }] }))
        .await
        .unwrap();
    let asset = added[0]["id"].as_str().unwrap().to_owned();
    mcp.call(
        "set_email_logo",
        json!({ "org": ORG, "reason": "Use it", "asset_id": asset }),
    )
    .await
    .unwrap();
    let a = mcp
        .call(
            "update_email_brand_asset",
            json!({ "org": ORG, "reason": "Name", "asset_id": asset, "name": "Logo 2" }),
        )
        .await
        .unwrap();
    assert_eq!(a["name"], "Logo 2");
    let s = mcp
        .call("get_email_settings", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(s["emailLogo"], json!(asset));
    mcp.call(
        "remove_email_brand_asset",
        json!({ "org": ORG, "reason": "Old", "asset_id": asset, "confirm": true }),
    )
    .await
    .unwrap();

    let prompts = mcp
        .call("list_email_ai_prompts", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(prompts.as_array().unwrap().len(), 2);
    let saved = mcp
        .call("update_email_ai_prompt", json!({ "org": ORG, "reason": "Tone", "key": "crm.email_mjml", "content": "Be brief.", "expected_version": 0 }))
        .await
        .unwrap();
    assert_eq!(saved["content"], "Be brief.");
    let reset = mcp
        .call(
            "reset_email_ai_prompt",
            json!({ "org": ORG, "reason": "Undo", "key": "crm.email_mjml", "confirm": true }),
        )
        .await
        .unwrap();
    assert_eq!(reset["isDefault"], true);
    let starter = mcp
        .call("get_email_starter_mjml", json!({ "org": ORG }))
        .await
        .unwrap();
    assert!(starter["mjml"].as_str().unwrap().contains("<mjml>"));
    w.h.drop().await;
}

/// Uploads `bytes` as a video of template `id` in chunks; answers the finish call.
async fn upload_video(w: &World, id: &str, name: &str, bytes: &[u8]) -> (StatusCode, Value) {
    use base64::Engine as _;
    let (s, up) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/email-templates/{id}/videos"),
            Some(json!({ "name": name, "size": bytes.len() })),
        )
        .await;
    if s != StatusCode::OK {
        return (s, up);
    }
    let upload = up["uploadId"].as_str().unwrap().to_owned();
    let size = usize::try_from(up["chunkSize"].as_u64().unwrap()).unwrap();
    for (n, part) in bytes.chunks(size).enumerate() {
        let (s, r) = w
            .call(
                &w.member,
                Method::PUT,
                &format!("/email-templates/{id}/videos/uploads/{upload}/{n}"),
                Some(json!({ "data": base64::engine::general_purpose::STANDARD.encode(part) })),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{r}");
    }
    w.call(
        &w.member,
        Method::POST,
        &format!("/email-templates/{id}/videos/uploads/{upload}/finish"),
        None,
    )
    .await
}

#[tokio::test]
async fn video_attachments_upload_in_chunks_and_go_as_links() {
    let w = world(false).await;
    let (_, t) = w
        .call(
            &w.member,
            Method::POST,
            "/email-templates",
            Some(json!({ "name": "Tour", "subject": "See the space" })),
        )
        .await;
    let id = t["id"].as_str().unwrap().to_owned();

    // Too large or empty is refused before any byte is sent.
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/email-templates/{id}/videos"),
            Some(json!({ "name": "big.mp4", "size": 25 * 1024 * 1024 + 1 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["file"], "Max 25MB per attachment.");

    // A file that is not a video is refused at the end, and nothing is kept.
    let (s, e) = upload_video(&w, &id, "notes.mp4", &[7_u8; 1000]).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    assert_eq!(
        e["fields"]["file"],
        "Only image or video files are allowed."
    );

    // A 200 KB MP4 arrives in two chunks.
    let mut mp4 = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2".to_vec();
    mp4.resize(200 * 1024, 1);
    let (s, v) = upload_video(&w, &id, "../tour.mp4", &mp4).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["name"], "tour.mp4");
    assert_eq!(v["mime"], "video/mp4");
    assert_eq!(v["size"], 200 * 1024);
    let vid = v["id"].as_str().unwrap().to_owned();
    let (s, l) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/email-templates/{id}/videos"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(l["videos"][0]["id"], json!(vid));
    assert_eq!(l["maxMb"], 25);

    // The link works without a session, only for this organization.
    let (s, bytes, mime) = w.raw(&format!("/api/crm-email/{ORG}/videos/{vid}")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(mime, "video/mp4");
    assert_eq!(bytes, mp4);
    let (s, _, _) = w.raw(&format!("/api/crm-email/other/videos/{vid}")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // A test send carries the link.
    let (s, r) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/email-templates/{id}/send-test"),
            Some(json!({ "to": "me@acme.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let msg =
        w.h.records
            .get(ORG, "broadcast-messages", r["id"].as_str().unwrap())
            .await
            .unwrap()
            .unwrap();
    let body = msg.values["body"].as_str().unwrap();
    assert!(
        body.contains(&format!("/api/crm-email/{ORG}/videos/{vid}")),
        "{body}"
    );
    assert!(body.contains("tour.mp4</a> (0.2 MB)"));

    // Videos and images share the limit of 10.
    let mut ids = Vec::new();
    for i in 0..9 {
        ids.push(w.png(&format!("p{i}.png")).await);
    }
    let (s, e) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/email-templates/{id}"),
            Some(json!({ "addAttachments": ids.clone() })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{e}");
    let (s, e) = w
        .call(
            &w.member,
            Method::PUT,
            &format!("/email-templates/{id}"),
            Some(json!({ "addAttachments": [w.png("extra.png").await] })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["attachments"],
        "A template sends at most 10 attachments."
    );
    let (s, e) = w
        .call(
            &w.member,
            Method::POST,
            &format!("/email-templates/{id}/videos"),
            Some(json!({ "name": "more.mp4", "size": 10 })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["attachments"],
        "A template sends at most 10 attachments."
    );

    // MCP reads them, and removing one needs the person's OK.
    let mut mcp = w.h.mcp().await;
    let got = mcp
        .call(
            "get_email_template",
            json!({ "org": ORG, "template_id": id }),
        )
        .await
        .unwrap();
    assert_eq!(got["videos"][0]["name"], "tour.mp4");
    let listed = mcp
        .call(
            "list_email_template_videos",
            json!({ "org": ORG, "template_id": id }),
        )
        .await
        .unwrap();
    assert_eq!(listed[0]["id"], json!(vid));
    let refused = mcp
        .call(
            "remove_email_template_video",
            json!({ "org": ORG, "reason": "Old", "template_id": id, "video_id": vid }),
        )
        .await;
    assert!(refused.is_err(), "a confirmed tool refuses without confirm");

    // Removing takes it off and the link stops working.
    let removed = mcp
        .call(
            "remove_email_template_video",
            json!({ "org": ORG, "reason": "Old", "template_id": id, "video_id": vid, "confirm": true }),
        )
        .await
        .unwrap();
    assert_eq!(removed["removed"], json!(vid));
    let (s, _, _) = w.raw(&format!("/api/crm-email/{ORG}/videos/{vid}")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("/email-templates/{id}/videos/{vid}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn the_apps_in_a_store_are_offered_for_an_email() {
    let w = world(false).await;
    let hear = async |kind: &str, id: &str, values: Value| {
        let mut ev = org_event(ORG, 1, "Acme");
        ev.kind = format!("mobile.apps.{kind}");
        ev.data = json!({ "id": id, "title": format!("App {id}"), "values": values });
        super::apps::on_event(&w.h.records, &ev).await.unwrap();
    };
    let play = "https://play.example/a";
    hear("created", "b", json!({ "playUrl": play })).await;
    hear(
        "created",
        "a",
        json!({ "playUrl": "http://no", "appStoreUrl": "https://apps.example/a", "active": true }),
    )
    .await;
    hear("created", "c", json!({ "playUrl": play, "active": false })).await;
    hear("created", "d", json!({})).await;
    let list = async || {
        let (s, v) = w
            .call(&w.member, Method::GET, "/email-templates/apps", None)
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["apps"].clone()
    };
    assert_eq!(
        list().await,
        json!([
            { "name": "App a", "play": "", "appStore": "https://apps.example/a" },
            { "name": "App b", "play": play, "appStore": "" },
        ])
    );
    hear("deleted", "a", Value::Null).await;
    hear("updated", "b", json!({ "playUrl": "" })).await;
    assert_eq!(list().await, json!([]));
    w.h.drop().await;
}
