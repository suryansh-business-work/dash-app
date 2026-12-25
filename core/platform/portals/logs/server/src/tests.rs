//! The Logs API end to end against MongoDB (`TEST_MONGODB_URI`): importing a logs file once and again, who may import,
//! and the Monitoring figures from records, reactions and the event stream.

use crate::Logs;
use crate::figures::today;
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use portal_engine::extension::Extension;
use portal_engine::records::Actor;
use portal_engine::testing::{Harness, member_event, org_event, sso};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const DEFINITION: &str = include_str!("../../portal.json");
pub const ORG: &str = "acme";

pub struct World {
    pub h: Harness,
    pub owner: String,
    pub member: String,
}

impl World {
    pub async fn call(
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

    pub async fn seed(&self, module: &str, values: Value) {
        let values: Map<String, Value> = values.as_object().unwrap().clone();
        self.h
            .records
            .create(ORG, module, &values, None, &Actor::person("olga@acme.com"))
            .await
            .unwrap();
    }
}

pub async fn world() -> World {
    let h = Harness::with_ext(DEFINITION, true, false, Some(Arc::new(Logs))).await;
    h.send(org_event(ORG, 1, "Acme")).await;
    h.send(member_event(ORG, "olga@acme.com", "owner", &["logs"], 1))
        .await;
    h.send(member_event(ORG, "max@acme.com", "member", &["logs"], 1))
        .await;
    World {
        h,
        owner: sso("olga@acme.com", false),
        member: sso("max@acme.com", false),
    }
}

fn file() -> Value {
    json!({ "dashapp_logs_export": 1, "level": "error", "logs": [
        { "logId": "L-1", "app": "web", "level": "error", "page": "/checkout", "component": "Pay", "errorName": "TypeError", "message": "x is undefined" },
        { "logId": "L-2", "app": "web", "level": "warn", "page": "/home", "component": "Hero" }
    ]})
}

#[tokio::test]
async fn a_logs_file_imports_once() {
    let w = world().await;
    let (s, first) = w
        .call(&w.owner, Method::POST, "/telemetry/import", Some(file()))
        .await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert_eq!(first, json!({ "created": 2, "skipped": 0 }));
    let (_, again) = w
        .call(&w.owner, Method::POST, "/telemetry/import", Some(file()))
        .await;
    assert_eq!(again, json!({ "created": 0, "skipped": 2 }));
    let (_, page) = w
        .call(&w.owner, Method::GET, "/m/telemetry?f.level=error", None)
        .await;
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["values"]["summary"], "/checkout / Pay");
    w.h.drop().await;
}

#[tokio::test]
async fn a_bad_file_imports_nothing_and_members_cannot_import() {
    let w = world().await;
    let mut bad = file();
    bad["logs"][1]["component"] = json!("");
    let (s, body) = w
        .call(&w.owner, Method::POST, "/telemetry/import", Some(bad))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["error"],
        "One of the logs is missing its app, level, page or component, so nothing was imported."
    );
    let (s, _) = w
        .call(&w.member, Method::POST, "/telemetry/import", Some(file()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, page) = w.call(&w.owner, Method::GET, "/m/telemetry", None).await;
    assert_eq!(page["total"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn monitoring_counts_logs_messages_payments_blocks_events_and_alerts() {
    let w = world().await;
    let now = format!("{}T08:00:00Z", today());
    w.seed("telemetry", json!({ "summary": "Pay failed", "level": "error", "environment": "production", "errorName": "TypeError", "page": "/checkout", "occurredAt": now })).await;
    w.seed(
        "telemetry",
        json!({ "summary": "Slow", "level": "warn", "environment": "staging" }),
    )
    .await;
    w.seed("message-logs", json!({ "summary": "Welcome", "channel": "email", "status": "delivered", "recipient": "a@b.co" })).await;
    w.seed("message-logs", json!({ "summary": "Code", "channel": "otp", "status": "failed", "recipient": "+91 98765 43210" })).await;
    w.seed(
        "payment-logs",
        json!({ "summary": "Order 1", "status": "captured", "amount": 1200.5 }),
    )
    .await;
    w.seed(
        "payment-logs",
        json!({ "summary": "Order 2", "status": "failed", "amount": 99 }),
    )
    .await;
    w.seed(
        "blocked-requests",
        json!({ "summary": "Too many sign-ins", "mode": "enforce", "rule": "login" }),
    )
    .await;
    w.seed("alert-rules", json!({ "name": "Deals", "pattern": "crm.deals.*", "severity": "info", "channel": "email", "enabled": true })).await;
    // Every event of every portal lands in the audit stream.
    w.h.send(Envelope::new(
        "crm.deals.created",
        "crm",
        ORG,
        "asha@acme.com",
        0,
        json!({ "id": "d1", "title": "Big deal", "values": {} }),
    ))
    .await;

    let (s, m) = w
        .call(&w.member, Method::GET, "/monitoring?days=7", None)
        .await;
    assert_eq!(s, StatusCode::OK, "{m}");
    assert_eq!(m["telemetry"]["total"], 2);
    assert_eq!(m["telemetry"]["byLevel"]["error"], 1);
    assert_eq!(m["telemetry"]["productionErrors"], 1);
    assert_eq!(m["telemetry"]["topErrors"][0]["errorName"], "TypeError");
    assert_eq!(m["telemetry"]["perDay"].as_array().unwrap().len(), 7);
    let email = m["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["channel"] == "email")
        .unwrap()
        .clone();
    assert_eq!(email["rate"], 1.0);
    assert_eq!(m["payments"]["captured"], 1);
    assert_eq!(m["payments"]["successRate"], 0.5);
    assert_eq!(m["blocked"]["enforced"], 1);
    assert!(m["events"]["total"].as_u64().unwrap() >= 1);
    let deals = m["alerts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "Deals")
        .unwrap()
        .clone();
    assert!(deals["matched"].as_u64().unwrap() >= 1, "{deals}");

    let (s, _) =
        w.h.call(Method::GET, &format!("/api/o/{ORG}/monitoring"), None, None)
            .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    w.h.drop().await;
}

#[tokio::test]
async fn deliveries_from_integrations_fill_the_message_log() {
    let w = world().await;
    let values = json!({ "summary": "Order shipped", "channel": "whatsapp", "recipient": "+91 98765 43210", "status": "sent", "provider": "AiSensy", "requestedBy": "marketing" });
    let data = |values: &Value, changed: &[&str]| json!({ "id": "dl1", "title": "Order shipped", "values": values, "changed": changed, "source": null });
    w.h.send(Envelope::new(
        "integrations.deliveries.created",
        "integrations",
        ORG,
        "bot@acme.com",
        0,
        data(&values, &["status"]),
    ))
    .await;
    let mut later = values.clone();
    later["status"] = json!("read");
    w.h.send(Envelope::new(
        "integrations.deliveries.updated",
        "integrations",
        ORG,
        "bot@acme.com",
        0,
        data(&later, &["status"]),
    ))
    .await;
    let (_, page) = w.call(&w.owner, Method::GET, "/m/message-logs", None).await;
    assert_eq!(page["total"], 1, "the update changes the same log: {page}");
    assert_eq!(page["items"][0]["values"]["status"], "read");
    assert_eq!(page["items"][0]["values"]["provider"], "AiSensy");
    assert_eq!(
        page["items"][0]["values"]["cost"],
        Value::Null,
        "no price set"
    );
    w.h.drop().await;
}

/// The price of the day is written on a message when it goes out, and stays.
#[tokio::test]
async fn a_message_log_says_what_the_message_cost() {
    let w = world().await;
    let (_, mut s) = w.call(&w.owner, Method::GET, "/log-settings", None).await;
    let price = async |s: &mut Value, amount: f64| {
        s["messagePrices"] = json!([{ "channel": "whatsapp", "countryCode": "", "price": 2 },
            { "channel": "whatsapp", "countryCode": "44", "price": amount }]);
        let (code, b) = w
            .call(&w.owner, Method::PUT, "/log-settings", Some(s.clone()))
            .await;
        assert_eq!(code, StatusCode::OK, "{b}");
    };
    price(&mut s, 0.0345).await;
    let tell = async |org: &str, id: &str, change: &str, status: &str| {
        let kind = format!("integrations.deliveries.{change}");
        let data = json!({ "id": id, "title": id, "changed": ["status"], "source": null, "values": { "summary": id,
            "channel": "whatsapp", "recipient": "+44 20 7946 0000", "status": status } });
        w.h.send(Envelope::new(&kind, "integrations", org, "", 0, data))
            .await;
    };
    tell(ORG, "a", "created", "sent").await;
    tell(ORG, "b", "created", "failed").await;
    price(&mut s, 5.0).await;
    tell(ORG, "a", "updated", "read").await;
    tell(ORG, "c", "created", "sent").await;
    let costs = async || {
        let (_, page) = w.call(&w.owner, Method::GET, "/m/message-logs", None).await;
        let rows = page["items"].as_array().unwrap();
        let of = |id: &str| {
            rows.iter().find(|r| r["values"]["summary"] == id).unwrap()["values"]["cost"].clone()
        };
        [of("a"), of("b"), of("c")]
    };
    assert_eq!(costs().await, [json!(0.0345), Value::Null, json!(5)]);
    // WhatsApp charges only what arrives.
    tell(ORG, "c", "updated", "failed").await;
    assert_eq!(costs().await[2], 0);
    let (_, m) = w.call(&w.owner, Method::GET, "/monitoring", None).await;
    let whatsapp = m["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["channel"] == "whatsapp")
        .unwrap();
    assert_eq!(whatsapp["cost"], 0.0345);
    // Another organization's prices are not these.
    w.h.send(org_event("beta", 1, "Beta")).await;
    tell("beta", "z", "created", "sent").await;
    let rows = w.h.records.all("beta", "message-logs", &Map::new()).await;
    let rows = rows.unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].values.get("cost").is_none_or(Value::is_null));
    w.h.drop().await;
}

/// WhatsApp bills by the kind of message: Integrations says it, at the latest with the delivery report.
#[tokio::test]
async fn a_whatsapp_message_costs_what_its_kind_costs() {
    let w = world().await;
    let (_, mut s) = w.call(&w.owner, Method::GET, "/log-settings", None).await;
    s["messagePrices"] = json!([{ "channel": "whatsapp", "price": 1 }, { "channel": "whatsapp", "category": "marketing", "price": 4 }]);
    let put = async |s: &Value| {
        w.call(&w.owner, Method::PUT, "/log-settings", Some(s.clone()))
            .await
    };
    assert_eq!(put(&s).await.0, StatusCode::OK);
    let mut wrong = s.clone();
    wrong["messagePrices"][1]["channel"] = json!("sms");
    let (code, b) = put(&wrong).await;
    assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(b["fields"]["messagePrices.1.category"].is_string(), "{b}");
    let tell = async |id: &str, change: &str, status: &str, category: Value| {
        let kind = format!("integrations.deliveries.{change}");
        let data = json!({ "id": id, "title": id, "changed": ["status"], "source": null, "values": { "summary": id,
            "channel": "whatsapp", "recipient": "+1 212 555 0100", "status": status, "category": category } });
        w.h.send(Envelope::new(&kind, "integrations", ORG, "", 0, data))
            .await;
    };
    tell("a", "created", "sent", json!("marketing")).await;
    tell("b", "created", "sent", Value::Null).await;
    let seen = async |id: &str| {
        let filter = json!({ "filters": [{ "field": "summary", "op": "eq", "value": id }] });
        let page = w.find("message-logs", filter).await;
        let v = &page["items"][0]["values"];
        (v["category"].clone(), v["cost"].clone())
    };
    assert_eq!(seen("a").await, (json!("marketing"), json!(4)));
    assert_eq!(seen("b").await, (Value::Null, json!(1)));
    // The report names the kind: the price is found again, with the prices of that moment, and then it stays.
    tell("b", "updated", "delivered", json!("marketing")).await;
    assert_eq!(seen("b").await, (json!("marketing"), json!(4)));
    s["messagePrices"][1]["price"] = json!(9);
    assert_eq!(put(&s).await.0, StatusCode::OK);
    tell("b", "updated", "read", json!("marketing")).await;
    assert_eq!(seen("b").await.1, json!(4));
    w.h.drop().await;
}

#[tokio::test]
async fn the_event_log_never_keeps_a_full_account_number() {
    let w = world().await;
    let coll =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>(portal_engine::events::AUDIT);
    // Kept in full by an earlier version, then one that arrives now.
    coll.insert_one(mongodb::bson::doc! { "_id": "old", "orgId": ORG, "data": { "values": { "accountNumber": "999988887777" } } })
        .await
        .unwrap();
    Logs.init(&w.h.records).await.unwrap();
    let ev = Envelope::new(
        "finance.transfers.created",
        "finance",
        ORG,
        "priya@acme.com",
        0,
        json!({ "id": "t1", "title": "Ravi", "values": { "accountNumber": "123456789012" } }),
    );
    let id = ev.id.clone();
    w.h.send(ev).await;
    for (id, tail) in [("old".to_owned(), "•••• 7777"), (id, "•••• 9012")] {
        let row = coll
            .find_one(mongodb::bson::doc! { "_id": &id })
            .await
            .unwrap()
            .unwrap();
        let values = row
            .get_document("data")
            .and_then(|d| d.get_document("values"))
            .unwrap();
        assert_eq!(values.get_str("accountNumber").unwrap(), tail);
    }
    w.h.drop().await;
}

#[tokio::test]
async fn an_ai_app_imports_a_logs_file() {
    let w = world().await;
    let mut mcp = w.h.mcp().await;
    let ask = json!({ "org": ORG, "reason": "From the old server", "file": file() });
    let first = mcp.call("import_logs", ask.clone()).await.unwrap();
    assert_eq!(first, json!({ "created": 2, "skipped": 0 }));
    assert!(
        mcp.call(
            "import_logs",
            json!({ "org": ORG, "reason": "Bad", "file": {} })
        )
        .await
        .is_err()
    );
    w.h.drop().await;
}
