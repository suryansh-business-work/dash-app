//! The catalogue of AI models from the provider's list to the warnings, and the model that answers a question, with
//! local mock providers.

use crate::ai_tests::{acme, request, seven};
use crate::health_tests::{MEMBER, OWNER, STRANGER, by, company};
use crate::inbound_tests::{harness_with, sent};
use crate::mock_tests::{Replies, Seen, answer, mock_live, ok};
use crate::routes_tests::{LIST, add};
use crate::{ai_catalogue, dispatch, store};
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::{Harness, sso};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const PAGE: &str = "/api/o/demo/ai-models";
const FEED: &str = "/BerriAI/litellm/main/model_prices_and_context_window.json";

fn day(n: i64) -> String {
    let at = DateTime::from_millis(DateTime::now().timestamp_millis() + n * 86_400_000);
    at.try_to_rfc3339_string().unwrap()[..10].to_owned()
}

fn list(ids: &[&str]) -> Value {
    json!({ "data": ids.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>() })
}

async fn provider() -> (crate::http::Ctx, Arc<Mutex<Vec<Seen>>>, Replies) {
    mock_live(vec![
        ("/v1/models", ok(list(&["claude-opus-9", "claude-mini-9-20300101", "claude-old-3"]))),
        ("/v1/models/claude-opus-9", ok(json!({ "id": "claude-opus-9" }))),
        ("/v1/models/claude-old-3", ok(json!({ "id": "claude-old-3" }))),
        ("/v1/messages", seven()),
        (
            FEED,
            ok(json!({
                "claude-opus-9": { "litellm_provider": "anthropic", "mode": "chat", "input_cost_per_token": 0.000015,
                    "output_cost_per_token": 0.000075, "max_input_tokens": 200_000, "supports_vision": true },
                "claude-mini-9": { "litellm_provider": "anthropic", "mode": "chat", "input_cost_per_token": 0.000001,
                    "output_cost_per_token": 0.000005, "supports_reasoning": true },
                "claude-old-3": { "litellm_provider": "anthropic", "mode": "chat", "output_cost_per_token": 0.000004,
                    "deprecation_date": day(20), "successor_model": "claude-mini-9-20300101" }
            })),
        ),
    ])
    .await
}

async fn anthropic(h: &Harness, name: &str, model: &str) -> String {
    let id = add(
        h,
        "anthropic",
        name,
        json!({ "api_key": "sk-secret", "model": model }),
    )
    .await;
    let (s, t) = h.post(&format!("{LIST}/{id}/test"), json!({})).await;
    assert_eq!((s, &t["ok"]), (StatusCode::OK, &json!(true)), "{t}");
    id
}

fn of<'a>(page: &'a Value, model: &str) -> &'a Value {
    page["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["model"] == json!(model))
        .unwrap_or(&Value::Null)
}

#[tokio::test]
async fn models_are_read_judged_and_told() {
    let (ctx, seen, replies) = provider().await;
    let (h, ext) = harness_with(ctx).await;
    let id = anthropic(&h, "Main", "claude-old-3").await;
    ai_catalogue::sweep(&ext, &h.records).await.unwrap();
    let (_, page) = h.get(PAGE).await;
    assert_eq!(page["models"].as_array().unwrap().len(), 3);
    assert_eq!(page["canManage"], true);
    assert_eq!(page["connections"][0]["count"], 3);
    assert_eq!(page["connections"][0]["model"], "claude-old-3");
    assert!(page["connections"][0]["at"].is_string());
    let opus = of(&page, "claude-opus-9");
    assert_eq!(
        (&opus["priceIn"], &opus["priceOut"], &opus["priceSource"]),
        (&json!(15), &json!(75), &json!("list"))
    );
    assert_eq!(
        (&opus["dear"], &opus["vision"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(opus["warning"], "Dear: $75 for a million tokens of answer.");
    let mini = of(&page, "claude-mini-9-20300101");
    assert_eq!(
        (&mini["priceOut"], &mini["reasoning"], &mini["status"]),
        (&json!(5), &json!(true), &json!("available"))
    );
    let old = of(&page, "claude-old-3");
    assert_eq!(
        (&old["status"], &old["ends"]),
        (&json!("ending"), &json!(day(20)))
    );

    // The model in use ends: an alert once, and a line on the page of what needs attention.
    let alerts = sent(&h, "integrations.alerts.created").await;
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0]["data"]["values"]["kind"], "model-ending");
    let say = alerts[0]["data"]["values"]["message"].as_str().unwrap();
    assert!(say.contains("successor is claude-mini-9-20300101"), "{say}");
    let (_, v) = h.get("/api/o/demo/attention").await;
    assert_eq!(
        (&v["items"][0]["reason"], &v["items"][0]["action"]),
        (&json!("model"), &json!("models"))
    );

    // Read again: nothing changed, so nothing is told; the public list is asked once a day.
    let told = sent(&h, "integrations.ai-models.updated").await.len();
    let (s, r) = h.post(&format!("{PAGE}/sync"), json!({})).await;
    assert_eq!(
        (s, &r["results"][0]["count"]),
        (StatusCode::OK, &json!(3)),
        "{r}"
    );
    assert_eq!(sent(&h, "integrations.ai-models.updated").await.len(), told);
    assert_eq!(sent(&h, "integrations.ai-models.created").await.len(), 3);
    assert_eq!(sent(&h, "integrations.alerts.created").await.len(), 1);
    let asked = |path: &str| {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|s| s.path == path)
            .count()
    };
    assert_eq!(asked(FEED), 1);

    // Two models are gone: the one in use stays, marked.
    answer(&replies, "/v1/models", ok(list(&["claude-opus-9"])));
    h.post(&format!("{PAGE}/sync"), json!({ "connection": id }))
        .await;
    let (_, page) = h.get(PAGE).await;
    assert_eq!(page["models"].as_array().unwrap().len(), 2);
    assert_eq!(of(&page, "claude-old-3")["status"], "gone");
    assert_eq!(sent(&h, "integrations.alerts.created").await.len(), 2);

    // A provider that does not answer leaves everything as it was and says why.
    answer(
        &replies,
        "/v1/models",
        (500, json!({ "message": "down" }), vec![]),
    );
    let (_, r) = h.post(&format!("{PAGE}/sync"), json!({})).await;
    assert!(
        r["results"][0]["error"].as_str().unwrap().contains("down"),
        "{r}"
    );
    let (_, page) = h.get(PAGE).await;
    assert_eq!(page["models"].as_array().unwrap().len(), 2);
    assert!(
        page["connections"][0]["error"]
            .as_str()
            .unwrap()
            .contains("down")
    );

    let (s, _) = h
        .call(Method::DELETE, &format!("{LIST}/{id}"), None, None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, page) = h.get(PAGE).await;
    assert_eq!(page["models"], json!([]));
    let body = serde_json::to_string(&sent(&h, "integrations.ai-models.created").await).unwrap();
    assert!(!body.contains("sk-secret"));
    h.drop().await;
}

#[tokio::test]
async fn own_prices_and_limits_change_the_warnings() {
    let (ctx, _, _) = provider().await;
    let (h, ext) = harness_with(ctx).await;
    anthropic(&h, "Main", "claude-opus-9").await;
    anthropic(&h, "Second", "claude-opus-9").await;
    ai_catalogue::sweep(&ext, &h.records).await.unwrap();
    let (_, page) = h.get(PAGE).await;
    let id = of(&page, "claude-opus-9")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let price = format!("{PAGE}/{id}/price");
    let (s, page) = h
        .put(
            &price,
            json!({ "input": 3, "output": 12.5, "ends": day(-2) }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{page}");
    let mine: Vec<&Value> = page["models"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["model"] == "claude-opus-9")
        .collect();
    assert_eq!(mine.len(), 2);
    for m in mine {
        assert_eq!(
            (&m["priceOut"], &m["priceSource"], &m["status"], &m["dear"]),
            (&json!(12.5), &json!("own"), &json!("ended"), &json!(false))
        );
    }
    // The own price outlives the next reading.
    h.post(&format!("{PAGE}/sync"), json!({})).await;
    let (_, page) = h.get(PAGE).await;
    assert_eq!(of(&page, "claude-opus-9")["priceOut"], 12.5);
    let (_, page) = h.put(&price, json!({})).await;
    let back = of(&page, "claude-opus-9");
    assert_eq!(
        (&back["priceOut"], &back["status"], &back["ends"]),
        (&json!(75), &json!("available"), &Value::Null)
    );

    let limits = "/api/o/demo/ai-model-limits";
    let (s, page) = h
        .put(
            limits,
            json!({ "dearInput": 1, "dearOutput": null, "warnDays": 10 }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(
        of(&page, "claude-mini-9-20300101")["warning"],
        "Dear: $1 for a million tokens of question."
    );
    assert_eq!(of(&page, "claude-old-3")["status"], "available");
    for (path, body) in [
        (limits, json!({ "warnDays": 0 })),
        (limits, json!({ "warnDays": 30, "dearInput": -1 })),
        (price.as_str(), json!({ "input": 1e9 })),
        (price.as_str(), json!({ "ends": "31.12.2030" })),
    ] {
        let (s, e) = h.put(path, body).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{path}: {e}");
    }
    let (s, _) = h.put(&format!("{PAGE}/none/price"), json!({})).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    h.drop().await;
}

async fn delivered(h: &Harness, id: &str) -> Value {
    for _ in 0..800 {
        let source = format!("crm.ai-requests:{id}");
        if let Some(d) = h
            .records
            .find_by_source("acme", dispatch::MODULE, &source)
            .await
            .unwrap()
        {
            return Value::Object(d.values);
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("question {id} was never answered");
}

#[tokio::test]
async fn each_kind_of_question_has_its_model() {
    let (ctx, seen, _) = provider().await;
    let h = acme(ctx).await;
    let root = sso("root@dashapp.cloud", true);
    let call = async |method: Method, path: &str, body: Value| {
        h.call(
            method,
            &format!("/api/o/acme/{path}"),
            Some(body),
            Some(&root),
        )
        .await
    };
    let mut ids = Vec::new();
    for (name, model) in [("Main", "claude-opus-9"), ("Other", "claude-old-3")] {
        let values = json!({ "api_key": "k", "model": model });
        let (_, c) = call(
            Method::POST,
            "connections",
            json!({ "provider": "anthropic", "name": name, "values": values }),
        )
        .await;
        let id = c["id"].as_str().unwrap().to_owned();
        call(Method::POST, &format!("connections/{id}/test"), json!({})).await;
        ids.push(id);
    }
    let ask = async |id: &str, more: Value| -> String {
        h.send(request(id, more)).await;
        let d = delivered(&h, id).await;
        assert_eq!(d["status"], "completed", "{d}");
        let last = seen.lock().unwrap().last().unwrap().json();
        assert_eq!(last["model"], d["model"]);
        format!(
            "{}/{}",
            d["connection"].as_str().unwrap(),
            d["model"].as_str().unwrap()
        )
    };
    assert_eq!(ask("q1", json!({})).await, "Main/claude-opus-9");

    // A model nobody read yet may be named; once the list is there, it must be in it.
    let set = async |body: Value| call(Method::PUT, "ai-defaults", body).await;
    let (s, _) = set(json!({ "task": "chat", "connection": ids[0], "model": "claude-any" })).await;
    assert_eq!(s, StatusCode::OK);
    call(Method::POST, "ai-models/sync", json!({})).await;
    let mini = "claude-mini-9-20300101";
    let (s, page) = set(
        json!({ "task": "reasoning", "connection": ids[1], "model": mini,
        "features": ["crm.score.*"] }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(page["defaults"][2]["features"], json!(["crm.score.*"]));
    set(json!({ "task": "chat", "connection": ids[0], "model": "claude-old-3" })).await;
    assert_eq!(ask("q2", json!({})).await, format!("Other/{mini}"));
    assert_eq!(
        ask("q3", json!({ "feature": "email.write" })).await,
        "Main/claude-old-3"
    );
    // A kind without a model of its own takes chat's; one the question names counts before its feature.
    assert_eq!(
        ask("q4", json!({ "task": "quick" })).await,
        "Main/claude-old-3"
    );
    assert_eq!(
        ask(
            "q5",
            json!({ "task": "reasoning", "feature": "email.write" })
        )
        .await,
        format!("Other/{mini}")
    );
    assert_eq!(
        ask("q6", json!({ "model": "claude-named" })).await,
        "Main/claude-named"
    );
    // A model somebody picked for this question counts before the one of its prompt, and must be one that is offered.
    let pick = |model: &str| {
        let picture = json!({ "mime": "image/png", "data": "aGk=" });
        json!({ "prompt": "", "model": "claude-named",
            "ask": { "prompt": "What is this?", "model": model, "images": [picture] } })
    };
    for model in [mini, "claude-opus-9"] {
        let id = format!("picked-{model}");
        assert_eq!(ask(&id, pick(model)).await, format!("Main/{model}"));
    }
    let last = seen.lock().unwrap().last().unwrap().json();
    assert_eq!(last["messages"][0]["content"][1]["text"], "What is this?");
    h.send(request("picked-none", pick("claude-none"))).await;
    let d = delivered(&h, "picked-none").await;
    assert_eq!(d["status"], "failed");
    assert!(
        d["error"]
            .as_str()
            .unwrap()
            .contains("not one your organization's"),
        "{d}"
    );
    assert!(!d.to_string().contains("aGk="));

    // Switched off in the meantime: the connection's own model answers.
    h.records
        .coll(ai_catalogue::MODULE)
        .update_many(
            doc! { "values.model": "claude-old-3" },
            doc! { "$set": { "values.status": "ended" } },
        )
        .await
        .unwrap();
    assert_eq!(
        ask("q7", json!({ "feature": "email.write" })).await,
        "Main/claude-opus-9"
    );

    // Kept for the CRM alone: its own model, whatever the kind.
    store::coll(&h.records.db)
        .update_one(
            doc! { "_id": &ids[1] },
            doc! { "$set": { "portals": ["crm"] } },
        )
        .await
        .unwrap();
    assert_eq!(ask("q8", json!({})).await, "Other/claude-old-3");

    for (body, why) in [
        (json!({ "task": "poetry" }), "Unknown kind"),
        (
            json!({ "task": "quick", "model": "x" }),
            "connection and a model",
        ),
        (
            json!({ "task": "quick", "connection": ids[0], "model": "claude-none" }),
            "no such model",
        ),
        (
            json!({ "task": "quick", "features": ["crm"] }),
            "write a feature",
        ),
        (
            json!({ "task": "chat", "features": ["crm.*"] }),
            "takes no features",
        ),
        (
            json!({ "task": "image", "connection": ids[0], "model": "claude-any" }),
            "cannot do that",
        ),
        (
            json!({ "task": "speech", "features": ["crm.*"] }),
            "Only questions",
        ),
    ] {
        let (s, e) = set(body).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        assert!(e["error"].as_str().unwrap().contains(why), "{e}");
    }
    let (s, _) = set(json!({ "task": "quick", "connection": "none", "model": "x" })).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // A removed connection answers nothing any more, its features stay.
    call(
        Method::DELETE,
        &format!("connections/{}", ids[1]),
        json!({}),
    )
    .await;
    let (_, page) = call(Method::GET, "ai-models", json!({})).await;
    assert_eq!(
        (
            &page["defaults"][2]["model"],
            &page["defaults"][2]["features"]
        ),
        (&json!(""), &json!(["crm.score.*"]))
    );
    h.drop().await;
}

#[tokio::test]
async fn members_look_and_only_managers_change() {
    let (ctx, _, _) = provider().await;
    let h = company(ctx).await;
    let base = "/api/o/acme";
    let values = json!({ "api_key": "k", "model": "claude-opus-9" });
    let body = json!({ "provider": "anthropic", "name": "Main", "values": values });
    let (_, c) = by(
        &h,
        OWNER,
        Method::POST,
        &format!("{base}/connections"),
        Some(body),
    )
    .await;
    let id = c["id"].as_str().unwrap();
    let all = [
        (Method::POST, "ai-models/sync", json!({ "connection": id })),
        (Method::PUT, "ai-model-limits", json!({ "warnDays": 30 })),
        (Method::PUT, "ai-defaults", json!({ "task": "chat" })),
        (Method::PUT, "ai-models/x/price", json!({})),
    ];
    for (method, path, body) in &all {
        let url = format!("{base}/{path}");
        for who in [MEMBER, STRANGER] {
            let (s, _) = by(&h, who, method.clone(), &url, Some(body.clone())).await;
            assert!(
                matches!(s, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND),
                "{who} {path}: {s}"
            );
        }
    }
    let (s, _) = by(
        &h,
        OWNER,
        Method::POST,
        &format!("{base}/ai-models/sync"),
        Some(json!({})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, page) = by(&h, MEMBER, Method::GET, &format!("{base}/ai-models"), None).await;
    assert_eq!((s, &page["canManage"]), (StatusCode::OK, &json!(false)));
    let model = page["models"][0]["id"].as_str().unwrap().to_owned();
    let (s, _) = by(
        &h,
        STRANGER,
        Method::GET,
        &format!("{base}/ai-models"),
        None,
    )
    .await;
    assert!(s.is_client_error());
    // Another organization reads neither this connection nor this model through its own address.
    let other = "/api/o/other";
    let (s, _) = by(
        &h,
        STRANGER,
        Method::POST,
        &format!("{other}/ai-models/sync"),
        Some(json!({ "connection": id })),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let path = format!("{other}/ai-models/{model}/price");
    let (s, _) = by(&h, STRANGER, Method::PUT, &path, Some(json!({}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let body = json!({ "task": "chat", "connection": id, "model": "claude-opus-9" });
    let (s, _) = by(
        &h,
        STRANGER,
        Method::PUT,
        &format!("{other}/ai-defaults"),
        Some(body),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    h.drop().await;
}

#[tokio::test]
async fn agents_use_the_catalogue_too() {
    let (ctx, _, _) = provider().await;
    let h = company(ctx).await;
    let values = json!({ "api_key": "k", "model": "claude-opus-9" });
    let body = json!({ "provider": "anthropic", "name": "Main", "values": values });
    let (_, c) = by(
        &h,
        OWNER,
        Method::POST,
        "/api/o/acme/connections",
        Some(body),
    )
    .await;
    let id = c["id"].as_str().unwrap();
    let mut mcp = h.mcp_as("acme", OWNER, true).await;
    let mut call = async |tool: &str, mut args: Value| {
        args["org"] = json!("acme");
        mcp.call(tool, args)
            .await
            .unwrap_or_else(|e| panic!("{tool}: {e}"))
    };
    let why = "Testing the catalogue";
    let r = call("sync_ai_models", json!({ "reason": why })).await;
    assert_eq!(r["results"][0]["count"], 3, "{r}");
    let r = call(
        "list_ai_catalogue",
        json!({ "query": "OPUS", "warnings": true }),
    )
    .await;
    assert_eq!(
        (&r["total"], &r["models"][0]["priceOut"]),
        (&json!(1), &json!(75))
    );
    let model = r["models"][0]["id"].clone();
    let price = json!({ "id": model, "output": 2, "reason": why });
    call("set_ai_model_price", price).await;
    let limits = json!({ "warn_days": 5, "dear_output": 1, "reason": why });
    assert_eq!(call("set_ai_cost_limits", limits).await["warnDays"], 5);
    let choice = json!({ "task": "quick", "connection": id, "model": "claude-opus-9", "reason": why, "confirm": true });
    let r = call("set_ai_default", choice).await;
    assert_eq!(r["warning"], "Dear: $2 for a million tokens of answer.");
    assert_eq!(r["defaults"][1]["model"], "claude-opus-9");
    h.drop().await;
}

#[tokio::test]
async fn the_ai_portal_hears_every_model_when_it_starts() {
    let (ctx, _, _) = provider().await;
    let (h, ext) = harness_with(ctx).await;
    anthropic(&h, "Main", "claude-opus-9").await;
    ai_catalogue::sweep(&ext, &h.records).await.unwrap();
    let before = sent(&h, "integrations.ai-models.updated").await.len();
    let hello =
        |from: &str| Envelope::new("platform.snapshot.requested", from, "", "x", 0, json!({}));
    h.send(hello("support")).await;
    assert_eq!(
        sent(&h, "integrations.ai-models.updated").await.len(),
        before
    );
    h.send(hello("ai")).await;
    let all = sent(&h, "integrations.ai-models.updated").await;
    assert_eq!(all.len(), before + 3);
    assert!(all[before]["data"]["values"]["model"].is_string());
    h.drop().await;
}
