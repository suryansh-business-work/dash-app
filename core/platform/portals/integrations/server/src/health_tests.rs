//! What needs somebody: the daily test and its alerts, the attention list, diagnostics, limits, the request log, who
//! may see what, and the MCP tools.

use crate::inbound_tests::{connect, harness, harness_with, number_reply, outside, sent};
use crate::mock_tests::{answer, mock, mock_live, ok};
use crate::{Integrations, health, store};
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, doc};
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Value, json};
use std::sync::Arc;

const NUMBER: &str = "/v27.0/77";
const DAY: i64 = 86_400_000;

fn at(ms: i64) -> DateTime {
    DateTime::from_millis(DateTime::now().timestamp_millis() + ms)
}

/// Makes every connection as if last tested two days ago.
async fn old(h: &Harness) {
    store::coll(&h.records.db)
        .update_many(
            doc! {},
            doc! { "$set": { "lastTest.at": at(-2 * DAY) }, "$unset": { "retest": "" } },
        )
        .await
        .unwrap();
}

async fn alerts(h: &Harness) -> Vec<String> {
    sent(h, "integrations.alerts.created")
        .await
        .iter()
        .map(|e| e["data"]["values"]["kind"].as_str().unwrap().to_owned())
        .collect()
}

async fn items(h: &Harness) -> Vec<Value> {
    let (s, v) = h.get("/api/o/demo/attention").await;
    assert_eq!(s, StatusCode::OK);
    v["items"].as_array().unwrap().clone()
}

#[tokio::test]
async fn a_connection_that_stops_working_is_noticed() {
    let (ctx, seen, replies) = mock_live(vec![number_reply()]).await;
    let (h, ext) = harness_with(ctx).await;
    let id = connect(&h, "Main").await;
    assert!(items(&h).await.is_empty());
    let tries = || {
        let seen = seen.lock().unwrap();
        seen.iter().filter(|s| s.path == NUMBER).count()
    };
    let before = tries();
    health::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(tries(), before, "tested today already");

    // No answer proves nothing.
    old(&h).await;
    answer(&replies, NUMBER, (503, json!({}), vec![]));
    health::sweep(&ext, &h.records).await.unwrap();
    assert!(tries() > before);
    assert!(items(&h).await.is_empty() && alerts(&h).await.is_empty());

    old(&h).await;
    let refused = json!({ "error": { "message": "Token expired" } });
    answer(&replies, NUMBER, (401, refused, vec![]));
    health::sweep(&ext, &h.records).await.unwrap();
    let (_, kept) = h.get("/api/o/demo/m/alerts?sort=createdAt").await;
    assert!(kept.to_string().contains("stopped working"), "{kept}");
    let told = sent(&h, "integrations.alerts.created").await;
    let v = &told[0]["data"]["values"];
    assert_eq!(
        (&v["kind"], &v["connection"]),
        (&json!("failed"), &json!(id))
    );
    assert_eq!(v["link"], "https://integrations.example/o/demo/connections");
    assert!(v["message"].as_str().unwrap().contains("Token expired"));
    let need = items(&h).await;
    assert_eq!(need.len(), 1);
    assert_eq!(
        (&need[0]["reason"], &need[0]["level"], &need[0]["action"]),
        (&json!("failed"), &json!("error"), &json!("test"))
    );
    // Still broken tomorrow: one alert is enough. Then it works again.
    old(&h).await;
    health::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(alerts(&h).await, ["failed"]);
    old(&h).await;
    answer(&replies, NUMBER, number_reply().1);
    health::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(alerts(&h).await, ["failed", "recovered"]);
    let by = h
        .records
        .coll(crate::routes::TESTS)
        .count_documents(doc! { "values.testedBy": "integrations@schedule" })
        .await
        .unwrap();
    assert_eq!(by, 3, "failures and changes are in the Test log");
    h.drop().await;
}

#[tokio::test]
async fn credit_and_sign_ins_are_watched() {
    const LEFT: &str = "/2010-04-01/Accounts/AC1/Balance.json";
    let (ctx, _, replies) = mock_live(vec![
        (
            "/2010-04-01/Accounts/AC1.json",
            ok(json!({ "status": "active", "friendly_name": "Acme" })),
        ),
        (LEFT, ok(json!({ "balance": "4", "currency": "USD" }))),
    ])
    .await;
    let (h, ext) = harness_with(ctx).await;
    let (_, c) = h
        .post(
            "/api/o/demo/connections",
            json!({ "provider": "twilio-sms", "name": "Texts", "values": {
                "account_sid": "AC1", "auth_token": "12345", "from": "+14155550100", "low_balance": "5" } }),
        )
        .await;
    let id = c["id"].as_str().unwrap();
    assert_eq!(items(&h).await[0]["reason"], "untested");
    h.post(&format!("/api/o/demo/connections/{id}/test"), json!({}))
        .await;
    for _ in 0..2 {
        old(&h).await;
        health::sweep(&ext, &h.records).await.unwrap();
    }
    assert_eq!(alerts(&h).await, ["low-balance"], "told once");
    assert_eq!(items(&h).await[0]["text"], "Only 4.00 USD left.");
    answer(
        &replies,
        LEFT,
        ok(json!({ "balance": "50", "currency": "USD" })),
    );
    old(&h).await;
    health::sweep(&ext, &h.records).await.unwrap();
    assert!(items(&h).await.is_empty());

    // A sign-in that cannot renew itself and ends in two days.
    let (_, g) = h
        .post(
            "/api/o/demo/connections",
            json!({ "provider": "linkedin", "name": "Page", "values": { "client_id": "c", "client_secret": "s" } }),
        )
        .await;
    let id = g["id"].as_str().unwrap_or_else(|| panic!("{g}"));
    assert_eq!(items(&h).await[0]["reason"], "authorize");
    let works = doc! { "status": "connected", "statusMessage": null, "tokenExpiresAt": at(2 * DAY),
    "lastTest": { "ok": true, "message": "", "at": DateTime::now() } };
    store::coll(&h.records.db)
        .update_one(doc! { "_id": id }, doc! { "$set": works })
        .await
        .unwrap();
    let need = items(&h).await;
    assert_eq!(
        (&need[0]["reason"], &need[0]["action"]),
        (&json!("expiring"), &json!("authorize")),
        "{need:?}"
    );
    // Switched off while it is the default.
    h.put(
        &format!("/api/o/demo/connections/{id}/active"),
        json!({ "active": false }),
    )
    .await;
    let need = items(&h).await;
    assert_eq!(
        (&need[0]["reason"], &need[0]["action"]),
        (&json!("off"), &json!("on")),
        "{need:?}"
    );
    h.drop().await;
}

#[tokio::test]
async fn diagnostics_say_what_to_do() {
    let (ctx, _, replies) = mock_live(vec![number_reply()]).await;
    let h = harness(ctx).await;
    let id = connect(&h, "Main").await;
    let path = format!("/api/o/demo/connections/{id}/diagnostics");
    let check = async |what: &str| {
        let (s, v) = h.get(&path).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let all = v["checks"].as_array().unwrap();
        let c = all.iter().find(|c| c["id"] == json!(what)).cloned();
        c.unwrap_or_else(|| panic!("no {what}: {v}"))
    };
    for (what, state) in [
        ("on", "ok"),
        ("use", "ok"),
        ("test", "ok"),
        ("address", "warn"),
        ("signature", "ok"),
        ("templates", "info"),
    ] {
        assert_eq!(check(what).await["state"], state, "{what}");
    }
    let (_, a) = h
        .post(&format!("/api/o/demo/connections/{id}/inbound"), json!({}))
        .await;
    assert_eq!(check("address").await["state"], "info");
    let url = a["url"].as_str().unwrap();
    let post = &url[url.find("/api/").unwrap()..];
    outside(&h, Method::POST, post, "{}", Some("sha256=1")).await;
    let c = check("posts").await;
    assert_eq!(c["state"], "bad");
    let said = c["detail"].as_str().unwrap();
    assert!(said.contains("1 with a wrong signature"), "{said}");
    let refused = json!({ "error": { "message": "Token expired" } });
    answer(&replies, NUMBER, (401, refused, vec![]));
    h.post(&format!("/api/o/demo/connections/{id}/test"), json!({}))
        .await;
    assert_eq!(check("test").await["state"], "bad");
    let on = check("on").await;
    assert!(on["detail"].as_str().unwrap().contains("Token expired"));
    h.drop().await;
}

#[tokio::test]
async fn every_call_is_noted_without_secrets() {
    let (ctx, _, replies) = mock_live(vec![number_reply()]).await;
    let h = harness(ctx).await;
    let id = connect(&h, "Main").await;
    answer(&replies, NUMBER, (500, json!({}), vec![]));
    h.post(&format!("/api/o/demo/connections/{id}/test"), json!({}))
        .await;
    let (s, v) = h.get(&format!("/api/o/demo/calls?connection={id}")).await;
    assert_eq!(s, StatusCode::OK);
    let all = v["calls"].as_array().unwrap();
    assert_eq!(all.len(), 2);
    let c = &all[0];
    assert_eq!(
        (&c["purpose"], &c["status"], &c["ok"], &c["path"]),
        (&json!("test"), &json!(500), &json!(false), &json!(NUMBER))
    );
    assert!(!v.to_string().contains("shh"), "{v}");
    let (_, bad) = h.get("/api/o/demo/calls?failed=true&limit=500").await;
    assert_eq!(bad["calls"].as_array().unwrap().len(), 1);
    h.drop().await;
}

#[tokio::test]
async fn test_sends_are_limited() {
    let took = ok(json!({ "messages": [{ "id": "w" }] }));
    let (ctx, _) = mock(vec![number_reply(), ("/v27.0/77/messages", took)]).await;
    let h = harness(ctx).await;
    let id = connect(&h, "Main").await;
    let send = format!("/api/o/demo/connections/{id}/send");
    let body = json!({ "to": "+919876543210", "body": "Hi" });
    let mut seen = Vec::new();
    for _ in 0..12 {
        let from = [("x-real-ip", "203.0.113.9")];
        let (s, _) = h
            .call_with(Method::POST, &send, Some(body.clone()), None, &from)
            .await;
        seen.push(s);
    }
    let good = seen.iter().filter(|s| **s == StatusCode::OK).count();
    assert_eq!(good, 10);
    assert_eq!(seen[11], StatusCode::TOO_MANY_REQUESTS);
    h.drop().await;
}

#[tokio::test]
async fn fields_are_checked_and_notes_kept() {
    let (ctx, _) = mock(vec![]).await;
    let h = harness(ctx).await;
    let add = async |provider: &str, values: Value, notes: &str| {
        let body = json!({ "provider": provider, "name": "X", "notes": notes, "values": values });
        h.post("/api/o/demo/connections", body).await
    };
    for (provider, values, field) in [
        (
            "sendgrid",
            json!({ "api_key": "k", "from_email": "not-an-address" }),
            "from_email",
        ),
        (
            "smtp",
            json!({ "host": "https://mail.example", "port": "587", "from_email": "a@example.com" }),
            "host",
        ),
        (
            "smtp",
            json!({ "host": "mail.example", "port": "many", "from_email": "a@example.com" }),
            "port",
        ),
        (
            "fcm",
            json!({ "service_account_json": "nope" }),
            "service_account_json",
        ),
        (
            "wati",
            json!({ "api_host": "wati", "api_token": "k" }),
            "api_host",
        ),
    ] {
        let (s, e) = add(provider, values, "").await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{provider}: {e}");
        assert!(e.to_string().contains(field), "{provider} {field}: {e}");
    }
    let good = json!({ "api_key": "k", "from_email": "a@example.com" });
    let (s, _) = add("sendgrid", good.clone(), &"x".repeat(5000)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, c) = add("sendgrid", good, "Paid by the marketing team.").await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(c["notes"], "Paid by the marketing team.");
    // The list of providers says what each can do.
    let (_, all) = h.get("/api/integrations/providers").await;
    let can = |id: &str| {
        let all = all["providers"].as_array().unwrap();
        all.iter().find(|p| p["id"] == json!(id)).unwrap()["can"].clone()
    };
    assert_eq!(
        can("meta-whatsapp"),
        json!(["messages", "reports", "templates", "number", "costs"])
    );
    assert_eq!(
        can("twilio-voice"),
        json!(["reports", "balance", "records", "status"])
    );
    assert_eq!(can("msg91-otp"), json!(["reports", "code"]));
    assert_eq!(can("slack"), json!(["slack"]));
    h.drop().await;
}

pub const ORG: &str = "acme";
pub const OWNER: &str = "owner@acme.example";
pub const MEMBER: &str = "member@acme.example";
pub const STRANGER: &str = "owner@other.example";

/// With sign-in: two organizations, each with an owner and a member.
pub async fn company(ctx: crate::http::Ctx) -> Harness {
    let ext = Integrations {
        vault: crate::vault::Vault::from_base64(portal_engine::seal::DEV_KEY).unwrap(),
        ctx,
        asking: Arc::new(tokio::sync::Semaphore::new(1)),
        pushing: Arc::new(tokio::sync::Semaphore::new(1)),
        transit: portal_engine::seal::Sealer::from_base64(portal_engine::seal::DEV_KEY, "").ok(),
        origin: "https://integrations.example".into(),
    };
    let h = Harness::with_ext(crate::DEFINITION, true, true, Some(Arc::new(ext))).await;
    for org in [ORG, "other"] {
        h.send(org_event(org, 1, org)).await;
        let (owner, member) = (
            format!("owner@{org}.example"),
            format!("member@{org}.example"),
        );
        h.send(member_event(org, &owner, "owner", &[], 1)).await;
        h.send(member_event(org, &member, "member", &["integrations"], 1))
            .await;
    }
    h
}

pub async fn by(
    h: &Harness,
    who: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    h.call(method, path, body, Some(&sso(who, false))).await
}

async fn owned(h: &Harness) -> String {
    let body = json!({ "provider": "meta-whatsapp", "name": "Main", "values": {
        "access_token": "tok-secret", "phone_number_id": "77", "app_secret": "shh-secret", "business_account_id": "900" } });
    let path = "/api/o/acme/connections";
    let (s, c) = by(h, OWNER, Method::POST, path, Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    c["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn only_managers_of_the_organization_see_the_logs() {
    let (ctx, _) = mock(vec![number_reply()]).await;
    let h = company(ctx).await;
    let id = owned(&h).await;
    let post = || Some(json!({}));
    let routes = [
        (Method::GET, "webhooks".to_owned(), None),
        (Method::POST, "webhooks/x/replay".to_owned(), post()),
        (Method::GET, "calls".to_owned(), None),
        (Method::GET, format!("connections/{id}/diagnostics"), None),
        (Method::GET, format!("connections/{id}/balance"), None),
        (Method::GET, format!("connections/{id}/call-records"), None),
        (Method::POST, format!("connections/{id}/code"), post()),
        (
            Method::POST,
            format!("connections/{id}/templates/sync"),
            post(),
        ),
        (Method::POST, format!("connections/{id}/inbound"), post()),
    ];
    for (method, path, body) in routes {
        let url = format!("/api/o/{ORG}/{path}");
        for who in [MEMBER, STRANGER] {
            let (s, e) = by(&h, who, method.clone(), &url, body.clone()).await;
            let refused = matches!(s, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND);
            assert!(refused, "{who} {path}: {s} {e}");
        }
        let (s, _) = h.call(method.clone(), &url, body.clone(), None).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{path}");
        // Another organization's owner does not reach this connection through their own.
        if path.contains(&id) {
            let url = format!("/api/o/other/{path}");
            let (s, e) = by(&h, STRANGER, method, &url, body).await;
            assert_eq!(s, StatusCode::NOT_FOUND, "{path}: {e}");
        }
    }
    // Everybody who works here sees what needs attention.
    let path = "/api/o/acme/attention";
    let (s, v) = by(&h, MEMBER, Method::GET, path, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["items"][0]["reason"], "untested");
    let (s, _) = by(&h, STRANGER, Method::GET, path, None).await;
    assert!(s.is_client_error());
    h.drop().await;
}

const TOOLS: [&str; 43] = [
    "list_providers",
    "list_connections",
    "list_connections_needing_attention",
    "diagnose_connection",
    "test_connection",
    "set_default_connection",
    "switch_connection",
    "list_webhook_posts",
    "replay_webhook_post",
    "list_provider_calls",
    "sync_whatsapp_templates",
    "get_carrier_balance",
    "list_carrier_calls",
    "list_portal_connections",
    "get_slack_workspace",
    "get_carrier_call",
    "check_whatsapp_number",
    "check_whatsapp_message",
    "estimate_whatsapp_cost",
    "list_ai_models",
    "assign_portal_connection",
    "join_slack_channel",
    "set_slack_default_channel",
    "set_ai_model",
    "refresh_delivery_status",
    "list_ai_catalogue",
    "sync_ai_models",
    "set_ai_model_price",
    "set_ai_default",
    "set_ai_cost_limits",
    "get_shipping_rates",
    "track_shipment",
    "get_shipping_label",
    "cancel_shipment",
    "read_mailbox",
    "revoke_warmup_access",
    "remove_published_post",
    "search_stock_media",
    "transcribe_recording",
    "check_tax_number",
    "upload_file_to_storage",
    "get_gateway_payment",
    "read_gateway_settlements",
];

#[tokio::test]
async fn ai_apps_manage_connections_without_seeing_keys() {
    let list =
        json!({ "data": [{ "id": "1", "name": "offer", "language": "en", "status": "APPROVED" }] });
    let (ctx, _) = mock(vec![
        number_reply(),
        ("/v27.0/900/message_templates", ok(list)),
    ])
    .await;
    let h = company(ctx).await;
    let id = owned(&h).await;
    let mut mcp = h.mcp_as(ORG, OWNER, true).await;
    let names: Vec<Value> = mcp
        .tools()
        .await
        .iter()
        .map(|t| t["name"].clone())
        .collect();
    for tool in TOOLS {
        assert!(names.contains(&json!(tool)), "{tool}: {names:?}");
    }
    let all = json!({ "org": ORG });
    let one = |more: Value| {
        let mut a = json!({ "org": ORG, "connection": id });
        a.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        a
    };
    let why = "The owner asked.";
    let v = mcp.call("list_connections", all.clone()).await.unwrap();
    assert_eq!(v["connections"][0]["name"], "Main", "{v}");
    let asked = one(json!({ "reason": why }));
    let v = mcp.call("test_connection", asked.clone()).await.unwrap();
    assert_eq!(v["ok"], true, "{v}");
    let v = mcp.call("sync_whatsapp_templates", asked).await.unwrap();
    assert_eq!(v["count"], 1);
    let off = one(json!({ "active": false, "reason": why }));
    let e = mcp.call("switch_connection", off).await.unwrap_err();
    assert!(e.contains("confirm"), "{e}");
    let off = one(json!({ "active": false, "reason": why, "confirm": true }));
    let v = mcp.call("switch_connection", off).await.unwrap();
    assert_eq!(v["connections"][0]["active"], false);
    let v = mcp
        .call("list_connections_needing_attention", all.clone())
        .await
        .unwrap();
    assert_eq!(v["items"][0]["reason"], "off");
    let default = one(json!({ "reason": why, "confirm": true }));
    let v = mcp.call("set_default_connection", default).await.unwrap();
    assert_eq!(v["connections"][0]["inUse"], true, "{v}");
    for (tool, args) in [
        ("list_connections", all.clone()),
        ("diagnose_connection", one(json!({}))),
        ("list_webhook_posts", all.clone()),
        ("list_provider_calls", all.clone()),
        ("list_providers", all),
    ] {
        let v = mcp.call(tool, args).await.unwrap().to_string();
        assert!(
            !v.contains("tok-secret") && !v.contains("shh-secret"),
            "{tool}"
        );
    }
    for tool in ["get_carrier_balance", "list_carrier_calls"] {
        assert!(mcp.call(tool, one(json!({}))).await.is_err(), "{tool}");
    }
    let nope = json!({ "org": ORG, "id": "nope", "reason": why });
    assert!(mcp.call("replay_webhook_post", nope).await.is_err());

    // Not for another organization's connection.
    let mut other = h.mcp_as("other", STRANGER, true).await;
    let theirs = json!({ "org": "other", "connection": id });
    assert!(other.call("diagnose_connection", theirs).await.is_err());
    h.drop().await;
}
