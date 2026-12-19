//! The dashboard, end to end against MongoDB: its numbers, the filters behind them and whose records they count.

use crate::rules::{day_at, iso, now_ms};
use crate::tests::{ORG, World, world_with};
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, doc};
use portal_engine::calendar::add_days;
use portal_engine::records::Actor;
use serde_json::{Value, json};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

impl World {
    /// A record that was made `days` ago.
    async fn old(&self, org: &str, module: &str, days: i64, values: Value) {
        let records = &self.h.records;
        let made = records
            .create(
                org,
                module,
                values.as_object().unwrap(),
                None,
                &Actor::person("a@b.com"),
            )
            .await
            .unwrap_or_else(|e| panic!("{module}: {} {:?}", e.message, e.extra));
        let at = DateTime::from_millis(now_ms() - days * DAY);
        records
            .coll(module)
            .update_one(
                doc! { "_id": &made.id },
                doc! { "$set": { "createdAt": at } },
            )
            .await
            .unwrap();
    }
}

fn number(report: &Value, list: &str, id: &str) -> Value {
    let all = report[list].as_array().unwrap();
    all.iter().find(|t| t["id"] == id).unwrap().clone()
}

#[tokio::test]
async fn the_dashboard_counts_what_its_lists_show() {
    let w = world_with(false).await;
    w.settings(json!({ "utcOffsetMinutes": 0 })).await;
    let ago = |days: i64, hours: i64| iso(now_ms() - days * DAY + hours * HOUR);
    let solved = json!({
        "subject": "Solved", "customer": "Asha", "status": "resolved", "priority": "high", "category": "billing", "channel": "email",
        "assignee": "agent@acme.com", "rating": 5, "firstResponseDue": ago(3, 4), "firstResponseAt": ago(3, 2), "resolvedAt": ago(3, 10),
    });
    w.old(ORG, "tickets", 3, solved.clone()).await;
    let late = json!({
        "subject": "Late", "customer": "Ben", "status": "open", "priority": "urgent", "category": "billing", "channel": "chat", "rating": 2,
        "dueBy": add_days(&day_at(now_ms(), 0), -1), "firstResponseDue": ago(2, 1), "firstResponseAt": ago(2, 4),
    });
    w.old(ORG, "tickets", 2, late).await;
    // Before the week asked for, and in another organization: counted only as the week before, and not at all.
    w.old(
        ORG,
        "tickets",
        9,
        json!({ "subject": "Old", "customer": "Cy", "status": "closed", "resolvedAt": ago(9, 1) }),
    )
    .await;
    w.old("other", "tickets", 3, solved).await;
    w.old(
        ORG,
        "callbacks",
        1,
        json!({ "name": "Dia", "phone": "+919876543210", "status": "pending" }),
    )
    .await;

    let today = day_at(now_ms(), 0);
    let from = add_days(&today, -6);
    let (s, r) = w.get(&format!("/dashboard?from={from}&to={today}")).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    for (list, id, value) in [
        ("now", "open", 1),
        ("now", "urgent", 1),
        ("now", "overdue", 1),
        ("now", "callbacks", 1),
        ("now", "alerts", 0),
        ("period", "opened", 2),
        ("period", "resolved", 1),
        ("period", "called", 0),
    ] {
        assert_eq!(number(&r, list, id)["value"], value, "{id} {r}");
    }
    assert_eq!(number(&r, "period", "opened")["before"], 1);
    let resolved = number(&r, "period", "resolved");
    assert_eq!(resolved["section"], "tickets");
    assert_eq!(
        resolved["filters"],
        json!({ "status": "resolved,closed", "resolvedAt": format!("{from}..{today}") })
    );
    assert_eq!(number(&r, "period", "chatted")["section"], Value::Null);

    let q = &r["quality"];
    assert_eq!(q["onTime"], 50.0, "{q}");
    assert_eq!(q["satisfied"], 50.0);
    assert_eq!(q["firstReplyMinutes"], 180.0);
    assert_eq!(q["solvingMinutes"], 600.0);
    assert_eq!(
        q["parts"]["category"],
        json!([{ "key": "billing", "count": 2 }])
    );
    assert_eq!(r["before"]["solvingMinutes"], 60.0);
    assert_eq!(r["daily"].as_array().unwrap().len(), 7);
    let opened: u64 = r["daily"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["opened"].as_u64().unwrap())
        .sum();
    assert_eq!(opened, 2);
    assert_eq!(r["agents"].as_array().unwrap().len(), 1);
    assert_eq!(r["agents"][0]["agent"], "agent@acme.com");
    assert_eq!(r["agents"][0]["rating"], 5.0);

    let (s, _) = w.get("/dashboard?from=2026-02-01&to=2026-01-01").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = w.get("/dashboard?from=2020-01-01&to=2026-01-01").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, r) = w.get("/dashboard").await;
    assert_eq!((s, &r["days"]), (StatusCode::OK, &json!(30)));
    w.closed_to_others(Method::GET, "/dashboard", None).await;

    let mut mcp = w.h.mcp_as(ORG, "owner@acme.com", false).await;
    let told = mcp
        .call("support_dashboard", json!({ "from": from, "to": today }))
        .await
        .unwrap();
    assert_eq!(number(&told, "now", "open")["value"], 1);
    w.h.drop().await;
}
