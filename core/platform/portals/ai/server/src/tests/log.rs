//! The call log: filled from the other portals' events, read with filters, and tidied.

use super::*;
use crate::calls::{self, TEXTS, text_id};
use crate::util::{iso, now_ms};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::{Envelope, OUTBOX};

/// The Integrations portal says that a portal's AI call is done.
pub fn delivery(id: &str, more: Value) -> Envelope {
    let mut values = json!({ "channel": "ai", "status": "completed", "feature": "lead.score", "requestedBy": "CRM",
        "person": "asha@acme.com", "provider": "OpenAI", "model": "gpt-4o-mini", "tokensIn": 1000, "tokensOut": 500,
        "durationMs": 640, "sentAt": iso(now_ms() - 1000) });
    let Value::Object(more) = more else { panic!() };
    values.as_object_mut().unwrap().extend(more);
    Envelope::new(
        "integrations.deliveries.created",
        "integrations",
        ORG,
        "asha@acme.com",
        1,
        json!({ "id": id, "title": "AI", "values": values, "changed": [], "source": format!("crm.ai-requests:{id}") }),
    )
}

#[tokio::test]
async fn logs_every_ai_call_of_the_portals_and_learns_their_features() {
    let w = world().await;
    let first = delivery("r1", json!({}));
    w.h.send(first.clone()).await;
    // Told twice, logged once.
    w.h.send(first).await;
    w.h.send(delivery(
        "r2",
        json!({ "status": "failed", "error": "Rate limited", "person": "", "model": "mystery-1" }),
    ))
    .await;
    // Other deliveries are no AI calls.
    w.h.send(delivery("r3", json!({ "channel": "email" })))
        .await;

    let (s, log) = w.get(&w.admin, "/calls").await;
    assert_eq!(s, StatusCode::OK, "{log}");
    assert_eq!(log["total"], 2, "{log}");
    let call = &log["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["status"] == "success")
        .unwrap()
        .clone();
    assert_eq!(
        (
            &call["app"],
            &call["channel"],
            &call["featureName"],
            &call["provider"],
            &call["costUsd"]
        ),
        (
            &json!("crm"),
            &json!("portal"),
            &json!("Lead score"),
            &json!("openai"),
            &json!(0.00045)
        )
    );
    let (_, features) = w.get(&w.admin, "/features/dashboard").await;
    let f = &features["features"][0];
    assert_eq!(
        (&f["key"], &f["area"], &f["calls"], &f["enabled"]),
        (
            &json!("crm.lead.score"),
            &json!("sales"),
            &json!(2),
            &json!(true)
        )
    );

    for (filter, found) in [
        ("status=failed", 1),
        ("person=ASHA@acme.com", 1),
        ("app=crm", 2),
        ("app=hr", 0),
        ("channel=system", 1),
        ("q=rate%20lim", 1),
        ("q=.*", 0),
        ("model=mystery-1", 1),
        ("pageSize=1&page=5", 2),
    ] {
        let (_, got) = w.get(&w.admin, &format!("/calls?{filter}")).await;
        assert_eq!(got["total"], found, "{filter}: {got}");
    }
    let (_, dear) = w.get(&w.admin, "/calls?sort=cost&dir=desc").await;
    assert_eq!(dear["items"][0]["status"], "success");
    assert_eq!(w.get(&w.asha, "/calls").await.0, StatusCode::FORBIDDEN);
    let id = call["id"].as_str().unwrap();
    assert_eq!(
        w.get(&w.asha, &format!("/calls/{id}")).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.get(&w.admin, "/calls/nope").await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_call_that_was_stopped_is_skipped_and_the_rules_are_said_again() {
    let w = world_with_events().await;
    let stopped = json!({ "status": "failed", "stoppedBy": "limit", "error": "Your AI usage limit of $5.00 is used up." });
    w.h.send(delivery("r1", stopped)).await;
    let (_, log) = w.get(&w.admin, "/calls").await;
    let call = &log["items"][0];
    assert_eq!(
        (&call["status"], &call["costUsd"]),
        (&json!("skipped"), &json!(0.0)),
        "{log}"
    );

    let outbox = w.h.records.db.collection::<Document>(OUTBOX);
    outbox.delete_many(doc! {}).await.unwrap();
    let start = |who: &str| Envelope::new("platform.snapshot.requested", who, "", "", 0, json!({}));
    w.h.send(start("crm")).await;
    let said = doc! { "routingKey": "ai.rules.snapshot" };
    assert_eq!(outbox.count_documents(said.clone()).await.unwrap(), 0);
    w.h.send(start("integrations")).await;
    let row = outbox.find_one(said).await.unwrap().unwrap();
    let ev: Envelope = serde_json::from_str(row.get_str("body").unwrap()).unwrap();
    assert_eq!((ev.org_id.as_str(), &ev.data["org"]), ("", &json!(ORG)));
    let rules = ev.data["rules"].as_array().unwrap();
    assert!(
        rules
            .iter()
            .any(|r| r["module"] == "features" && r["values"]["key"] == "crm.lead.score"),
        "{rules:?}"
    );
    // As moments: the text leaves out zeros at the end of a second.
    let moment = |t: &str| DateTime::parse_rfc3339_str(t).unwrap();
    assert!(moment(ev.data["at"].as_str().unwrap()) <= moment(&ev.occurred_at));
}

fn asked(id: &str) -> Envelope {
    Envelope::new(
        "crm.ai-requests.created",
        "crm",
        ORG,
        "asha@acme.com",
        0,
        json!({ "id": id, "title": "lead.score", "changed": [], "source": null,
            "values": { "system": "You score leads", "prompt": "Score Ravi", "feature": "lead.score" } }),
    )
}

fn answered(id: &str) -> Envelope {
    Envelope::new(
        "integrations.ai-answers.created",
        "integrations",
        ORG,
        "integrations@events",
        1,
        json!({ "id": format!("a-{id}"), "title": "AI", "changed": [], "source": format!("crm.ai-requests:{id}"),
            "values": { "channel": "ai", "status": "completed", "answer": "82 of 100" } }),
    )
}

#[tokio::test]
async fn keeps_prompts_and_answers_only_when_the_organization_says_so() {
    let w = world().await;
    let hear = async |id: &str| {
        w.h.send(asked(id)).await;
        w.h.send(delivery(id, json!({}))).await;
        w.h.send(answered(id)).await;
    };
    hear("quiet").await;
    let settings =
        w.h.records
            .all(ORG, "limit-settings", &Map::new())
            .await
            .unwrap()
            .remove(0);
    let mut values = settings.values.clone();
    values.insert("keepTexts".into(), json!(true));
    w.h.records
        .update(
            ORG,
            "limit-settings",
            &settings.id,
            &values,
            settings.version,
            &Actor::person("olu@acme.com"),
        )
        .await
        .unwrap();
    hear("kept").await;

    let detail = async |id: &str| {
        let source = format!("crm.ai-requests:{id}");
        let rec =
            w.h.records
                .find_by_source(ORG, "usage", &source)
                .await
                .unwrap()
                .unwrap();
        w.get(&w.admin, &format!("/calls/{}", rec.id)).await.1
    };
    let quiet = detail("quiet").await;
    assert_eq!(
        (&quiet["request"], &quiet["answer"]),
        (&Value::Null, &Value::Null)
    );
    let kept = detail("kept").await;
    assert_eq!(
        (
            &kept["system"],
            &kept["request"],
            &kept["answer"],
            &kept["reported"]
        ),
        (
            &json!("You score leads"),
            &json!("Score Ravi"),
            &json!("82 of 100"),
            &json!(false)
        )
    );
    let texts = w.h.records.db.collection::<Document>(TEXTS);
    let row = texts
        .find_one(doc! { "_id": text_id(ORG, "crm.ai-requests:kept") })
        .await
        .unwrap()
        .unwrap();
    assert!(row.get_datetime("expireAt").is_ok());
}

#[tokio::test]
async fn a_portals_call_that_uses_up_an_allowance_tells_the_person_once() {
    let w = world().await;
    // 1M in and 1.5M out on gpt-4o-mini: $1.05, over Asha's $1.
    for id in ["b1", "b2"] {
        w.h.send(delivery(
            id,
            json!({ "tokensIn": 1_000_000, "tokensOut": 1_500_000 }),
        ))
        .await;
    }
    let alerts =
        w.h.records
            .all(ORG, "limit-alerts", &Map::new())
            .await
            .unwrap();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert_eq!(alerts[0].values["recipient"], "asha@acme.com");
    assert_eq!(alerts[0].values["about"], "used-up");
}

#[tokio::test]
async fn shows_what_people_do_with_their_own_ai_apps() {
    let w = world().await;
    let used = |actor: &str, tool: &str, ok: bool, operator: bool| {
        Envelope::new(
            "crm.mcp-calls.created",
            "crm",
            ORG,
            actor,
            0,
            json!({ "id": tool, "title": tool, "changed": [], "source": null, "values": { "tool": tool,
                "kind": if tool == "get_lead" { "read" } else { "write" }, "ok": ok, "ms": 20, "client": "Claude", "operator": operator } }),
        )
    };
    w.h.send(used("Asha@acme.com", "get_lead", true, false))
        .await;
    w.h.send(used("asha@acme.com", "update_lead", false, false))
        .await;
    w.h.send(used("mcp@crm", "get_lead", true, true)).await;
    let (s, got) = w.get(&w.admin, "/limits/subscriptions?days=7").await;
    assert_eq!(s, StatusCode::OK, "{got}");
    let t = &got["tools"];
    assert_eq!(
        (&t["calls"], &t["failedCalls"], &t["writes"], &t["people"]),
        (&json!(2), &json!(1), &json!(1), &json!(1))
    );
    assert_eq!(t["byClient"][0]["key"], "Claude");
    assert_eq!(t["byTool"].as_array().unwrap().len(), 2);
    assert_eq!(t["daily"].as_array().unwrap().last().unwrap()["calls"], 2);
    assert_eq!(
        w.get(&w.asha, "/limits/subscriptions").await.0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn deletes_calls_after_the_days_the_organization_keeps_them() {
    let w = world().await;
    let old = iso(now_ms() - 200 * 24 * 3_600_000);
    w.h.send(delivery("old", json!({ "sentAt": old }))).await;
    w.h.send(delivery("new", json!({}))).await;
    calls::tidy(w.h.records.clone()).await.unwrap();
    let left = w.h.records.all(ORG, "usage", &Map::new()).await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].source.as_deref(), Some("crm.ai-requests:new"));
    assert_eq!(calls::keep_days(&w.h.records, ORG).await.unwrap(), 180);
}

#[tokio::test]
async fn the_dashboards_rank_channels_portals_and_providers() {
    let w = world().await;
    w.h.send(delivery("o1", json!({}))).await;
    let (_, over) = w.get(&w.admin, "/overview").await;
    for (list, key) in [
        ("byChannel", "portal"),
        ("byApp", "crm"),
        ("byProvider", "openai"),
    ] {
        assert_eq!(over[list][0]["key"], key, "{list}");
    }
    assert_eq!(over["latest"][0]["model"], "gpt-4o-mini");
    let (_, spend) = w.get(&w.admin, "/models?days=7").await;
    assert_eq!(spend["allTime"]["calls"], 1);
    assert_eq!(spend["daily"].as_array().unwrap().len(), 8);
}

#[tokio::test]
async fn one_organization_never_sees_the_calls_of_another() {
    let w = world().await;
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event("other", "eve@other.com", "owner", &["ai"], 1))
        .await;
    w.h.send(delivery("x1", json!({}))).await;
    let eve = sso("eve@other.com", false);
    let (s, log) =
        w.h.call(Method::GET, "/api/o/other/calls", None, Some(&eve))
            .await;
    assert_eq!((s, &log["total"]), (StatusCode::OK, &json!(0)));
    let (_, mine) = w.get(&w.admin, "/calls").await;
    let id = mine["items"][0]["id"].as_str().unwrap();
    let (s, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/other/calls/{id}"),
            None,
            Some(&eve),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(w.get(&eve, "/calls").await.0, StatusCode::FORBIDDEN);
}
