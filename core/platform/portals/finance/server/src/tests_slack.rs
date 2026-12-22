//! Choosing the Slack channel of an alert: the workspace's channels come from Integrations (played by `slack::serve`),
//! and a rule is saved only with a destination that suits its channel.

use crate::tests::{ORG, World, world_of};
use axum::http::{Method, StatusCode};
use portal_engine::asks::serve;
use serde_json::{Value, json};

fn workspace() -> Value {
    json!({ "team": "Acme", "channels": [
        { "id": "C01BUILDS", "name": "builds", "private": false, "member": true },
        { "id": "C02ALERTS", "name": "alerts", "private": true, "member": false } ] })
}

fn slack(asked: &Value) -> Result<Value, String> {
    match asked["kind"].as_str().unwrap_or_default() {
        "slack.channels" => Ok(workspace()),
        other => Err(format!("not asked: {other}")),
    }
}

async fn channels(
    w: &World,
    who: &str,
    brain: impl Fn(&Value) -> Result<Value, String>,
) -> (StatusCode, Value, Vec<Value>) {
    let ((s, v), asked) = serve(
        &crate::slack::LINE,
        &w.h,
        ORG,
        w.call(who, Method::GET, "/finance/slack/channels", None),
        brain,
    )
    .await;
    (s, v, asked)
}

#[tokio::test]
async fn an_admin_reads_the_channels_of_the_workspace() {
    let w = world_of(true).await;
    // Only owners and admins may read the workspace.
    let (s, _, asked) = channels(&w, &w.dev, slack).await;
    assert_eq!((s, asked.len()), (StatusCode::FORBIDDEN, 0));
    let (s, v, asked) = channels(&w, &w.priya, slack).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (v["team"].as_str(), v["channels"][1]["name"].as_str()),
        (Some("Acme"), Some("alerts"))
    );
    assert_eq!(
        (asked[0]["kind"].as_str(), asked[0]["connection"].as_str()),
        (Some("slack.channels"), Some(""))
    );
    // What Integrations or Slack says is passed on.
    let (s, v, _) = channels(&w, &w.priya, |_| Err("Slack is not connected.".into())).await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("Slack is not connected.")),
        "{v}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn nothing_is_asked_without_events() {
    let w = world_of(false).await;
    let (s, v) = w
        .call(&w.priya, Method::GET, "/finance/slack/channels", None)
        .await;
    assert_eq!(s, StatusCode::BAD_GATEWAY, "{v}");
    assert!(v["error"].as_str().unwrap().contains("without events"));
    w.h.drop().await;
}

#[tokio::test]
async fn an_answer_for_someone_else_changes_nothing() {
    let w = world_of(true).await;
    for source in [
        "tech.connection-requests:x1",
        "finance.connection-requests:x1",
        "finance",
    ] {
        let data = json!({ "id": "e1", "title": "Answer", "values": { "status": "completed", "data": {} }, "changed": [], "source": source });
        let ev = portal_engine::events::Envelope::new(
            portal_engine::asks::HEARD,
            "integrations",
            ORG,
            "i@events",
            1,
            data,
        );
        crate::slack::LINE.heard(&w.h.records, &ev).await.unwrap();
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_rule_must_go_where_its_channel_can_reach() {
    let w = world_of(false).await;
    let rule = |channel: &str, to: &str| json!({ "values": { "name": "R", "event": "refund-stuck", "channel": channel, "destination": to, "enabled": true } });
    for (channel, to) in [
        ("email", "nobody"),
        ("email", ""),
        ("slack", ""),
        ("slack", "two words"),
        ("whatsapp", "12"),
        ("whatsapp", "abc12345"),
    ] {
        let (s, v) = w
            .call(
                &w.priya,
                Method::POST,
                "/m/alert-rules",
                Some(rule(channel, to)),
            )
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{channel} {to}: {v}");
        assert!(
            v["fields"]["destination"].is_string(),
            "{channel} {to}: {v}"
        );
    }
    let mut ids = Vec::new();
    for (channel, to) in [
        ("email", "cfo@acme.com"),
        ("slack", "C02ALERTS"),
        ("slack", "#finance"),
        ("whatsapp", "+919876543210"),
    ] {
        let (s, v) = w
            .call(
                &w.priya,
                Method::POST,
                "/m/alert-rules",
                Some(rule(channel, to)),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{channel} {to}: {v}");
        ids.push((v["id"].as_str().unwrap().to_owned(), v["version"].clone()));
    }
    // A change is checked too, and a rule can always be deleted.
    let (id, version) = &ids[0];
    let mut bad = rule("email", "not an address");
    bad["version"] = version.clone();
    let (s, _) = w
        .call(
            &w.priya,
            Method::PUT,
            &format!("/m/alert-rules/{id}"),
            Some(bad),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, v) = w
        .call(
            &w.priya,
            Method::DELETE,
            &format!("/m/alert-rules/{id}?version={version}"),
            None,
        )
        .await;
    assert!(s.is_success(), "{v}");
    w.h.drop().await;
}

#[tokio::test]
async fn an_assistant_lists_the_channels_too() {
    let w = world_of(true).await;
    let mut mcp = w.h.mcp_as(ORG, "priya@acme.com", true).await;
    let asked = json!({ "org": ORG });
    let (found, seen) = serve(
        &crate::slack::LINE,
        &w.h,
        ORG,
        mcp.call("list_slack_channels", asked),
        slack,
    )
    .await;
    assert_eq!(found.unwrap()["channels"][0]["id"], "C01BUILDS");
    assert_eq!(seen.len(), 1);
    w.h.drop().await;
}

#[test]
fn destinations_are_told_apart_by_channel() {
    use crate::slack::destination_problem as bad;
    assert!(bad("email", "a@b.co").is_none() && bad("email", "a b@c.co").is_some());
    assert!(bad("slack", " C01 ").is_none() && bad("slack", " ").is_some());
    assert!(bad("whatsapp", "+919876543210").is_none() && bad("whatsapp", "9876").is_some());
    assert!(bad("sms", "anything").is_none());
}
