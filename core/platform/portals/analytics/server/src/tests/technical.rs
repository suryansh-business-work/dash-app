//! The platform team's dashboards: filled by what Tech and every portal tell, and closed to every organization.

use super::control::root;
use super::*;

const AREAS: [&str; 6] = [
    "server",
    "database",
    "answers",
    "background",
    "keys",
    "stress",
];
const PLATFORM: &str = "platform";

fn from(source: &str, kind: &str, org: &str, data: Value) -> Envelope {
    Envelope::new(&format!("{source}.{kind}"), source, org, PLATFORM, 0, data)
}

/// A reading of Tech, some minutes ago.
fn reading(what: &str, org: &str, minutes: i64, v: Value, parts: Value) -> Envelope {
    let rows = json!([{ "at": ago(minutes), "v": v, "parts": parts }]);
    let data = json!({ "what": what, "rows": rows });
    from("tech", "readings.snapshot", org, data)
}

impl World {
    async fn technical(&self, area: &str) -> Value {
        let path = format!("/analytics/board/{area}?days=7");
        let (s, v) = self.call(&root(), Method::GET, &path, None).await;
        assert_eq!(s, StatusCode::OK, "{area}: {v}");
        v
    }
}

fn figure(v: &Value, key: &str) -> Value {
    let tiles = v["board"]["tiles"].as_array().unwrap();
    let tile = tiles.iter().find(|t| t["key"] == key);
    tile.unwrap_or_else(|| panic!("no {key}"))["value"].clone()
}

#[tokio::test]
async fn only_the_platform_team_opens_them() {
    let w = world().await;
    for area in AREAS {
        for who in [&w.owner, &w.member] {
            for path in ["board", "export"] {
                let path = format!("/analytics/{path}/{area}");
                let (s, v) = w.call(who, Method::GET, &path, None).await;
                assert_eq!(s, StatusCode::FORBIDDEN, "{path}: {v}");
            }
        }
        let mut owner = w.h.mcp_as(ORG, "olga@acme.com", true).await;
        let asked = json!({ "dashboard": area });
        let refused = owner.call("get_platform_dashboard", asked).await;
        assert!(refused.unwrap_err().contains("platform team"));
        // Nothing an organization can keep or ask for knows them.
        let asked = json!({ "org": ORG, "dashboard": area });
        let mut operator = w.h.mcp().await;
        let unknown = operator.call("get_business_dashboard", asked).await;
        assert!(unknown.is_err(), "{area}");
        let rule = json!({ "everyone": true });
        let (s, _) = w.readers(area, rule).await;
        assert!(s.is_client_error(), "{area}: {s}");
        // To the team they are empty, not zero, before anything was told.
        let v = w.technical(area).await;
        assert_eq!(v["since"], Value::Null);
        let tiles = v["board"]["tiles"].as_array().unwrap().iter();
        assert!(tiles.clone().all(|t| t["value"].is_null()), "{v}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn readings_errors_and_calls_fill_them() {
    let w = world().await;
    let cpu = |minutes, n: i64| {
        let v = json!({ "cpu": n, "memory": 50, "disk": 30, "load": 1, "up": 86_400, "x y": 1 });
        reading("server", PLATFORM, minutes, v, json!([]))
    };
    let first = cpu(20, 10);
    w.h.send(first.clone()).await;
    w.h.send(first).await;
    w.h.send(cpu(15, 30)).await;
    // Only Tech takes readings.
    let mut fake = cpu(10, 99);
    fake.source = "crm".into();
    w.h.send(fake).await;
    let size = json!({ "stored": 2_097_152, "indexes": 0, "records": 7, "ms": 3, "answers": 1 });
    let parts = json!([{ "name": "portal_tech", "v": size }]);
    w.h.send(reading("database", PLATFORM, 10, size, parts))
        .await;
    let crm = json!([{ "name": "CRM", "v": { "ms": 120, "up": 1 } }]);
    w.h.send(reading("portals", PLATFORM, 10, json!({}), crm))
        .await;
    let call =
        json!({ "values": { "tool": "list_leads", "ms": 42, "ok": true, "person": "olga" } });
    let call = from("crm", "mcp-calls.created", ORG, call);
    w.h.send(call.clone()).await;
    w.h.send(call).await;
    let errors = json!([
        { "name": "ScheduleError", "component": "crm.reminders", "message": "timed out for olga" },
        { "name": "ServerError", "component": "GET /api/leads", "message": "x" }
    ]);
    let errors = json!({ "values": { "errors": errors } });
    w.h.send(from("crm", "server-errors.created", PLATFORM, errors))
        .await;

    let v = w.technical("server").await;
    assert_eq!(figure(&v, "server-cpu"), 20.0);
    assert!(v["since"].is_string());
    let v = w.technical("database").await;
    assert_eq!(figure(&v, "database-size"), 2.0);
    let v = w.technical("answers").await;
    assert_eq!(figure(&v, "answers-portals"), 120.0);
    assert_eq!(figure(&v, "answers-calls"), 1.0);
    assert_eq!(figure(&v, "answers-errors"), 1.0);
    let v = w.technical("background").await;
    assert_eq!(figure(&v, "background-failed"), 1.0);
    assert_eq!(v["board"]["table"]["rows"][0][0], "CRM: crm.reminders");
    assert!(!v.to_string().contains("olga"));

    let path = "/analytics/export/server?days=7";
    let (s, _) = w.call(&root(), Method::GET, path, None).await;
    assert_eq!(s, StatusCode::OK);
    let mut operator = w.h.mcp().await;
    let asked = json!({ "org": ORG, "dashboard": "server" });
    let v = operator.call("get_platform_dashboard", asked).await;
    assert_eq!(figure(&v.unwrap(), "server-cpu-peak"), 30.0);
    w.h.drop().await;
}

#[tokio::test]
async fn keys_are_the_ones_of_the_organization() {
    let w = world().await;
    w.globex().await;
    let told = |org: &str, missing: i64| {
        let v = json!({ "keys": 5, "set": 5 - missing, "missing": missing });
        let parts = json!([{ "name": format!("{org} / production"), "v": v }]);
        reading("env-keys", org, 10, v, parts)
    };
    w.h.send(told("globex", 4)).await;
    let v = w.technical("keys").await;
    assert_eq!(figure(&v, "keys-missing"), Value::Null);
    w.h.send(told(ORG, 2)).await;
    let v = w.technical("keys").await;
    assert_eq!(figure(&v, "keys-missing"), 2.0);
    assert!(!v.to_string().contains("globex"));
    w.h.drop().await;
}
