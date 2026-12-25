//! What a connection's account looks like from here: Slack's permissions and channels, models, WhatsApp numbers,
//! prices and checks before a send, one call in full, deliveries without news, and which portal uses what.

use crate::adapters::{self, Outbound};
use crate::health_tests::{MEMBER, ORG, OWNER, STRANGER, by, company};
use crate::inbound_tests::{connect, harness, harness_with};
use crate::mock_tests::{answer, conn, message, mock, mock_live, ok};
use crate::routes_tests::{LIST, add};
use crate::{carrier, code, dispatch, reconcile, whatsapp};
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, doc};
use portal_engine::records::Actor;
use portal_engine::testing::Harness;
use serde_json::{Map, Value, json};

const MAP: &str = "/api/o/demo/portals";

fn refused(v: &Value) -> &str {
    v["error"].as_str().unwrap_or_default()
}

/* ----------------------------------- slack --------------------------------- */

fn auth(scopes: &'static str) -> (u16, Value, Vec<(&'static str, &'static str)>) {
    (
        200,
        json!({ "ok": true, "team": "Acme", "user": "alerts" }),
        vec![("x-oauth-scopes", scopes)],
    )
}

#[tokio::test]
async fn slack_tells_what_the_bot_may_do_and_where() {
    let channels = json!({ "ok": true, "channels": [
        { "id": "C2", "name": "support", "is_member": true, "num_members": 7 },
        { "id": "C1", "name": "alerts", "is_private": false, "num_members": 2 }], "response_metadata": { "next_cursor": "" } });
    let (ctx, seen, replies) = mock_live(vec![
        ("/api/auth.test", auth("chat:write,channels:read")),
        ("/api/conversations.list", ok(channels)),
        (
            "/api/conversations.join",
            ok(json!({ "ok": true, "channel": { "id": "C1", "name": "alerts", "is_member": true } })),
        ),
    ])
    .await;
    let h = harness(ctx).await;
    let id = add(&h, "slack", "Team", json!({ "bot_token": "xoxb-secret" })).await;
    let one = format!("{LIST}/{id}/slack");
    let (s, v) = h.get(&one).await;
    assert_eq!((s, &v["team"]), (StatusCode::OK, &json!("Acme")), "{v}");
    let granted: Vec<(&str, bool)> = v["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["scope"].as_str().unwrap(), p["granted"] == true))
        .collect();
    assert_eq!(
        granted[..3],
        [
            ("chat:write", true),
            ("channels:read", true),
            ("channels:join", false)
        ]
    );
    assert_eq!(
        (
            &v["channels"][0]["name"],
            &v["channels"][1]["joined"],
            &v["more"]
        ),
        (&json!("alerts"), &json!(true), &json!(false)),
        "by name"
    );
    let asked = seen.lock().unwrap().last().unwrap().clone();
    assert_eq!(asked.auth, "Bearer xoxb-secret");
    assert!(
        asked.body.contains("types=public_channel&"),
        "no private ones without the scope: {}",
        asked.body
    );

    // Joined with one click, then made the default.
    let (s, v) = h
        .post(&format!("{one}/join"), json!({ "channel": "C1" }))
        .await;
    assert_eq!(
        (s, &v["channel"]["joined"]),
        (StatusCode::OK, &json!(true)),
        "{v}"
    );
    let (s, v) = h
        .put(&format!("{one}/channel"), json!({ "channel": " C1 " }))
        .await;
    assert_eq!(
        (s, &v["config"]["default_channel"]),
        (StatusCode::OK, &json!("C1"))
    );
    assert_eq!(v["version"], 2, "an open edit form notices it");
    let (_, v) = h.get(&one).await;
    assert_eq!(v["defaultChannel"], "C1");
    let (s, _) = h
        .put(&format!("{one}/channel"), json!({ "channel": "two words" }))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // Without a scope to list, the permissions say why there is nothing; a refusal is told in words.
    answer(&replies, "/api/auth.test", auth("chat:write"));
    let (_, v) = h.get(&one).await;
    assert_eq!(v["channels"], json!([]));
    for (error, word) in [
        ("method_not_supported_for_channel_type", "/invite"),
        ("is_archived", "archived"),
        ("missing_scope", "channels:join"),
    ] {
        let no = json!({ "ok": false, "error": error, "needed": "channels:join" });
        answer(&replies, "/api/conversations.join", ok(no));
        let (s, v) = h
            .post(&format!("{one}/join"), json!({ "channel": "C1" }))
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        assert!(refused(&v).contains(word), "{v}");
    }
    let chat = add(&h, "telegram", "Bot", json!({ "bot_token": "1:a" })).await;
    let (s, v) = h.get(&format!("{LIST}/{chat}/slack")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(refused(&v).contains("not a Slack"), "{v}");
    h.drop().await;
}

#[tokio::test]
async fn an_alert_has_a_title_details_and_a_button() {
    let (ctx, seen) = mock(vec![
        (
            "/api/chat.postMessage",
            ok(json!({ "ok": true, "channel": "C1", "ts": "1" })),
        ),
        ("/api/webhooks/1/x", ok(json!({ "id": "9" }))),
    ])
    .await;
    let mut alert = message("#ops", None, &[]);
    if let Outbound::Message {
        subject,
        body,
        options,
        ..
    } = &mut alert
    {
        *subject = "Payout failed".into();
        *body = "The bank said no.".into();
        options.link = "https://finance.example/p/1".into();
    }
    let mut c = conn("slack", json!({}), json!({ "bot_token": "xoxb-1" }));
    adapters::send(&ctx, &mut c, &alert).await.unwrap();
    let form: std::collections::HashMap<String, String> =
        url::form_urlencoded::parse(seen.lock().unwrap()[0].body.as_bytes())
            .into_owned()
            .collect();
    assert_eq!(
        form["text"],
        "Payout failed\nThe bank said no.\nhttps://finance.example/p/1"
    );
    let blocks: Value = serde_json::from_str(&form["blocks"]).unwrap();
    assert_eq!(blocks[0]["text"]["text"], "Payout failed");
    assert_eq!(
        blocks[2]["elements"][0]["url"],
        "https://finance.example/p/1"
    );

    // Discord has no buttons for webhooks: one text.
    let hook = json!({ "webhook_url": "https://discord.com/api/webhooks/1/x" });
    let mut c = conn("discord", json!({}), hook);
    adapters::send(&ctx, &mut c, &alert).await.unwrap();
    let said = seen.lock().unwrap().last().unwrap().json();
    assert_eq!(said["content"], form["text"].as_str());
}

/* ----------------------------------- models -------------------------------- */

#[tokio::test]
async fn models_are_chosen_from_the_providers_list() {
    let list = json!({ "data": [
        { "id": "big", "pricing": { "prompt": "0.00001", "completion": "0.00005" }, "context_length": 9 },
        { "id": "a-small", "pricing": { "prompt": "0.0000001", "completion": "0.0000002" } },
        { "id": "a-small" }] });
    let (ctx, _, replies) = mock_live(vec![("/api/v1/models", ok(list))]).await;
    let h = harness(ctx).await;
    let id = add(
        &h,
        "openrouter",
        "Router",
        json!({ "api_key": "k", "model": "old" }),
    )
    .await;
    let one = format!("{LIST}/{id}");
    let (s, v) = h.get(&format!("{one}/models")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let names: Vec<&Value> = v["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| &m["id"])
        .collect();
    assert_eq!(names, [&json!("a-small"), &json!("big")]);
    assert!(
        v["models"][1]["warning"].as_str().unwrap().contains("$50"),
        "{v}"
    );
    assert_eq!((&v["current"], &v["known"]), (&json!("old"), &json!(false)));
    let (s, v) = h
        .put(&format!("{one}/model"), json!({ "model": "a-small" }))
        .await;
    assert_eq!(
        (s, &v["config"]["model"]),
        (StatusCode::OK, &json!("a-small"))
    );
    let (_, v) = h.get(&format!("{one}/models")).await;
    assert_eq!(v["known"], true);
    let (s, _) = h
        .put(&format!("{one}/model"), json!({ "model": " " }))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    answer(&replies, "/api/v1/models", ok(json!({ "nothing": 1 })));
    let (s, v) = h.get(&format!("{one}/models")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(refused(&v).contains("did not send a list"), "{v}");
    let mail = crate::routes_tests::resend(&h, "Mail").await;
    let (s, _) = h.get(&format!("{LIST}/{mail}/models")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    h.drop().await;
}

#[tokio::test]
async fn anthropic_and_gemini_list_theirs_their_own_way() {
    let (ctx, seen) = mock(vec![
        (
            "/v1/models",
            ok(json!({ "data": [{ "id": "claude-x", "display_name": "Claude X" }] })),
        ),
        (
            "/v1beta/models",
            ok(json!({ "models": [
                { "name": "models/writer", "supportedGenerationMethods": ["generateContent"] },
                { "name": "models/embedder", "supportedGenerationMethods": ["embedContent"] }] })),
        ),
    ])
    .await;
    let c = conn("anthropic", json!({}), json!({ "api_key": "k1" }));
    let all = crate::models::fetch(&ctx, &c).await.unwrap();
    assert_eq!(all[0]["name"], "Claude X");
    let c = conn("gemini", json!({}), json!({ "api_key": "k2" }));
    let all = crate::models::fetch(&ctx, &c).await.unwrap();
    assert_eq!((all.len(), &all[0]["id"]), (1, &json!("writer")));
    let seen = seen.lock().unwrap();
    assert_eq!(
        (
            seen[0].header("x-api-key"),
            seen[1].header("x-goog-api-key")
        ),
        ("k1", "k2")
    );
}

/* ---------------------------------- whatsapp ------------------------------- */

fn states(v: &[Value]) -> Vec<(String, String)> {
    let s = |l: &Value, k: &str| l[k].as_str().unwrap_or_default().to_owned();
    v.iter().map(|l| (s(l, "id"), s(l, "state"))).collect()
}

fn pairs(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

#[tokio::test]
async fn a_number_tells_its_limit_and_quality() {
    let (ctx, _, replies) = mock_live(vec![(
        "/v27.0/100",
        ok(json!({ "verified_name": "Acme", "display_phone_number": "+91 1", "quality_rating": "YELLOW",
            "name_status": "APPROVED", "status": "CONNECTED", "messaging_limit_tier": "TIER_10K" })),
    )])
    .await;
    let c = conn(
        "meta-whatsapp",
        json!({ "phone_number_id": "100", "api_version": "v27.0" }),
        json!({ "access_token": "t" }),
    );
    let v = whatsapp::number(&ctx, &c).await.unwrap();
    let fine = [
        ("number", "info"),
        ("name", "ok"),
        ("status", "ok"),
        ("quality", "warn"),
        ("limit", "ok"),
    ];
    assert_eq!(states(&v), pairs(&fine));
    assert_eq!(v[4]["detail"], "10,000 new people a day.");
    for (name, status, seen) in [
        ("DECLINED", "BANNED", ["bad", "bad"]),
        ("PENDING_REVIEW", "FLAGGED", ["warn", "warn"]),
        ("", "", ["info", "info"]),
    ] {
        let body = json!({ "name_status": name, "status": status, "quality_rating": "GREEN" });
        answer(&replies, "/v27.0/100", ok(body));
        let v = whatsapp::number(&ctx, &c).await.unwrap();
        assert_eq!(
            [&v[1]["state"], &v[2]["state"]],
            [&json!(seen[0]), &json!(seen[1])]
        );
        assert_eq!(v[4]["state"], "info", "no limit told");
    }
    answer(
        &replies,
        "/v27.0/100",
        (
            401,
            json!({ "error": { "message": "Token expired" } }),
            vec![],
        ),
    );
    let why = whatsapp::number(&ctx, &c).await.unwrap_err();
    assert!(why.contains("Token expired"), "{why}");
}

#[tokio::test]
async fn gupshup_and_aisensy_tell_theirs_and_the_credit() {
    let project = json!({ "data": { "credit": 12_345_678, "billing_currency": "INR", "wa_messaging_tier": "TIER_1K",
        "wa_quality_rating": "GREEN", "status": "CONNECTED", "active_plan": "PRO", "plan_renewal_on": "2026-12-31",
        "wa_number": 919_999_999_999_u64, "wa_display_name": "Acme" } });
    let (ctx, seen, replies) = mock_live(vec![
        ("/wa/app/app1/health", ok(json!({ "healthy": "true" }))),
        ("/wa/app/app1/ratings", ok(json!({ "ratings": { "currentQuality": "Low", "currentLimit": "TIER_100K" } }))),
        (
            "/wa/app/app1/wallet/balance",
            ok(json!({ "status": "success", "walletResponse": { "currency": "USD", "currentBalance": 30.5 } })),
        ),
        ("/project-apis/v1/project/p1", ok(project)),
    ])
    .await;
    let gs = conn(
        "gupshup",
        json!({ "app_id": "app1", "low_balance": "50" }),
        json!({ "api_key": "gk" }),
    );
    let v = whatsapp::number(&ctx, &gs).await.unwrap();
    assert_eq!(
        states(&v),
        pairs(&[("status", "ok"), ("quality", "bad"), ("limit", "ok")])
    );
    assert_eq!(seen.lock().unwrap()[0].header("apikey"), "gk");
    let b = carrier::balance(&ctx, &gs).await.unwrap();
    assert_eq!(
        (b.amount, b.currency.as_str(), carrier::is_low(&gs, &b)),
        (30.5, "USD", true)
    );
    answer(
        &replies,
        "/wa/app/app1/health",
        ok(json!({ "healthy": false })),
    );
    answer(&replies, "/wa/app/app1/ratings", (404, json!({}), vec![]));
    let v = whatsapp::number(&ctx, &gs).await.unwrap();
    assert_eq!(
        states(&v),
        pairs(&[("status", "bad"), ("quality", "info"), ("limit", "info")])
    );

    let mut c = conn(
        "aisensy",
        json!({ "project_id": "p1" }),
        json!({ "api_key": "k", "project_key": "pw" }),
    );
    let v = whatsapp::number(&ctx, &c).await.unwrap();
    let all = [
        ("name", "info"),
        ("status", "ok"),
        ("quality", "ok"),
        ("limit", "ok"),
        ("plan", "info"),
    ];
    assert_eq!(states(&v), pairs(&all));
    assert_eq!(v[4]["detail"], "PRO, until 2026-12-31");
    let b = carrier::balance(&ctx, &c).await.unwrap();
    assert_eq!((b.amount, b.currency.as_str()), (123.45678, "INR"));
    let last = seen.lock().unwrap().last().unwrap().clone();
    assert_eq!(last.header("x-aisensy-project-api-pwd"), "pw");
    let said = adapters::test(&ctx, &mut c).await.unwrap();
    assert_eq!(said, "Project Acme (919999999999), connected.");
    answer(
        &replies,
        "/project-apis/v1/project/p1",
        ok(json!({ "status": "PENDING", "active_plan": "FREE" })),
    );
    let v = whatsapp::number(&ctx, &c).await.unwrap();
    assert_eq!(
        (&v[1]["state"], &v[4]["detail"]),
        (&json!("bad"), &json!("FREE"))
    );
    assert!(
        carrier::balance(&ctx, &c).await.is_err(),
        "no credit told is no credit of zero"
    );
    answer(
        &replies,
        "/project-apis/v1/project/p1",
        ok(json!({ "odd": 1 })),
    );
    let v = whatsapp::number(&ctx, &c).await.unwrap();
    assert_eq!((v.len(), &v[1]["state"]), (4, &json!("info")));
    let bare = conn("aisensy", json!({}), json!({ "api_key": "k" }));
    assert!(
        whatsapp::number(&ctx, &bare)
            .await
            .unwrap_err()
            .contains("project ID")
    );
    let other = conn("interakt", json!({}), json!({}));
    assert!(
        whatsapp::number(&ctx, &other)
            .await
            .unwrap_err()
            .contains("Interakt")
    );
}

async fn price(h: &Harness, name: &str, category: &str, code: &str, price: f64) {
    let values = json!({ "name": name, "category": category, "countryCode": code, "price": price });
    let (s, v) = h
        .post("/api/o/demo/m/message-rates", json!({ "values": values }))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
}

#[tokio::test]
async fn messages_cost_what_the_price_list_says() {
    let (ctx, _) = mock(vec![]).await;
    let h = harness(ctx).await;
    price(&h, "Marketing, India", "marketing", "+91", 0.8631).await;
    price(&h, "Marketing, elsewhere", "marketing", "", 5.0).await;
    let cost = async |q: &str| h.get(&format!("/api/o/demo/whatsapp-cost?{q}")).await;
    let (s, v) = cost("category=marketing&to=%2B919876543210&count=1000").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["price"], &v["total"], &v["currency"], &v["rate"]),
        (
            &json!(0.8631),
            &json!(863.1),
            &json!("INR"),
            &json!("Marketing, India")
        )
    );
    let (_, v) = cost("category=marketing&to=44").await;
    assert_eq!((&v["total"], &v["count"]), (&json!(5.0), &json!(1)));
    let (s, v) = cost("category=utility&to=91").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert!(refused(&v).contains("Message prices"), "{v}");
    assert_eq!(cost("category=gold").await.0, StatusCode::BAD_REQUEST);
    h.drop().await;
}

#[tokio::test]
async fn a_message_is_checked_before_it_goes_out() {
    let image = || (200, json!(""), vec![("content-type", "image/png")]);
    let (ctx, seen, replies) = mock_live(vec![
        crate::inbound_tests::number_reply(),
        ("/a.png", image()),
    ])
    .await;
    let h = harness(ctx).await;
    let id = connect(&h, "Main").await;
    price(&h, "Utility", "utility", "91", 0.115).await;
    let template = json!({ "name": "offer", "language": "en", "category": "utility", "status": "approved",
        "header": "image", "variables": 1, "connection": id, "provider": "WhatsApp Cloud API" });
    let by_us = Actor::person("integrations@events");
    let values = template.as_object().unwrap();
    h.records
        .create("demo", "templates", values, None, &by_us)
        .await
        .unwrap();
    let check = async |body: Value| {
        let (s, v) = h.post(&format!("{LIST}/{id}/preflight"), body).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    };
    let before = seen.lock().unwrap().len();
    let good = json!({ "to": "+91 98765 43210", "template": "offer", "language": "en", "body": "Asha", "mediaUrl": "https://x.example/a.png" });
    let v = check(good.clone()).await;
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(
        states(v["checks"].as_array().unwrap()),
        pairs(&[("to", "ok"), ("template", "ok"), ("file", "ok")])
    );
    assert_eq!(
        (&v["cost"]["total"], &v["cost"]["currency"]),
        (&json!(0.115), &json!("INR"))
    );
    assert_eq!(v["checks"][1]["detail"], "utility, en");
    {
        let asked = seen.lock().unwrap();
        assert_eq!(asked.len(), before + 1, "only the file was looked at");
        assert_eq!(asked[before].method, "HEAD");
    }
    let with = |k: &str, x: &str| {
        let mut b = good.clone();
        b[k] = json!(x);
        b
    };
    for (body, what, word) in [
        (with("to", "12"), "to", ""),
        (with("body", "a\nb"), "template", "needs 1 value"),
        (with("language", "hi"), "template", "no language"),
        (
            with("mediaUrl", "http://x.example/a.png"),
            "file",
            "https://",
        ),
        (
            with("mediaUrl", "https://x.example/none.png"),
            "file",
            "404",
        ),
    ] {
        let v = check(body).await;
        assert_eq!(v["ok"], false, "{v}");
        let all = v["checks"].as_array().unwrap().clone();
        let bad = all.iter().find(|l| l["state"] == "bad").unwrap();
        assert_eq!(bad["id"], what, "{v}");
        assert!(bad["detail"].as_str().unwrap().contains(word), "{v}");
    }
    let page = (
        200,
        json!("<html>"),
        vec![("content-type", "text/html; charset=utf-8")],
    );
    answer(&replies, "/a.png", page);
    let v = check(good.clone()).await;
    assert!(v.to_string().contains("opens a web page"), "{v}");
    // Plain text and an unknown template may go out, with a word of warning and no price.
    let v = check(json!({ "to": "+919876543210", "body": "Hi" })).await;
    assert_eq!(v["ok"], true);
    assert_eq!(
        states(v["checks"].as_array().unwrap()),
        pairs(&[("to", "ok"), ("template", "warn"), ("cost", "info")])
    );
    let v = check(json!({ "to": "+919876543210", "template": "new_one" })).await;
    assert!(v.to_string().contains("not in the list"), "{v}");
    h.put(&format!("{LIST}/{id}/active"), json!({ "active": false }))
        .await;
    let v = check(good.clone()).await;
    assert_eq!(
        (&v["checks"][0]["id"], &v["ok"]),
        (&json!("connection"), &json!(false))
    );
    let mail = crate::routes_tests::resend(&h, "Mail").await;
    let (s, _) = h.post(&format!("{LIST}/{mail}/preflight"), good).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    h.drop().await;
}

/* ----------------------------------- calls --------------------------------- */

#[tokio::test]
async fn one_call_is_shown_in_full() {
    let full = json!({ "data": { "uuid": "u1", "total_cost": 0.95, "hangup_cause_name": "Normal Hangup", "recorded": true,
        "auth_id": "MA1", "answer_url": "https://x.example", "empty": "", "legs": [1],
        "billing": { "streaming_cost": 0.35, "deeper": { "a": 1 } } }, "success": true });
    let (ctx, seen) = mock(vec![
        ("/api/v1/Account/MA1/cdr/u1", ok(full)),
        ("/api/v1/Account/MA1/cdr", ok(json!({ "data": [] }))),
        (
            "/v1/Accounts/S/Calls/e1.json",
            ok(json!({ "Call": { "Sid": "e1", "HangupCause": "busy" } })),
        ),
        ("/v1/Account/P1/Call/p1/", ok(json!({ "call_uuid": "p1" }))),
        ("/2010-04-01/Accounts/AC1/Calls/t1.json", ok(json!({}))),
    ])
    .await;
    let h = harness(ctx.clone()).await;
    let keys = json!({ "auth_id": "MA1", "auth_token": "shh-secret", "from": "+911140000000" });
    let id = add(&h, "vobiz", "Calls", keys).await;
    let (s, v) = h.get(&format!("{LIST}/{id}/call-records/u1")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let fact = |label: &str, value: &str| json!({ "label": label, "value": value });
    let mut facts = v["facts"].as_array().unwrap().clone();
    facts.sort_by_key(|f| f["label"].as_str().unwrap().to_owned());
    assert_eq!(
        facts,
        [
            fact("Billing: streaming cost", "0.35"),
            fact("Hangup cause name", "Normal Hangup"),
            fact("Recorded", "Yes"),
            fact("Total cost", "0.95"),
            fact("Uuid", "u1"),
        ]
    );
    let (s, _) = h.get(&format!("{LIST}/{id}/call-records/a%2Fb")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = h
        .get(&format!("{LIST}/{id}/call-records?from=%2B919876543210"))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert!(
        seen.lock()
            .unwrap()
            .last()
            .unwrap()
            .query
            .contains("from_number=919876543210")
    );
    h.drop().await;

    let exotel = conn(
        "exotel",
        json!({ "api_key": "a", "account_sid": "S" }),
        json!({ "api_token": "b" }),
    );
    let all = carrier::one_call(&ctx, &exotel, "e1").await.unwrap();
    assert!(
        all.contains(&("Hangup cause".into(), "busy".into())),
        "{all:?}"
    );
    let plivo = conn(
        "plivo-voice",
        json!({ "auth_id": "P1" }),
        json!({ "auth_token": "b" }),
    );
    assert_eq!(
        carrier::one_call(&ctx, &plivo, "p1").await.unwrap().len(),
        1
    );
    let twilio = conn(
        "twilio-voice",
        json!({ "account_sid": "AC1" }),
        json!({ "auth_token": "b" }),
    );
    let none = carrier::one_call(&ctx, &twilio, "t1").await.unwrap_err();
    assert!(none.contains("told nothing"), "{none}");
    let mail = conn("resend", json!({}), json!({}));
    assert!(carrier::one_call(&ctx, &mail, "x").await.is_err());
}

#[tokio::test]
async fn calls_are_recorded_when_the_connection_says_so() {
    let (ctx, seen) = mock(vec![
        (
            "/2010-04-01/Accounts/AC1/Calls.json",
            ok(json!({ "sid": "CA1" })),
        ),
        (
            "/v1/Accounts/S/Calls/connect.json",
            ok(json!({ "Call": { "Sid": "e1" } })),
        ),
        (
            "/api/v1/Account/MA1/Call/",
            ok(json!({ "request_uuid": "r1" })),
        ),
    ])
    .await;
    crate::voice::init("https://integrations.dashapp.cloud/", b"k");
    let call = Outbound::Call {
        to: "+919876543210".into(),
        agent: "+919876500000".into(),
    };
    for record in ["yes", "no"] {
        let yes = record == "yes";
        let mut c = conn(
            "twilio-voice",
            json!({ "account_sid": "AC1", "from": "+15550001111", "record_calls": record }),
            json!({ "auth_token": "t" }),
        );
        adapters::send(&ctx, &mut c, &call).await.unwrap();
        assert_eq!(
            seen.lock()
                .unwrap()
                .last()
                .unwrap()
                .body
                .contains("record-from-answer"),
            yes
        );
        let mut c = conn(
            "exotel",
            json!({ "api_key": "a", "account_sid": "S", "caller_id": "0111", "record_calls": record }),
            json!({ "api_token": "b" }),
        );
        adapters::send(&ctx, &mut c, &call).await.unwrap();
        assert_eq!(
            seen.lock()
                .unwrap()
                .last()
                .unwrap()
                .body
                .contains("Record=true"),
            yes
        );
        let mut c = conn(
            "vobiz",
            json!({ "auth_id": "MA1", "from": "+911140000000", "record_calls": record }),
            json!({ "auth_token": "t" }),
        );
        adapters::send(&ctx, &mut c, &call).await.unwrap();
        let asked = seen.lock().unwrap().last().unwrap().json();
        let address = url::Url::parse(asked["answer_url"].as_str().unwrap()).unwrap();
        let q: std::collections::HashMap<String, String> =
            address.query_pairs().into_owned().collect();
        let exp = q["exp"].parse().unwrap();
        let dial = crate::voice::Dial {
            from: q["from"].clone(),
            to: q["to"].clone(),
            record: yes,
            ..Default::default()
        };
        assert!(crate::voice::valid(&dial, exp, &q["sig"]));
        assert_eq!(q["say"], "", "nothing is said unless somebody wrote it");
        let xml = crate::voice::xml(&dial, "");
        assert_eq!(xml.contains("<Record recordSession=\"true\""), yes, "{xml}");
    }
}

#[tokio::test]
async fn answers_to_an_email_go_where_the_connection_says() {
    let (ctx, seen) = mock(vec![("/emails", ok(json!({ "id": "e1" })))]).await;
    let mut c = conn(
        "resend",
        json!({ "from_email": "a@x.example", "reply_to": "help@x.example" }),
        json!({ "api_key": "k" }),
    );
    let mut mail = message("b@y.example", None, &[]);
    adapters::send(&ctx, &mut c, &mail).await.unwrap();
    if let Outbound::Message { options, .. } = &mut mail {
        options.reply_to = "asha@x.example".into();
    }
    adapters::send(&ctx, &mut c, &mail).await.unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].json()["reply_to"], "help@x.example");
    assert_eq!(
        seen[1].json()["reply_to"],
        "asha@x.example",
        "the message's own wins"
    );
}

/* --------------------------------- monitoring ------------------------------ */

#[tokio::test]
async fn sonarqube_and_signoz_keys_are_tested() {
    let (ctx, seen, replies) = mock_live(vec![
        ("/api/authentication/validate", ok(json!({ "valid": true }))),
        (
            "/api/components/search_projects",
            ok(json!({ "paging": { "total": 4 } })),
        ),
        (
            "/api/v1/rules",
            ok(json!({ "data": { "rules": [{}, {}] } })),
        ),
    ])
    .await;
    let mut c = conn(
        "sonarqube",
        json!({ "base_url": "https://sonar.example/", "organization": "my org" }),
        json!({ "token": "squ" }),
    );
    let said = code::test(&ctx, &mut c).await.unwrap();
    assert!(said.contains("4 projects"), "{said}");
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].auth, "Bearer squ");
        assert_eq!(seen[1].query, "ps=1&organization=my+org");
    }
    answer(
        &replies,
        "/api/authentication/validate",
        ok(json!({ "valid": false })),
    );
    assert!(
        code::test(&ctx, &mut c)
            .await
            .unwrap_err()
            .contains("refused")
    );
    let mut c = conn(
        "signoz",
        json!({ "base_url": "https://sz.example" }),
        json!({ "api_key": "sk" }),
    );
    assert_eq!(
        code::test(&ctx, &mut c).await.unwrap(),
        "The key works; 2 alert rules."
    );
    assert_eq!(
        seen.lock()
            .unwrap()
            .last()
            .unwrap()
            .header("signoz-api-key"),
        "sk"
    );
}

/* -------------------------------- without news ------------------------------ */

async fn sent_ago(h: &Harness, conn: &str, reference: &str, hours: i64) {
    let at = DateTime::from_millis(DateTime::now().timestamp_millis() - hours * 3_600_000 - 60_000);
    let values = json!({ "summary": reference, "channel": "sms", "status": "sent", "connectionId": conn,
        "reference": reference, "sentAt": at.try_to_rfc3339_string().unwrap() });
    let values: Map<String, Value> = values.as_object().unwrap().clone();
    let by_us = Actor::person("integrations@events");
    h.records
        .create("demo", dispatch::MODULE, &values, None, &by_us)
        .await
        .unwrap();
}

async fn status(h: &Harness, reference: &str) -> (String, Value) {
    let d = h
        .records
        .coll(dispatch::MODULE)
        .find_one(doc! { "values.reference": reference })
        .await
        .unwrap()
        .unwrap();
    let v = json!(d.get_document("values").unwrap());
    (v["status"].as_str().unwrap().to_owned(), v["error"].clone())
}

#[tokio::test]
async fn messages_without_news_are_asked_about() {
    let one =
        |s: &str| ok(json!({ "status": s, "error_code": 30003, "error_message": "Unreachable" }));
    let (ctx, seen, replies) = mock_live(vec![
        (
            "/2010-04-01/Accounts/AC1/Messages/SM1.json",
            one("delivered"),
        ),
        (
            "/2010-04-01/Accounts/AC1/Messages/SM2.json",
            one("undelivered"),
        ),
        ("/2010-04-01/Accounts/AC1/Messages/SM3.json", one("queued")),
    ])
    .await;
    let (h, ext) = harness_with(ctx).await;
    let keys = json!({ "account_sid": "AC1", "auth_token": "shh", "from": "+15550001111" });
    let id = add(&h, "twilio-sms", "SMS", keys).await;
    for (r, hours) in [
        ("SM1", 3),
        ("SM2", 3),
        ("SM3", 25),
        ("SM4", 3),
        ("SM5", 0),
        ("SM6", 80),
    ] {
        sent_ago(&h, &id, r, hours).await;
    }
    sent_ago(&h, "gone", "SM7", 3).await;
    let asked = |r: &str| {
        let path = format!("/{r}.json");
        seen.lock()
            .unwrap()
            .iter()
            .filter(|s| s.path.ends_with(&path))
            .count()
    };
    reconcile::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(status(&h, "SM1").await.0, "delivered");
    let (s, why) = status(&h, "SM2").await;
    assert_eq!(s, "failed");
    assert!(
        why.as_str().unwrap().contains("Twilio error 30003"),
        "{why}"
    );
    assert_eq!(status(&h, "SM3").await.0, "sent", "still on its way");
    let all = ["SM3", "SM4", "SM5", "SM6", "SM7"].map(asked);
    assert_eq!(
        all,
        [1, 1, 0, 0, 0],
        "not the new one, the old one, or one without a connection"
    );
    // Once per age: the next run does not ask again.
    reconcile::sweep(&ext, &h.records).await.unwrap();
    assert_eq!(asked("SM3"), 1);

    // By hand, at once, also the new one.
    answer(
        &replies,
        "/2010-04-01/Accounts/AC1/Messages/SM5.json",
        one("delivered"),
    );
    let path = format!("{LIST}/{id}/reconcile");
    let (s, v) = h.post(&path, json!({})).await;
    assert_eq!((s, &v), (StatusCode::OK, &json!({ "asked": 3, "news": 1 })));
    let no = (401, json!({ "message": "Authenticate" }), vec![]);
    for r in ["SM3", "SM4"] {
        let path: &'static str = format!("/2010-04-01/Accounts/AC1/Messages/{r}.json").leak();
        answer(&replies, path, no.clone());
    }
    let (s, v) = h.post(&path, json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(refused(&v).contains("Authenticate"), "{v}");
    let chat = add(&h, "telegram", "Bot", json!({ "bot_token": "1:a" })).await;
    let (s, v) = h.post(&format!("{LIST}/{chat}/reconcile"), json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(refused(&v).contains("only reports by itself"), "{v}");
    h.drop().await;
}

#[tokio::test]
async fn every_provider_is_asked_its_own_way() {
    let (ctx, seen) = mock(vec![
        (
            "/2010-04-01/Accounts/AC1/Calls/CA1.json",
            ok(json!({ "status": "completed", "duration": "65" })),
        ),
        (
            "/v1/Account/P1/Message/m1/",
            ok(json!({ "message_state": "undelivered", "error_code": "450" })),
        ),
        (
            "/v1/Account/P1/Message/m2/",
            ok(json!({ "objects": [{ "message_state": "delivered" }] })),
        ),
        (
            "/v1/Accounts/S/Calls/e1.json",
            ok(json!({ "Call": { "Status": "no-answer" } })),
        ),
        ("/emails/r1", ok(json!({ "last_event": "delivered" }))),
    ])
    .await;
    let of = async |provider: &str, config: Value, secrets: Value, r: &str| {
        let c = conn(provider, config, secrets);
        reconcile::ask(&ctx, &c, r).await
    };
    let twilio = (
        json!({ "account_sid": "AC1" }),
        json!({ "auth_token": "t" }),
    );
    let r = of("twilio-voice", twilio.0, twilio.1, "CA1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!((r.state.as_str(), r.seconds), ("completed", Some(65)));
    let plivo = || (json!({ "auth_id": "P1" }), json!({ "auth_token": "t" }));
    let r = of("plivo-sms", plivo().0, plivo().1, "m1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (r.state.as_str(), r.reason.as_str()),
        ("failed", "Plivo error 450")
    );
    let r = of("plivo-sms", plivo().0, plivo().1, "m2")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.state.as_str(), "delivered");
    let keys = json!({ "api_key": "a", "account_sid": "S" });
    let r = of("exotel", keys, json!({ "api_token": "b" }), "e1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.reason, "Nobody answered.");
    let r = of("resend", json!({}), json!({ "api_key": "re" }), "r1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.state.as_str(), "delivered");
    assert_eq!(seen.lock().unwrap().last().unwrap().auth, "Bearer re");
    assert!(of("wati", json!({}), json!({}), "x").await.is_err());
    let before = seen.lock().unwrap().len();
    let odd = of("resend", json!({}), json!({}), "../keys").await.unwrap();
    assert_eq!(
        (odd, seen.lock().unwrap().len()),
        (None, before),
        "an odd id is not asked about"
    );
}

/* --------------------------------- by portal -------------------------------- */

/// What a portal uses for email: the connection's name, whether it is kept for the portal, and the problem.
async fn email_of(h: &Harness, portal: &str) -> (Value, bool, Value) {
    let (s, v) = h.get(MAP).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let all = v["portals"].as_array().unwrap();
    let p = all.iter().find(|p| p["id"] == portal).unwrap();
    let slots = p["slots"].as_array().unwrap();
    let e = slots.iter().find(|s| s["slot"] == "email").unwrap();
    (e["name"].clone(), e["kept"] == true, e["problem"].clone())
}

#[tokio::test]
async fn a_portal_is_given_its_own_connection() {
    let (ctx, _) = mock(vec![]).await;
    let h = harness(ctx).await;
    let (_, v) = h.get(MAP).await;
    assert_eq!(v["portals"][0]["slots"], json!([]), "nothing is connected");
    let a = crate::routes_tests::resend(&h, "A").await;
    let b = crate::routes_tests::resend(&h, "B").await;
    let give = async |portal: &str, id: &str| {
        h.put(
            MAP,
            json!({ "portal": portal, "slot": "email", "connection": id }),
        )
        .await
    };
    assert_eq!(email_of(&h, "crm").await, (json!("A"), false, Value::Null));
    let (s, v) = give("crm", &b).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(email_of(&h, "crm").await, (json!("B"), true, Value::Null));
    assert_eq!(email_of(&h, "hr").await.0, json!("A"));
    // What the page says is what sends.
    let used = dispatch::pick(&h.records, "demo", "crm", "CRM", "email")
        .await
        .unwrap();
    assert_eq!(used.get_str("name").unwrap(), "B");
    // Back to the default.
    give("crm", "").await;
    assert_eq!(email_of(&h, "crm").await, (json!("A"), false, Value::Null));

    // A default kept for one portal alone must not open to all by the way.
    let (_, v) = h.get(LIST).await;
    let edit = json!({ "name": "A", "version": v["connections"][0]["version"], "portals": ["crm"],
        "values": { "from_email": "a@x.example" } });
    let (s, v) = h.put(&format!("{LIST}/{a}"), edit).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        email_of(&h, "hr").await.2,
        "The default is kept for other portals."
    );
    let (s, v) = give("crm", &b).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(refused(&v).contains("every portal would send"), "{v}");
    give("hr", "").await;
    assert_eq!(email_of(&h, "hr").await, (json!("A"), true, Value::Null));
    assert_eq!(
        give("crm", &b).await.0,
        StatusCode::OK,
        "now it is kept for another too"
    );

    h.put(&format!("{LIST}/{b}/active"), json!({ "active": false }))
        .await;
    let (s, v) = give("hr", &b).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(refused(&v).contains("switched off"), "{v}");
    for (portal, slot, id, want) in [
        ("nope", "email", "", StatusCode::BAD_REQUEST),
        ("integrations", "email", "", StatusCode::BAD_REQUEST),
        ("crm", "nope", "", StatusCode::BAD_REQUEST),
        ("crm", "sms", "", StatusCode::BAD_REQUEST),
        ("crm", "email", "nope", StatusCode::NOT_FOUND),
    ] {
        let body = json!({ "portal": portal, "slot": slot, "connection": id });
        assert_eq!(h.put(MAP, body).await.0, want, "{portal} {slot} {id}");
    }
    h.put(&format!("{LIST}/{a}/active"), json!({ "active": false }))
        .await;
    assert_eq!(email_of(&h, "hr").await.2, "It is switched off.");
    h.drop().await;
}

/* --------------------------------- who and how ------------------------------ */

#[tokio::test]
async fn only_managers_look_into_accounts() {
    let (ctx, _) = mock(vec![("/api/auth.test", auth("chat:write"))]).await;
    let h = company(ctx).await;
    let body =
        json!({ "provider": "slack", "name": "Team", "values": { "bot_token": "xoxb-secret" } });
    let path = format!("/api/o/{ORG}/connections");
    let (s, c) = by(&h, OWNER, Method::POST, &path, Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    let id = c["id"].as_str().unwrap().to_owned();
    let channel = json!({ "channel": "C1" });
    for (method, what, body) in [
        (Method::GET, "slack", None),
        (Method::POST, "slack/join", Some(channel.clone())),
        (Method::PUT, "slack/channel", Some(channel)),
        (Method::GET, "models", None),
        (Method::PUT, "model", Some(json!({ "model": "m" }))),
        (Method::GET, "number", None),
        (Method::POST, "preflight", Some(json!({ "to": "1" }))),
        (Method::POST, "reconcile", Some(json!({}))),
        (Method::GET, "call-records/x", None),
    ] {
        let one = format!("{path}/{id}/{what}");
        let (s, _) = by(&h, MEMBER, method.clone(), &one, body.clone()).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{what}");
        let theirs = format!("/api/o/other/connections/{id}/{what}");
        let (s, _) = by(&h, STRANGER, method, &theirs, body).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{what}");
    }
    let map = format!("/api/o/{ORG}/portals");
    let (s, v) = by(&h, MEMBER, Method::GET, &map, None).await;
    assert_eq!((s, &v["canManage"]), (StatusCode::OK, &json!(false)));
    let give = Some(json!({ "portal": "crm", "slot": "chat", "connection": id }));
    assert_eq!(
        by(&h, MEMBER, Method::PUT, &map, give).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        by(&h, STRANGER, Method::GET, &map, None).await.0,
        StatusCode::FORBIDDEN
    );
    h.drop().await;
}

#[tokio::test]
async fn ai_apps_do_it_too() {
    let (ctx, _) = mock(vec![
        ("/api/auth.test", auth("chat:write")),
        (
            "/api/conversations.join",
            ok(json!({ "ok": true, "channel": { "id": "C1" } })),
        ),
        ("/v1/models", ok(json!({ "data": [{ "id": "claude-x" }] }))),
        (
            "/api/v1/Account/MA1/cdr/u1",
            ok(json!({ "data": { "uuid": "u1" } })),
        ),
        crate::inbound_tests::number_reply(),
    ])
    .await;
    let h = company(ctx).await;
    let path = format!("/api/o/{ORG}/connections");
    let add = async |provider: &str, values: Value| {
        let body = json!({ "provider": provider, "name": provider, "values": values });
        let (s, c) = by(&h, OWNER, Method::POST, &path, Some(body)).await;
        assert_eq!(s, StatusCode::CREATED, "{c}");
        c["id"].as_str().unwrap().to_owned()
    };
    let slack = add("slack", json!({ "bot_token": "xoxb-secret" })).await;
    let ai = add(
        "anthropic",
        json!({ "api_key": "sk-secret", "model": "old" }),
    )
    .await;
    let calls = add(
        "vobiz",
        json!({ "auth_id": "MA1", "auth_token": "shh-secret", "from": "+911140000000" }),
    )
    .await;
    let wa = add(
        "meta-whatsapp",
        json!({ "access_token": "tok-secret", "phone_number_id": "77", "api_version": "v27.0" }),
    )
    .await;
    let sms = add(
        "twilio-sms",
        json!({ "account_sid": "AC1", "auth_token": "shh-secret", "from": "+15550001111" }),
    )
    .await;
    let rate = json!({ "values": { "name": "All", "category": "utility", "price": 0.5 } });
    let rates = format!("/api/o/{ORG}/m/message-rates");
    assert_eq!(
        by(&h, OWNER, Method::POST, &rates, Some(rate)).await.0,
        StatusCode::CREATED
    );

    let mut mcp = h.mcp_as(ORG, OWNER, true).await;
    let with = |more: Value| {
        let mut a = json!({ "org": ORG });
        a.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        a
    };
    let v = mcp
        .call("list_portal_connections", with(json!({})))
        .await
        .unwrap();
    assert_eq!(v["portals"][0]["slots"].as_array().unwrap().len(), 5);
    for (tool, args, at, want) in [
        (
            "get_slack_workspace",
            json!({ "connection": slack }),
            "/team",
            json!("Acme"),
        ),
        (
            "get_carrier_call",
            json!({ "connection": calls, "call": "u1" }),
            "/facts/0/value",
            json!("u1"),
        ),
        (
            "check_whatsapp_number",
            json!({ "connection": wa }),
            "/checks/0/id",
            json!("number"),
        ),
        (
            "check_whatsapp_message",
            json!({ "connection": wa, "to": "+919876543210", "text": "Hi" }),
            "/ok",
            json!(true),
        ),
        (
            "estimate_whatsapp_cost",
            json!({ "category": "utility", "count": 10 }),
            "/total",
            json!(5.0),
        ),
        (
            "list_ai_models",
            json!({ "connection": ai }),
            "/models/0/id",
            json!("claude-x"),
        ),
    ] {
        let v = mcp
            .call(tool, with(args))
            .await
            .unwrap_or_else(|e| panic!("{tool}: {e}"));
        assert_eq!(v.pointer(at), Some(&want), "{tool}: {v}");
        assert!(!v.to_string().contains("-secret"), "{tool}");
    }
    let why = "The owner asked.";
    let asks = [
        (
            "assign_portal_connection",
            json!({ "portal": "crm", "slot": "chat", "connection": slack }),
            "/portals/0/id",
        ),
        (
            "join_slack_channel",
            json!({ "connection": slack, "channel": "C1" }),
            "/channel/id",
        ),
        (
            "set_slack_default_channel",
            json!({ "connection": slack, "channel": "C1" }),
            "/defaultChannel",
        ),
        (
            "set_ai_model",
            json!({ "connection": ai, "model": "claude-x" }),
            "/model",
        ),
    ];
    for (tool, args, at) in asks {
        let mut a = with(args);
        a["reason"] = json!(why);
        let e = mcp.call(tool, a.clone()).await.unwrap_err();
        assert!(e.contains("confirm"), "{tool}: {e}");
        a["confirm"] = json!(true);
        let v = mcp
            .call(tool, a)
            .await
            .unwrap_or_else(|e| panic!("{tool}: {e}"));
        assert!(v.pointer(at).is_some_and(|x| !x.is_null()), "{tool}: {v}");
    }
    let refresh = with(json!({ "connection": sms, "reason": why }));
    let v = mcp.call("refresh_delivery_status", refresh).await.unwrap();
    assert_eq!(v, json!({ "asked": 0, "news": 0 }));
    h.drop().await;
}
