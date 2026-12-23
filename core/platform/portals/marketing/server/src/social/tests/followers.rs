//! The people of the social accounts and messages to them.

use super::{BAD, BUSY, NO};
use crate::social::followers::{self, Follower, reach};
use crate::social::{DAY, chats::Chat};
use crate::tests::{ORG, World, world_of};
use crate::util::{instant, now_ms};
use axum::http::Method;
use serde_json::{Value, json};

const LIST: &str = "/social/followers";
const SETTINGS: &str = "/social/followers/settings";

impl World {
    async fn wrote(&self, id: &str, person: &str, handle: &str, at: i64) {
        self.hear(
            "messages.created",
            json!({ "connection": "c1", "network": "instagram", "message": id, "person": person, "name": handle.to_uppercase(),
                "handle": handle, "text": "Hello", "files": [], "out": false, "at": instant(at) }),
        )
        .await;
    }

    async fn people(&self, query: &str) -> Value {
        self.see(&format!("{LIST}{query}")).await
    }

    /// The id of the follower with this handle.
    async fn who(&self, handle: &str) -> String {
        let v = self.people("").await;
        let all = v["followers"].as_array().unwrap();
        let f = all
            .iter()
            .find(|f| f["handle"] == handle)
            .unwrap_or_else(|| panic!("{handle}: {v}"));
        f["id"].as_str().unwrap().to_owned()
    }

    async fn settle_followers(&self, change: Value) {
        let mut s = self.see(SETTINGS).await;
        for (k, x) in change.as_object().unwrap() {
            s[k] = x.clone();
        }
        self.ok(&self.owner, Method::PUT, SETTINGS, Some(s)).await;
    }
}

async fn ready() -> World {
    let w = world_of(true).await;
    w.account("c1", "instagram", json!({})).await;
    w.wrote("m1", "p1", "asha", now_ms()).await;
    w
}

#[tokio::test]
async fn people_who_wrote_and_people_of_a_file() {
    let w = ready().await;
    let v = w.people("").await;
    assert_eq!(v["total"], 1, "{v}");
    let a = &v["followers"][0];
    assert_eq!(
        (a["reach"].as_str(), a["reason"].as_str()),
        (Some("now"), Some("ready"))
    );
    assert_eq!(a["sources"], json!(["chat"]));
    assert!(a["windowClosesAt"].is_string());
    let acc = &v["accounts"][0];
    assert_eq!(
        (
            acc["listed"].as_i64(),
            acc["reachable"].as_i64(),
            acc["canMessage"].as_bool()
        ),
        (Some(1), Some(1), Some(true))
    );
    // Reading again changes nothing.
    assert_eq!(w.people("").await["total"], 1);

    let file = json!({ "account": "c1", "fileName": "followers.json", "people": [
        { "handle": "@asha" }, { "handle": "bo", "name": "Bo", "followedAt": "2026-01-02T00:00:00Z" },
        { "url": "https://social.test/cy/" }, { "handle": "" }, { "handle": "bo" }, { "handle": "no way" },
    ] });
    let r = w.act("/social/followers/import", file).await;
    assert_eq!(
        (
            r["added"].as_i64(),
            r["returned"].as_i64(),
            r["skipped"].as_i64(),
            r["found"].as_i64()
        ),
        (Some(2), Some(0), Some(3), Some(6))
    );
    let v = w.people("?reach=by_hand").await;
    assert_eq!(v["total"], 2);
    assert_eq!(v["followers"][0]["reason"], "never_wrote");
    assert_eq!(w.people("?source=file").await["total"], 3);
    assert_eq!(w.people("?search=BO").await["total"], 1);
    assert_eq!(w.people("?account=c1&reach=now").await["counts"]["now"], 1);

    // The whole list now: who is not in it left; asha wrote, and stays.
    let only = json!({ "account": "c1", "fileName": "f2.csv", "people": [{ "handle": "asha" }], "replace": true });
    assert_eq!(w.act("/social/followers/import", only).await["left"], 2);
    let left = w.people("?state=left").await;
    assert_eq!(left["total"], 2);
    assert_eq!(left["followers"][0]["reach"], "none");
    assert_eq!(w.people("").await["accounts"][0]["left30Days"], 2);
    let back = json!({ "account": "c1", "fileName": "f3.csv", "people": [{ "handle": "bo" }] });
    assert_eq!(w.act("/social/followers/import", back).await["returned"], 1);
    let reads = w.see("/social/followers/imports").await;
    assert_eq!(reads["reads"].as_array().unwrap().len(), 3);
    assert!(w.people("").await["accounts"][0]["lastFile"]["fileName"].is_string());

    w.bar(
        "/social/followers/import",
        json!({ "account": "c1", "people": [] }),
        BAD,
    )
    .await;
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/social/followers/import",
            Some(json!({ "account": "nope", "people": [{ "handle": "x" }] })),
        )
        .await;
    assert_eq!(s.as_u16(), 404);
    w.strangers(&[
        LIST,
        SETTINGS,
        "/social/followers/messages",
        "/social/followers/imports",
    ])
    .await;
}

#[tokio::test]
async fn one_message_now_or_by_hand() {
    let w = ready().await;
    let file =
        json!({ "account": "c1", "people": [{ "handle": "bo", "url": "https://social.test/bo" }] });
    w.act("/social/followers/import", file).await;
    let (asha, bo) = (w.who("asha").await, w.who("bo").await);

    let r = w
        .act(
            &format!("{LIST}/{asha}/message"),
            json!({ "text": "Hi {handle}" }),
        )
        .await;
    assert_eq!(r["message"]["status"], "sent");
    assert_eq!(r["message"]["way"], "direct");
    assert!(r["action"]["id"].is_string());
    let r = w
        .bar(
            &format!("{LIST}/{bo}/message"),
            json!({ "text": "Hi" }),
            BUSY,
        )
        .await;
    assert!(r.to_string().contains("never wrote"), "{r}");
    w.bar(
        &format!("{LIST}/{asha}/message"),
        json!({ "text": "" }),
        BAD,
    )
    .await;
    let r = w
        .act(
            &format!("{LIST}/{bo}/by-hand"),
            json!({ "text": "Wrote in the app" }),
        )
        .await;
    assert_eq!(r["profile"], "https://social.test/bo");
    let v = w.people("").await;
    let a = v["followers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["handle"] == "asha")
        .unwrap()
        .clone();
    assert_eq!(a["messagesSent"], 1);

    w.act(&format!("{LIST}/{bo}"), json!({ "doNotMessage": true }))
        .await;
    w.bar(
        &format!("{LIST}/{bo}/by-hand"),
        json!({ "text": "Again" }),
        BUSY,
    )
    .await;
    let log = w.see("/social/followers/messages?way=by_hand").await;
    assert_eq!(log["total"], 1);
    assert_eq!(w.see("/social/followers/messages").await["total"], 2);
    assert!(log["messages"][0]["finishedAt"].is_string());
}

#[tokio::test]
async fn many_at_once_with_pauses_limits_and_reasons() {
    let w = ready().await;
    w.wrote("m2", "p2", "bo", now_ms()).await;
    let old = now_ms() - 3 * DAY;
    w.wrote("m3", "p3", "cy", old).await;
    let (asha, bo, cy) = (w.who("asha").await, w.who("bo").await, w.who("cy").await);
    let body = |ids: &[&str], dry: bool| json!({ "ids": ids, "text": "News for {first_name}", "dryRun": dry });

    // Off until an owner or admin switches it on.
    let (s, _) = w
        .call(
            &w.owner,
            Method::POST,
            "/social/followers/bulk",
            Some(body(&[&asha], false)),
        )
        .await;
    assert_eq!(s, BAD);
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            SETTINGS,
            Some(json!({ "bulkEnabled": true })),
        )
        .await;
    assert_eq!(s, NO);
    let bad = json!({ "bulkEnabled": true, "bulkMax": 0, "bulkGapSeconds": 1, "personGapDays": 400, "accountDailyLimit": 0 });
    let r = w
        .refused(&w.owner, Method::PUT, SETTINGS, Some(bad), BAD)
        .await;
    assert_eq!(r["fields"].as_object().map(|f| f.len()), Some(4), "{r}");
    w.settle_followers(json!({ "bulkEnabled": true, "bulkGapSeconds": 600, "personGapDays": 0 }))
        .await;
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            "/social/followers/bulk",
            Some(body(&[&asha], false)),
        )
        .await;
    assert_eq!(s, NO);

    let ids = [asha.as_str(), bo.as_str(), cy.as_str(), "missing"];
    let dry = w
        .ok(
            &w.owner,
            Method::POST,
            "/social/followers/bulk",
            Some(body(&ids, true)),
        )
        .await;
    assert_eq!(
        (dry["queued"].as_i64(), dry["batch"].is_null()),
        (Some(2), true)
    );
    let reasons: Vec<&str> = dry["leftOut"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["reason"].as_str().unwrap())
        .collect();
    assert_eq!(reasons, ["gone", "window_closed"]);
    assert_eq!(w.see("/social/followers/messages").await["total"], 0);

    let sent = w
        .ok(
            &w.owner,
            Method::POST,
            "/social/followers/bulk",
            Some(body(&ids, false)),
        )
        .await;
    let batch = sent["batch"].as_str().unwrap().to_owned();
    assert_eq!(sent["minutes"], 20);
    let again = w
        .ok(
            &w.owner,
            Method::POST,
            "/social/followers/bulk",
            Some(body(&[&asha], true)),
        )
        .await;
    assert_eq!(again["leftOut"][0]["reason"], "already_queued");
    w.minute().await;
    let log = w
        .see(&format!("/social/followers/messages?batch={batch}"))
        .await;
    let states: Vec<&str> = log["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["status"].as_str().unwrap())
        .collect();
    assert!(
        states.contains(&"sent") && states.contains(&"queued"),
        "{log}"
    );
    let c = w
        .ok(
            &w.owner,
            Method::POST,
            &format!("/social/followers/batches/{batch}/cancel"),
            None,
        )
        .await;
    assert_eq!(c["cancelled"], 1);
    assert_eq!(
        w.see("/social/followers/messages?status=cancelled").await["total"],
        1
    );

    w.settle_followers(json!({ "personGapDays": 7 })).await;
    let soon = w
        .ok(
            &w.owner,
            Method::POST,
            "/social/followers/bulk",
            Some(body(&[&asha], true)),
        )
        .await;
    assert_eq!(soon["leftOut"][0]["reason"], "too_soon");
    w.settle_followers(json!({ "personGapDays": 0, "accountDailyLimit": 1 }))
        .await;
    let full = w
        .ok(
            &w.owner,
            Method::POST,
            "/social/followers/bulk",
            Some(body(&[&bo], true)),
        )
        .await;
    assert_eq!(full["leftOut"][0]["reason"], "daily_limit");
    w.bar(
        "/social/followers/bulk",
        json!({ "ids": [], "text": "x" }),
        NO,
    )
    .await;
    let r = w
        .refused(
            &w.owner,
            Method::POST,
            "/social/followers/bulk",
            Some(json!({ "ids": [bo], "text": " " })),
            BAD,
        )
        .await;
    assert!(r["fields"]["text"].is_string(), "{r}");
}

#[tokio::test]
async fn what_waits_is_checked_again_when_it_goes() {
    let w = ready().await;
    w.wrote("m2", "p2", "bo", now_ms()).await;
    let (asha, bo) = (w.who("asha").await, w.who("bo").await);
    w.settle_followers(json!({ "bulkEnabled": true, "bulkGapSeconds": 5, "personGapDays": 0 }))
        .await;
    let body = json!({ "ids": [asha, bo], "text": "Hello" });
    w.ok(
        &w.owner,
        Method::POST,
        "/social/followers/bulk",
        Some(body.clone()),
    )
    .await;
    w.act(&format!("{LIST}/{asha}"), json!({ "doNotMessage": true }))
        .await;
    w.minute().await;
    let log = w.see("/social/followers/messages?status=skipped").await;
    assert_eq!(log["messages"][0]["reason"], "do_not_message");
    assert!(log["messages"][0]["reasonText"].is_string());
    // Switched off before the rest went out.
    w.settle_followers(json!({ "bulkEnabled": false })).await;
    followers::send_due(&w.h.records, ORG, now_ms() + 60_000)
        .await
        .unwrap();
    let log = w.see("/social/followers/messages?status=skipped").await;
    assert_eq!(log["total"], 2);
    assert!(log.to_string().contains("switched_off"));
}

#[test]
fn reach_reasons() {
    let now = now_ms();
    let f = Follower {
        state: "following".into(),
        ..Follower::default()
    };
    let chat = |last_in: i64| Chat {
        last_in,
        ..Chat::default()
    };
    assert_eq!(
        reach(&f, None, true, false, now),
        ("by_hand", "never_wrote")
    );
    assert_eq!(
        reach(&f, Some(&chat(now)), true, false, now),
        ("now", "ready")
    );
    assert_eq!(
        reach(&f, Some(&chat(now - 2 * DAY)), true, false, now),
        ("by_hand", "window_closed")
    );
    assert_eq!(
        reach(&f, Some(&chat(now - 2 * DAY)), true, true, now),
        ("now", "ready")
    );
    assert_eq!(
        reach(&f, Some(&chat(now)), false, false, now),
        ("none", "account_not_ready")
    );
    let no = Follower {
        do_not_message: true,
        ..f.clone()
    };
    assert_eq!(reach(&no, None, true, false, now).1, "do_not_message");
    let gone = Follower {
        state: "left".into(),
        ..f
    };
    assert_eq!(reach(&gone, None, true, false, now).1, "left");
    for r in [
        "never_wrote",
        "window_closed",
        "account_not_ready",
        "opted_out",
        "do_not_message",
        "left",
        "too_soon",
        "already_queued",
        "daily_limit",
        "switched_off",
        "gone",
    ] {
        assert!(!followers::why(r).is_empty());
    }
    let names: Vec<String> = followers::tools().iter().map(|t| t.name.clone()).collect();
    assert!(
        names.contains(&"message_followers".to_owned())
            && names.contains(&"list_followers".to_owned())
    );
}
