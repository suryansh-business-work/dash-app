//! Social work end to end against MongoDB, with the events Integrations sends and the answers it gives.

mod asked;
mod asks;
mod followers;
mod people;

use super::queue::{Action, REQUEST};
use super::{DAY, HOUR, SYSTEM, run};
use crate::store::{self, Row};
use crate::tests::{ORG, World, world_of};
use crate::util::{instant, now_ms};
use axum::http::{Method, StatusCode};
use mongodb::bson::doc;
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const BUSY: StatusCode = StatusCode::CONFLICT;
const NO: StatusCode = StatusCode::FORBIDDEN;

impl World {
    /// Integrations tells something about social accounts.
    async fn hear(&self, what: &str, values: Value) {
        let kind = format!("integrations.social-{what}");
        let data =
            json!({ "id": "x", "title": "x", "values": values, "changed": [], "source": null });
        let ev = Envelope::new(&kind, "integrations", ORG, "integrations@events", 0, data);
        self.h.send(ev).await;
    }

    async fn account(&self, connection: &str, network: &str, more: Value) {
        let mut v = json!({
            "connection": connection, "network": network, "name": format!("Acme {network}"), "handle": "@acme",
            "url": "https://social.test/acme", "followers": 120, "following": 7, "posts": 3, "label": "Main",
            "status": "connected", "error": "", "at": instant(now_ms()), "expiresAt": "2027-03-01T00:00:00Z",
            "can": { "reply": true, "hide": true, "remove": true, "message": true, "private": true,
                "mentions": true, "hashtags": network == "facebook" },
            "webhooks": { "possible": true, "address": true, "signed": true, "lastAt": null },
        });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        self.hear("accounts.updated", v).await;
    }

    async fn comment(&self, id: &str, author: &str, text: &str, at: i64) {
        self.hear(
            "comments.created",
            json!({ "connection": "c1", "network": "instagram", "comment": id, "post": "p1", "text": text,
                "postText": "New menu", "postUrl": "https://social.test/p1", "author": author,
                "authorId": format!("id-{author}"), "at": instant(at) }),
        )
        .await;
    }

    async fn message(&self, id: &str, person: &str, text: &str, out: bool, at: i64) {
        self.hear(
            "messages.created",
            json!({ "connection": "c1", "network": "instagram", "message": id, "person": person, "name": "Asha Rao",
                "handle": "asha", "text": text, "files": [], "out": out, "at": instant(at) }),
        )
        .await;
    }

    /// The inbox record of a comment.
    async fn item(&self, comment: &str) -> Value {
        let source = format!("integrations.social-comments:c1:{comment}");
        let found = self.h.records.find_by_source(ORG, "inbox", &source);
        found.await.unwrap().unwrap().json()
    }

    async fn actions(&self) -> Vec<Row<Action>> {
        let first = doc! { "at": 1 };
        store::some(&self.h.records, ORG, doc! {}, first, 0, 100)
            .await
            .unwrap()
    }

    /// What became of the newest thing that was sent.
    async fn answer(&self, good: bool, found: Value) {
        let all = self.actions().await;
        let a = all.iter().rfind(|a| a.data.state == "sending").unwrap();
        self.answer_to(a, good, found).await;
    }

    async fn answer_to(&self, a: &Row<Action>, good: bool, found: Value) {
        let source = format!("marketing.social-requests:{}", a.id);
        let status = if good { "completed" } else { "failed" };
        let error = if good { "" } else { "400 The network said no." };
        let values = json!({ "status": status, "kind": a.data.kind, "connection": a.data.connection,
            "reference": "r", "found": found, "error": error });
        let data =
            json!({ "id": "a", "title": "a", "values": values, "changed": [], "source": source });
        let kind = "integrations.social-answers.created";
        let ev = Envelope::new(kind, "integrations", ORG, "integrations@events", 0, data);
        self.h.send(ev).await;
    }

    async fn set(&self, change: Value) -> Value {
        let v = self
            .ok(&self.owner, Method::GET, "/social/automation", None)
            .await;
        let mut s = v["settings"].clone();
        for (k, x) in change.as_object().unwrap() {
            s[k] = x.clone();
        }
        self.ok(&self.owner, Method::PUT, "/social/automation", Some(s))
            .await
    }

    async fn see(&self, path: &str) -> Value {
        self.ok(&self.member, Method::GET, path, None).await
    }

    async fn act(&self, path: &str, body: Value) -> Value {
        self.ok(&self.member, Method::POST, path, Some(body)).await
    }

    async fn bar(&self, path: &str, body: Value, status: StatusCode) -> Value {
        self.refused(&self.member, Method::POST, path, Some(body), status)
            .await
    }

    async fn minute(&self) {
        run(&self.h.records, ORG, now_ms()).await.unwrap();
    }

    /// Nobody of another organization sees or changes any of it.
    async fn strangers(&self, paths: &[&str]) {
        let eve = self.eve().await;
        for path in paths {
            let (s, _) = self
                .h
                .call(
                    Method::GET,
                    &format!("/api/o/{ORG}{path}"),
                    None,
                    Some(&eve),
                )
                .await;
            assert_eq!(s, NO, "{path}");
            let there = format!("/api/o/other{path}");
            let (s, v) = self.h.call(Method::GET, &there, None, Some(&eve)).await;
            let empty = v.as_object().is_some_and(|o| {
                o.values().all(|x| {
                    x.as_array().is_none_or(Vec::is_empty) && x["open"].as_i64().unwrap_or(0) == 0
                })
            });
            assert!(
                s == StatusCode::NOT_FOUND || s == StatusCode::OK && empty,
                "{path}: {v}"
            );
        }
    }
}

#[tokio::test]
async fn real_figures_come_by_themselves() {
    let w = world_of(true).await;
    let hand = w
        .seed("channels", json!({ "name": "Our Insta", "network": "instagram", "handle": "https://instagram.com/Acme/", "followers": 5 }))
        .await;
    let post = w
        .seed("posts", json!({ "title": "Menu", "network": "instagram", "text": "New menu", "status": "published" }))
        .await;
    w.account("c1", "instagram", json!({})).await;
    let v = w.values("channels", &hand).await;
    assert_eq!(
        (v["followers"].as_f64(), v["postsCount"].as_f64()),
        (Some(120.0), Some(3.0))
    );
    assert_eq!(
        (&v["name"], &v["tokenExpires"]),
        (&json!("Our Insta"), &json!("2027-03-01"))
    );
    assert!(v["lastSynced"].is_string());

    // A second account of the same name gets a record of its own; what is old news changes nothing.
    w.account(
        "c2",
        "facebook",
        json!({ "name": "Our Insta", "handle": "" }),
    )
    .await;
    w.account(
        "c1",
        "instagram",
        json!({ "followers": 9, "at": "2020-01-01T00:00:00Z" }),
    )
    .await;
    let error =
        json!({ "status": "reconnect", "error": "Sign in again", "name": "", "followers": null });
    w.account("c2", "facebook", error).await;
    w.account(
        "c3",
        "x",
        json!({ "status": "error", "name": "", "handle": "" }),
    )
    .await;
    w.hear("accounts.updated", json!({ "network": "x" })).await;
    let all = w.see("/social/accounts").await;
    assert_eq!(all["canManage"], false);
    let all = all["accounts"].as_array().unwrap();
    assert_eq!(all.len(), 3);
    let fb = &all[0];
    assert_eq!(
        (&fb["status"], &fb["name"], &fb["followers"]),
        (&json!("reconnect"), &json!("Our Insta"), &json!(120))
    );
    let made = w.values("channels", fb["channel"].as_str().unwrap()).await;
    assert_eq!(
        (&made["name"], &made["status"]),
        (&json!("Our Insta (facebook)"), &json!("reconnect"))
    );
    assert_eq!(made["lastError"], "Sign in again");
    assert_eq!(all[1]["followers"], 120);
    assert!(all[2]["channel"].is_null(), "one that never worked");

    // The daily snapshot for follower growth takes the real number.
    crate::jobs::snapshot_followers(&w.h.records, ORG, now_ms())
        .await
        .unwrap();
    let snaps =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>(crate::common::SNAPSHOTS);
    let snap = snaps
        .find_one(doc! { "orgId": ORG, "account": &hand })
        .await
        .unwrap()
        .unwrap();
    assert!(snap.to_string().contains("120"), "{snap}");

    let posts = |likes: i64| {
        json!({ "connection": "c1", "network": "instagram", "posts": [
            { "id": "p1", "text": "New menu", "url": "https://social.test/p1", "at": instant(now_ms()), "likes": likes,
              "comments": 2, "shares": null, "views": 90, "record": post },
            { "id": "p2", "text": "Old", "url": "javascript:x", "at": "2024-01-01T00:00:00Z", "likes": 1, "record": "gone" },
            { "id": "" } ] })
    };
    w.hear("posts.updated", posts(4)).await;
    w.hear("posts.updated", posts(7)).await;
    let v = w.values("posts", &post).await;
    assert_eq!(
        (v["likes"].as_f64(), v["views"].as_f64()),
        (Some(7.0), Some(90.0))
    );
    let seen = w.see("/social/accounts/c1/posts").await;
    assert_eq!(seen["posts"].as_array().unwrap().len(), 2);
    assert_eq!(
        (&seen["posts"][0]["likes"], &seen["posts"][1]["url"]),
        (&json!(7), &json!(""))
    );

    let ads = |spend: f64| {
        json!({ "connection": "c2", "network": "facebook", "ads": [
            { "id": "a1", "name": "Boosted menu", "status": "ACTIVE", "adAccount": "Acme ads", "currency": "INR", "spend": spend,
              "impressions": 900, "reach": 700, "clicks": 12, "url": "https://social.test/p1" },
            { "id": "a2", "currency": "INR", "spend": 0.5 }, { "id": "" } ] })
    };
    w.hear("ads.updated", ads(100.0)).await;
    w.hear("ads.updated", ads(250.25)).await;
    let sums = w.see("/social/totals").await;
    assert_eq!(
        sums["boost"]["total"],
        json!([{ "currency": "INR", "spend": 250.75, "impressions": 900, "clicks": 12, "ads": 2 }])
    );
    assert_eq!(sums["boost"]["ads"][0]["name"], "Boosted menu");
    assert_eq!(
        (
            &sums["total"]["posts"],
            &sums["total"]["likes"],
            &sums["total"]["views"]
        ),
        (&json!(2), &json!(8), &json!(90))
    );
    assert_eq!(sums["top"][0]["post"], "p1");
    let mine = sums["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["connection"] == "c1")
        .unwrap();
    assert_eq!(mine["sum"]["comments"], 2);

    // Reading now: asked once a minute at most.
    w.act("/social/accounts/c1/sync", json!({})).await;
    w.bar("/social/accounts/c1/sync", json!({}), BUSY).await;
    let asked = w.h.told(REQUEST).await;
    assert_eq!(
        (&asked[0]["kind"], &asked[0]["connection"]),
        (&json!("sync"), &json!("c1"))
    );
    w.answer(true, json!({ "told": 1 })).await;
    w.strangers(&[
        "/social/accounts",
        "/social/accounts/c1/posts",
        "/social/actions",
    ])
    .await;
    w.h.drop().await;
}

#[tokio::test]
async fn comments_come_in_once_and_are_answered_at_the_network() {
    let w = world_of(true).await;
    w.account("c1", "instagram", json!({})).await;
    let now = now_ms();
    w.comment("m1", "asha", "Is it open on Sunday?", now - HOUR)
        .await;
    w.comment("m1", "asha", "Is it open on Sunday?", now - HOUR)
        .await;
    w.comment("own", "Acme", "Our own words", now).await;
    w.comment("m2", "ben", &"long ".repeat(200), now - HOUR)
        .await;
    w.hear("comments.created", json!({ "connection": "c1" }))
        .await;
    let n =
        w.h.records
            .all(ORG, "inbox", &serde_json::Map::new())
            .await
            .unwrap()
            .len();
    assert_eq!(n, 2);
    let item = w.item("m1").await;
    let (id, v) = (item["id"].as_str().unwrap(), &item["values"]);
    assert_eq!(
        (&v["message"], &v["postText"]),
        (&json!("Is it open on Sunday?"), &json!("New menu"))
    );
    assert_eq!(
        (&v["status"], &v["kind"], &v["visibility"]),
        (&json!("open"), &json!("comment"), &json!("visible"))
    );
    assert!(v["account"].is_string());
    let long = w.item("m2").await;
    let long = long["id"].as_str().unwrap();
    let d = w.see(&format!("/inbox/{long}/social")).await;
    assert!(
        d["text"].as_str().unwrap().len() > 900 && d["can"]["reply"] == true,
        "{d}"
    );

    // A reply goes out once; the answer settles it, and coming twice it changes nothing.
    let path = format!("/inbox/{id}/reply");
    w.bar(&path, json!({ "text": " " }), BAD).await;
    let r = w.act(&path, json!({ "text": " Yes, until 6. " })).await;
    let v = &r["item"]["values"];
    assert_eq!(
        (&v["status"], &v["delivery"]),
        (&json!("replied"), &json!("sending"))
    );
    assert_eq!(v["repliedBy"], "sam@acme.com");
    w.bar(&path, json!({ "text": "Twice" }), BUSY).await;
    let asked = w.h.told(REQUEST).await;
    assert_eq!(asked.len(), 1);
    assert_eq!(
        (&asked[0]["kind"], &asked[0]["target"], &asked[0]["text"]),
        (&json!("reply"), &json!("m1"), &json!("Yes, until 6."))
    );
    let sent = w.actions().await.pop().unwrap();
    w.answer(true, Value::Null).await;
    w.answer_to(&sent, false, Value::Null).await;
    assert_eq!(w.values("inbox", id).await["delivery"], "sent");

    // One that failed is open again, with the reason.
    w.act(&path, json!({ "text": "Come by!", "private": true }))
        .await;
    w.answer(false, Value::Null).await;
    let v = w.values("inbox", id).await;
    assert_eq!(
        (&v["status"], &v["delivery"]),
        (&json!("open"), &json!("failed"))
    );
    assert_eq!(v["deliveryError"], "400 The network said no.");
    let d = w.see(&format!("/inbox/{id}/social")).await;
    assert_eq!(d["actions"].as_array().unwrap().len(), 2);

    // Hiding, showing and deleting at the network.
    let path = format!("/inbox/{id}/moderate");
    w.bar(&path, json!({ "action": "burn" }), BAD).await;
    w.bar(&path, json!({ "action": "unhide" }), BUSY).await;
    w.bar(&path, json!({ "action": "delete" }), NO).await;
    w.act(&path, json!({ "action": "hide" })).await;
    w.answer(true, Value::Null).await;
    let v = w.values("inbox", id).await;
    assert_eq!(
        (&v["visibility"], &v["status"]),
        (&json!("hidden"), &json!("spam"))
    );
    w.bar(&format!("/inbox/{id}/reply"), json!({ "text": "x" }), BUSY)
        .await;
    w.act(&path, json!({ "action": "unhide" })).await;
    w.answer(true, Value::Null).await;
    assert_eq!(w.values("inbox", id).await["status"], "open");
    w.ok(
        &w.owner,
        Method::POST,
        &path,
        Some(json!({ "action": "delete" })),
    )
    .await;
    w.answer(false, Value::Null).await;
    assert_eq!(w.values("inbox", id).await["visibility"], "visible");
    w.ok(
        &w.owner,
        Method::POST,
        &path,
        Some(json!({ "action": "delete" })),
    )
    .await;
    w.answer(true, Value::Null).await;
    assert_eq!(w.values("inbox", id).await["visibility"], "deleted");
    w.bar(&path, json!({ "action": "hide" }), BUSY).await;

    // Nobody answered: it counts as failed after a quarter of an hour, until the answer comes after all.
    let path = format!("/inbox/{long}/reply");
    w.act(&path, json!({ "text": "Thank you" })).await;
    run(&w.h.records, ORG, now_ms() + HOUR).await.unwrap();
    assert!(
        w.values("inbox", long).await["deliveryError"]
            .as_str()
            .unwrap()
            .contains("No answer")
    );
    let late = w.actions().await.pop().unwrap();
    w.answer_to(&late, true, Value::Null).await;
    assert_eq!(w.values("inbox", long).await["delivery"], "sent");

    // What the account does not allow, and what somebody wrote by hand.
    w.account("c1", "instagram", json!({ "can": {} })).await;
    let why = w.bar(&path, json!({ "text": "x" }), BAD).await;
    assert!(why["error"].to_string().contains("Integrations"), "{why}");
    for action in ["hide", "delete"] {
        let path = format!("/inbox/{long}/moderate");
        w.refused(
            &w.owner,
            Method::POST,
            &path,
            Some(json!({ "action": action })),
            BAD,
        )
        .await;
    }
    w.bar(&path, json!({ "text": "x", "private": true }), BAD)
        .await;
    w.account("c1", "instagram", json!({ "status": "error" }))
        .await;
    w.bar(&path, json!({ "text": "x" }), BUSY).await;
    let hand = w
        .seed(
            "inbox",
            json!({ "message": "Hi", "network": "x", "kind": "comment", "status": "open" }),
        )
        .await;
    let d = w.see(&format!("/inbox/{hand}/social")).await;
    assert_eq!(d["connected"], false);
    let path = format!("/inbox/{hand}/reply");
    w.bar(&path, json!({ "text": "Hello", "private": true }), BAD)
        .await;
    w.act(&path, json!({ "text": "Hello" })).await;
    w.bar(
        &format!("/inbox/{hand}/moderate"),
        json!({ "action": "hide" }),
        BAD,
    )
    .await;
    let v = w.values("inbox", &hand).await;
    assert!(v["status"] == "replied" && v["delivery"].is_null());
    w.strangers(&[&format!("/inbox/{id}/social")]).await;
    w.h.drop().await;
}

fn rule(name: &str, trigger: &str, words: &[&str], action: &str, text: &str) -> Value {
    json!({ "data": { "name": name, "on": true, "trigger": trigger, "words": words, "action": action, "text": text } })
}

#[tokio::test]
async fn rules_answer_within_their_limits() {
    let w = world_of(true).await;
    w.account("c1", "instagram", json!({})).await;
    let now = now_ms();
    w.comment("before", "old", "price?", now - HOUR).await;
    w.bar(
        "/social/rules",
        rule("Price", "comment", &["price"], "reply", "Hi"),
        NO,
    )
    .await;
    let save = |v: Value| w.ok(&w.owner, Method::POST, "/social/rules", Some(v));
    let bad = w
        .refused(
            &w.owner,
            Method::POST,
            "/social/rules",
            Some(rule("", "comment", &[], "fax", "{price}")),
            BAD,
        )
        .await;
    for f in ["name", "words", "action", "text"] {
        assert!(bad["fields"][f].is_string(), "{f}: {bad}");
    }
    let made = save(rule(
        "Price",
        "comment",
        &["price"],
        "reply",
        "Hi {first_name}, see our page",
    ))
    .await;
    let again = Some(rule("price", "comment", &["x"], "reply", "x"));
    w.refused(&w.owner, Method::POST, "/social/rules", again, BAD)
        .await;
    save(rule(
        "Menu",
        "comment",
        &["menu"],
        "message",
        "Here is our menu",
    ))
    .await;
    save(rule(
        "Hours",
        "message",
        &["hours"],
        "message",
        "We open at 9, {name}",
    ))
    .await;
    save(rule(
        "Hello",
        "welcome",
        &["ignored"],
        "message",
        "Welcome to {business}",
    ))
    .await;
    let mut change = rule(
        "Price",
        "comment",
        &["price", "cost"],
        "reply",
        "Hi {first_name}!",
    );
    change["id"] = made["id"].clone();
    change["rev"] = json!(9);
    w.refused(
        &w.owner,
        Method::POST,
        "/social/rules",
        Some(change.clone()),
        BUSY,
    )
    .await;
    change["rev"] = made["rev"].clone();
    save(change).await;

    // Off until somebody switches it on, for accounts they pick; members only look.
    w.comment("c0", "zoe", "What is the price?", now).await;
    w.minute().await;
    assert!(w.actions().await.is_empty());
    let v = w.see("/social/automation").await;
    assert_eq!(
        (&v["settings"]["rules"], &v["canManage"]),
        (&json!(false), &json!(false))
    );
    w.refused(
        &w.member,
        Method::PUT,
        "/social/automation",
        Some(json!({})),
        NO,
    )
    .await;
    for bad in [
        json!({ "rules": true }),
        json!({ "rules": true, "accounts": ["nope"] }),
    ] {
        let v = w
            .refused(&w.owner, Method::PUT, "/social/automation", Some(bad), BAD)
            .await;
        assert!(v["fields"]["accounts"].is_string());
    }
    w.set(
        json!({ "rules": true, "accounts": ["c1", " "], "delay": 0, "quietOn": false, "daily": 2 }),
    )
    .await;
    let old = Some(json!({ "version": 0 }));
    w.refused(&w.owner, Method::PUT, "/social/automation", old, BUSY)
        .await;

    // Comments from before stay with people; the new ones get one answer each, and a person one a day.
    let now = now_ms() + 1005;
    w.comment("c1", "asha", "What's the PRICE?", now).await;
    w.comment("c2", "asha", "and the price of tea", now + 1)
        .await;
    w.comment("c3", "ben", "Refund! The price was wrong", now + 2)
        .await;
    w.comment("c4", "cem", "nice", now + 3).await;
    w.comment("c5", "dia", "menu please", now + 4).await;
    let taken = w.item("c5").await;
    w.minute().await;
    w.minute().await;
    let told = w.h.told(REQUEST).await;
    assert_eq!(told.len(), 2, "{told:?}");
    assert_eq!(
        (&told[0]["target"], &told[0]["text"]),
        (&json!("c1"), &json!("Hi asha!"))
    );
    assert_eq!(
        (&told[1]["kind"], &told[1]["target"]),
        (&json!("private-reply"), &json!("c5"))
    );
    let v = w.values("inbox", taken["id"].as_str().unwrap()).await;
    assert_eq!(
        (&v["status"], &v["repliedBy"]),
        (&json!("replied"), &json!(SYSTEM))
    );
    let list = w.see("/social/actions?state=skipped").await;
    assert!(
        list["actions"][0]["error"]
            .as_str()
            .unwrap()
            .contains("not long ago"),
        "{list}"
    );
    let held = w.item("c3").await;
    let d = w
        .see(&format!("/inbox/{}/social", held["id"].as_str().unwrap()))
        .await;
    assert!(d["decided"].as_str().unwrap().contains("refund"), "{d}");
    for a in w.actions().await {
        if a.data.state == "sending" {
            w.answer_to(&a, true, Value::Null).await;
        }
    }
    let rules = w.see("/social/rules").await;
    assert_eq!(rules["rules"].as_array().unwrap().len(), 4);
    assert_eq!(
        (
            &rules["rules"][0]["name"],
            &rules["rules"][0]["sentThisWeek"]
        ),
        (&json!("Price"), &json!(1))
    );

    // Direct messages: the welcome once, keywords, never to our own words or after a stop.
    let now = now_ms() + 1010;
    w.message("d1", "u1", "Hello there", false, now).await;
    w.message("d2", "u2", "ours", true, now).await;
    w.message("d3", "u3", "STOP", false, now).await;
    w.minute().await;
    let told = w.h.told(REQUEST).await;
    assert_eq!(told.len(), 3, "{told:?}");
    assert_eq!(
        (&told[2]["person"], &told[2]["text"]),
        (&json!("u1"), &json!("Welcome to Acme"))
    );
    w.answer(true, json!({ "ids": ["w1"] })).await;
    // The echo of our own answer brings no answer to it.
    w.message("w1", "u1", "Welcome to Acme", true, now + 1050)
        .await;
    w.message("d4", "u4", "which hours?", false, now + 2060)
        .await;
    w.minute().await;
    assert_eq!(
        w.h.told(REQUEST).await.len(),
        3,
        "the day's limit of two, without what was asked for"
    );
    let list = w.see("/social/actions").await;
    let why = list["actions"].to_string();
    assert!(
        why.contains("limit") && why.contains("wants no automatic"),
        "{why}"
    );
    assert_eq!(
        (&list["counts"]["sent"], &list["counts"]["waiting"]),
        (&json!(3), &json!(0))
    );

    // Quiet hours wait, and switching off stops what was planned.
    let hour = crate::util::hour_of(now_ms(), 0);
    let quiet = json!({ "daily": 50, "quietOn": true, "quietFrom": hour, "quietTo": (hour + 2) % 24, "offset": 0 });
    w.set(quiet).await;
    w.comment("c6", "eli", "cost?", now_ms() + 1005).await;
    w.minute().await;
    assert_eq!(
        w.see("/social/actions?state=scheduled").await["actions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    w.set(json!({ "rules": false })).await;
    w.minute().await;
    assert_eq!(
        w.see("/social/actions?state=scheduled").await["actions"],
        json!([])
    );
    let path = format!("/social/rules/{}", made["id"].as_str().unwrap());
    w.refused(&w.member, Method::DELETE, &path, None, NO).await;
    w.ok(&w.owner, Method::DELETE, &path, None).await;
    w.refused(&w.owner, Method::DELETE, &path, None, StatusCode::NOT_FOUND)
        .await;
    w.strangers(&["/social/rules", "/social/actions"]).await;
    w.h.drop().await;
}

fn reading(n: usize, sentiment: &str, flagged: bool, reply: &str) -> Value {
    json!({ "number": n, "sentiment": sentiment, "urgency": "HIGH", "lead": true, "flagged": flagged,
        "reason": "rude", "reply": reply })
}

#[tokio::test]
async fn ai_reads_comments_and_answers_when_it_may() {
    let w = world_of(true).await;
    w.account("c1", "instagram", json!({})).await;
    w.comment("a1", "asha", "Love it, can I book?", now_ms())
        .await;
    let a1 = w.item("a1").await["id"].as_str().unwrap().to_owned();

    // By hand.
    let one = json!({ "comments": [reading(1, "Positive", false, "Yes, call us!"), reading(9, "x", false, "")] }).to_string();
    let (r, _) = tokio::join!(
        w.act("/inbox/read", json!({ "ids": [a1] })),
        w.h.ai_reply(ORG, Ok(&one), 10)
    );
    assert_eq!(r["read"], 1);
    let v = w.values("inbox", &a1).await;
    assert_eq!(
        (&v["sentiment"], &v["urgency"], &v["lead"]),
        (&json!("positive"), &json!("high"), &json!(true))
    );
    assert_eq!(
        (&v["suggestion"], &v["flagReason"]),
        (&json!("Yes, call us!"), &Value::Null)
    );
    w.bar("/inbox/read", json!({}), BUSY).await;
    let many: Vec<&str> = vec![a1.as_str(); 21];
    w.bar("/inbox/read", json!({ "ids": many }), BAD).await;
    let hand = w
        .seed(
            "inbox",
            json!({ "message": "Hi", "network": "x", "kind": "comment", "status": "open" }),
        )
        .await;
    let none = json!({ "comments": [] }).to_string();
    tokio::join!(
        w.bar("/inbox/read", json!({}), BAD),
        w.h.ai_reply(ORG, Ok(&none), 1)
    );
    assert!(w.values("inbox", &hand).await["urgency"].is_null());

    // By itself: it reads, hides what is flagged, and waits for a yes before it answers.
    w.set(
        json!({ "answer": true, "accounts": ["c1"], "delay": 0, "quietOn": false, "hide": true }),
    )
    .await;
    let now = now_ms() + 1005;
    w.comment("a2", "ben", "Great place", now).await;
    w.comment("a3", "spammer", "Buy followers", now + 1).await;
    w.comment("a4", "cem", "Bad soup", now + 2).await;
    let got = json!({ "comments": [reading(1, "positive", false, "Thank you, Ben!"), reading(2, "neutral", true, ""),
        reading(3, "negative", false, "Sorry")] })
    .to_string();
    tokio::join!(w.minute(), w.h.ai_reply(ORG, Ok(&got), 10));
    let wait = w.see("/social/actions?state=waiting").await;
    let wait = wait["actions"].as_array().unwrap();
    assert_eq!(wait.len(), 2, "{wait:?}");
    let by = |kind: &str| {
        wait.iter().find(|a| a["kind"] == kind).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(
        w.h.told(REQUEST).await.is_empty(),
        "nothing leaves without a yes"
    );
    let path = format!("/social/actions/{}/decide", by("reply"));
    w.bar(&path, json!({ "yes": true, "text": " " }), BAD).await;
    w.act(&path, json!({ "yes": true, "text": "Thanks, Ben!" }))
        .await;
    w.bar(&path, json!({ "yes": false }), BUSY).await;
    w.act(
        &format!("/social/actions/{}/decide", by("hide")),
        json!({ "yes": false }),
    )
    .await;
    let told = w.h.told(REQUEST).await;
    assert_eq!((told.len(), &told[0]["text"]), (1, &json!("Thanks, Ben!")));
    w.answer(true, Value::Null).await;

    // Without approval it answers alone, but a person reads what has an address in it.
    w.set(json!({ "approve": false, "sentiments": ["positive", "negative"] }))
        .await;
    let now = now_ms() + 1005;
    w.comment("a5", "dia", "Where?", now).await;
    w.comment("a6", "eli", "Cold food", now + 1).await;
    let got = json!({ "comments": [reading(1, "positive", false, "See https://x.test"), reading(2, "negative", false, "We are sorry.")] });
    let got = got.to_string();
    tokio::join!(w.minute(), w.h.ai_reply(ORG, Ok(&got), 10));
    let told = w.h.told(REQUEST).await;
    assert_eq!((told.len(), &told[1]["text"]), (2, &json!("We are sorry.")));
    let wait = w.see("/social/actions?state=waiting").await;
    assert_eq!(wait["counts"]["waiting"], 1);
    // Somebody answered meanwhile.
    let a5 = w.item("a5").await["id"].as_str().unwrap().to_owned();
    w.act(
        &format!("/inbox/{a5}/reply"),
        json!({ "text": "Main street" }),
    )
    .await;
    let path = format!(
        "/social/actions/{}/decide",
        wait["actions"][0]["id"].as_str().unwrap()
    );
    w.bar(&path, json!({ "yes": true }), BUSY).await;
    // What nobody decides goes after a week.
    run(&w.h.records, ORG, now_ms() + 8 * DAY).await.unwrap();
    assert_eq!(
        w.see("/social/actions?state=done").await["counts"]["waiting"],
        0
    );

    // AI fails: said in the settings, and nothing is asked again for a while.
    w.comment("a7", "fay", "Hello", now_ms() + 1005).await;
    tokio::join!(w.minute(), w.h.ai_reply(ORG, Err("No key"), 0));
    let v = w.see("/social/automation").await;
    assert!(!v["reading"]["error"].as_str().unwrap().is_empty(), "{v}");
    w.minute().await;
    w.h.drop().await;
}

#[tokio::test]
async fn chats_are_read_answered_and_closed() {
    let w = world_of(true).await;
    w.account("c1", "instagram", json!({})).await;
    let now = now_ms();
    // Out of order, twice, and with what somebody wrote in the network's own app.
    w.message("m3", "u1", "Is there a table?", false, now - 10 * 60_000)
        .await;
    w.message("m1", "u1", "Hi", false, now - 60 * 60_000).await;
    w.message("m2", "u1", "Hello!", true, now - 30 * 60_000)
        .await;
    w.message("m3", "u1", "Is there a table?", false, now - 10 * 60_000)
        .await;
    w.message("o1", "u2", "From long ago", false, now - 3 * DAY)
        .await;
    w.hear(
        "messages.created",
        json!({ "connection": "c1", "person": "u9" }),
    )
    .await;
    let list = w.see("/chats").await;
    assert_eq!(
        (&list["total"], &list["chats"][0]["name"]),
        (&json!(2), &json!("Asha Rao"))
    );
    let chat = &list["chats"][0];
    assert_eq!(
        (&chat["unread"], &chat["lastText"]),
        (&json!(2), &json!("Is there a table?"))
    );
    let id = chat["id"].as_str().unwrap().to_owned();
    let old = list["chats"][1]["id"].as_str().unwrap().to_owned();
    for (q, n) in [
        ("view=waiting", 2),
        ("view=mine", 0),
        ("view=hot", 0),
        ("view=done", 0),
        ("view=unread&account=c1", 2),
        ("search=TABLE%3F", 1),
        ("account=c9", 0),
        ("page=2", 2),
    ] {
        assert_eq!(w.see(&format!("/chats?{q}")).await["total"], n, "{q}");
    }
    let o = w.see("/chats/overview").await;
    assert_eq!(
        (
            &o["all"]["open"],
            &o["all"]["unreadMessages"],
            &o["replyMinutes"]
        ),
        (&json!(2), &json!(3), &json!(30.0))
    );
    assert_eq!(
        (&o["longest"][0]["person"], &o["accounts"][0]["ready"]),
        (&json!("u2"), &json!(true))
    );

    let t = w.see(&format!("/chats/{id}")).await;
    let texts: Vec<&str> = t["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["Hi", "Hello!", "Is there a table?"]);
    assert_eq!(
        (&t["window"], &t["more"], &t["limit"]),
        (&json!("open"), &json!(false), &json!(1000))
    );
    let before = format!("/chats/{id}?before={}", now - 20 * 60_000);
    assert_eq!(
        w.see(&before).await["messages"].as_array().unwrap().len(),
        2
    );

    // Writing: placeholders, a picture, once.
    let path = format!("/chats/{id}/send");
    for (body, field) in [
        (json!({ "text": "{price}" }), "text"),
        (json!({ "text": "" }), "text"),
        (
            json!({ "text": "x", "picture": "http://x.test/a.png" }),
            "picture",
        ),
    ] {
        assert!(w.bar(&path, body, BAD).await["fields"][field].is_string());
    }
    let body = json!({ "text": "Yes, {first_name}", "picture": "https://x.test/a.png" });
    w.act(&path, body.clone()).await;
    w.bar(&path, body, BUSY).await;
    assert_eq!(
        w.see(&format!("/chats/{id}")).await["pending"][0]["state"],
        "sending"
    );
    let told = w.h.told(REQUEST).await;
    assert_eq!(
        (&told[0]["person"], &told[0]["text"], &told[0]["late"]),
        (&json!("u1"), &json!("Yes, Asha"), &json!(false))
    );
    // The network's own copy comes first, then the answer: still one message each.
    w.message("s2", "u1", "Yes, Asha", true, now + 100).await;
    w.answer(true, json!({ "ids": ["s1", "s2"] })).await;
    let t = w.see(&format!("/chats/{id}")).await;
    let m = t["messages"].as_array().unwrap();
    assert_eq!((m.len(), t["pending"].as_array().unwrap().len()), (5, 0));
    assert!(
        m.iter().filter(|m| m["sender"] == "sam@acme.com").count() == 2,
        "{m:?}"
    );
    assert!(t["chat"]["waiting"].is_null());

    // After a day only where the organization allows it, and never after a week.
    let path = format!("/chats/{old}/send");
    w.bar(&path, json!({ "text": "Hi" }), BUSY).await;
    w.set(json!({ "late": true })).await;
    w.act(&path, json!({ "text": "Hi" })).await;
    assert_eq!(w.h.told(REQUEST).await[1]["late"], true);
    w.answer(false, Value::Null).await;
    assert_eq!(
        w.see(&format!("/chats/{old}")).await["pending"][0]["error"],
        "400 The network said no."
    );

    // Working on it.
    let path = format!("/chats/{id}");
    for bad in [
        json!({ "status": "gone" }),
        json!({ "lead": "burning" }),
        json!({ "assignee": "sam" }),
    ] {
        w.bar(&path, bad, BAD).await;
    }
    let v = w
        .act(
            &path,
            json!({ "read": true, "assignee": "Sam@acme.com", "lead": "hot", "stopped": true }),
        )
        .await;
    assert_eq!(
        (&v["unread"], &v["assignee"], &v["lead"]),
        (&json!(0), &json!("sam@acme.com"), &json!("hot"))
    );
    assert_eq!(w.see("/chats?view=mine").await["total"], 1);
    let v = w
        .act(
            &path,
            json!({ "status": "done", "lead": "", "assignee": "" }),
        )
        .await;
    assert!(v["status"] == "done" && v["lead"].is_null() && v["assignee"].is_null());
    w.message("m4", "u1", "", false, now_ms() + 1000).await;
    assert_eq!(
        w.see("/chats").await["total"],
        2,
        "a new message opens it again"
    );
    assert_eq!(
        w.act("/chats/read-all", json!({ "account": "c1" })).await["read"],
        2
    );
    assert_eq!(w.see("/chats/overview").await["all"]["unread"], 0);

    // AI gives answers to choose from.
    let path = format!("/chats/{id}/draft");
    let good = json!({ "replies": ["One", " ", "Two", "Three", "Four"], "lead": "Hot", "reason": "Wants a table" }).to_string();
    let (d, _) = tokio::join!(
        w.act(
            &path,
            json!({ "hint": "offer 8 pm", "language": "Hinglish" })
        ),
        w.h.ai_reply(ORG, Ok(&good), 9)
    );
    assert_eq!(d["replies"], json!(["One", "Two", "Three"]));
    assert_eq!(
        w.see(&format!("/chats/{id}")).await["chat"]["leadReason"],
        "Wants a table"
    );
    w.bar(&path, json!({ "language": "Klingon" }), BAD).await;
    let empty = json!({ "replies": [""], "lead": "?", "reason": "" }).to_string();
    tokio::join!(
        w.bar(&path, json!({}), BAD),
        w.h.ai_reply(ORG, Ok(&empty), 9)
    );

    w.account("c1", "instagram", json!({ "can": {} })).await;
    w.bar(&format!("/chats/{id}/send"), json!({ "text": "x" }), BAD)
        .await;
    let thread = format!("/chats/{id}");
    w.strangers(&["/chats", "/chats/overview", &thread]).await;
    w.h.drop().await;
}

#[tokio::test]
async fn mentions_hashtags_and_saved_replies() {
    let w = world_of(true).await;
    w.account("c1", "instagram", json!({})).await;
    let mention = |id: &str, kind: &str| {
        json!({ "connection": "c1", "network": "instagram", "id": id, "kind": kind, "text": "@acme is great",
            "author": "asha", "url": "https://social.test/m", "likes": 4, "at": instant(now_ms()) })
    };
    for m in [
        mention("t1", "tagged"),
        mention("t1", "tagged"),
        mention("t2", "mention"),
        mention("", "x"),
    ] {
        w.hear("mentions.created", m).await;
    }
    let v = w.see("/mentions").await;
    assert_eq!(
        (&v["total"], &v["mentions"][0]["likes"]),
        (&json!(2), &json!(4))
    );
    let v = w.see("/mentions?kind=tagged").await;
    assert_eq!(v["total"], 1);
    let id = v["mentions"][0]["id"].as_str().unwrap();
    w.act(&format!("/mentions/{id}"), json!({ "done": true }))
        .await;
    assert_eq!(w.see("/mentions").await["total"], 1);
    assert_eq!(w.see("/mentions?all=true").await["total"], 2);

    // Hashtags go through a Facebook account.
    w.bar("/hashtags", json!({ "tag": "two words" }), BAD).await;
    w.bar("/hashtags", json!({ "tag": "#Coffee" }), BAD).await;
    w.account("c2", "facebook", json!({ "handle": "acmepage" }))
        .await;
    w.act("/hashtags", json!({ "tag": "#Coffee" })).await;
    w.bar("/hashtags", json!({ "tag": "coffee" }), BUSY).await;
    assert_eq!(w.h.told(REQUEST).await[0]["tag"], "coffee");
    w.answer(
        true,
        json!({ "posts": [{ "text": "Top", "url": "https://social.test/t", "likes": 50 }] }),
    )
    .await;
    let v = w.see("/hashtags").await;
    assert_eq!(
        (
            &v["hashtags"][0]["state"],
            &v["hashtags"][0]["posts"][0]["likes"]
        ),
        (&json!("ready"), &json!(50))
    );
    // What was found stays when the next search fails or is never answered.
    w.act("/hashtags", json!({ "tag": "coffee", "account": "c2" }))
        .await;
    w.answer(false, Value::Null).await;
    w.act("/hashtags", json!({ "tag": "coffee" })).await;
    run(&w.h.records, ORG, now_ms() + HOUR).await.unwrap();
    let v = w.see("/hashtags").await;
    assert_eq!(
        (
            &v["hashtags"][0]["state"],
            v["hashtags"][0]["posts"].as_array().unwrap().len()
        ),
        (&json!("failed"), 1)
    );
    for n in 0..29 {
        w.act("/hashtags", json!({ "tag": format!("tag{n}") }))
            .await;
    }
    let why = w.bar("/hashtags", json!({ "tag": "more" }), BUSY).await;
    assert!(why["error"].to_string().contains("30"), "{why}");

    let save = |data: Value| json!({ "data": data });
    let bad = w
        .bar(
            "/social/replies",
            save(json!({ "text": "{x}", "picture": "ftp://x" })),
            BAD,
        )
        .await;
    for f in ["title", "text", "picture"] {
        assert!(bad["fields"][f].is_string(), "{bad}");
    }
    let r = w
        .act(
            "/social/replies",
            save(json!({ "title": "Hours", "text": "We open at 9, {name}" })),
        )
        .await;
    let change =
        json!({ "id": r["id"], "rev": r["rev"], "data": { "title": "Opening", "text": "9 to 5" } });
    w.act("/social/replies", change.clone()).await;
    w.bar("/social/replies", change, BUSY).await;
    assert_eq!(
        w.see("/social/replies").await["replies"][0]["title"],
        "Opening"
    );
    w.strangers(&["/mentions", "/hashtags", "/social/replies"])
        .await;
    let path = format!("/social/replies/{}", r["id"].as_str().unwrap());
    w.ok(&w.member, Method::DELETE, &path, None).await;
    assert_eq!(w.see("/social/replies").await["replies"], json!([]));
    w.h.drop().await;
}

#[tokio::test]
async fn ai_clients_do_the_same_work() {
    let w = world_of(true).await;
    w.account("c1", "facebook", json!({})).await;
    w.comment("k1", "asha", "Hi", now_ms()).await;
    w.message("k2", "u1", "Hi", false, now_ms()).await;
    let m = json!({ "connection": "c1", "network": "facebook", "id": "k3", "kind": "tagged", "text": "x", "at": instant(now_ms()) });
    w.hear("mentions.created", m).await;
    let item = w.item("k1").await["id"].clone();
    let chat = w.see("/chats").await["chats"][0]["id"].clone();
    let mention = w.see("/mentions").await["mentions"][0]["id"].clone();
    let mut mcp = w.h.mcp().await;
    for (tool, args) in [
        ("list_social_accounts", json!({})),
        ("get_social_totals", json!({})),
        ("list_account_posts", json!({ "account": "c1" })),
        ("get_comment_context", json!({ "id": item })),
        ("get_social_automation", json!({})),
        ("list_auto_reply_rules", json!({})),
        ("list_automatic_answers", json!({})),
        ("get_chat_overview", json!({})),
        ("list_chats", json!({ "view": "open" })),
        ("read_chat", json!({ "chat_id": chat })),
        ("list_saved_replies", json!({})),
        ("list_mentions", json!({})),
        ("list_hashtags", json!({})),
    ] {
        let mut args = args;
        args["org"] = json!(ORG);
        mcp.call(tool, args)
            .await
            .unwrap_or_else(|e| panic!("{tool}: {e}"));
    }
    let rule = json!({ "name": "R", "on": true, "trigger": "comment", "words": ["hi"], "action": "reply", "text": "Hello", "approve": true });
    let mut settings = w.see("/social/automation").await["settings"].clone();
    for (k, v) in [
        ("rules", json!(true)),
        ("accounts", json!(["c1"])),
        ("delay", json!(0)),
    ] {
        settings[k] = v;
    }
    let mut made = Vec::new();
    for (tool, args, confirm) in [
        ("sync_social_account", json!({ "account": "c1" }), false),
        (
            "reply_to_comment",
            json!({ "comment_id": item, "text": "Hello" }),
            true,
        ),
        ("save_social_automation", settings, true),
        ("save_auto_reply_rule", json!({ "rule": rule }), true),
        (
            "send_chat_message",
            json!({ "chat_id": chat, "message": { "text": "Hello" } }),
            true,
        ),
        (
            "update_chat",
            json!({ "chat_id": chat, "change": { "read": true } }),
            false,
        ),
        (
            "save_saved_reply",
            json!({ "reply": { "title": "A", "text": "B" } }),
            false,
        ),
        (
            "mark_mention",
            json!({ "id": mention, "done": true }),
            false,
        ),
        ("look_up_hashtag", json!({ "tag": "tea" }), false),
    ] {
        let mut args = args;
        args["org"] = json!(ORG);
        args["reason"] = json!("The user asked for it");
        if confirm {
            assert!(
                mcp.call(tool, args.clone()).await.is_err(),
                "{tool} asks first"
            );
            args["confirm"] = json!(true);
        }
        let v = mcp
            .call(tool, args)
            .await
            .unwrap_or_else(|e| panic!("{tool}: {e}"));
        made.push((tool, v["id"].clone()));
    }
    let id = |tool: &str| made.iter().find(|m| m.0 == tool).unwrap().1.clone();
    w.comment("k4", "ben", "hi", now_ms() + 1005).await;
    w.minute().await;
    let wait = w.see("/social/actions?state=waiting").await["actions"][0]["id"].clone();
    let other = w.item("k4").await["id"].clone();
    let read = json!({ "comments": [reading(1, "neutral", false, "")] }).to_string();
    let draft = json!({ "replies": ["Sure"], "lead": "cold", "reason": "" }).to_string();
    for (tool, args, answer) in [
        (
            "decide_automatic_answer",
            json!({ "id": wait, "yes": false, "confirm": true }),
            None,
        ),
        (
            "moderate_comment",
            json!({ "comment_id": other, "action": "hide", "confirm": true }),
            None,
        ),
        (
            "read_comments_with_ai",
            json!({ "comment_ids": [other] }),
            Some(&read),
        ),
        (
            "draft_chat_replies",
            json!({ "chat_id": chat }),
            Some(&draft),
        ),
        (
            "remove_auto_reply_rule",
            json!({ "id": id("save_auto_reply_rule"), "confirm": true }),
            None,
        ),
        (
            "remove_saved_reply",
            json!({ "id": id("save_saved_reply"), "confirm": true }),
            None,
        ),
    ] {
        let mut args = args;
        args["org"] = json!(ORG);
        args["reason"] = json!("The user asked for it");
        let done = match answer {
            Some(a) => tokio::join!(mcp.call(tool, args), w.h.ai_reply(ORG, Ok(a), 5)).0,
            None => mcp.call(tool, args).await,
        };
        done.unwrap_or_else(|e| panic!("{tool}: {e}"));
    }
    // The clock of the portal runs it too.
    assert!(
        w.h.run_schedules()
            .await
            .iter()
            .any(|s| s == "marketing.social")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_linkedin_page_is_read_answered_and_exchanged_for_another() {
    use crate::reels::made::LINE;
    use portal_engine::asks::serve;
    let w = world_of(true).await;
    let linked =
        json!({ "name": "Acme", "handle": "acme", "can": { "reply": true, "remove": true } });
    w.account("c1", "linkedin", linked).await;
    let first = w.see("/social/accounts").await["accounts"][0].clone();
    assert_eq!(
        (&first["name"], &first["followers"]),
        (&json!("Acme"), &json!(120))
    );

    // LinkedIn does not say who wrote a comment, and no answer calls them "A".
    let on = json!({ "rules": true, "accounts": ["c1"], "delay": 0, "quietOn": false });
    w.set(on).await;
    let rule = json!({ "name": "Hello", "on": true, "trigger": "comment", "words": ["open"], "action": "reply",
        "text": "Hi {first_name}, from nine." });
    let rule = Some(json!({ "data": rule }));
    w.ok(&w.owner, Method::POST, "/social/rules", rule).await;
    let id = "urn:li:comment:(urn:li:share:7,9)";
    let comment = json!({ "connection": "c1", "network": "linkedin", "comment": id, "post": "urn:li:share:7",
        "text": "When do you open?", "author": "A LinkedIn member", "authorId": "urn:li:person:x", "at": instant(now_ms() + 1005) });
    w.hear("comments.created", comment).await;
    let item = w.item(id).await;
    assert_eq!(item["values"]["author"], "A LinkedIn member");
    assert_eq!(item["values"]["authorHandle"], Value::Null);
    w.minute().await;
    w.minute().await;
    let a = &w.actions().await[0].data;
    assert_eq!(
        (a.text.as_str(), a.post.as_str(), a.target.as_str()),
        ("Hi, from nine.", "urn:li:share:7", id)
    );

    // Another Page of the same sign-in: only an owner or admin picks it.
    let path = "/social/accounts/c1/pages";
    w.refused(&w.member, Method::GET, path, None, NO).await;
    let all = json!({ "pages": [{ "id": "1", "name": "Acme", "chosen": true }, { "id": "2", "name": "Acme Labs", "chosen": false }] });
    let ask = w.ok(&w.owner, Method::GET, path, None);
    let (seen, asked) = serve(&LINE, &w.h, ORG, ask, |_| Ok(all.clone())).await;
    assert_eq!(seen, all);
    assert_eq!(
        (&asked[0]["kind"], &asked[0]["connection"]),
        (&json!("social.pages"), &json!("c1"))
    );
    let empty = Some(json!({ "page": " " }));
    w.refused(&w.owner, Method::POST, path, empty, BAD).await;
    let pick = Some(json!({ "page": "2" }));
    let ask = w.ok(&w.owner, Method::POST, path, pick);
    let labs = json!({ "id": "2", "name": "Acme Labs" });
    let (now, asked) = serve(&LINE, &w.h, ORG, ask, |_| Ok(labs.clone())).await;
    assert_eq!(asked[0]["args"], json!({ "page": "2" }));
    assert_eq!(
        (&now["name"], &now["followers"], &now["channel"]),
        (&json!("Acme Labs"), &Value::Null, &Value::Null)
    );
    // Its figures go to a record of its own.
    let labs = json!({ "name": "Acme Labs", "handle": "acme-labs", "followers": 5, "at": instant(now_ms() + 1000) });
    w.account("c1", "linkedin", labs).await;
    let after = w.see("/social/accounts").await["accounts"][0].clone();
    assert_ne!(after["channel"], first["channel"]);

    w.account("c2", "x", json!({})).await;
    let other = "/social/accounts/c2/pages";
    w.refused(&w.owner, Method::GET, other, None, BAD).await;
    w.h.drop().await;
}

#[tokio::test]
async fn an_account_named_after_its_network_is_joined_and_its_posts_are_looked_at_closely() {
    use crate::reels::made::LINE;
    use portal_engine::asks::serve;
    let w = world_of(true).await;
    let hand = json!({ "name": "Acme YouTube", "network": "youtube", "status": "reconnect" });
    let hand = w.seed("channels", hand).await;
    let post =
        json!({ "title": "Pizza", "network": "youtube", "text": "Look", "status": "published" });
    let post = w.seed("posts", post).await;
    let bare = json!({ "name": "Acme", "handle": "", "url": "", "followers": null, "posts": null });
    w.account("c1", "youtube", bare).await;
    let v = w.values("channels", &hand).await;
    assert_eq!(
        (&v["name"], &v["status"]),
        (&json!("Acme YouTube"), &json!("connected"))
    );

    let of_record = format!("/planner/posts/{post}/insights");
    w.refused(&w.member, Method::GET, &of_record, None, BAD)
        .await;
    let news = json!({ "connection": "c1", "network": "youtube", "posts": [
        { "id": "v1", "text": "Pizza", "url": "https://youtu.be/v1", "at": instant(now_ms()), "record": post }] });
    w.hear("posts.updated", news).await;
    let told = json!({ "network": "youtube", "countries": [{ "name": "IN", "likes": 12 }] });
    for path in [of_record.as_str(), "/social/accounts/c1/posts/v1/insights"] {
        let ask = w.ok(&w.member, Method::GET, path, None);
        let (seen, asked) = serve(&LINE, &w.h, ORG, ask, |_| Ok(told.clone())).await;
        assert_eq!(seen, told);
        assert_eq!(
            (&asked[0]["kind"], &asked[0]["args"]),
            (&json!("social.insights"), &json!({ "post": "v1" }))
        );
    }
    w.h.drop().await;
}
