//! Work through a connection: DNS records at GoDaddy and Cloudflare, the channels of a Slack workspace, a message for a
//! channel, the route and the MCP tools. Against MongoDB and a local stand-in for each provider.

use crate::health_tests::{MEMBER, OWNER, STRANGER, by, company};
use crate::inbound_tests::{harness, sent};
use crate::mock_tests::{Replies, Seen, answer, mock_live, ok};
use crate::routes_tests::add;
use axum::http::{Method, StatusCode};
use futures::TryStreamExt;
use mongodb::bson::doc;
use portal_engine::events::Envelope;
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ANSWERS: &str = "integrations.connection-answers.created";
const RECORDS: &str = "/v1/domains/a.com/records";

pub fn please(
    portal: &str,
    id: &str,
    org: &str,
    kind: &str,
    args: &Value,
    connection: &str,
) -> Envelope {
    let values =
        json!({ "status": "queued", "kind": kind, "connection": connection, "args": args });
    let data = json!({ "id": id, "title": kind, "changed": [], "values": values });
    Envelope::new(
        &format!("{portal}.connection-requests.created"),
        portal,
        org,
        "asha@example.com",
        0,
        data,
    )
}

/// The answer to a request, as soon as it is there.
pub async fn answered(h: &Harness, portal: &str, org: &str, id: &str) -> Value {
    let source = json!(format!("{portal}.connection-requests:{id}"));
    for _ in 0..600 {
        let all = sent(h, ANSWERS).await;
        if let Some(a) = all
            .iter()
            .find(|a| a["orgId"] == org && a["data"]["source"] == source)
        {
            return a["data"]["values"].clone();
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("no answer to {id}");
}

struct Desk {
    h: Harness,
    seen: Arc<Mutex<Vec<Seen>>>,
    replies: Replies,
}

impl Desk {
    async fn new(replies: Vec<(&'static str, Value)>) -> Self {
        let replies = replies.into_iter().map(|(p, v)| (p, ok(v))).collect();
        let (ctx, seen, replies) = mock_live(replies).await;
        Self {
            h: harness(ctx).await,
            seen,
            replies,
        }
    }

    async fn ask(&self, id: &str, kind: &str, args: Value) -> Value {
        self.h
            .send(please("tech", id, "demo", kind, &args, ""))
            .await;
        answered(&self.h, "tech", "demo", id).await
    }

    fn calls(&self, method: &str, path: &str) -> Vec<Seen> {
        let all = self.seen.lock().unwrap();
        all.iter()
            .filter(|s| s.method == method && s.path == path)
            .cloned()
            .collect()
    }

    async fn changes(&self) -> Vec<Value> {
        let rows: Vec<mongodb::bson::Document> = self
            .h
            .records
            .coll("deliveries")
            .find(doc! { "values.channel": "change" })
            .sort(doc! { "createdAt": 1, "_id": 1 })
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        rows.iter()
            .map(|d| json!(d.get_document("values").unwrap()))
            .collect()
    }
}

fn godaddy() -> Vec<(&'static str, Value)> {
    let records = json!([
        { "type": "A", "name": "@", "data": "1.1.1.1", "ttl": 600 },
        { "type": "SOA", "name": "@", "data": "ns1", "ttl": 600 },
        { "type": "MX", "name": "@", "data": "mail.a.com", "ttl": 3600, "priority": 10 }
    ]);
    vec![
        (
            "/v1/domains",
            json!([{ "domain": "a.com" }, { "domain": "b.org" }]),
        ),
        (RECORDS, records),
        (
            "/v1/domains/a.com/records/A/@",
            json!([{ "data": "1.1.1.1", "ttl": 600 }]),
        ),
    ]
}

async fn with_godaddy() -> Desk {
    let d = Desk::new(godaddy()).await;
    add(
        &d.h,
        "godaddy",
        "DNS",
        json!({ "api_key": "gd-key", "api_secret": "gd-secret" }),
    )
    .await;
    d
}

#[tokio::test]
async fn dns_records_are_listed_previewed_changed_and_written_down() {
    let d = with_godaddy().await;
    let v = d.ask("r1", "dns.domains", json!({})).await;
    assert_eq!(
        (&v["status"], &v["secret"]),
        (&json!("completed"), &json!(true)),
        "{v}"
    );
    assert_eq!(
        v["data"]["domains"],
        json!([{ "id": "a.com", "name": "a.com" }, { "id": "b.org", "name": "b.org" }])
    );
    let v = d
        .ask("r2", "dns.records", json!({ "domain": "A.com" }))
        .await;
    let rows = v["data"]["records"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{v}");
    assert_eq!(rows[0]["id"], "A|@|1.1.1.1");
    assert_eq!(rows[1]["priority"], 10);
    // The credentials went out as GoDaddy wants them.
    assert!(
        d.seen
            .lock()
            .unwrap()
            .iter()
            .all(|s| s.auth == "sso-key gd-key:gd-secret")
    );

    // A preview changes nothing and writes nothing down.
    let new = json!({ "type": "a", "name": "app", "content": "2.2.2.2", "ttl": 600 });
    let v = d
        .ask(
            "r3",
            "dns.save",
            json!({ "domain": "a.com", "record": new, "dryRun": true }),
        )
        .await;
    assert_eq!(v["data"]["action"], "create", "{v}");
    assert_eq!(v["data"]["after"]["type"], "A");
    assert!(d.calls("PATCH", RECORDS).is_empty());
    assert!(d.changes().await.is_empty());

    let v = d
        .ask(
            "r4",
            "dns.save",
            json!({ "domain": "a.com", "record": new }),
        )
        .await;
    assert_eq!(v["status"], "completed", "{v}");
    let patch = d.calls("PATCH", RECORDS);
    assert_eq!(
        patch[0].json(),
        json!([{ "type": "A", "name": "app", "data": "2.2.2.2", "ttl": 600 }])
    );
    let rows = d.changes().await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["summary"], "DNS: A app through DNS");
    assert_eq!(
        (&rows[0]["status"], &rows[0]["requestedBy"]),
        (&json!("completed"), &json!("asha@example.com"))
    );
    assert!(!rows[0].to_string().contains("gd-secret"));

    // Delete: the preview names the record, the real call takes it away.
    let gone = json!({ "domain": "a.com", "id": "A|@|1.1.1.1" });
    let mut pre = gone.clone();
    pre["dryRun"] = json!(true);
    let v = d.ask("r5", "dns.delete", pre).await;
    assert_eq!(
        (&v["data"]["action"], &v["data"]["before"]["content"]),
        (&json!("delete"), &json!("1.1.1.1")),
        "{v}"
    );
    assert!(
        d.calls("DELETE", "/v1/domains/a.com/records/A/@")
            .is_empty()
    );
    let v = d.ask("r6", "dns.delete", gone).await;
    assert_eq!(v["data"]["deleted"], true, "{v}");
    assert_eq!(d.calls("DELETE", "/v1/domains/a.com/records/A/@").len(), 1);
    assert_eq!(d.changes().await.len(), 2);
    let v = d
        .ask(
            "r7",
            "dns.delete",
            json!({ "domain": "a.com", "id": "A|@|9.9.9.9", "dryRun": true }),
        )
        .await;
    assert!(v["error"].as_str().unwrap().contains("already gone"), "{v}");
    d.h.drop().await;
}

#[tokio::test]
async fn a_wrong_dns_request_says_what_is_wrong_and_changes_nothing() {
    let d = with_godaddy().await;
    let v = d
        .ask("r1", "dns.records", json!({ "domain": "not a domain" }))
        .await;
    assert_eq!(v["status"], "failed");
    assert!(
        v["error"].as_str().unwrap().contains("like example.com"),
        "{v}"
    );
    let bad = json!({ "type": "SRV", "name": "", "content": "", "ttl": 5 });
    let v = d
        .ask(
            "r2",
            "dns.save",
            json!({ "domain": "a.com", "record": bad }),
        )
        .await;
    let says = v["error"].as_str().unwrap();
    assert!(
        says.contains("Use A, AAAA")
            && says.contains("Write the name")
            && says.contains("Use 1 for automatic"),
        "{says}"
    );
    let mx = json!({ "type": "MX", "name": "@", "content": "mail.a.com" });
    let v = d
        .ask("r3", "dns.save", json!({ "domain": "a.com", "record": mx }))
        .await;
    assert!(v["error"].as_str().unwrap().contains("priority"), "{v}");
    let v = d.ask("r4", "dns.dance", json!({})).await;
    assert!(v["error"].as_str().unwrap().contains("may not ask"), "{v}");
    let v = d.ask("r5", "dance", json!({})).await;
    assert_eq!(v["status"], "failed");
    assert!(d.calls("PATCH", RECORDS).is_empty());
    // A request that was refused is written down as failed; nothing reached the provider.
    let rows = d.changes().await;
    assert!(
        rows.len() == 2 && rows.iter().all(|r| r["status"] == "failed"),
        "{rows:?}"
    );
    // A provider that refuses says so, and the failed change is written down.
    answer(
        &d.replies,
        "/v1/domains/a.com/records",
        (403, json!({ "message": "denied" }), vec![]),
    );
    let rec = json!({ "type": "TXT", "name": "@", "content": "v=spf1 -all" });
    let v = d
        .ask(
            "r6",
            "dns.save",
            json!({ "domain": "a.com", "record": rec }),
        )
        .await;
    assert!(v["error"].as_str().unwrap().contains("domains.dns"), "{v}");
    let rows = d.changes().await;
    assert_eq!((&rows[2]["status"], rows.len()), (&json!("failed"), 3));
    d.h.drop().await;
}

#[tokio::test]
async fn each_request_is_done_once_and_each_organization_has_its_own_connection() {
    let d = with_godaddy().await;
    let rec = json!({ "type": "A", "name": "x", "content": "3.3.3.3" });
    let ev = please(
        "tech",
        "r1",
        "demo",
        "dns.save",
        &json!({ "domain": "a.com", "record": rec }),
        "",
    );
    d.h.send(ev.clone()).await;
    answered(&d.h, "tech", "demo", "r1").await;
    d.h.send(ev).await;
    let mut done = please(
        "tech",
        "r1",
        "demo",
        "dns.save",
        &json!({ "domain": "a.com", "record": rec }),
        "",
    );
    done.data["values"]["status"] = json!("completed");
    d.h.send(done).await;
    // The domain control of another organization is not this one's.
    d.h.send(please("tech", "r2", "other", "dns.domains", &json!({}), ""))
        .await;
    let v = answered(&d.h, "tech", "other", "r2").await;
    assert!(v["error"].as_str().unwrap().contains("No default"), "{v}");
    // A connection of another kind is not DNS, named or not.
    let chat = add(&d.h, "slack", "Chat", json!({ "bot_token": "xoxb" })).await;
    d.h.send(please(
        "tech",
        "r3",
        "demo",
        "dns.domains",
        &json!({}),
        &chat,
    ))
    .await;
    let v = answered(&d.h, "tech", "demo", "r3").await;
    assert_eq!(v["status"], "failed", "{v}");
    // A portal that is not named in the event does not get an answer for another.
    let mut stray = please("tech", "r4", "demo", "dns.domains", &json!({}), "");
    stray.source = "finance".into();
    d.h.send(stray).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(d.calls("PATCH", RECORDS).len(), 1);
    assert_eq!(sent(&d.h, ANSWERS).await.len(), 3);
    assert!(!format!("{:?}", sent(&d.h, ANSWERS).await).contains("gd-secret"));
    d.h.drop().await;
}

#[tokio::test]
async fn cloudflare_changes_a_record_by_its_id() {
    let zone = json!({ "result": [{ "id": "z1", "name": "a.com" }] });
    let one = json!({ "result": { "id": "rec1", "type": "A", "name": "a.com", "content": "9.9.9.9", "ttl": 1, "proxied": true } });
    let list = json!({ "result": [{ "id": "rec1", "type": "A", "name": "a.com", "content": "1.1.1.1", "ttl": 1, "proxied": false }] });
    let d = Desk::new(vec![
        ("/client/v4/zones", zone),
        ("/client/v4/zones/z1/dns_records", list),
        ("/client/v4/zones/z1/dns_records/rec1", one),
    ])
    .await;
    add(&d.h, "cloudflare", "DNS", json!({ "api_token": "cf" })).await;
    let rec = json!({ "id": "rec1", "type": "A", "name": "a.com", "content": "9.9.9.9", "proxied": true });
    let args = json!({ "domain": "a.com", "record": rec });
    let mut pre = args.clone();
    pre["dryRun"] = json!(true);
    let v = d.ask("r1", "dns.save", pre).await;
    assert_eq!(
        (&v["data"]["action"], &v["data"]["before"]["content"]),
        (&json!("update"), &json!("1.1.1.1")),
        "{v}"
    );
    assert!(
        d.calls("PUT", "/client/v4/zones/z1/dns_records/rec1")
            .is_empty()
    );
    let v = d.ask("r2", "dns.save", args).await;
    assert_eq!(v["data"]["record"]["content"], "9.9.9.9", "{v}");
    let put = d.calls("PUT", "/client/v4/zones/z1/dns_records/rec1");
    assert_eq!(
        put[0].json(),
        json!({ "type": "A", "name": "a.com", "content": "9.9.9.9", "ttl": 1, "proxied": true })
    );
    assert_eq!(put[0].auth, "Bearer cf");
    let gone = json!({ "domain": "a.com", "record": { "id": "nope", "type": "A", "name": "a.com", "content": "1.1.1.1" }, "dryRun": true });
    let v = d.ask("r3", "dns.save", gone).await;
    assert!(v["error"].as_str().unwrap().contains("gone"), "{v}");
    let v = d
        .ask(
            "r4",
            "dns.delete",
            json!({ "domain": "a.com", "id": "rec1" }),
        )
        .await;
    assert_eq!(v["data"]["deleted"], true, "{v}");
    assert_eq!(
        d.calls("DELETE", "/client/v4/zones/z1/dns_records/rec1")
            .len(),
        1
    );
    let v = d
        .ask("r5", "dns.delete", json!({ "domain": "a.com", "id": " " }))
        .await;
    assert!(v["error"].as_str().unwrap().contains("which record"), "{v}");
    let v = d
        .ask("r6", "dns.records", json!({ "domain": "zzz.com" }))
        .await;
    assert_eq!(v["status"], "completed");
    d.h.drop().await;
}

fn workspace() -> Vec<(&'static str, Value)> {
    vec![
        (
            "/api/auth.test",
            json!({ "ok": true, "team": "Acme", "user": "bot" }),
        ),
        (
            "/api/conversations.list",
            json!({ "ok": true, "channels": [
                { "id": "C2", "name": "ops", "is_private": true, "is_member": false },
                { "id": "C1", "name": "builds", "is_private": false, "is_member": true }
            ] }),
        ),
        (
            "/api/chat.postMessage",
            json!({ "ok": true, "channel": "C1", "ts": "1.2" }),
        ),
    ]
}

async fn with_slack() -> Desk {
    let d = Desk::new(workspace()).await;
    // The scopes Slack reports for the bot decide which channels can be listed.
    let scopes = (
        200,
        json!({ "ok": true, "team": "Acme", "user": "bot" }),
        vec![("x-oauth-scopes", "channels:read,groups:read,chat:write")],
    );
    answer(&d.replies, "/api/auth.test", scopes);
    add(
        &d.h,
        "slack",
        "Team",
        json!({ "bot_token": "xoxb-secret", "default_channel": "#builds" }),
    )
    .await;
    d
}

#[tokio::test]
async fn the_channels_of_the_workspace_are_a_lookup_kept_for_a_minute() {
    let d = with_slack().await;
    let v = d.ask("r1", "slack.channels", json!({})).await;
    assert_eq!(v["status"], "completed", "{v}");
    let data = &v["data"];
    assert_eq!(
        (&data["team"], &data["defaultChannel"], &data["more"]),
        (&json!("Acme"), &json!("#builds"), &json!(false))
    );
    assert_eq!(
        data["channels"],
        json!([
            { "id": "C1", "name": "builds", "private": false, "member": true },
            { "id": "C2", "name": "ops", "private": true, "member": false }
        ])
    );
    // Asked again, Slack is not.
    let v = d.ask("r2", "slack.channels", json!({})).await;
    assert_eq!(v["data"], *data);
    assert_eq!(d.calls("POST", "/api/conversations.list").len(), 1);
    // The workspace of another organization is not shown.
    d.h.send(please(
        "tech",
        "r3",
        "other",
        "slack.channels",
        &json!({}),
        "",
    ))
    .await;
    let v = answered(&d.h, "tech", "other", "r3").await;
    assert_eq!(v["status"], "failed");
    assert!(!format!("{:?}", sent(&d.h, ANSWERS).await).contains("xoxb-secret"));
    // Other kinds of work need their own kind of connection.
    d.h.send(please(
        "intel",
        "r4",
        "demo",
        "github.repos",
        &json!({}),
        "",
    ))
    .await;
    let v = answered(&d.h, "intel", "demo", "r4").await;
    assert!(v["error"].as_str().unwrap().contains("No default"), "{v}");
    d.h.drop().await;
}

fn message(portal: &str, id: &str, channel: &str) -> Envelope {
    let values = json!({ "status": "queued", "channel": channel, "text": "Build 42 passed", "title": "Build", "link": "https://ci.example/42" });
    let data = json!({ "id": id, "title": "Build", "changed": ["status"], "source": null, "values": values });
    Envelope::new(
        &format!("{portal}.slack-messages.created"),
        portal,
        "demo",
        "asha@example.com",
        0,
        data,
    )
}

#[tokio::test]
async fn tech_posts_to_a_slack_channel_and_the_delivery_says_how_it_went() {
    let d = with_slack().await;
    d.h.send(message("tech", "m1", "C1")).await;
    let row =
        d.h.records
            .find_by_source("demo", "deliveries", "tech.slack-messages:m1")
            .await
            .unwrap()
            .unwrap();
    let row = json!(row.values);
    assert_eq!(
        (&row["channel"], &row["status"], &row["recipient"]),
        (&json!("slack"), &json!("sent"), &json!("C1")),
        "{row}"
    );
    let posted = d.calls("POST", "/api/chat.postMessage");
    assert!(
        posted[0].body.contains("Build+42+passed") || posted[0].body.contains("Build 42 passed"),
        "{}",
        posted[0].body
    );
    // The same event again posts nothing more.
    d.h.send(message("tech", "m1", "C1")).await;
    assert_eq!(d.calls("POST", "/api/chat.postMessage").len(), 1);
    // A channel Slack does not know fails with Slack's own words.
    answer(
        &d.replies,
        "/api/chat.postMessage",
        ok(json!({ "ok": false, "error": "channel_not_found" })),
    );
    d.h.send(message("tech", "m2", "C9")).await;
    let row =
        d.h.records
            .find_by_source("demo", "deliveries", "tech.slack-messages:m2")
            .await
            .unwrap()
            .unwrap();
    let row = json!(row.values);
    assert_eq!(row["status"], "failed", "{row}");
    assert!(
        row["error"].as_str().unwrap().contains("no channel"),
        "{row}"
    );
    d.h.drop().await;
}

#[tokio::test]
async fn people_use_the_run_route_when_they_manage_the_connection() {
    let (ctx, seen, _) = mock_live(godaddy().into_iter().map(|(p, v)| (p, ok(v))).collect()).await;
    let h = company(ctx).await;
    let body = json!({ "provider": "godaddy", "name": "DNS", "values": { "api_key": "k", "api_secret": "s" } });
    let (s, c) = by(
        &h,
        OWNER,
        Method::POST,
        "/api/o/acme/connections",
        Some(body),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    let id = c["id"].as_str().unwrap();
    let url = format!("/api/o/acme/connections/{id}/run");
    let go = |who: &'static str, body: Value| {
        let url = url.clone();
        let h = &h;
        async move { by(h, who, Method::POST, &url, Some(body)).await }
    };
    let (s, v) = go(
        OWNER,
        json!({ "kind": "dns.records", "args": { "domain": "a.com" } }),
    )
    .await;
    assert_eq!(
        (
            s,
            v["ok"].clone(),
            v["data"]["records"].as_array().map(Vec::len)
        ),
        (StatusCode::OK, json!(true), Some(2)),
        "{v}"
    );
    for who in [MEMBER, STRANGER] {
        let (s, _) = go(
            who,
            json!({ "kind": "dns.records", "args": { "domain": "a.com" } }),
        )
        .await;
        assert!(
            matches!(s, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND),
            "{who}: {s}"
        );
    }
    let (s, _) = h
        .call(
            Method::POST,
            &url,
            Some(json!({ "kind": "dns.domains" })),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // The wrong kind of work for this connection, and one nobody knows.
    for kind in ["slack.channels", "storage.upload", "nothing"] {
        let (s, v) = go(OWNER, json!({ "kind": kind })).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{kind}: {v}");
    }
    // A change by a person is written down with who did it.
    let rec = json!({ "type": "TXT", "name": "@", "content": "hello" });
    let (s, _) = go(
        OWNER,
        json!({ "kind": "dns.save", "args": { "domain": "a.com", "record": rec } }),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let row = h
        .records
        .coll("deliveries")
        .find_one(doc! { "values.channel": "change" })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        row.get_document("values")
            .unwrap()
            .get_str("requestedBy")
            .unwrap(),
        OWNER
    );
    assert!(seen.lock().unwrap().iter().any(|s| s.method == "PATCH"));
    h.drop().await;
}

#[tokio::test]
async fn an_ai_client_manages_dns_through_tools_with_a_yes_for_deletes() {
    let d = with_godaddy().await;
    let mut mcp = d.h.mcp().await;
    let names: Vec<String> = mcp
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    for n in [
        "list_dns_domains",
        "list_dns_records",
        "save_dns_record",
        "delete_dns_record",
        "list_slack_channels",
        "call_mcp_server_tool",
        "attach_vobiz_number",
    ] {
        assert!(names.contains(&n.to_owned()), "{n}");
    }
    let v = mcp
        .call("list_dns_domains", json!({ "org": "demo" }))
        .await
        .unwrap();
    assert_eq!(v["domains"][0]["name"], "a.com");
    let v = mcp
        .call(
            "list_dns_records",
            json!({ "org": "demo", "domain": "a.com" }),
        )
        .await
        .unwrap();
    assert_eq!(v["records"].as_array().unwrap().len(), 2);
    let rec = json!({ "org": "demo", "domain": "a.com", "type": "TXT", "name": "@", "content": "x", "reason": "Verify the domain." });
    let mut pre = rec.clone();
    pre["dry_run"] = json!(true);
    let v = mcp.call("save_dns_record", pre).await.unwrap();
    assert_eq!(v["action"], "create");
    assert!(d.calls("PATCH", RECORDS).is_empty());
    mcp.call("save_dns_record", rec).await.unwrap();
    assert_eq!(d.calls("PATCH", RECORDS).len(), 1);
    let del =
        json!({ "org": "demo", "domain": "a.com", "id": "A|@|1.1.1.1", "reason": "Old address." });
    assert!(
        mcp.call("delete_dns_record", del.clone())
            .await
            .unwrap_err()
            .contains("confirm")
    );
    let mut yes = del;
    yes["confirm"] = json!(true);
    mcp.call("delete_dns_record", yes).await.unwrap();
    assert_eq!(d.changes().await.len(), 2);
    // Without a connection of its kind, the tool says where to make one.
    let e = mcp
        .call("list_slack_channels", json!({ "org": "demo" }))
        .await
        .unwrap_err();
    assert!(e.contains("No Team chat connection"), "{e}");
    let e = mcp
        .call(
            "list_dns_records",
            json!({ "org": "demo", "domain": "a.com", "connection": "nope" }),
        )
        .await
        .unwrap_err();
    assert!(e.contains("No "), "{e}");
    d.h.drop().await;
}

#[test]
fn a_portal_may_only_ask_for_the_work_that_is_its_own() {
    use crate::requests_in::allowed;
    for kind in [
        "dns.domains",
        "dns.records",
        "dns.save",
        "dns.delete",
        "slack.channels",
        "storage.upload",
    ] {
        assert!(allowed("tech", kind), "{kind}");
    }
    assert!(
        allowed("communications", "vobiz.numbers") && allowed("communications", "slack.channels")
    );
    // Support lists the channels for its alert rules, and nothing else of the workspace.
    assert!(allowed("support", "slack.channels") && !allowed("support", "slack.history"));
    assert!(!allowed("support", "dns.records") && !allowed("support", "vobiz.numbers"));
    for kind in [
        "gmail.search",
        "slack.history",
        "github.issues",
        "github.readme",
        "mcp.call",
        "slack.channels",
    ] {
        assert!(allowed("intel", kind), "{kind}");
    }
    for (portal, kind) in [
        ("tech", "gmail.search"),
        ("tech", "data.find"),
        ("tech", "mcp.call"),
        ("tech", "vobiz.attach"),
        ("finance", "dns.save"),
        ("crm", "slack.channels"),
        ("crm", "gmail.search"),
        ("intel", "dns.delete"),
        ("intel", "data.find"),
        ("intel", "vobiz.apps"),
        ("communications", "dns.records"),
        ("crm", "nothing"),
        ("crm", "vobiz.apps"),
    ] {
        assert!(!allowed(portal, kind), "{portal} {kind}");
    }
    for portal in ["crm", "finance", "tech", "intel"] {
        assert!(
            allowed(portal, "analytics.track") && allowed(portal, "storage.upload"),
            "{portal}"
        );
    }
}

#[tokio::test]
async fn a_portal_that_may_not_ask_gets_no_work_done_and_no_key_goes_back() {
    let d = with_godaddy().await;
    d.h.send(please("crm", "x1", "demo", "dns.domains", &json!({}), ""))
        .await;
    let v = answered(&d.h, "crm", "demo", "x1").await;
    assert_eq!(v["status"], "failed", "{v}");
    assert!(v["error"].as_str().unwrap().contains("may not ask"), "{v}");
    d.h.send(please(
        "tech",
        "x2",
        "demo",
        "gmail.search",
        &json!({ "query": "a" }),
        "",
    ))
    .await;
    let v = answered(&d.h, "tech", "demo", "x2").await;
    assert!(v["error"].as_str().unwrap().contains("may not ask"), "{v}");
    assert!(d.calls("GET", "/v1/domains").is_empty());
    d.h.drop().await;

    // A provider that echoes the key in its answer: the answer is withheld, never sent.
    let leaky = json!([{ "type": "TXT", "name": "@", "data": "gd-secret", "ttl": 600 }]);
    let d = Desk::new(vec![
        ("/v1/domains", json!([{ "domain": "a.com" }])),
        (RECORDS, leaky),
    ])
    .await;
    add(
        &d.h,
        "godaddy",
        "DNS",
        json!({ "api_key": "gd-key", "api_secret": "gd-secret" }),
    )
    .await;
    let v = d
        .ask("y1", "dns.records", json!({ "domain": "a.com" }))
        .await;
    assert_eq!(v["status"], "failed", "{v}");
    assert!(v["error"].as_str().unwrap().contains("withheld"), "{v}");
    assert!(!format!("{:?}", sent(&d.h, ANSWERS).await).contains("gd-secret"));
    d.h.drop().await;
}
