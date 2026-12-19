//! Social campaigns end to end: posts planned together, checked and launched together, paused, tried again and added
//! up, with the yes of somebody else in between.

use crate::tests::{ORG, World, world};
use crate::util::{DAY_MS, HOUR_MS, instant, now_ms, parse_instant};
use axum::http::Method;
use axum::http::StatusCode as S;
use serde_json::{Value, json};

const BUSY: S = S::CONFLICT;
const BAD: S = S::UNPROCESSABLE_ENTITY;

fn later(days: i64) -> String {
    instant(now_ms() + days * DAY_MS)
}

impl World {
    async fn do_it(&self, who: &str, path: &str, body: Value) -> Value {
        self.ok(who, Method::POST, path, Some(body)).await
    }

    async fn not_now(&self, path: &str, body: Value, status: S) -> Value {
        self.refused(&self.owner, Method::POST, path, Some(body), status)
            .await
    }

    async fn campaign(&self, name: &str) -> String {
        let v = json!({ "name": name, "channel": "social", "status": "planned", "goal": "More bookings" });
        self.seed("campaigns", v).await
    }

    /// A draft of the campaign, written with the composer.
    async fn written(&self, campaign: &str, network: &str, title: &str, at: &str) -> String {
        let body = json!({ "title": title, "text": format!("{title}, all week"), "targets": [{ "network": network }], "campaign": campaign, "action": "draft", "at": at });
        let r = self.do_it(&self.member, "/planner/posts", body).await;
        r["posts"][0]["id"].as_str().unwrap().to_owned()
    }

    async fn seen(&self, campaign: &str) -> Value {
        let path = format!("/social-campaigns/{campaign}");
        self.ok(&self.member, Method::GET, &path, None).await
    }

    async fn where_is(&self, post: &str) -> String {
        self.values("posts", post).await["status"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// What the network said about a post that was on its way.
    async fn answered(&self, post: &str, change: Value) {
        let p = self.h.records.get(ORG, "posts", post).await.unwrap();
        let change = change.as_object().unwrap().clone();
        crate::common::save(
            &self.h.records,
            ORG,
            "posts",
            &p.unwrap(),
            change,
            "integrations@events",
        )
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn posts_are_planned_launched_and_added_up_together() {
    let w = world().await;
    let c = w.campaign("Opening").await;
    let act = |a: &str| format!("/campaigns/{c}/do/{a}");
    let times = format!("/social-campaigns/{c}/times");
    w.not_now(&act("launch"), json!({}), BAD).await;
    w.not_now(&times, json!({}), BAD).await;

    let a = w.written(&c, "x", "Doors open", "").await;
    let b = w.written(&c, "facebook", "First menu", "").await;
    let i = w.written(&c, "instagram", "The room", "").await;
    let seen = w.seen(&c).await;
    assert_eq!(seen["figures"]["posts"], 3);
    assert_eq!(seen["figures"]["likes"], Value::Null);
    let wrong = |v: &Value, id: &str| {
        let posts = v["posts"].as_array().unwrap();
        let p = posts.iter().find(|p| p["id"] == id).unwrap();
        p["problems"].as_array().unwrap().len()
    };
    assert_eq!((wrong(&seen, &a), wrong(&seen, &i)), (0, 1));
    let e = w.not_now(&act("launch"), json!({}), BAD).await;
    let said = e["fields"][&i].as_str().unwrap();
    assert!(said.contains("The room (Instagram)"), "{e}");
    assert_eq!(w.where_is(&a).await, "draft");

    // The post without a picture leaves the campaign; it stays in the planner.
    let posts = format!("/social-campaigns/{c}/posts");
    let left = w
        .do_it(&w.member, &posts, json!({ "ids": [i], "out": true }))
        .await;
    assert_eq!(left["posts"].as_array().unwrap().len(), 2);
    assert!(w.values("posts", &i).await["campaign"].is_null());
    w.not_now(&posts, json!({ "ids": [] }), BAD).await;

    // Times: with a gap in the order given, or the planner's own.
    for bad in [
        json!({ "at": "yesterday" }),
        json!({ "at": later(-1) }),
        json!({ "at": later(1), "gapHours": 200 }),
        json!({}),
    ] {
        w.not_now(&times, bad, BAD).await;
    }
    let first = later(1);
    let body = json!({ "ids": [b, a], "at": first, "gapHours": 3 });
    let r = w.do_it(&w.member, &times, body).await;
    assert_eq!(
        (&r["posts"][0]["id"], &r["posts"][1]["id"]),
        (&json!(b), &json!(a))
    );
    let at = |v: &Value| parse_instant(v["values"]["scheduledAt"].as_str().unwrap()).unwrap();
    assert_eq!(at(&r["posts"][1]) - at(&r["posts"][0]), 3 * HOUR_MS);
    let o = w.ok(&w.owner, Method::GET, "/planner", None).await;
    let mut s = o["settings"].clone();
    s["times"] = json!([{ "weekday": 1, "time": "09:00" }, { "weekday": 4, "time": "18:00" }]);
    w.ok(&w.owner, Method::PUT, "/planner", Some(s)).await;
    let r = w.do_it(&w.member, &times, json!({})).await;
    assert!(at(&r["posts"][0]) > now_ms());

    // Launched together: what has a time waits for it.
    w.refused(&w.member, Method::POST, &act("launch"), None, S::FORBIDDEN)
        .await;
    let r = w.do_it(&w.owner, &act("launch"), json!({})).await;
    assert_eq!(
        (&r["campaign"]["values"]["status"], &r["posts"]),
        (&json!("active"), &json!(2))
    );
    assert_eq!(w.where_is(&a).await, "scheduled");
    w.not_now(&act("resume"), json!({}), BUSY).await;
    w.not_now(&act("dance"), json!({}), S::NOT_FOUND).await;

    // Paused, everything waits as a draft and keeps its time.
    w.do_it(&w.owner, &act("pause"), json!({})).await;
    assert_eq!(w.where_is(&b).await, "draft");
    for a in ["pause", "launch", "retry"] {
        w.not_now(&act(a), json!({}), BUSY).await;
    }
    w.do_it(&w.owner, &act("resume"), json!({})).await;
    assert_eq!(w.where_is(&b).await, "scheduled");

    // A post written later goes out with another launch, at once without a time.
    let n = w.written(&c, "threads", "One more", "").await;
    w.pass(now_ms()).await;
    assert_eq!(w.status(&c).await, "active");
    w.do_it(
        &w.owner,
        "/planner/guard",
        json!({ "paused": true, "reason": "Storm" }),
    )
    .await;
    let e = w.not_now(&act("launch"), json!({}), BUSY).await;
    assert!(e["error"].as_str().unwrap().contains("Storm"), "{e}");
    w.do_it(&w.owner, "/planner/guard", json!({ "paused": false }))
        .await;
    w.do_it(&w.owner, &act("launch"), json!({})).await;
    assert_eq!(w.where_is(&n).await, "queued");
    w.not_now(&act("retry"), json!({}), BAD).await;

    // Two are out, one failed: the campaign is done and says what happened.
    let out = |likes: i64| json!({ "status": "published", "likes": likes, "views": 100 });
    w.answered(&a, out(5)).await;
    w.answered(&n, out(7)).await;
    w.answered(&b, json!({ "status": "failed", "error": "Too long" }))
        .await;
    let link = json!({ "label": "Book now", "code": "book-now", "destination": "https://acme.com/book", "channel": "instagram", "medium": "social", "campaign": c, "clicks": 4 });
    w.seed("links", link).await;
    w.pass(now_ms()).await;
    assert_eq!(w.status(&c).await, "completed");
    let seen = w.seen(&c).await;
    let f = &seen["figures"];
    assert_eq!(
        (
            &f["published"],
            &f["failed"],
            &f["waiting"],
            &f["likes"],
            &f["views"],
            &f["shares"]
        ),
        (
            &json!(2),
            &json!(1),
            &json!(0),
            &json!(12),
            &json!(200),
            &Value::Null
        )
    );
    assert_eq!(seen["networks"].as_array().unwrap().len(), 3);
    assert_eq!(seen["links"][0]["clicks"], 4);
    let why = seen["campaign"]["values"]["error"].as_str().unwrap();
    assert!(why.contains("1 of 3") && why.contains("Too long"), "{why}");

    let r = w.do_it(&w.owner, &act("retry"), json!({})).await;
    assert_eq!(r["retried"], 1);
    assert_eq!(w.where_is(&b).await, "queued");
    w.do_it(&w.owner, &act("cancel"), json!({})).await;
    w.not_now(&act("cancel"), json!({}), BUSY).await;

    // A copy starts again with drafts and no results.
    let r = w
        .do_it(&w.member, &format!("/campaigns/{c}/duplicate"), json!({}))
        .await;
    assert_eq!(r["campaign"]["values"]["name"], "Opening (copy)");
    let copy = w.seen(r["campaign"]["id"].as_str().unwrap()).await;
    assert_eq!(
        (&copy["figures"]["waiting"], &copy["figures"]["likes"]),
        (&json!(3), &Value::Null)
    );
    assert!(copy["posts"][0]["values"]["scheduledAt"].is_null());
    w.h.drop().await;
}

#[tokio::test]
async fn nothing_changes_while_it_waits_for_a_yes() {
    let w = world().await;
    let c = w.campaign("Opening").await;
    let a = w.written(&c, "x", "Doors open", &later(1)).await;
    let act = |a: &str| format!("/campaigns/{c}/do/{a}");
    let ask = format!("/campaigns/{c}/submit");
    let body = json!({ "reviewer": "", "note": "For Monday" });
    w.not_now(&act("withdraw"), json!({}), BUSY).await;
    w.not_now(&act("pause"), json!({}), BUSY).await;
    let r = w.do_it(&w.member, &ask, body.clone()).await;
    let approval = r["approval"]["id"].as_str().unwrap().to_owned();
    let details = r["approval"]["values"]["details"].as_str().unwrap();
    assert!(
        details.contains("1 post on X") && details.contains("For Monday"),
        "{details}"
    );
    w.not_now(&ask, body.clone(), BUSY).await;

    // The posts stay as they were shown, whichever way somebody tries.
    let change = json!({ "title": "Other", "text": "Other", "targets": [{ "network": "x" }], "campaign": c });
    let other = w.written("", "x", "Not in it", "").await;
    for (path, body) in [
        (format!("/planner/posts/{a}/do/publish"), json!({})),
        (format!("/planner/posts/{a}/do/copy"), json!({})),
        (
            format!("/calendar/posts/{a}/move"),
            json!({ "to": later(3) }),
        ),
        (format!("/social-campaigns/{c}/times"), json!({})),
        (
            format!("/social-campaigns/{c}/posts"),
            json!({ "ids": [other] }),
        ),
        ("/planner/posts".to_owned(), change.clone()),
    ] {
        w.not_now(&path, body, BUSY).await;
    }
    let path = format!("/planner/posts/{a}");
    w.refused(&w.owner, Method::PUT, &path, Some(change), BUSY)
        .await;
    let bulk = json!({ "ids": [a], "action": "shift", "amount": 1, "unit": "days" });
    let r = w.do_it(&w.owner, "/planner/bulk", bulk).await;
    assert_eq!(r["failed"], 1);
    let form = format!("/m/posts/{a}");
    let was = w.ok(&w.owner, Method::GET, &form, None).await;
    let next = json!({ "version": was["version"], "values": { "title": "Other", "network": "x", "status": "draft", "text": "Other" } });
    w.refused(&w.owner, Method::PUT, &form, Some(next), BUSY)
        .await;

    // Taken back it changes again; asked again and approved, it launches.
    w.do_it(&w.member, &act("withdraw"), json!({})).await;
    assert_eq!(w.status(&c).await, "planned");
    w.do_it(
        &w.member,
        &format!("/social-campaigns/{c}/posts"),
        json!({ "ids": [other] }),
    )
    .await;
    let r = w.do_it(&w.member, &ask, body).await;
    let again = r["approval"]["id"].as_str().unwrap().to_owned();
    assert_ne!(again, approval);
    let decide = format!("/approvals/{again}/decide");
    w.do_it(&w.owner, &decide, json!({ "decision": "approved" }))
        .await;
    assert_eq!(w.status(&c).await, "active");
    assert_eq!(
        (w.where_is(&a).await, w.where_is(&other).await),
        ("scheduled".into(), "queued".into())
    );
    assert_eq!(w.values("approvals", &again).await["status"], "approved");

    // Nothing went out at all.
    w.do_it(&w.owner, &act("pause"), json!({})).await;
    w.do_it(
        &w.owner,
        &format!("/social-campaigns/{c}/posts"),
        json!({ "ids": [a], "out": true }),
    )
    .await;
    w.answered(&other, json!({ "status": "failed" })).await;
    w.do_it(&w.owner, &act("resume"), json!({})).await;
    w.pass(now_ms()).await;
    assert_eq!(w.status(&c).await, "failed");
    w.h.drop().await;
}

#[tokio::test]
async fn tools_do_the_same_and_other_organizations_see_nothing() {
    let w = world().await;
    let c = w.campaign("Opening").await;
    let a = w.written("", "x", "Doors open", "").await;
    let mut mcp = w.h.mcp().await;
    let args = |more: Value| {
        let mut v = json!({ "org": ORG, "campaign_id": c });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    let why = "asked by the owner";
    let r = mcp
        .call(
            "set_social_campaign_posts",
            args(json!({ "ids": [a], "reason": why })),
        )
        .await
        .unwrap();
    assert_eq!(r["figures"]["posts"], 1);
    let body = args(json!({ "at": later(2), "gapHours": 1, "reason": why }));
    let r = mcp.call("plan_social_campaign", body).await.unwrap();
    assert!(r["posts"][0]["values"]["scheduledAt"].is_string());
    let r = mcp.call("get_social_campaign", args(json!({}))).await;
    assert_eq!(r.unwrap()["posts"][0]["id"], a);
    let body = args(json!({ "confirm": true, "reason": why }));
    mcp.call("launch_campaign", body).await.unwrap();
    assert_eq!(w.where_is(&a).await, "scheduled");

    // Another kind of campaign is not one of these, and one kept by hand is left alone.
    let mail = json!({ "name": "Mail", "channel": "email", "status": "planned" });
    let mail = w.seed("campaigns", mail).await;
    w.refused(
        &w.owner,
        Method::GET,
        &format!("/social-campaigns/{mail}"),
        None,
        S::NOT_FOUND,
    )
    .await;
    let hand = json!({ "name": "Agency", "channel": "social", "status": "active" });
    let hand = w.seed("campaigns", hand).await;
    w.pass(now_ms()).await;
    assert_eq!(w.status(&hand).await, "active");
    let values =
        json!({ "values": { "name": "X", "channel": "social", "status": "pending-approval" } });
    w.not_now("/m/campaigns", values, BAD).await;

    let path = format!("/social-campaigns/{c}");
    w.foreign(Method::GET, &path, Value::Null).await;
    for end in ["posts", "times"] {
        w.foreign(
            Method::POST,
            &format!("{path}/{end}"),
            json!({ "ids": [a] }),
        )
        .await;
    }
    w.h.drop().await;
}
