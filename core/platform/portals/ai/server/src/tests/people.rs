//! One person's usage, the emails about requests, and the portal's MCP tools.

use super::*;

const WHY: &str = "Customer backlog this week";

impl World {
    async fn mails(&self, about: &str) -> Vec<(String, String)> {
        let wanted = json!({ "about": about }).as_object().unwrap().clone();
        self.h
            .records
            .all(ORG, "limit-alerts", &wanted)
            .await
            .unwrap()
            .into_iter()
            .map(|r| {
                let part = |k: &str| r.values[k].as_str().unwrap().to_owned();
                (part("recipient"), part("body"))
            })
            .collect()
    }
}

#[tokio::test]
async fn shows_one_person_with_their_allowance_calls_and_requests() {
    let w = world().await;
    w.post(
        &w.admin,
        "/calls",
        call_body("asha@acme.com", 1_000_000, 500_000),
    )
    .await;
    w.post(&w.admin, "/calls", call_body("dev@acme.com", 10, 10))
        .await;
    w.post(
        &w.asha,
        "/limit-requests",
        json!({ "amountUsd": 5, "reason": WHY }),
    )
    .await;
    let path = "/limits/person?email=Asha@acme.com&days=7";
    let (s, got) = w.get(&w.admin, path).await;
    assert_eq!(s, StatusCode::OK, "{got}");
    assert_eq!(
        (
            &got["allowance"]["usedUsd"],
            &got["allowance"]["state"],
            &got["totals"]["calls"]
        ),
        (&json!(0.45), &json!("ok"), &json!(1))
    );
    assert_eq!(got["byApp"][0]["key"], "support");
    assert_eq!(got["latest"].as_array().unwrap().len(), 1);
    assert_eq!(got["requests"][0]["values"]["status"], "pending");
    assert_eq!(got["daily"].as_array().unwrap().len(), 8);
    assert_eq!(w.get(&w.asha, path).await.0, StatusCode::FORBIDDEN);
    let (s, bad) = w.get(&w.admin, "/limits/person?email=asha").await;
    assert_eq!(
        (s, &bad["fields"]["email"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("Enter the person's email.")
        )
    );
}

#[tokio::test]
async fn emails_the_admins_about_a_request_and_the_person_about_the_answer() {
    let w = world().await;
    let ask = json!({ "amountUsd": 5, "reason": WHY });
    let (_, req) = w.post(&w.asha, "/limit-requests", ask.clone()).await;
    let mut told = w.mails("request").await;
    told.sort();
    assert_eq!(told.len(), 2, "{told:?}");
    assert_eq!(told[0].0, "dev@acme.com");
    assert!(
        told[0].1.contains("$5.00") && told[0].1.contains(WHY),
        "{}",
        told[0].1
    );
    let decide = |id: &Value| format!("/limit-requests/{}/decide", id.as_str().unwrap());
    let (s, _) = w
        .post(
            &w.admin,
            &decide(&req["id"]),
            json!({ "approve": true, "amountUsd": 2 }),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let answer = w.mails("decision").await;
    assert_eq!(answer[0].0, "asha@acme.com");
    assert!(
        answer[0].1.contains("$2.00 more AI usage"),
        "{}",
        answer[0].1
    );

    // Only the addresses in the settings, once there are any; and nobody when the emails are off.
    let set = async |changes: Value| {
        let r = &w.h.records;
        let s = r
            .all(ORG, "limit-settings", &Map::new())
            .await
            .unwrap()
            .remove(0);
        let mut values = s.values.clone();
        values.extend(changes.as_object().unwrap().clone());
        let by = Actor::person("olu@acme.com");
        r.update(ORG, "limit-settings", &s.id, &values, s.version, &by)
            .await
            .unwrap();
    };
    set(json!({ "alertEmails": ["ops@acme.com"], "emailPeople": false })).await;
    let (_, req) = w.post(&w.asha, "/limit-requests", ask.clone()).await;
    assert_eq!(w.mails("request").await.last().unwrap().0, "ops@acme.com");
    let no = json!({ "approve": false, "note": "Not this month" });
    w.post(&w.admin, &decide(&req["id"]), no).await;
    assert_eq!(w.mails("decision").await.len(), 1);
    set(json!({ "emailAdmins": false })).await;
    w.post(&w.asha, "/limit-requests", ask).await;
    assert_eq!(w.mails("request").await.len(), 3);
}

#[tokio::test]
async fn mcp_tools_follow_the_rules_of_the_person() {
    let w = world().await;
    w.post(&w.admin, "/calls", call_body("asha@acme.com", 1000, 100))
        .await;
    let prompt = w
        .seed(
            "prompts",
            json!({ "title": "Reply", "key": "support.reply", "kind": "feature", "role": "system", "category": "support",
                "status": "approved", "prompt": "Answer {{name}} kindly", "defaultPrompt": "Answer {{name}}" }),
        )
        .await;
    let feature = w
        .seed(
            "features",
            json!({ "name": "Support reply", "key": "support.reply", "area": "support", "systemPrompt": prompt }),
        )
        .await;
    let org = |v: Value| {
        let mut v = v;
        v["org"] = json!(ORG);
        v
    };
    let yes = |v: Value| {
        let mut v = org(v);
        v["reason"] = json!("Asked by the team");
        v["confirm"] = json!(true);
        v
    };

    w.opens_mcp().await;
    let mut dev = w.h.mcp_as(ORG, "dev@acme.com", true).await;
    for (tool, args, at, want) in [
        ("get_ai_overview", json!({}), "/totals/calls", json!(1)),
        (
            "list_ai_features",
            json!({ "days": 7 }),
            "/features/0/key",
            json!("support.reply"),
        ),
        (
            "list_ai_calls",
            json!({ "person": "asha@acme.com" }),
            "/total",
            json!(1),
        ),
        ("get_ai_spend", json!({}), "/allTime/calls", json!(1)),
        ("get_own_ai_app_usage", json!({}), "/tools/calls", json!(0)),
        (
            "get_ai_limits",
            json!({}),
            "/people/0/key",
            json!("asha@acme.com"),
        ),
        (
            "get_ai_person_usage",
            json!({ "email": "asha@acme.com" }),
            "/totals/calls",
            json!(1),
        ),
        (
            "get_my_ai_usage",
            json!({}),
            "/allowance/key",
            json!("dev@acme.com"),
        ),
        (
            "list_ai_prompts",
            json!({ "tab": "feature" }),
            "/total",
            // The one made here and the six of the Note Taker.
            json!(7),
        ),
        (
            "get_ai_prompt",
            json!({ "id": prompt }),
            "/features/0/name",
            json!("Support reply"),
        ),
        (
            "get_ai_prompt_versions",
            json!({ "id": prompt }),
            "/items/0/current",
            json!(true),
        ),
        (
            "get_ai_prompt_analytics",
            json!({ "id": prompt }),
            "/total",
            json!(0),
        ),
        (
            "preview_ai_prompt",
            json!({ "id": prompt, "vars": { "name": "Ravi" } }),
            "/rendered",
            json!("Answer Ravi kindly"),
        ),
    ] {
        let got = dev
            .call(tool, org(args))
            .await
            .unwrap_or_else(|e| panic!("{tool}: {e}"));
        assert_eq!(got.pointer(at), Some(&want), "{tool}: {got}");
    }
    let log = dev.call("list_ai_calls", org(json!({}))).await.unwrap();
    let call = dev
        .call("get_ai_call", org(json!({ "id": log["items"][0]["id"] })))
        .await
        .unwrap();
    assert_eq!(call["reported"], true);

    let who = json!({ "scope": "person", "target": "asha@acme.com" });
    let with = |more: Value| {
        let mut v = who.clone();
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    for (tool, args, at, want) in [
        (
            "switch_ai_feature",
            json!({ "id": feature, "enabled": false }),
            "/values/enabled",
            json!(false),
        ),
        (
            "set_ai_limit",
            with(json!({ "limit_usd": 3 })),
            "/custom",
            json!(true),
        ),
        (
            "give_extra_ai_usage",
            with(json!({ "amount_usd": 2 })),
            "/bonusUsd",
            json!(2.0),
        ),
        (
            "block_ai_usage",
            with(json!({ "blocked": true })),
            "/state",
            json!("blocked"),
        ),
        (
            "block_ai_usage",
            with(json!({ "blocked": false })),
            "/state",
            json!("ok"),
        ),
        ("reset_ai_limit", who.clone(), "/custom", json!(false)),
        (
            "archive_ai_prompt",
            json!({ "id": prompt, "archived": false }),
            "/values/status",
            json!("draft"),
        ),
        (
            "reset_ai_prompt",
            json!({ "id": prompt }),
            "/values/prompt",
            json!("Answer {{name}}"),
        ),
    ] {
        let args = if ["set_ai_limit", "give_extra_ai_usage"].contains(&tool) {
            yes_without_confirm(args)
        } else {
            yes(args)
        };
        let got = dev
            .call(tool, args)
            .await
            .unwrap_or_else(|e| panic!("{tool}: {e}"));
        assert_eq!(got.pointer(at), Some(&want), "{tool}: {got}");
    }
    let versions = dev
        .call("get_ai_prompt_versions", org(json!({ "id": prompt })))
        .await
        .unwrap();
    let old = versions["items"][1]["version"].clone();
    let back = dev
        .call(
            "restore_ai_prompt",
            yes(json!({ "id": prompt, "version": old })),
        )
        .await
        .unwrap();
    assert_eq!(back["values"]["prompt"], "Answer {{name}} kindly");
    // Hard to undo: not without a yes.
    let mut hasty = org(who.clone());
    hasty["reason"] = json!("Asked by the team");
    assert!(dev.call("reset_ai_limit", hasty).await.is_err());

    // Flows.
    let flow = w
        .seed("flows", json!({ "name": "Hello", "channel": "whatsapp", "status": "draft", "trigger": "inbound-message" }))
        .await;
    let issues = dev
        .call("check_ai_flow", org(json!({ "id": flow })))
        .await
        .unwrap();
    assert!(!issues["issues"].as_array().unwrap().is_empty());
    let on = dev
        .call(
            "set_ai_flow_status",
            yes(json!({ "id": flow, "status": "active" })),
        )
        .await;
    assert!(on.unwrap_err().contains("Fix the flow's problems"));
    let run = dev
        .call(
            "test_ai_flow",
            yes_without_confirm(json!({ "id": flow, "text": "Hi", "contact_name": "Ravi" })),
        )
        .await
        .unwrap();
    assert_eq!(run["record"]["values"]["title"], "Test: Hello with Ravi");

    // A member has their own allowance and the library, and nothing of the organization.
    let mut asha = w.h.mcp_as(ORG, "asha@acme.com", true).await;
    let asked = asha
        .call(
            "request_more_ai_usage",
            yes_without_confirm(json!({ "amount_usd": 4, "why": WHY })),
        )
        .await
        .unwrap();
    assert_eq!(asked["values"]["requestedBy"], "asha@acme.com");
    assert!(asha.call("get_ai_overview", org(json!({}))).await.is_err());
    assert!(
        asha.call(
            "restore_ai_prompt",
            yes(json!({ "id": prompt, "version": 1 }))
        )
        .await
        .is_err()
    );
    let done = dev
        .call(
            "decide_ai_request",
            yes(json!({ "id": asked["id"], "approve": true, "always": true })),
        )
        .await
        .unwrap();
    assert_eq!(done["request"]["values"]["grantMode"], "always");
}

fn yes_without_confirm(mut v: Value) -> Value {
    v["org"] = json!(ORG);
    v["reason"] = json!("Asked by the team");
    v
}
