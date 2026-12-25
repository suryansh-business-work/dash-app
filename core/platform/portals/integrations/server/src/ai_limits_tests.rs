//! The AI portal's switches and limits, from its events to a question that is not asked: no call to the model, a clear
//! reason to the portal that asked, and a delivery the AI portal logs.

use crate::ai_limits::{Call, Stopped, check};
use crate::ai_tests::{World, request, seven, world};
use mongodb::bson::DateTime;
use portal_engine::events::Envelope;
use portal_engine::testing::org_event;
use serde_json::{Value, json};

const ORG: &str = "acme";

fn ago(ms: i64) -> String {
    let at = DateTime::from_millis(DateTime::now().timestamp_millis() - ms);
    at.try_to_rfc3339_string().unwrap()
}

/// An event of the AI portal, as it happened `before` milliseconds ago.
fn said(org: &str, what: &str, id: &str, values: Value, before: i64) -> Envelope {
    let data = json!({ "id": id, "title": id, "values": values, "changed": [], "source": null });
    let mut ev = Envelope::new(&format!("ai.{what}"), "ai", org, "asha@acme.com", 0, data);
    ev.occurred_at = ago(before);
    ev
}

impl World {
    async fn says(&self, what: &str, id: &str, values: Value) {
        self.h.send(said(ORG, what, id, values, 0)).await;
    }

    async fn spent(&self, id: &str, more: Value) {
        let mut v = json!({ "status": "success", "person": "Asha@acme.com", "channel": "portal", "app": "CRM",
            "cost": 1.0, "tokensIn": 100, "tokensOut": 50, "at": ago(0) });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        self.says("usage.created", id, v).await;
    }

    /// May the CRM ask for Asha? The reason when not.
    async fn may(&self) -> Option<Stopped> {
        self.may_for("asha@acme.com").await
    }

    async fn may_for(&self, person: &str) -> Option<Stopped> {
        let call = Call {
            org: ORG,
            portal: "crm",
            portal_name: "CRM",
            feature: "score.user",
            person,
        };
        check(&self.h.records.db, &call).await.unwrap()
    }
}

fn limit(scope: &str, target: &str, more: Value) -> Value {
    let mut v = json!({ "scope": scope, "target": target });
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

#[tokio::test]
async fn a_feature_that_is_switched_off_is_not_asked() {
    let w = world(seven()).await;
    w.connect(&[]).await;
    let feature = |on: bool, text: &str| json!({ "key": "crm.score.user", "name": "Lead score", "enabled": on, "whenOff": text });
    w.says("features.updated", "f1", feature(false, "")).await;
    let d = w.ask("q1", json!({})).await;
    let why = "Lead score is switched off in the AI portal.";
    for (key, value) in [
        ("status", "failed"),
        ("stoppedBy", "feature"),
        ("error", why),
        ("feature", "score.user"),
        ("person", "asha@acme.com"),
        ("requestedBy", "CRM"),
    ] {
        assert_eq!(d[key], value, "{key}");
    }
    let back = w.answers("q1").await;
    assert_eq!(
        json!([back[0]["status"], back[0]["error"], back[0]["stoppedBy"]]),
        json!(["failed", why, "feature"])
    );
    assert_eq!(w.asked(), 0, "the model was not asked");
    // Another feature of the same portal runs on.
    let d = w.ask("q2", json!({ "feature": "write.email" })).await;
    assert_eq!(d["status"], "completed");
    assert!(d["stoppedBy"].is_null(), "{d:?}");

    // The organization's own words; then on again, and an older event that comes late changes nothing.
    w.says(
        "features.updated",
        "f1",
        feature(false, "Scores rest until January."),
    )
    .await;
    let stopped = w.may().await.unwrap();
    assert_eq!(stopped.message, "Scores rest until January.");
    w.says("features.updated", "f1", feature(true, "")).await;
    assert_eq!(w.may().await, None);
    let late = said(ORG, "features.updated", "f1", feature(false, ""), 60_000);
    w.h.send(late).await;
    assert_eq!(w.may().await, None);
    // Another organization's switch, and one that only claims to come from the AI portal.
    w.h.send(said(
        "other",
        "features.updated",
        "f9",
        feature(false, ""),
        0,
    ))
    .await;
    let mut false_one = said(ORG, "features.updated", "f2", feature(false, ""), 0);
    false_one.source = "crm".into();
    w.h.send(false_one).await;
    assert_eq!(w.may().await, None);
    w.h.drop().await;
}

#[tokio::test]
async fn an_allowance_that_is_used_up_stops_the_next_call() {
    let w = world(seven()).await;
    w.connect(&[]).await;
    // Nothing was said about limits: nothing is limited.
    w.spent("u1", json!({ "cost": 4.0 })).await;
    w.spent("u1", json!({ "cost": 4.0 })).await;
    w.spent(
        "u2",
        json!({ "cost": 900.0, "person": "ravi@acme.com", "channel": "web", "app": "shop" }),
    )
    .await;
    w.spent("old", json!({ "cost": 900.0, "at": ago(39 * 86_400_000) }))
        .await;
    w.spent("no", json!({ "cost": 900.0, "status": "skipped" }))
        .await;
    assert_eq!(w.may().await, None);

    let mine = async |more: Value| {
        let rule = limit("person", "asha@acme.com", more);
        w.says("limits.updated", "l1", rule).await;
        w.may().await.map(|s| s.message)
    };
    // The same call is counted once, whoever wrote the address how; older periods and stopped calls are not.
    assert_eq!(mine(json!({ "limitUsd": 4.5 })).await, None);
    let why = mine(json!({ "limitUsd": 4 })).await.unwrap();
    assert!(
        why.starts_with("Your AI usage limit of $4.00 is used up. It starts again on "),
        "{why}"
    );
    let d = w.ask("q1", json!({})).await;
    assert_eq!((&d["stoppedBy"], w.asked()), (&json!("limit"), 0));
    let month = &ago(-330 * 60_000)[0..7];
    let bonus = json!({ "limitUsd": 4, "bonusUsd": 1, "bonusPeriod": month });
    assert_eq!(mine(bonus).await, None);
    let past = json!({ "limitUsd": 4, "bonusUsd": 1, "bonusPeriod": "2020-01" });
    assert!(mine(past).await.is_some(), "a bonus of another month");
    let why = mine(json!({ "limitTokens": 150 })).await.unwrap();
    assert!(why.contains("limit of 150 tokens"), "{why}");
    let free = json!({ "unlimited": true, "limitUsd": 0 });
    assert_eq!(mine(free).await, None);
    let why = mine(json!({ "blocked": true })).await.unwrap();
    assert!(why.contains("switched off for your account"), "{why}");
    assert_eq!(w.may_for("ravi@acme.com").await, None, "only hers");
    assert_eq!(w.may_for("").await, None, "nor background work");
    w.says("limits.deleted", "l1", json!({})).await;
    assert_eq!(w.may().await, None);

    // The portal's own limit, under its id or its name.
    for target in ["crm", "CRM"] {
        let rule = limit("app", target, json!({ "limitUsd": 3 }));
        w.says("limits.updated", "l2", rule).await;
        let why = w.may().await.unwrap().message;
        assert!(why.starts_with("The CRM AI usage limit of $3.00"), "{why}");
    }
    let rule = limit("app", "crm", json!({ "blocked": true }));
    w.says("limits.updated", "l2", rule).await;
    let why = w.may().await.unwrap().message;
    assert_eq!(why, "AI usage is switched off for CRM.");
    w.says("limits.deleted", "l2", json!({})).await;
    // All portals together, and work nobody asked for.
    let rule = limit("channel", "portal", json!({ "limitUsd": 4 }));
    w.says("limits.created", "l3", rule).await;
    let why = w.may().await.unwrap().message;
    assert!(why.starts_with("The portals AI usage limit"), "{why}");
    assert_eq!(w.may_for("").await, None);
    let rule = limit("channel", "system", json!({ "limitUsd": 0 }));
    w.says("limits.created", "l4", rule).await;
    let why = w.may_for(" ").await.unwrap().message;
    assert!(
        why.starts_with("The background work AI usage limit of $0.00"),
        "{why}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_settings_hold_for_everybody() {
    let w = world(seven()).await;
    w.spent("u1", json!({ "cost": 5.0 })).await;
    let set = async |more: Value| {
        let mut v = json!({ "name": "default", "enabled": true });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        w.says("limit-settings.updated", "s1", v).await;
        w.may().await.map(|s| s.message)
    };
    let why = set(json!({})).await.unwrap();
    assert!(
        why.starts_with("Your AI usage limit of $5.00"),
        "the default: {why}"
    );
    assert_eq!(set(json!({ "enabled": false })).await, None);
    let exempt = json!({ "exemptFeatures": ["crm.score.user"] });
    assert_eq!(set(exempt).await, None);
    let more = json!({ "defaultPersonUsd": 20, "defaultChannelUsd": 30 });
    assert_eq!(set(more).await, None);
    let tokens =
        json!({ "defaultPersonUsd": 20, "defaultChannelUsd": 30, "defaultPersonTokens": 100 });
    assert!(set(tokens).await.unwrap().contains("limit of 100 tokens"));
    let channel = json!({ "defaultPersonUsd": 20, "defaultChannelUsd": 5 });
    assert!(set(channel).await.unwrap().starts_with("The portals"));
    // Every day: yesterday's calls are forgotten.
    w.spent("u1", json!({ "cost": 5.0, "at": ago(86_400_000) }))
        .await;
    assert_eq!(set(json!({ "period": "day" })).await, None);
    // Another settings record does not replace the one in force.
    w.says(
        "limit-settings.created",
        "s2",
        json!({ "name": "draft", "enabled": false }),
    )
    .await;
    w.spent("u3", json!({ "cost": 5.0 })).await;
    assert!(w.may().await.is_some());
    w.h.drop().await;
}

#[tokio::test]
async fn the_budget_of_the_organization_stops_every_call() {
    let w = world(seven()).await;
    let set = async |budget: Value| {
        let v = json!({ "name": "default", "defaultPersonUsd": 100, "defaultChannelUsd": 100, "monthlyBudgetUsd": budget });
        w.says("limit-settings.updated", "s1", v).await;
        w.may_for("").await.map(|s| s.message)
    };
    w.spent("u1", json!({ "cost": 6.0 })).await;
    w.spent("u2", json!({ "cost": 50.0, "channel": "own-ai-app" }))
        .await;
    assert_eq!(set(json!(null)).await, None);
    assert_eq!(set(json!(7)).await, None, "own AI apps are not counted");
    let why = set(json!(6)).await.unwrap();
    assert!(
        why.starts_with("The AI budget of your organization for this month, $6.00, is used up."),
        "{why}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_diagnostics_of_a_model_name_what_is_stopped() {
    let w = world(seven()).await;
    w.connect(&[]).await;
    let lines = async || {
        let root = portal_engine::testing::sso("root@dashapp.cloud", true);
        let get = async |path: String| {
            let method = axum::http::Method::GET;
            w.h.call(method, &path, None, Some(&root)).await.1
        };
        let all = get(format!("/api/o/{ORG}/connections")).await;
        let id = all["connections"][0]["id"].as_str().unwrap().to_owned();
        let v = get(format!("/api/o/{ORG}/connections/{id}/diagnostics")).await;
        let checks = v["checks"].as_array().unwrap().clone();
        let one = |id: &str| checks.iter().find(|c| c["id"] == id).cloned();
        (one("off"), one("limits").unwrap())
    };
    let (off, limits) = lines().await;
    assert!(
        off.is_none() && limits["label"] == "No default AI limit",
        "{limits}"
    );
    let feature = json!({ "key": "crm.score.user", "name": "Lead score", "enabled": false });
    w.says("features.created", "f1", feature).await;
    w.says("limit-settings.created", "s1", json!({ "name": "default" }))
        .await;
    let (off, limits) = lines().await;
    let off = off.unwrap()["detail"].as_str().unwrap().to_owned();
    assert!(off.contains("Lead score"), "{off}");
    assert_eq!(limits["state"], "ok");
    // A question without a feature is the portal's "other".
    let other = json!({ "key": "crm.other", "name": "Other", "enabled": false });
    w.says("features.created", "f2", other).await;
    w.h.send(request("q9", json!({ "feature": "" }))).await;
    for _ in 0..400 {
        if w.delivery("q9").await.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert_eq!(w.delivery("q9").await.unwrap()["stoppedBy"], "feature");
    w.h.drop().await;
}

#[tokio::test]
async fn the_rules_come_again_when_this_portal_starts() {
    let w = world(seven()).await;
    let feature = |on: bool| json!({ "key": "crm.score.user", "name": "Lead score", "enabled": on, "whenOff": "Later" });
    let all = |at: String, on: bool| {
        let rules = json!([
            { "module": "features", "id": "f1", "values": feature(on) },
            { "module": "usage", "id": "u1", "values": {} },
            { "module": "limits" },
        ]);
        let data = json!({ "org": ORG, "at": at, "rules": rules });
        Envelope::new("ai.rules.snapshot", "ai", "", "", 0, data)
    };
    w.h.send(all(ago(5000), false)).await;
    assert_eq!(w.may().await.unwrap().message, "Later");
    // Switched on since: what was read before that does not switch it off again.
    w.h.send(said(ORG, "features.updated", "f1", feature(true), 1000))
        .await;
    w.h.send(all(ago(2000), false)).await;
    assert_eq!(w.may().await, None);
    w.h.drop().await;
}

#[tokio::test]
async fn the_plan_of_the_organization_caps_a_month_for_exempt_features_too() {
    let w = world(seven()).await;
    w.connect(&[]).await;
    let plan = async |version: i64, plan: Value| {
        let mut ev = org_event(ORG, version, "Acme");
        ev.data["plan"] = plan;
        w.h.send(ev).await;
    };
    let start = |cap: Value| json!({ "name": "Start", "portals": null, "endsAt": null, "aiMonthlyUsd": cap });
    let settings =
        json!({ "name": "default", "enabled": true, "exemptFeatures": ["crm.score.user"] });
    w.says("limit-settings.updated", "s1", settings).await;
    w.spent("u1", json!({ "cost": 5.0 })).await;
    w.spent("mine", json!({ "cost": 90.0, "channel": "own-ai-app" }))
        .await;
    assert_eq!(w.may().await, None, "no plan");
    plan(50, start(json!(5.5))).await;
    assert_eq!(w.may().await, None, "under the cap");
    plan(51, start(json!(5))).await;
    let d = w.ask("q1", json!({})).await;
    assert_eq!((&d["stoppedBy"], w.asked()), (&json!("plan"), 0));
    let why = d["error"].as_str().unwrap();
    assert!(
        why.starts_with("The AI usage of the Start plan ($5.00 a month) is used up."),
        "{why}"
    );
    assert!(w.may_for("").await.is_some(), "background work as well");
    plan(52, start(Value::Null)).await;
    assert_eq!(w.may().await, None, "a plan without a cap");
    w.h.drop().await;
}
