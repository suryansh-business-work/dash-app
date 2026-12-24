//! The AI API end to end against MongoDB (`TEST_MONGODB_URI`): admins record calls, set limits and answer requests;
//! members see their own allowance and ask for more. No AI provider is called anywhere: calls are recorded as a
//! service would report them, and flow test runs never send or call a model.

mod assistant;
mod budget;
mod library;
mod log;
mod notetaker;
mod people;
mod prices;
mod runs;
mod scan;
mod whatsapp;

use crate::Ai;
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::records::Actor;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../portal.json");
const ORG: &str = "acme";

struct World {
    h: Harness,
    owner: String,
    admin: String,
    asha: String,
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
            .call(method, &format!("/api/o/{ORG}{path}"), body, Some(who))
            .await
    }

    async fn post(&self, who: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(who, Method::POST, path, Some(body)).await
    }

    async fn get(&self, who: &str, path: &str) -> (StatusCode, Value) {
        self.call(who, Method::GET, path, None).await
    }

    /// Lets every member use AI apps, not only owners and admins.
    async fn opens_mcp(&self) {
        let everyone = json!({ "keys": [], "connections": [], "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
        let ev = Envelope::new(
            "mcp.access.snapshot",
            "mcp",
            "platform",
            "system",
            0,
            everyone,
        );
        self.h.send(ev).await;
    }

    async fn seed(&self, module: &str, values: Value) -> String {
        let values: Map<String, Value> = values.as_object().unwrap().clone();
        self.h
            .records
            .create(ORG, module, &values, None, &Actor::person("seed@acme.com"))
            .await
            .unwrap_or_else(|e| panic!("seed {module}: {} {:?}", e.message, e.extra))
            .id
    }
}

/// Olu owns Acme, Dev is an admin, Asha a member. A $1 monthly allowance per person, one feature, one rate card.
async fn world() -> World {
    build(false).await
}

/// The same world with an event queue, which the portal's own AI calls need.
async fn world_with_events() -> World {
    build(true).await
}

async fn build(events: bool) -> World {
    let h = Harness::with_ext(DEFINITION, true, events, Some(Arc::new(Ai))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    for (email, role) in [
        ("olu@acme.com", "owner"),
        ("dev@acme.com", "admin"),
        ("asha@acme.com", "member"),
    ] {
        h.send(member_event(ORG, email, role, &["ai"], 1)).await;
    }
    let w = World {
        h,
        owner: sso("olu@acme.com", false),
        admin: sso("dev@acme.com", false),
        asha: sso("asha@acme.com", false),
    };
    w.seed("limit-settings", json!({ "name": "default", "enabled": true, "period": "month", "defaultPersonUsd": 1, "defaultChannelUsd": 100, "utcOffsetMinutes": 0 })).await;
    w.seed("rate-cards", json!({ "model": "gpt-4o-mini", "provider": "openai", "inputPer1m": 0.15, "outputPer1m": 0.6 })).await;
    w
}

fn call_body(person: &str, tokens_in: u64, tokens_out: u64) -> Value {
    json!({ "feature": "support.reply", "model": "gpt-4o-mini", "provider": "openai", "person": person, "channel": "web",
        "app": "support", "tokensIn": tokens_in, "tokensOut": tokens_out, "durationMs": 800 })
}

#[tokio::test]
async fn records_and_prices_calls_and_shows_them_on_the_feature_dashboard() {
    let w = world().await;
    let feature = w.seed("features", json!({ "name": "Support reply", "key": "support.reply", "area": "support", "enabled": true })).await;
    let (s, call) = w
        .post(&w.admin, "/calls", call_body("asha@acme.com", 1200, 300))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{call}");
    assert_eq!(call["values"]["cost"], json!(0.00036));
    assert_eq!(call["values"]["priced"], json!(true));
    assert_eq!(call["values"]["feature"], json!(feature));
    let (_, unpriced) = w.post(&w.admin, "/calls", json!({ "model": "mystery-1", "tokensIn": 10, "tokensOut": 5, "status": "failed", "error": "timeout" })).await;
    assert_eq!(
        (
            unpriced["values"]["cost"].as_f64(),
            &unpriced["values"]["priced"]
        ),
        (Some(0.0), &json!(false))
    );

    let (s, dash) = w.get(&w.admin, "/features/dashboard?days=7").await;
    assert_eq!(s, StatusCode::OK, "{dash}");
    assert_eq!(dash["totals"]["calls"], 1);
    assert_eq!(dash["totals"]["featuresEnabled"], 1);
    assert_eq!(dash["features"][0]["totalTokens"].as_f64(), Some(1500.0));

    let (_, detail) = w.get(&w.admin, &format!("/features/{feature}")).await;
    assert_eq!(detail["recent"].as_array().unwrap().len(), 1);

    let (_, over) = w.get(&w.owner, "/overview").await;
    assert_eq!(
        (
            over["totals"]["calls"].as_u64(),
            over["totals"]["failedCalls"].as_u64()
        ),
        (Some(2), Some(1))
    );
    assert_eq!(over["unpricedModels"], json!(["mystery-1"]));
    assert_eq!(over["recentErrors"][0]["error"], "timeout");

    // Members see neither the dashboards nor anybody's calls.
    assert_eq!(w.get(&w.asha, "/overview").await.0, StatusCode::FORBIDDEN);
    assert_eq!(
        w.post(&w.asha, "/calls", call_body("asha@acme.com", 1, 1))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn refuses_a_switched_off_feature_and_logs_the_refusal() {
    let w = world().await;
    let feature = w.seed("features", json!({ "name": "Support reply", "key": "support.reply", "area": "support", "enabled": true, "whenOff": "Replies are written by hand for now." })).await;
    let (s, off) = w
        .post(
            &w.admin,
            &format!("/features/{feature}/switch"),
            json!({ "enabled": false }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{off}");
    assert_eq!(off["values"]["switchedBy"], "dev@acme.com");
    let (_, check) = w
        .post(
            &w.admin,
            "/limits/check",
            json!({ "person": "asha@acme.com", "channel": "web", "feature": "support.reply" }),
        )
        .await;
    assert_eq!(check["allowed"], false);
    assert_eq!(check["message"], "Replies are written by hand for now.");
    let (_, dash) = w.get(&w.admin, "/features/dashboard").await;
    assert_eq!(dash["totals"]["skippedCalls"], 1);
}

#[tokio::test]
async fn stops_a_person_at_their_limit_until_an_admin_gives_more() {
    let w = world().await;
    w.seed(
        "features",
        json!({ "name": "Support reply", "key": "support.reply", "area": "support" }),
    )
    .await;
    // 1M input tokens at $0.15 and 1.5M output at $0.60: $1.05, over Asha's $1.
    w.post(
        &w.admin,
        "/calls",
        call_body("asha@acme.com", 1_000_000, 1_500_000),
    )
    .await;
    let (_, check) = w
        .post(
            &w.admin,
            "/limits/check",
            json!({ "person": "asha@acme.com", "channel": "web", "app": "support" }),
        )
        .await;
    assert_eq!(check["allowed"], false, "{check}");
    assert!(
        check["message"]
            .as_str()
            .unwrap()
            .starts_with("Your AI usage limit of $1 is used up.")
    );
    // Her own AI app runs on her own subscription: never stopped.
    let (_, own) = w
        .post(
            &w.admin,
            "/limits/check",
            json!({ "person": "asha@acme.com", "channel": "own-ai-app" }),
        )
        .await;
    assert_eq!(own["allowed"], true);

    let (_, mine) = w.get(&w.asha, "/limits/me").await;
    assert_eq!(mine["allowance"]["state"], "reached");
    assert_eq!(mine["allowance"]["blockedCalls"], 1);

    let (s, short) = w
        .post(
            &w.asha,
            "/limit-requests",
            json!({ "amountUsd": 5, "reason": "short" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        short["fields"]["reason"],
        "Say what you need it for in at least 10 characters"
    );
    let (s, req) = w
        .post(
            &w.asha,
            "/limit-requests",
            json!({ "amountUsd": 5, "reason": "Customer backlog this week" }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{req}");
    assert_eq!(req["values"]["requestedBy"], "asha@acme.com");
    assert_eq!(
        w.post(
            &w.asha,
            "/limit-requests",
            json!({ "amountUsd": 5, "reason": "Customer backlog this week" })
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let id = req["id"].as_str().unwrap();

    assert_eq!(
        w.post(
            &w.asha,
            &format!("/limit-requests/{id}/decide"),
            json!({ "approve": true })
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (_, rejected) = w
        .post(
            &w.admin,
            &format!("/limit-requests/{id}/decide"),
            json!({ "approve": false, "note": " " }),
        )
        .await;
    assert_eq!(rejected["fields"]["note"], "Say why you decline.");
    let (s, done) = w
        .post(
            &w.admin,
            &format!("/limit-requests/{id}/decide"),
            json!({ "approve": true, "mode": "this-period" }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{done}");
    assert_eq!(done["request"]["values"]["status"], "approved");
    assert_eq!(done["allowance"]["limitUsd"].as_f64(), Some(6.0));
    assert_eq!(done["stillStopped"], false);
    assert_eq!(
        w.post(
            &w.admin,
            &format!("/limit-requests/{id}/decide"),
            json!({ "approve": true })
        )
        .await
        .0,
        StatusCode::CONFLICT
    );

    let (_, check) = w
        .post(
            &w.admin,
            "/limits/check",
            json!({ "person": "asha@acme.com", "channel": "web", "app": "support" }),
        )
        .await;
    assert_eq!(check["allowed"], true);
}

#[tokio::test]
async fn lets_admins_set_block_and_reset_limits_but_not_their_own() {
    let w = world().await;
    let (s, set) = w.post(&w.owner, "/limits/set", json!({ "scope": "person", "target": "Asha@acme.com", "limitUsd": 20, "note": "Support lead" })).await;
    assert_eq!(s, StatusCode::OK, "{set}");
    assert_eq!(
        (set["limitUsd"].as_f64(), &set["custom"], &set["key"]),
        (Some(20.0), &json!(true), &json!("asha@acme.com"))
    );
    let (_, bad) = w
        .post(
            &w.owner,
            "/limits/set",
            json!({ "scope": "person", "target": "asha@acme.com", "limitTokens": 1.5 }),
        )
        .await;
    assert_eq!(bad["fields"]["limitTokens"], "Enter a whole number.");
    let (_, blocked) = w
        .post(
            &w.owner,
            "/limits/block",
            json!({ "scope": "app", "target": "crm", "blocked": true }),
        )
        .await;
    assert_eq!(blocked["state"], "blocked");
    let (_, check) = w
        .post(
            &w.owner,
            "/limits/check",
            json!({ "channel": "portal", "app": "crm" }),
        )
        .await;
    assert_eq!(check["message"], "AI usage is switched off for crm.");
    let (_, reset) = w
        .post(
            &w.owner,
            "/limits/reset",
            json!({ "scope": "person", "target": "asha@acme.com" }),
        )
        .await;
    assert_eq!(
        (reset["limitUsd"].as_f64(), &reset["custom"]),
        (Some(1.0), &json!(false))
    );
    let (s, _) = w
        .post(
            &w.admin,
            "/limits/set",
            json!({ "scope": "person", "target": "dev@acme.com", "unlimited": true }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(
        w.post(
            &w.asha,
            "/limits/set",
            json!({ "scope": "person", "target": "asha@acme.com", "limitUsd": 99 })
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );

    let (s, over) = w.get(&w.owner, "/limits").await;
    assert_eq!(s, StatusCode::OK, "{over}");
    assert_eq!(over["counts"]["blocked"], 1);
    assert_eq!(over["channels"].as_array().unwrap().len(), 6);
}

#[tokio::test]
async fn checks_a_flow_before_it_goes_live_and_test_runs_it_without_sending() {
    let w = world().await;
    let flow = w.seed("flows", json!({ "name": "Price questions", "channel": "whatsapp", "status": "draft", "trigger": "inbound-message" })).await;
    let (_, empty) = w
        .post(&w.admin, &format!("/flows/{flow}/validate"), json!({}))
        .await;
    assert_eq!(
        empty["issues"][0]["message"],
        "A flow has exactly one trigger"
    );
    let (s, refused) = w
        .post(
            &w.admin,
            &format!("/flows/{flow}/status"),
            json!({ "status": "active" }),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused["issues"].is_array());

    let graph = json!({
        "nodes": [
            { "id": "t", "kind": "trigger", "x": 0, "y": 0 },
            { "id": "k", "kind": "keyword_router", "config": { "routes": ["price"] } },
            { "id": "s", "kind": "send_text", "config": { "text": "Hi {{ contact.name }}, see our prices." } }
        ],
        "edges": [{ "from": "t", "exit": "next", "to": "k" }, { "from": "k", "exit": "route:0", "to": "s" }]
    });
    let (s, saved) = w
        .post(
            &w.admin,
            &format!("/flows/{flow}/graph"),
            json!({ "graph": graph }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["issues"], json!([]));
    let (s, live) = w
        .post(
            &w.admin,
            &format!("/flows/{flow}/status"),
            json!({ "status": "active" }),
        )
        .await;
    assert_eq!(
        (s, &live["values"]["status"]),
        (StatusCode::OK, &json!("active"))
    );

    let (s, test) = w
        .post(
            &w.admin,
            &format!("/flows/{flow}/test"),
            json!({ "contactName": "Ravi", "text": "price please" }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{test}");
    assert_eq!(test["run"]["status"], "completed");
    assert_eq!(
        test["run"]["steps"][2]["note"],
        "Would send: Hi Ravi, see our prices."
    );
    assert_eq!(test["record"]["values"]["mode"], "test");
    let (_, overview) = w.get(&w.admin, "/overview").await;
    // Test runs are not automation activity.
    assert_eq!(overview["automation"]["runs"], 0);
    assert_eq!(overview["automation"]["activeFlows"], 1);
}

#[tokio::test]
async fn saves_the_monitoring_notice_and_files_verdicts() {
    let w = world().await;
    // Every member reads the notice, before and after it is changed.
    let (s, usual) = w.get(&w.asha, "/monitoring/notice").await;
    assert_eq!((s, &usual["shown"]), (StatusCode::OK, &json!(true)));
    assert_eq!(usual["points"].as_array().unwrap().len(), 3);
    let (_, defaults) = w.get(&w.admin, "/monitoring/settings").await;
    assert_eq!(defaults["values"]["chipLabel"], "AI checks uploads");
    let (s, bad) = w
        .call(
            &w.admin,
            Method::PUT,
            "/monitoring/settings",
            Some(json!({ "chipLabel": "x".repeat(81), "imagePromptText": "short" })),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        bad["fields"]["imagePromptText"],
        "Use at least 20 characters."
    );
    let (s, saved) = w
        .call(&w.admin, Method::PUT, "/monitoring/settings", Some(json!({ "chipLabel": "Checked by AI", "imagePromptText": "Rate this image as low, medium or high risk." })))
        .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["values"]["chipLabel"], "Checked by AI");
    let change = json!({ "dialogTitle": "", "dialogFootnote": "", "dialogPoints": " One \n\nTwo", "chipEnabled": false });
    let (s, b) = w
        .call(&w.admin, Method::PUT, "/monitoring/settings", Some(change))
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let (_, notice) = w.get(&w.asha, "/monitoring/notice").await;
    assert_eq!(
        notice,
        json!({ "shown": false, "label": "Checked by AI", "title": "How uploaded images are checked",
            "intro": usual["intro"], "points": ["One", "Two"], "footnote": "", "close": "Got it" })
    );
    assert_eq!(
        saved["imagePromptText"],
        "Rate this image as low, medium or high risk."
    );

    let check = w.seed("checks", json!({ "fileName": "a.png", "status": "pending", "risk": "pending", "action": "none" })).await;
    let (_, flagged) = w.post(&w.admin, &format!("/checks/{check}/verdict"), json!({ "content": "{\"risk\":\"high\",\"summary\":\"A weapon\"}", "model": "vision-1" })).await;
    assert_eq!(
        (&flagged["values"]["action"], &flagged["values"]["risk"]),
        (&json!("flagged"), &json!("high"))
    );
    let (_, failed) = w
        .post(
            &w.admin,
            &format!("/checks/{check}/verdict"),
            json!({ "content": "looks fine" }),
        )
        .await;
    assert_eq!(failed["values"]["status"], "failed");
    assert_eq!(
        w.get(&w.asha, "/monitoring/settings").await.0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn previews_a_prompt_and_summarises_the_library() {
    let w = world().await;
    let p = w.seed("prompts", json!({ "title": "Reply", "kind": "feature", "role": "system", "category": "support", "status": "approved",
        "prompt": "Answer {{ name }} about {{topic}}", "defaultPrompt": "Answer politely" })).await;
    let (s, pv) = w
        .post(
            &w.asha,
            &format!("/prompts/{p}/preview"),
            json!({ "vars": { "name": "Asha" } }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{pv}");
    assert_eq!(pv["rendered"], "Answer Asha about {{topic}}");
    assert_eq!(pv["missing"], json!(["topic"]));
    let (_, lib) = w.get(&w.admin, "/prompts/dashboard").await;
    assert_eq!(
        (
            lib["featurePrompts"].as_u64(),
            lib["editedFeaturePrompts"].as_u64()
        ),
        // The six prompts of the Note Taker are in the library too.
        (Some(7), Some(1))
    );
}

#[tokio::test]
async fn a_used_up_allowance_queues_one_alert_per_recipient_and_takes_the_send_result() {
    use portal_engine::events::Envelope;
    let w = world().await;
    let settings =
        w.h.records
            .all(ORG, "limit-settings", &Map::new())
            .await
            .unwrap()
            .remove(0);
    let mut v = settings.values.clone();
    v.insert("alertEmails".into(), json!(["ops@acme.com"]));
    w.h.records
        .update(
            ORG,
            "limit-settings",
            &settings.id,
            &v,
            settings.version,
            &Actor::person("seed@acme.com"),
        )
        .await
        .unwrap();
    w.post(
        &w.admin,
        "/calls",
        call_body("asha@acme.com", 1_000_000, 1_500_000),
    )
    .await;
    for _ in 0..2 {
        let (_, check) = w
            .post(
                &w.admin,
                "/limits/check",
                json!({ "person": "asha@acme.com", "channel": "web", "app": "support" }),
            )
            .await;
        assert_eq!(check["allowed"], false, "{check}");
    }
    let alerts =
        w.h.records
            .all(ORG, "limit-alerts", &Map::new())
            .await
            .unwrap();
    let to: Vec<&str> = alerts
        .iter()
        .map(|a| a.values["recipient"].as_str().unwrap())
        .collect();
    assert_eq!(
        to,
        ["asha@acme.com", "ops@acme.com"],
        "once each, however many refusals"
    );
    assert!(
        alerts
            .iter()
            .all(|a| a.values["status"] == "queued" && a.values["scope"] == "person")
    );

    // Communications sent the first one.
    w.h.send(Envelope::new(
        "communications.messages.updated",
        "communications",
        ORG,
        "integrations@events",
        0,
        json!({ "id": "m1", "title": "asha@acme.com", "values": { "status": "failed", "error": "Mailbox full" }, "changed": ["status"], "source": format!("ai.limit-alerts:{}", alerts[0].id) }),
    ))
    .await;
    let got =
        w.h.records
            .get(ORG, "limit-alerts", &alerts[0].id)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(got.values["status"], "failed");
    assert_eq!(got.values["error"], "Mailbox full");
}

#[tokio::test]
async fn the_plan_caps_the_ai_of_a_month_for_everybody_and_no_setting_lifts_it() {
    let w = world().await;
    let plan = async |version: i64, cap: Value| {
        let mut e = org_event(ORG, version, "Acme");
        e.data["plan"] =
            json!({ "name": "Start", "portals": null, "endsAt": null, "aiMonthlyUsd": cap });
        w.h.send(e).await;
    };
    let check = async |channel: &str| {
        let body = json!({ "person": "dev@acme.com", "channel": channel, "app": "crm" });
        w.post(&w.admin, "/limits/check", body).await.1
    };
    // $0.6 for a million tokens of answers.
    w.post(&w.admin, "/calls", call_body("asha@acme.com", 0, 1_000_000))
        .await;
    assert_eq!(check("system").await["allowed"], true, "no plan");
    plan(2, json!(1)).await;
    assert_eq!(check("system").await["allowed"], true, "under the cap");
    plan(3, json!(0.5)).await;
    let refused = check("system").await;
    assert_eq!(
        (&refused["allowed"], &refused["reason"]),
        (&json!(false), &json!("plan"))
    );
    let message = refused["message"].as_str().unwrap();
    assert!(
        message.starts_with("The AI usage of the Start plan ($0.50 a month) is used up."),
        "{message}"
    );
    assert_eq!(check("own-ai-app").await["allowed"], true);
    plan(4, Value::Null).await;
    assert_eq!(
        check("system").await["allowed"],
        true,
        "a plan without a cap"
    );
    w.h.drop().await;
}
