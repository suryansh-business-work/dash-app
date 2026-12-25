//! The Slack workspace end to end against MongoDB; Integrations is played by the test.

use crate::asks::{ANSWER, ASKS};
use crate::desk_tests::id;
use crate::slack::STATE;
use crate::tests::{ORG, World, world};
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::testing::{member_event, org_event, sso};
use serde_json::{Value, json};
use std::time::Duration;

/// Plays Integrations for the next question and returns what was asked.
pub async fn reply(w: &World, org: &str, answer: Result<Value, &str>) -> Value {
    let db = &w.h.records.db;
    for _ in 0..600 {
        let waiting = db
            .collection::<Document>(ASKS)
            .find_one(doc! { "orgId": org, "status": "queued" })
            .await
            .unwrap();
        if let Some(row) = waiting {
            let id = row.get_str("_id").unwrap();
            let values = match &answer {
                Ok(data) => json!({ "status": "completed", "data": data }),
                Err(why) => json!({ "status": "failed", "error": why }),
            };
            let source = format!("communications.provider-requests:{id}");
            let data = json!({ "id": "a", "title": "x", "values": values, "source": source });
            let asked = request(w, id).await;
            let mut false_one = data.clone();
            false_one["values"] = json!({ "status": "completed", "data": { "forged": true } });
            // Another organization's answer, and one that is not from Integrations, change nothing.
            let ev = |from: &str, org: &str, data: Value| {
                Envelope::new(ANSWER, from, org, "integrations@events", 1, data)
            };
            w.h.send(ev("integrations", "globex", false_one.clone()))
                .await;
            w.h.send(ev("marketing", org, false_one)).await;
            w.h.send(ev("integrations", org, data)).await;
            return asked;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("nothing was asked");
}

async fn request(w: &World, id: &str) -> Value {
    let rows = w.h.records.db.collection::<Document>(OUTBOX);
    let told = doc! { "routingKey": "communications.provider-requests.created" };
    // The question is written a moment before its event.
    for _ in 0..100 {
        let mut cursor = rows.find(told.clone()).await.unwrap();
        while cursor.advance().await.unwrap() {
            let row = cursor.deserialize_current().unwrap();
            let ev: Value = serde_json::from_str(row.get_str("body").unwrap()).unwrap();
            if ev["data"]["id"] == id {
                assert_eq!(ev["data"]["values"]["secret"], true);
                return ev["data"]["values"].clone();
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the request was not told");
}

async fn asked(w: &World) -> u64 {
    let rows = w.h.records.db.collection::<Document>(OUTBOX);
    rows.count_documents(doc! { "routingKey": "communications.provider-requests.created" })
        .await
        .unwrap()
}

fn channel(id: &str, name: &str) -> Value {
    json!({ "id": id, "name": name, "private": false, "joined": true, "people": 3, "topic": "Today" })
}

fn look(channels: &[Value]) -> Value {
    let may = |scope: &str, granted: bool| json!({ "scope": scope, "what": scope, "needed": false, "granted": granted });
    json!({ "team": "Acme", "bot": "alerts", "more": false, "channels": channels,
        "permissions": [may("channels:read", true), may("groups:read", false)] })
}

async fn synced(w: &World, channels: &[Value]) -> Value {
    let (r, _) = tokio::join!(
        w.post("/slack/workspace", json!({})),
        reply(w, ORG, Ok(look(channels)))
    );
    assert_eq!(r.0, StatusCode::OK, "{}", r.1);
    r.1
}

async fn list(w: &World) -> Vec<Value> {
    let (_, r) = w.get("/m/slack-channels?pageSize=100&sort=name").await;
    r["items"].as_array().unwrap().clone()
}

fn named<'a>(all: &'a [Value], name: &str) -> &'a Value {
    all.iter().find(|r| r["values"]["name"] == name).unwrap()
}

#[tokio::test]
async fn the_channels_follow_the_workspace() {
    let (w, _, _) = world().await;
    let (_, nothing) = w.get("/slack/workspace").await;
    assert_eq!(
        nothing,
        json!({ "team": "", "bot": "", "permissions": [], "readAt": null, "error": "", "more": false })
    );
    // One was typed by hand; it gets its id and keeps what was decided here.
    w.seed(
        "slack-channels",
        json!({ "name": "support", "purpose": "Tickets", "alerts": ["support"], "active": false }),
    )
    .await;
    let mut secret = channel("C03", "équipe-1");
    secret["private"] = json!(true);
    let r = synced(
        &w,
        &[
            channel("C01", "support"),
            channel("C02", "ops"),
            secret.clone(),
        ],
    )
    .await;
    assert_eq!(
        (&r["team"], &r["channels"], &r["skipped"]),
        (&json!("Acme"), &json!(3), &json!([]))
    );
    assert!(r["readAt"].is_string());
    let all = list(&w).await;
    assert_eq!(all.len(), 3);
    let support = &named(&all, "support")["values"];
    assert_eq!(
        (
            &support["channelId"],
            &support["purpose"],
            &support["active"],
            &support["people"]
        ),
        (&json!("C01"), &json!("Tickets"), &json!(false), &json!(3))
    );
    assert_eq!(named(&all, "ops")["values"]["topic"], "Today");
    assert_eq!(named(&all, "équipe-1")["values"]["topic"], Value::Null);

    // Nothing changed: nothing is written. Then one is renamed and one is gone; the private one is not listed
    // because the bot may not see private channels any more, which says nothing about it.
    let versions: Vec<Value> = all.iter().map(|r| r["version"].clone()).collect();
    synced(
        &w,
        &[channel("C01", "support"), channel("C02", "ops"), secret],
    )
    .await;
    let again: Vec<Value> = list(&w)
        .await
        .iter()
        .map(|r| r["version"].clone())
        .collect();
    assert_eq!(versions, again);
    synced(&w, &[channel("C01", "help")]).await;
    let all = list(&w).await;
    assert_eq!(all.len(), 3);
    assert_eq!(named(&all, "help")["id"], named(&all, "help")["id"]);
    assert_eq!(named(&all, "help")["values"]["purpose"], "Tickets");
    assert_eq!(named(&all, "ops")["values"]["archived"], true);
    assert_eq!(named(&all, "équipe-1")["values"]["archived"], false);
    // A list that was cut short says nothing about what is missing, and a name another record holds is told.
    let mut part = look(&[channel("C09", "help")]);
    part["more"] = json!(true);
    let (r, _) = tokio::join!(
        w.post("/slack/workspace", json!({})),
        reply(&w, ORG, Ok(part))
    );
    assert_eq!(r.1["skipped"], json!(["help"]), "{}", r.1);
    assert_eq!(named(&list(&w).await, "help")["values"]["archived"], false);

    // What Slack refuses is told and kept.
    let (r, _) = tokio::join!(
        w.post("/slack/workspace", json!({})),
        reply(&w, ORG, Err("Slack refused the bot token."))
    );
    assert_eq!(
        (r.0, &r.1["error"]),
        (
            StatusCode::BAD_REQUEST,
            &json!("Slack refused the bot token.")
        )
    );
    let (_, v) = w.get("/slack/workspace").await;
    assert_eq!(
        (&v["error"], &v["team"]),
        (&json!("Slack refused the bot token."), &json!("Acme"))
    );
    let left = w.h.records.db.collection::<Document>(ASKS);
    assert_eq!(left.count_documents(doc! {}).await.unwrap(), 0);
    w.h.drop().await;
}

#[tokio::test]
async fn a_workspace_is_read_again_after_an_hour() {
    let (w, _, _) = world().await;
    crate::slack::sweep(&w.h.records)
        .await
        .map_err(|e| e.message)
        .unwrap();
    assert_eq!(asked(&w).await, 0, "nobody connected Slack yet");
    synced(&w, &[channel("C01", "support")]).await;
    let hours_ago = DateTime::from_millis(DateTime::now().timestamp_millis() - 7_200_000);
    w.h.records
        .db
        .collection::<Document>(STATE)
        .update_one(
            doc! { "_id": ORG },
            doc! { "$set": { "readAt": hours_ago } },
        )
        .await
        .unwrap();
    let all = [channel("C01", "support"), channel("C02", "ops")];
    let sweep = crate::slack::sweep(&w.h.records);
    let (done, _) = tokio::join!(sweep, reply(&w, ORG, Ok(look(&all))));
    done.map_err(|e| e.message).unwrap();
    assert_eq!(list(&w).await.len(), 2);
    crate::slack::sweep(&w.h.records)
        .await
        .map_err(|e| e.message)
        .unwrap();
    assert_eq!(asked(&w).await, 2, "not again so soon");
    w.h.drop().await;
}

#[tokio::test]
async fn owners_and_admins_manage_channels() {
    let (w, _, _) = world().await;
    let ops = json!({ "name": " #Ops ", "topic": "Today", "private": false });
    for (path, body) in [
        ("/slack/channels", ops.clone()),
        ("/slack/channels/x/do/archive", json!({})),
    ] {
        assert_eq!(w.post(path, body).await.0, StatusCode::FORBIDDEN, "{path}");
    }
    for (field, body) in [
        ("name", json!({ "name": "two words" })),
        ("name", json!({ "name": "#" })),
        ("topic", json!({ "name": "ops", "topic": "x".repeat(251) })),
    ] {
        let (s, v) = w.boss(Method::POST, "/slack/channels", Some(body)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["fields"][field].is_string(), "{v}");
    }
    let ((s, v), asked) = tokio::join!(
        w.boss(Method::POST, "/slack/channels", Some(ops)),
        reply(
            &w,
            ORG,
            Ok(json!({ "channel": channel("C02", "ops"), "note": "The topic was not set." }))
        )
    );
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["note"], "The topic was not set.");
    assert_eq!(
        (&asked["kind"], &asked["args"]),
        (
            &json!("slack.create"),
            &json!({ "name": "ops", "topic": "Today", "private": false })
        )
    );
    let path = format!("/slack/channels/{}/do", id(&v["record"]));
    let act = async |what: &str, body: Value, answer: Value| {
        let at = format!("{path}/{what}");
        let ((s, v), asked) = tokio::join!(
            w.boss(Method::POST, &at, Some(body)),
            reply(&w, ORG, Ok(answer))
        );
        assert_eq!(s, StatusCode::OK, "{what}: {v}");
        (v, asked["args"].clone())
    };
    let (v, args) = act(
        "rename",
        json!({ "name": "Operations" }),
        json!({ "channel": channel("C02", "operations") }),
    )
    .await;
    assert_eq!(v["record"]["values"]["name"], "operations");
    assert_eq!(args, json!({ "channel": "C02", "name": "operations" }));
    let mut quiet = channel("C02", "operations");
    quiet["topic"] = json!("");
    let (v, _) = act("topic", json!({ "topic": "" }), json!({ "channel": quiet })).await;
    assert_eq!(v["record"]["values"]["topic"], Value::Null);
    let (_, args) = act("join", json!({}), json!({ "channel": quiet })).await;
    assert_eq!(args, json!({ "channel": "C02" }));
    let people = json!({ "emails": ["Asha@acme.com", " asha@acme.com ", ""] });
    let (v, args) = act("invite", people, json!({ "invited": 1 })).await;
    assert_eq!(
        (&v["invited"], &args["emails"]),
        (&json!(1), &json!(["asha@acme.com"]))
    );
    for emails in [json!([]), json!(["asha"])] {
        let body = Some(json!({ "emails": emails }));
        let (s, v) = w.boss(Method::POST, &format!("{path}/invite"), body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["fields"]["emails"].is_string());
    }
    let (v, _) = act("archive", json!({}), json!({ "archived": true })).await;
    assert_eq!(v["record"]["values"]["archived"], true);
    let (s, _) = w
        .boss(Method::POST, &format!("{path}/explode"), Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // A channel typed by hand has no id at Slack yet.
    let typed = w.seed("slack-channels", json!({ "name": "typed" })).await;
    let (s, v) = w
        .boss(
            Method::POST,
            &format!("/slack/channels/{typed}/do/join"),
            Some(json!({})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("Refresh"));
    w.h.drop().await;
}

async fn posted(w: &World, text: &str, ts: &str) -> String {
    let values = json!({ "title": text, "channel": "C01", "text": text, "status": "queued" });
    let (s, r) = w
        .post("/m/slack-messages", json!({ "values": values }))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    let id = id(&r);
    let sent = json!({ "status": "sent", "reference": format!("C01/{ts}"), "link": "https://acme.slack.com/p1", "sentAt": "2026-12-11T10:00:00Z" });
    w.answer("slack-messages", &id, 1, sent).await;
    id
}

#[tokio::test]
async fn reads_a_channel_and_who_posted_may_change_it() {
    let (w, _, _) = world().await;
    let mut secret = channel("C03", "board");
    secret["private"] = json!(true);
    synced(&w, &[channel("C01", "support"), secret]).await;
    let all = list(&w).await;
    let support = id(named(&all, "support"));
    let board = id(named(&all, "board"));
    let own = posted(&w, "Hello", "2.1").await;
    let said = json!({ "channel": {}, "next": "n2", "items": [
        { "ts": "3.1", "who": "Ravi", "ours": false, "text": "Hi" },
        { "ts": "2.1", "who": "Alerts", "ours": true, "text": "Hello" },
        { "ts": "1.1", "who": "Alerts", "ours": true, "text": "From an alert" }] });
    let path = format!("/slack/channels/{support}/history?before=n1&thread=3.1");
    let ((s, v), asked) = tokio::join!(w.get(&path), reply(&w, ORG, Ok(said.clone())));
    assert_eq!(s, StatusCode::OK, "{v}");
    let mine = |v: &Value| -> Vec<bool> {
        let items = v["items"].as_array().unwrap();
        items.iter().map(|m| m["mine"] == true).collect()
    };
    assert_eq!(
        (mine(&v), &v["next"]),
        (vec![false, true, false], &json!("n2"))
    );
    assert_eq!(
        asked["args"],
        json!({ "channel": "C01", "before": "n1", "thread": "3.1", "private": false })
    );
    let (r, _) = tokio::join!(w.boss(Method::GET, &path, None), reply(&w, ORG, Ok(said)));
    assert_eq!(mine(&r.1), [false, true, true], "an admin may change all");
    // A private channel is for owners and admins.
    let private = format!("/slack/channels/{board}/history");
    assert_eq!(w.get(&private).await.0, StatusCode::FORBIDDEN);

    let at = |ts: &str| format!("/slack/channels/{support}/messages/{ts}");
    let hers = at("2.1");
    let edit = Some(json!({ "text": " Hello all " }));
    let (s, _) = w.call(Method::PUT, &at("1.1"), edit.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "not hers");
    let long = Some(json!({ "text": "x".repeat(4001) }));
    let (s, _) = w.call(Method::PUT, &hers, long).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (r, asked) = tokio::join!(
        w.call(Method::PUT, &hers, edit),
        reply(&w, ORG, Ok(json!({})))
    );
    assert_eq!(r.1["record"]["values"]["text"], "Hello all", "{}", r.1);
    assert!(r.1["record"]["values"]["editedAt"].is_string());
    assert_eq!(
        asked["args"],
        json!({ "channel": "C01", "ts": "2.1", "text": "Hello all" })
    );
    // What Slack refuses leaves the record as it is.
    let (r, _) = tokio::join!(
        w.call(Method::DELETE, &hers, None),
        reply(&w, ORG, Err("Slack: that message is no longer there."))
    );
    assert_eq!(r.0, StatusCode::BAD_REQUEST);
    let (_, now) = w.get(&format!("/m/slack-messages/{own}")).await;
    assert_eq!(now["values"]["status"], "sent");
    let (r, _) = tokio::join!(
        w.call(Method::DELETE, &hers, None),
        reply(&w, ORG, Ok(json!({})))
    );
    assert_eq!(r.1["record"]["values"]["status"], "deleted", "{}", r.1);
    // The report of its sending comes once more: it stays deleted.
    let sent =
        json!({ "status": "sent", "reference": "C01/2.1", "link": "https://acme.slack.com/p1" });
    w.answer("slack-messages", &own, 1, sent).await;
    let (_, now) = w.get(&format!("/m/slack-messages/{own}")).await;
    assert_eq!(now["values"]["status"], "deleted");
    // An admin takes back one that has no record here.
    let path = at("1.1");
    let (r, _) = tokio::join!(
        w.boss(Method::DELETE, &path, None),
        reply(&w, ORG, Ok(json!({})))
    );
    assert_eq!((r.0, &r.1["record"]), (StatusCode::OK, &Value::Null));
    w.h.drop().await;
}

#[tokio::test]
async fn another_organization_sees_and_changes_nothing() {
    let (w, _, _) = world().await;
    synced(&w, &[channel("C01", "support")]).await;
    let support = id(&list(&w).await[0]);
    posted(&w, "Hello", "2.1").await;
    w.h.send(org_event("globex", 1, "Globex")).await;
    let eve = member_event("globex", "eve@globex.com", "owner", &["communications"], 1);
    w.h.send(eve).await;
    let eve = sso("eve@globex.com", false);
    let before = asked(&w).await;
    for (method, path, status) in [
        (
            Method::GET,
            format!("/slack/channels/{support}/history"),
            404,
        ),
        (
            Method::POST,
            format!("/slack/channels/{support}/do/archive"),
            404,
        ),
        (
            Method::DELETE,
            format!("/slack/channels/{support}/messages/2.1"),
            404,
        ),
        (Method::GET, "/slack/workspace".into(), 200),
    ] {
        let body = (method == Method::POST).then(|| json!({}));
        let at = format!("/api/o/globex{path}");
        let (s, v) =
            w.h.call(method.clone(), &at, body.clone(), Some(&eve))
                .await;
        assert_eq!(s.as_u16(), status, "{path}: {v}");
        assert_eq!(v["team"].as_str().unwrap_or_default(), "", "{path}");
        let at = format!("/api/o/{ORG}{path}");
        let (s, _) = w.h.call(method, &at, body, Some(&eve)).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
    }
    assert_eq!(asked(&w).await, before, "nothing was asked of Slack");
    w.h.drop().await;
}

#[tokio::test]
async fn agents_work_with_slack_for_admins() {
    let (w, _, _) = world().await;
    synced(&w, &[channel("C01", "support")]).await;
    let support = id(&list(&w).await[0]);
    w.boss(Method::GET, "/slack/workspace", None).await;
    let mut mcp = w.h.mcp_as(ORG, "boss@acme.com", true).await;
    let v = mcp.call("get_slack_workspace", json!({})).await.unwrap();
    assert_eq!(v["team"], "Acme");
    let args = json!({ "channelRecord": support });
    let (v, _) = tokio::join!(
        mcp.call("read_slack_channel", args),
        reply(&w, ORG, Ok(json!({ "items": [], "next": "" })))
    );
    assert_eq!(v.unwrap()["items"], json!([]));
    let args = json!({ "reason": "New on Slack" });
    let (v, _) = tokio::join!(
        mcp.call("sync_slack_channels", args),
        reply(&w, ORG, Ok(look(&[channel("C01", "support")])))
    );
    assert_eq!(v.unwrap()["channels"], 1);
    let create = json!({ "action": "create", "change": { "name": "ops" }, "reason": "Asked for", "confirm": true });
    let made = json!({ "channel": channel("C02", "ops") });
    let (v, _) = tokio::join!(
        mcp.call("manage_slack_channel", create),
        reply(&w, ORG, Ok(made))
    );
    assert_eq!(v.unwrap()["record"]["values"]["name"], "ops");
    let join = json!({ "action": "join", "channelRecord": support, "reason": "Asked for", "confirm": true });
    let (v, asked) = tokio::join!(
        mcp.call("manage_slack_channel", join),
        reply(&w, ORG, Ok(json!({ "channel": channel("C01", "support") })))
    );
    assert!(v.is_ok());
    assert_eq!(asked["kind"], "slack.join");
    let gone = json!({ "channelRecord": support, "ts": "1.1", "text": " ", "reason": "Asked for", "confirm": true });
    let (v, asked) = tokio::join!(
        mcp.call("change_slack_message", gone),
        reply(&w, ORG, Ok(json!({})))
    );
    assert!(v.is_ok());
    assert_eq!(asked["kind"], "slack.delete");
    w.h.drop().await;
}
