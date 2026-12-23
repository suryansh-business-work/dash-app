//! Build and release messages to Slack, DNS managed through the connection and the list of environment keys, end to
//! end. Integrations is played by `asks::serve`: it answers what Tech asks of a connection.

use crate::Tech;
use crate::people_tests::why;
use crate::status_tests::{GET, POST, PUT, REFUSED};
use crate::tests::{ORG, World, world_with};
use axum::http::StatusCode;
use portal_engine::asks::serve;
use portal_engine::events::Envelope;
use portal_engine::testing::member_event;
use portal_engine::testing::org_event;
use serde_json::{Value, json};
use std::sync::Mutex;

const BAD_GATEWAY: StatusCode = StatusCode::BAD_GATEWAY;
const CLOSED: StatusCode = StatusCode::FORBIDDEN;

async fn world() -> World {
    world_with(Tech::default(), true).await
}

fn workspace() -> Value {
    json!({ "team": "Acme", "channels": [
        { "id": "C01BUILDS", "name": "builds", "private": false, "member": true },
        { "id": "C02ALERTS", "name": "alerts", "private": true, "member": true } ] })
}

/// Integrations as far as Slack goes.
fn slack(asked: &Value) -> Result<Value, String> {
    match asked["kind"].as_str().unwrap_or_default() {
        "slack.channels" => Ok(workspace()),
        other => Err(format!("not asked: {other}")),
    }
}

async fn save(w: &World, body: Value) -> (StatusCode, Value, Vec<Value>) {
    let ((s, v), asked) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        w.call(&w.owner, PUT, "/settings/builds", Some(body)),
        slack,
    )
    .await;
    (s, v, asked)
}

fn on(channel: &str, events: Value) -> Value {
    json!({ "enabled": true, "channelId": channel, "events": events })
}

#[tokio::test]
async fn the_channel_is_picked_from_the_workspace() {
    let w = world().await;
    // Only owners and admins see the page, and Integrations says what is wrong when it cannot answer.
    assert_eq!(w.status(&w.dev, GET, "/builds", None).await, CLOSED);
    assert_eq!(
        w.status(&w.dev, GET, "/builds/channels", None).await,
        CLOSED
    );
    let ((s, v), asked) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        w.call(&w.owner, GET, "/builds/channels", None),
        |_| Err("Slack is not connected.".into()),
    )
    .await;
    assert_eq!(
        (s, v["error"].as_str()),
        (BAD_GATEWAY, Some("Slack is not connected.")),
        "{v}"
    );
    assert_eq!(asked[0]["kind"], "slack.channels");
    let ((s, v), _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        w.call(&w.owner, GET, "/builds/channels", None),
        slack,
    )
    .await;
    assert_eq!(
        (s, v["channels"][1]["name"].as_str()),
        (StatusCode::OK, Some("alerts")),
        "{v}"
    );

    // A typed name, a channel of nobody's workspace and a switch without a channel are not saved.
    for (body, field) in [
        (on("general", json!(["build-failed"])), "channelId"),
        (json!({ "enabled": true, "channelId": "" }), "channelId"),
        (on("C01BUILDS", json!([])), "events"),
        (on("C01BUILDS", json!(["coffee"])), "events"),
        (
            on("C01BUILDS", json!(["build-failed"]))
                .as_object()
                .map(|o| {
                    let mut o = o.clone();
                    o.insert("problemChannelId".into(), json!("alerts"));
                    Value::Object(o)
                })
                .unwrap(),
            "problemChannelId",
        ),
    ] {
        let (s, v, asked) = save(&w, body).await;
        assert_eq!(
            (s, v["fields"][field].is_string()),
            (REFUSED, true),
            "{field}: {v}"
        );
        assert!(asked.is_empty(), "a bad form asks nobody");
    }
    let (s, v, asked) = save(&w, on("C09NOPE", json!(["build-failed"]))).await;
    assert_eq!(s, REFUSED, "{v}");
    assert_eq!(
        v["fields"]["channelId"],
        "Pick a channel from the list of your Slack workspace."
    );
    assert_eq!(asked.len(), 1);

    let body = json!({ "enabled": true, "channelId": "C01BUILDS", "problemChannelId": "C02ALERTS", "events": ["deployed", "build-failed", "deployed"] });
    let (s, v, _) = save(&w, body.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let saved = &v["settings"]["builds"];
    assert_eq!(
        (
            saved["channelName"].as_str(),
            saved["problemChannelName"].as_str()
        ),
        (Some("builds"), Some("alerts"))
    );
    // In the order of the list, each once.
    assert_eq!(saved["events"], json!(["build-failed", "deployed"]));
    // The same channels again need no question; switching off needs none either.
    let (s, _, asked) = save(&w, body).await;
    assert_eq!((s, asked.len()), (StatusCode::OK, 0));
    let (s, v, asked) = save(&w, json!({ "enabled": false, "channelId": "C09NOPE" })).await;
    assert_eq!(
        (s, asked.len(), v["settings"]["builds"]["enabled"].clone()),
        (StatusCode::OK, 0, json!(false))
    );
    let (_, shown) = w.call(&w.dev, GET, "/settings", None).await;
    assert_eq!(shown["settings"]["builds"]["channelId"], "C09NOPE");
    w.h.drop().await;
}

fn app_build(number: i64, status: &str) -> Value {
    json!({ "version": "1.4.0", "number": number, "environment": "production", "status": status, "commit": "abc123", "notes": "Faster start" })
}

#[tokio::test]
async fn builds_releases_and_deploys_are_told_with_a_row_of_how_it_went() {
    let w = world().await;
    let (s, v, _) = save(&w, json!({ "enabled": true, "channelId": "C01BUILDS", "problemChannelId": "C02ALERTS", "events": ["build-failed", "store-live", "deployed"] })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let made = w.ok(&w.owner, POST, "/apps", Some(json!({ "name": "Shop", "platform": "android", "identifier": "com.acme.shop", "storeUrl": "", "minimumVersion": "", "notice": "" }))).await;
    let app = format!("/apps/{}", made["app"]["id"].as_str().unwrap());
    let told = || w.h.told("tech.slack-messages.created");
    // A good build is not on the list; a failed one goes to the channel for problems.
    w.ok(
        &w.dev,
        POST,
        &format!("{app}/builds"),
        Some(app_build(1, "built")),
    )
    .await;
    assert!(told().await.is_empty());
    w.ok(
        &w.dev,
        POST,
        &format!("{app}/builds"),
        Some(app_build(2, "failed")),
    )
    .await;
    let sent = told().await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["channel"], "C02ALERTS");
    assert_eq!(sent[0]["status"], "queued");
    assert!(
        sent[0]["title"]
            .as_str()
            .unwrap()
            .contains("Build 2 (1.4.0) failed"),
        "{}",
        sent[0]
    );
    assert!(sent[0]["text"].as_str().unwrap().contains("Commit: abc123"));

    // What Integrations says of the message lands on its row: waiting for a new try, then sent.
    let (_, one) = w.call(&w.owner, GET, "/builds", None).await;
    let post = one["posts"][0].clone();
    assert_eq!(
        (post["status"].as_str(), post["channel"].as_str()),
        (Some("queued"), Some("alerts")),
        "{one}"
    );
    let id = post["id"].as_str().unwrap();
    let delivery = |kind: &str, status: &str, error: &str| {
        let data = json!({ "id": "d1", "title": "t", "values": { "status": status, "error": error }, "changed": [], "source": format!("tech.slack-messages:{id}") });
        Envelope::new(kind, "integrations", ORG, "integrations@events", 1, data)
    };
    w.h.send(delivery(
        "integrations.deliveries.created",
        "retrying",
        "Slack is busy",
    ))
    .await;
    let (_, one) = w.call(&w.owner, GET, "/builds", None).await;
    assert_eq!(
        (
            one["posts"][0]["status"].as_str(),
            one["posts"][0]["error"].as_str()
        ),
        (Some("retrying"), Some("Slack is busy"))
    );
    w.h.send(delivery("integrations.deliveries.updated", "sent", ""))
        .await;
    let (_, one) = w.call(&w.owner, GET, "/builds", None).await;
    assert_eq!(
        (
            one["posts"][0]["status"].as_str(),
            one["posts"][0]["error"].clone()
        ),
        (Some("sent"), Value::Null)
    );
    w.h.send(delivery(
        "integrations.deliveries.updated",
        "failed",
        "channel_not_found",
    ))
    .await;
    let (_, one) = w.call(&w.owner, GET, "/builds", None).await;
    assert_eq!(one["posts"][0]["status"], "failed");

    // A store release that goes live, and a version that is deployed, go to the main channel.
    let version = |status: &str, at: &str| {
        let values = json!({ "release": "2026.12.1", "name": "December", "status": status, "environment": "production", "notes": "New checkout" });
        let data = json!({ "id": "r1", "title": "2026.12.1", "values": values, "changed": ["status"], "source": null });
        Envelope::new(
            &format!("tech.releases.{at}"),
            "tech",
            ORG,
            "olga@acme.com",
            0,
            data,
        )
    };
    w.h.send(version("planned", "created")).await;
    w.h.send(version("in-progress", "updated")).await;
    assert_eq!(told().await.len(), 1);
    w.h.send(version("released", "updated")).await;
    let sent = told().await;
    assert_eq!(
        (sent[1]["channel"].as_str(), sent[1]["title"].as_str()),
        (
            Some("C01BUILDS"),
            Some("Version 2026.12.1 was deployed to production")
        ),
        "{sent:?}"
    );
    // A roll-back is not switched on here, and what another portal calls tech.releases is not believed.
    w.h.send(version("rolled-back", "updated")).await;
    let mut other = version("released", "updated");
    other.source = "crm".into();
    w.h.send(other).await;
    assert_eq!(told().await.len(), 2);

    // Switched off, nothing is told.
    let (s, _, _) = save(
        &w,
        json!({ "enabled": false, "channelId": "C01BUILDS", "events": ["deployed"] }),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    w.h.send(version("released", "updated")).await;
    assert_eq!(told().await.len(), 2);

    // A test goes out whether or not it is on, but needs a channel.
    assert_eq!(w.status(&w.dev, POST, "/builds/test", None).await, CLOSED);
    let sent = w.ok(&w.owner, POST, "/builds/test", None).await;
    assert_eq!(sent["sent"], true);
    assert_eq!(told().await.len(), 3);
    w.h.drop().await;
}

#[tokio::test]
async fn a_test_needs_a_channel_and_posts_are_kept_per_organization() {
    let w = world().await;
    assert_eq!(
        w.status(&w.owner, POST, "/builds/test", None).await,
        REFUSED
    );
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "olga@acme.com",
        "owner",
        &["tech"],
        1,
    ))
    .await;
    let (_, v, _) = save(&w, on("C01BUILDS", json!(["deployed"]))).await;
    assert!(v["settings"]["builds"]["enabled"].as_bool().unwrap());
    w.ok(&w.owner, POST, "/builds/test", None).await;
    let (s, there) =
        w.h.call(GET, "/api/o/other/tech/builds", None, Some(&w.owner))
            .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (
            there["posts"].as_array().unwrap().len(),
            there["settings"]["enabled"].clone()
        ),
        (0, json!(false)),
        "{there}"
    );
    w.h.drop().await;
}

// ---- DNS ----

/// A DNS provider that writes whole names (Cloudflare) or relative ones, with the records of one zone.
struct Provider {
    whole: bool,
    records: Mutex<Vec<Value>>,
}

impl Provider {
    fn new(whole: bool, records: Vec<Value>) -> Self {
        Self {
            whole,
            records: Mutex::new(records),
        }
    }

    fn name(&self, relative: &str) -> String {
        match (self.whole, relative) {
            (true, "@") => "example.com".into(),
            (true, r) => format!("{r}.example.com"),
            (false, r) => r.into(),
        }
    }

    fn rec(&self, id: &str, kind: &str, relative: &str, content: &str) -> Value {
        json!({ "id": id, "type": kind, "name": self.name(relative), "content": content, "ttl": 3600, "proxied": null, "priority": null })
    }

    fn brain(&self, asked: &Value) -> Result<Value, String> {
        let args = &asked["args"];
        let dry = args["dryRun"] == json!(true);
        let mut all = self.records.lock().unwrap();
        match asked["kind"].as_str().unwrap_or_default() {
            "dns.domains" => Ok(
                json!({ "domains": [{ "id": if self.whole { "zone1" } else { "example.com" }, "name": "example.com",
                "nameServers": if self.whole { json!(["ada.ns.cloudflare.com", "bob.ns.cloudflare.com"]) } else { json!(null) } }] }),
            ),
            "dns.records" => Ok(json!({ "domain": "example.com", "records": all.clone() })),
            "dns.save" => {
                let mut record = args["record"].clone();
                let before = record["id"]
                    .as_str()
                    .and_then(|id| all.iter().find(|r| r["id"] == json!(id)).cloned());
                if record["id"].is_string() && before.is_none() {
                    return Err("That record is gone. Read the records again.".into());
                }
                if dry {
                    return Ok(
                        json!({ "dryRun": true, "domain": "example.com", "action": if before.is_some() { "update" } else { "create" }, "before": before, "after": record }),
                    );
                }
                if record["id"].is_null() {
                    record["id"] = json!(format!("r{}", all.len() + 10));
                    all.push(record.clone());
                } else if let Some(at) = all.iter().position(|r| r["id"] == record["id"]) {
                    all[at] = record.clone();
                }
                Ok(json!({ "domain": "example.com", "record": record }))
            }
            "dns.delete" => {
                let id = args["id"].clone();
                let Some(at) = all.iter().position(|r| r["id"] == id) else {
                    return Err("That record is already gone. Read the records again.".into());
                };
                if dry {
                    return Ok(
                        json!({ "dryRun": true, "domain": "example.com", "action": "delete", "before": all[at].clone() }),
                    );
                }
                all.remove(at);
                Ok(json!({ "domain": "example.com", "deleted": true }))
            }
            other => Err(format!("not asked: {other}")),
        }
    }
}

async fn domain(w: &World) -> String {
    w.seed(
        "domains",
        json!({ "domain": "example.com", "status": "active" }),
    )
    .await
}

async fn managed(
    w: &World,
    who: &str,
    method: axum::http::Method,
    path: &str,
    body: Option<Value>,
    p: &Provider,
) -> (StatusCode, Value, Vec<Value>) {
    let ((s, v), asked) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        w.call(who, method, path, body),
        |a| p.brain(a),
    )
    .await;
    (s, v, asked)
}

fn kinds(asked: &[Value]) -> Vec<&str> {
    asked.iter().filter_map(|a| a["kind"].as_str()).collect()
}

#[tokio::test]
async fn a_record_is_previewed_confirmed_written_at_the_provider_and_kept_in_the_list() {
    let w = world().await;
    let id = domain(&w).await;
    let p = Provider::new(true, vec![]);
    p.records
        .lock()
        .unwrap()
        .push(p.rec("old1", "A", "www", "1.1.1.1"));
    let path = |what: &str| format!("/dns/manage/{id}/{what}");

    // Only owners and admins; the page says which domains the connection reaches.
    assert_eq!(w.status(&w.dev, GET, "/dns/manage", None).await, CLOSED);
    let (s, v, _) = managed(&w, &w.owner, GET, "/dns/manage", None, &p).await;
    assert_eq!(
        (
            s,
            v["connected"].clone(),
            v["domains"][0]["reachable"].clone()
        ),
        (StatusCode::OK, json!(true), json!(true)),
        "{v}"
    );
    let ((_, v), _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        w.call(&w.owner, GET, "/dns/manage", None),
        |_| Err("DNS is not connected.".into()),
    )
    .await;
    assert_eq!(
        (v["connected"].clone(), v["message"].as_str()),
        (json!(false), Some("DNS is not connected."))
    );

    let (s, v, _) = managed(&w, &w.owner, GET, &path("records"), None, &p).await;
    assert_eq!(
        (
            s,
            v["records"][0]["relative"].as_str(),
            v["records"][0]["listed"].clone()
        ),
        (StatusCode::OK, Some("www"), json!(false)),
        "{v}"
    );
    assert_eq!(v["nameservers"][0], "ada.ns.cloudflare.com");

    // The preview changes nothing and the names are the provider's own.
    let add = json!({ "action": "save", "record": { "type": "a", "name": "api", "content": "2.2.2.2", "ttl": 300 } });
    let (s, v, asked) = managed(&w, &w.owner, POST, &path("preview"), Some(add.clone()), &p).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (
            v["action"].as_str(),
            v["after"]["name"].as_str(),
            v["after"]["type"].as_str()
        ),
        (Some("create"), Some("api.example.com"), Some("A"))
    );
    assert_eq!(kinds(&asked), ["dns.domains", "dns.save"]);
    assert_eq!(p.records.lock().unwrap().len(), 1);

    // Confirmation and reason first; then it is done.
    let mut go = add.clone();
    let (s, v, asked) = managed(&w, &w.owner, POST, &path("apply"), Some(go.clone()), &p).await;
    assert_eq!(
        (s, v["fields"]["confirm"].is_string(), asked.len()),
        (REFUSED, true, 0),
        "{v}"
    );
    go["confirm"] = json!(true);
    let (s, v, _) = managed(&w, &w.owner, POST, &path("apply"), Some(go.clone()), &p).await;
    assert_eq!(
        (s, v["fields"]["reason"].is_string()),
        (REFUSED, true),
        "{v}"
    );
    go["reason"] = json!("The new API server");
    let (s, v, asked) = managed(&w, &w.owner, POST, &path("apply"), Some(go.clone()), &p).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        kinds(&asked),
        ["dns.domains", "dns.save", "dns.domains", "dns.save"]
    );
    assert_eq!(asked[3]["args"]["dryRun"], false);
    assert_eq!(p.records.lock().unwrap().len(), 2);
    // The list of records follows; the history says who and why; other portals are told.
    let rows =
        w.h.records
            .all(ORG, "dns-records", &serde_json::Map::new())
            .await
            .unwrap();
    assert_eq!(
        (
            rows.len(),
            rows[0].values["name"].clone(),
            rows[0].values["value"].clone(),
            rows[0].values["type"].clone()
        ),
        (1, json!("api"), json!("2.2.2.2"), json!("a"))
    );
    let (_, past, _) = managed(&w, &w.owner, GET, &path("history"), None, &p).await;
    let row = &past["items"][0];
    assert_eq!(
        (
            row["action"].as_str(),
            row["reason"].as_str(),
            row["by"].as_str(),
            row["via"].as_str(),
            row["ok"].clone()
        ),
        (
            Some("create"),
            Some("The new API server"),
            Some("olga@acme.com"),
            Some("page"),
            json!(true)
        ),
        "{past}"
    );
    assert_eq!(w.h.told("tech.dns-changes.created").await.len(), 1);

    // Change it: the provider's id keeps it one record, and the list entry is changed, not doubled.
    let new_id = v["after"]["id"].as_str().unwrap().to_owned();
    let change = json!({ "action": "save", "confirm": true, "reason": "Moved to a new address", "record": { "id": new_id, "type": "A", "name": "api", "content": "3.3.3.3" } });
    let (s, v, _) = managed(&w, &w.owner, POST, &path("apply"), Some(change), &p).await;
    assert_eq!(
        (s, v["action"].as_str(), v["before"]["content"].as_str()),
        (StatusCode::OK, Some("update"), Some("2.2.2.2")),
        "{v}"
    );
    let rows =
        w.h.records
            .all(ORG, "dns-records", &serde_json::Map::new())
            .await
            .unwrap();
    assert_eq!(
        (rows.len(), rows[0].values["value"].clone()),
        (1, json!("3.3.3.3"))
    );
    let (_, v, _) = managed(&w, &w.owner, GET, &path("records"), None, &p).await;
    assert_eq!(
        v["records"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["listed"] == json!(true))
            .count(),
        1
    );

    // Delete: the record and its list entry go; one that is gone is said, not repeated; the failure is written down.
    let drop =
        json!({ "action": "delete", "id": new_id, "confirm": true, "reason": "Server retired" });
    let (s, v, _) = managed(&w, &w.owner, POST, &path("apply"), Some(drop.clone()), &p).await;
    assert_eq!(
        (s, v["action"].as_str()),
        (StatusCode::OK, Some("delete")),
        "{v}"
    );
    assert_eq!(p.records.lock().unwrap().len(), 1);
    assert!(
        w.h.records
            .all(ORG, "dns-records", &serde_json::Map::new())
            .await
            .unwrap()
            .is_empty()
    );
    let (s, v, _) = managed(&w, &w.owner, POST, &path("apply"), Some(drop), &p).await;
    assert_eq!(
        (s, v["error"].as_str()),
        (
            BAD_GATEWAY,
            Some("That record is already gone. Read the records again.")
        ),
        "{v}"
    );
    let (_, past, _) = managed(&w, &w.owner, GET, &path("history"), None, &p).await;
    assert_eq!(past["items"].as_array().unwrap().len(), 3);
    w.h.drop().await;
}

#[tokio::test]
async fn bad_records_and_other_organizations_domains_are_refused() {
    let w = world().await;
    let id = domain(&w).await;
    let p = Provider::new(false, vec![]);
    let path = format!("/dns/manage/{id}/preview");
    for (record, field) in [
        (
            json!({ "type": "SRV", "name": "api", "content": "x" }),
            "type",
        ),
        (
            json!({ "type": "A", "name": "a b", "content": "1.1.1.1" }),
            "name",
        ),
        (
            json!({ "type": "A", "name": "api", "content": "" }),
            "content",
        ),
        (
            json!({ "type": "A", "name": "api", "content": "1.1.1.1", "ttl": 5 }),
            "ttl",
        ),
        (
            json!({ "type": "MX", "name": "@", "content": "mail.example.com" }),
            "priority",
        ),
    ] {
        let (s, v, _) = managed(
            &w,
            &w.owner,
            POST,
            &path,
            Some(json!({ "action": "save", "record": record })),
            &p,
        )
        .await;
        assert_eq!(
            (s, v["fields"][field].is_string()),
            (REFUSED, true),
            "{field}: {v}"
        );
    }
    let (s, _, _) = managed(
        &w,
        &w.owner,
        POST,
        &path,
        Some(json!({ "action": "move" })),
        &p,
    )
    .await;
    assert_eq!(s, REFUSED);
    let (s, _, _) = managed(
        &w,
        &w.owner,
        POST,
        &path,
        Some(json!({ "action": "delete" })),
        &p,
    )
    .await;
    assert_eq!(s, REFUSED);
    assert_eq!(
        w.status(
            &w.dev,
            POST,
            &path,
            Some(json!({ "action": "delete", "id": "x" }))
        )
        .await,
        CLOSED
    );
    assert_eq!(
        w.status(&w.owner, GET, "/dns/manage/nothing/records", None)
            .await,
        StatusCode::NOT_FOUND
    );

    // The connection must reach the domain.
    let stranger = w
        .seed(
            "domains",
            json!({ "domain": "elsewhere.org", "status": "active" }),
        )
        .await;
    let (s, v, _) = managed(
        &w,
        &w.owner,
        POST,
        &format!("/dns/manage/{stranger}/preview"),
        Some(json!({ "action": "delete", "id": "x" })),
        &p,
    )
    .await;
    assert_eq!(s, REFUSED, "{v}");
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("does not reach elsewhere.org")
    );

    // Another organization that listed the same domain later cannot touch it; the first one can.
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "olga@acme.com",
        "owner",
        &["tech"],
        1,
    ))
    .await;
    let mut values = serde_json::Map::new();
    values.insert("domain".into(), json!("example.com"));
    values.insert("status".into(), json!("active"));
    let theirs =
        w.h.records
            .create(
                "other",
                "domains",
                &values,
                None,
                &portal_engine::records::Actor::person("olga@acme.com"),
            )
            .await
            .unwrap()
            .id;
    let ((s, v), asked) = serve(
        &crate::connect::LINE,
        &w.h,
        "other",
        w.h.call(
            POST,
            &format!("/api/o/other/tech/dns/manage/{theirs}/preview"),
            Some(json!({ "action": "delete", "id": "x" })),
            Some(&w.owner),
        ),
        |a| p.brain(a),
    )
    .await;
    assert_eq!((s, asked.len()), (CLOSED, 0), "{v}");
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("listed this domain first")
    );
    let (s, v, _) = managed(&w, &w.owner, POST, &path, Some(json!({ "action": "save", "record": { "type": "A", "name": "api", "content": "1.1.1.1" } })), &p).await;
    assert_eq!(
        (s, v["after"]["name"].as_str()),
        (StatusCode::OK, Some("api")),
        "relative names for this provider: {v}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn records_are_copied_to_the_new_provider_and_the_nameservers_are_shown() {
    let w = world().await;
    let id = domain(&w).await;
    let old = Provider::new(false, vec![]);
    for (rid, kind, name, content) in [
        ("1", "A", "@", "1.1.1.1"),
        ("2", "CNAME", "www", "example.com"),
        ("3", "NS", "@", "ns1.old.com"),
        ("4", "TXT", "@", "v=spf1 -all"),
    ] {
        let r = old.rec(rid, kind, name, content);
        old.records.lock().unwrap().push(r);
    }
    let new = Provider::new(true, vec![]);
    let twin = new.rec("n1", "TXT", "@", "v=spf1 -all");
    new.records.lock().unwrap().push(twin);
    let plan = json!({ "from": "old", "to": "cloud" });
    let brain_to = |a: &Value| {
        if a["connection"] == "old" {
            old.brain(a)
        } else {
            new.brain(a)
        }
    };
    let ((s, v), asked) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        w.call(
            &w.owner,
            POST,
            &format!("/dns/move/{id}/plan"),
            Some(plan.clone()),
        ),
        brain_to,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let copy: Vec<&str> = v["copy"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(copy, ["example.com", "www.example.com"], "{v}");
    let left: Vec<&str> = v["left"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["why"].as_str().unwrap())
        .collect();
    assert_eq!(
        left,
        [
            "Name server records stay with the new provider.",
            "The new provider has it already."
        ]
    );
    assert_eq!(v["nameservers"][1], "bob.ns.cloudflare.com");
    assert!(v["steps"][2].as_str().unwrap().contains("nameservers"));
    assert!(
        !kinds(&asked).contains(&"dns.save"),
        "a plan writes nothing"
    );

    let go =
        json!({ "from": "old", "to": "cloud", "confirm": true, "reason": "Moving to Cloudflare" });
    assert_eq!(
        w.status(
            &w.dev,
            POST,
            &format!("/dns/move/{id}/apply"),
            Some(go.clone())
        )
        .await,
        CLOSED
    );
    let ((s, v), _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        w.call(
            &w.owner,
            POST,
            &format!("/dns/move/{id}/apply"),
            Some(json!({ "from": "old", "to": "cloud" })),
        ),
        brain_to,
    )
    .await;
    assert_eq!(s, REFUSED, "{v}");
    let ((s, v), _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        w.call(
            &w.owner,
            POST,
            &format!("/dns/move/{id}/plan"),
            Some(json!({ "from": "old", "to": "old" })),
        ),
        brain_to,
    )
    .await;
    assert_eq!(s, REFUSED, "{v}");
    let ((s, v), _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        w.call(&w.owner, POST, &format!("/dns/move/{id}/apply"), Some(go)),
        brain_to,
    )
    .await;
    assert_eq!(
        (s, v["copied"].clone(), v["failed"].as_array().map(Vec::len)),
        (StatusCode::OK, json!(2), Some(0)),
        "{v}"
    );
    assert_eq!(new.records.lock().unwrap().len(), 3);
    let (_, past) = w
        .call(&w.owner, GET, &format!("/dns/manage/{id}/history"), None)
        .await;
    assert_eq!(past["items"][0]["action"], "move");
    w.h.drop().await;
}

#[tokio::test]
async fn assistants_use_the_same_rules() {
    let w = world().await;
    let id = domain(&w).await;
    let p = Provider::new(true, vec![]);
    let existing = p.rec("old1", "A", "www", "1.1.1.1");
    p.records.lock().unwrap().push(existing);
    let mut mcp = w.h.mcp_as(ORG, "olga@acme.com", true).await;
    let record = json!({ "type": "A", "name": "api", "content": "2.2.2.2" });
    let (found, _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        mcp.call("dns_provider_records", json!({ "org": ORG, "domain": id })),
        |a| p.brain(a),
    )
    .await;
    assert_eq!(found.unwrap()["records"][0]["relative"], "www");
    let (seen, _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        mcp.call(
            "preview_dns_change",
            json!({ "org": ORG, "domain": id, "record": record }),
        ),
        |a| p.brain(a),
    )
    .await;
    assert_eq!(seen.unwrap()["action"], "create");
    assert_eq!(p.records.lock().unwrap().len(), 1);
    let (saved, _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        mcp.call(
            "save_dns_record",
            why(json!({ "domain": id, "record": record })),
        ),
        |a| p.brain(a),
    )
    .await;
    assert_eq!(saved.unwrap()["action"], "create");
    assert_eq!(p.records.lock().unwrap().len(), 2);
    let drop = why(json!({ "domain": id, "id": "old1" }));
    let (refused, asked) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        mcp.call("delete_dns_record", drop.clone()),
        |a| p.brain(a),
    )
    .await;
    assert!(
        refused.is_err() && asked.is_empty(),
        "a delete needs the person's yes"
    );
    let mut yes = drop;
    yes["confirm"] = json!(true);
    let (done, _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        mcp.call("delete_dns_record", yes),
        |a| p.brain(a),
    )
    .await;
    assert_eq!(done.unwrap()["action"], "delete");
    let (past, _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        w.call(&w.owner, GET, &format!("/dns/manage/{id}/history"), None),
        |a| p.brain(a),
    )
    .await;
    assert_eq!(past.1["items"][0]["via"], "assistant");

    // The notification tools.
    let (channels, _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        mcp.call("slack_channels", json!({ "org": ORG })),
        slack,
    )
    .await;
    assert_eq!(channels.unwrap()["channels"][0]["id"], "C01BUILDS");
    let (set, _) = serve(
        &crate::connect::LINE,
        &w.h,
        ORG,
        mcp.call(
            "set_build_notifications",
            why(json!({ "enabled": true, "channel_id": "C01BUILDS", "events": ["deployed"] })),
        ),
        slack,
    )
    .await;
    assert_eq!(set.unwrap()["settings"]["channelName"], "builds");
    let shown = mcp
        .call("build_notifications", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(shown["settings"]["events"], json!(["deployed"]));
    assert_eq!(shown["events"].as_array().unwrap().len(), 8);
    mcp.call("test_build_notification", why(json!({})))
        .await
        .unwrap();
    assert_eq!(w.h.told("tech.slack-messages.created").await.len(), 1);
    w.h.drop().await;
}
