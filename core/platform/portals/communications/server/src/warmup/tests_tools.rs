//! The MCP tools of the warm-up, as an admin and as a plain member use them.

use super::fakes::install;
use crate::tests::{ORG, world};
use portal_engine::testing::member_event;
use serde_json::{Value, json};

fn args(mut v: Value, confirmed: bool) -> Value {
    v["reason"] = json!("asked by the team");
    if confirmed {
        v["confirm"] = json!(true);
    }
    v
}

const TOOLS: [&str; 16] = [
    "get_warmup_dashboard",
    "list_warmup_mailboxes",
    "list_warmup_accounts",
    "get_warmup_plan",
    "search_warmup_log",
    "get_warmup_domains",
    "add_warmup_mailbox",
    "authorize_warmup_mailbox",
    "connect_warmup_gmail",
    "switch_warmup_mailbox",
    "set_warmup_mailbox_limits",
    "remove_warmup_mailbox",
    "save_warmup_plan",
    "renew_warmup_tag",
    "check_warmup_domain",
    "run_warmup_now",
];

#[tokio::test]
async fn the_assistant_runs_the_whole_warmup() {
    let (w, _, _) = world().await;
    let (fake, dns) = install(&w.h.records);
    fake.set_accounts(&[("g1", "ravi@acme.com"), ("g2", "meera@acme.com")], &[]);
    dns.healthy("acme.com");
    w.h.send(member_event(
        ORG,
        "boss@acme.com",
        "admin",
        &["communications"],
        1,
    ))
    .await;
    let mut mcp = w.h.mcp_as(ORG, "boss@acme.com", true).await;
    let listed: Vec<String> = mcp
        .tools()
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    for name in TOOLS {
        assert!(listed.iter().any(|n| n == name), "{name}");
    }

    let accounts = mcp.call("list_warmup_accounts", json!({})).await.unwrap();
    assert_eq!(accounts["gmail"].as_array().unwrap().len(), 2);
    assert_eq!(accounts["gmail"][0]["warmup"], "ready");

    // A mailbox that did not give its permission is signed in from here, and cannot join before.
    fake.set_warmup("g2", "reauthorize");
    let refused = mcp
        .call(
            "add_warmup_mailbox",
            args(json!({ "connection": "g2", "kind": "gmail" }), false),
        )
        .await;
    assert!(refused.is_err());
    let going = mcp
        .call(
            "authorize_warmup_mailbox",
            args(json!({ "connection": "g2" }), false),
        )
        .await
        .unwrap();
    assert_eq!(going["url"], "https://accounts.google.com/authorize");
    let more = json!({ "like": "g1", "name": "Sales" });
    mcp.call("connect_warmup_gmail", args(more, false))
        .await
        .unwrap();
    assert!(
        mcp.call("authorize_warmup_mailbox", json!({ "connection": "g2" }))
            .await
            .is_err(),
        "a change needs its reason"
    );
    assert!(
        mcp.call(
            "authorize_warmup_mailbox",
            args(json!({ "connection": "nope" }), false)
        )
        .await
        .is_err()
    );
    fake.set_warmup("g2", "ready");
    let added = mcp
        .call(
            "add_warmup_mailbox",
            args(json!({ "connection": "g1", "kind": "gmail" }), false),
        )
        .await
        .unwrap();
    let id = added["id"].as_str().unwrap().to_owned();
    let bad = mcp
        .call(
            "add_warmup_mailbox",
            args(json!({ "connection": "nope", "kind": "gmail" }), false),
        )
        .await;
    assert!(bad.is_err());
    mcp.call(
        "add_warmup_mailbox",
        args(json!({ "connection": "g2", "kind": "gmail" }), false),
    )
    .await
    .unwrap();
    // A change needs its reason.
    assert!(
        mcp.call(
            "switch_warmup_mailbox",
            json!({ "mailboxId": id, "on": true })
        )
        .await
        .is_err()
    );
    let on = mcp
        .call(
            "switch_warmup_mailbox",
            args(json!({ "mailboxId": id, "on": true }), false),
        )
        .await
        .unwrap();
    assert_eq!(on["status"], "warming");
    let limits = json!({ "mailboxId": id, "limits": { "maxPerDay": 3, "replyRate": 10, "languages": ["hindi"] } });
    let r = mcp
        .call("set_warmup_mailbox_limits", args(limits, false))
        .await
        .unwrap();
    assert_eq!(
        (r["maxPerDay"].clone(), r["languages"].clone()),
        (json!(3), json!(["hindi"]))
    );
    let list = mcp.call("list_warmup_mailboxes", json!({})).await.unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 2);

    let plan = mcp.call("get_warmup_plan", json!({})).await.unwrap();
    let mut next = json!({ "startPerDay": 4, "rampPerDay": 1, "maxPerDay": 30, "replyRate": 25, "weekdaysOnly": true,
        "windowStart": "10:00", "windowEnd": "16:00", "timezone": "UTC", "label": "Team", "languages": ["english"], "pauseFailureRate": 5 });
    let saved = mcp
        .call("save_warmup_plan", args(next.clone(), false))
        .await
        .unwrap();
    assert_eq!(
        (saved["startPerDay"].clone(), saved["tag"].clone()),
        (json!(4), plan["tag"].clone())
    );
    next["windowEnd"] = json!("09:00");
    assert!(
        mcp.call("save_warmup_plan", args(next, false))
            .await
            .is_err()
    );
    let renew = json!({});
    assert!(
        mcp.call("renew_warmup_tag", args(renew.clone(), false))
            .await
            .is_err(),
        "asks the user first"
    );
    let renewed = mcp
        .call("renew_warmup_tag", args(renew, true))
        .await
        .unwrap();
    assert_ne!(renewed["tag"], plan["tag"]);

    let checked = mcp
        .call(
            "check_warmup_domain",
            args(json!({ "domain": "acme.com" }), false),
        )
        .await
        .unwrap();
    assert_eq!(checked["domain"]["score"], 100);
    assert!(
        mcp.call(
            "check_warmup_domain",
            args(json!({ "domain": "other.com" }), false)
        )
        .await
        .is_err()
    );
    let domains = mcp.call("get_warmup_domains", json!({})).await.unwrap();
    assert_eq!(domains["items"][0]["score"], 100);
    let dash = mcp
        .call("get_warmup_dashboard", json!({ "days": 7 }))
        .await
        .unwrap();
    assert_eq!(
        (
            dash["mailboxes"]["total"].clone(),
            dash["chart"].as_array().unwrap().len()
        ),
        (json!(2), 7)
    );
    let log = mcp
        .call(
            "search_warmup_log",
            json!({ "kind": "send", "page": 1, "pageSize": 10, "search": "x", "dir": "asc" }),
        )
        .await
        .unwrap();
    assert_eq!(log["total"], 0);
    assert!(
        mcp.call("search_warmup_log", json!({ "status": "lost" }))
            .await
            .is_err()
    );

    // Making mail go out and removing ask the user first.
    let run = json!({ "mailboxId": id });
    assert!(
        mcp.call("run_warmup_now", args(run.clone(), false))
            .await
            .is_err()
    );
    let ran = mcp.call("run_warmup_now", args(run, true)).await.unwrap();
    assert_eq!(ran["sent"], 0, "no other mailbox is on to write to");
    let gone = json!({ "mailboxId": id });
    assert!(
        mcp.call("remove_warmup_mailbox", args(gone.clone(), false))
            .await
            .is_err()
    );
    let r = mcp
        .call("remove_warmup_mailbox", args(gone, true))
        .await
        .unwrap();
    assert_eq!(r["removed"], true);
    w.h.drop().await;
}

#[tokio::test]
async fn a_member_who_is_not_an_admin_cannot_use_the_tools() {
    let (w, _, _) = world().await;
    // The organization lets every member use AI apps; the warm-up tools are still for owners and admins.
    let everyone = mongodb::bson::doc! { "_id": ORG, "who": "everyone", "version": 1_i64 };
    let settings =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>("_mcp_settings");
    settings.insert_one(everyone).await.unwrap();
    let mut asha = w.h.mcp_as(ORG, "asha@acme.com", true).await;
    for (name, body) in [
        ("get_warmup_dashboard", json!({})),
        ("list_warmup_mailboxes", json!({})),
        ("get_warmup_plan", json!({})),
        (
            "add_warmup_mailbox",
            args(json!({ "connection": "g1", "kind": "gmail" }), true),
        ),
        ("renew_warmup_tag", args(json!({}), true)),
    ] {
        let said = asha.call(name, body).await;
        assert!(said.is_err(), "{name}: {said:?}");
    }
    w.h.drop().await;
}
