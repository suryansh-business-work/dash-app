//! The post planner end to end: writing for several networks, approval, the queue and its stop switch, bulk changes,
//! AI help, publishing by hand, library pictures, push checks, link edits, and what runs after a campaign.

use crate::planner::Planner;
use crate::tests::{ORG, World, world, world_of};
use crate::util::{DAY_MS, HOUR_MS, instant, now_ms, parse_instant};
use axum::http::Method;
use axum::http::StatusCode as S;
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use serde_json::{Map, Value, json};

const PICTURE: &str = "https://cdn.example.com/a.jpg";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";

fn later(days: i64) -> String {
    instant(now_ms() + days * DAY_MS)
}

/// `base` with some values changed.
fn with(base: &Value, more: &Value) -> Value {
    let mut b = base.clone();
    for (k, v) in more.as_object().unwrap() {
        b[k] = v.clone();
    }
    b
}

impl World {
    async fn get(&self, who: &str, path: &str) -> Value {
        self.ok(who, Method::GET, path, None).await
    }

    async fn post(&self, who: &str, path: &str, body: Value) -> Value {
        self.ok(who, Method::POST, path, Some(body)).await
    }

    /// A refused POST.
    async fn no(&self, who: &str, path: &str, body: Value, status: S) -> Value {
        self.refused(who, Method::POST, path, Some(body), status)
            .await
    }

    async fn planner(&self, change: Value) -> Value {
        let o = self.get(&self.owner, "/planner").await;
        self.ok(
            &self.owner,
            Method::PUT,
            "/planner",
            Some(with(&o["settings"], &change)),
        )
        .await
    }

    async fn post_status(&self, id: &str) -> String {
        self.values("posts", id).await["status"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn draft(&self, network: &str) -> String {
        self.seed("posts", json!({ "title": format!("On {network}"), "network": network, "text": "Hello", "mediaUrl": PICTURE, "status": "draft" })).await
    }

    async fn empty_draft(&self) -> String {
        self.seed(
            "posts",
            json!({ "title": "Empty", "network": "instagram", "status": "draft" }),
        )
        .await
    }
}

#[tokio::test]
async fn one_post_is_written_for_several_networks() {
    let w = world().await;
    let account = w
        .seed(
            "channels",
            json!({ "name": "Shop", "type": "social", "network": "x", "status": "connected" }),
        )
        .await;
    w.seed("channels", json!({ "name": "Old", "type": "social", "network": "x", "status": "connected", "active": false })).await;
    let o = w.get(&w.member, "/planner").await;
    assert_eq!(
        (&o["manager"], o["accounts"].as_array().unwrap().len()),
        (&json!(false), 1)
    );
    assert_eq!(o["guard"]["paused"], false);

    let base = json!({
        "title": "Launch", "text": "We are open", "captions": { "x": "Open!" , "facebook": "  " },
        "targets": [{ "network": "x", "account": account }, { "network": "facebook" }],
        "labels": [" Sale", "sale"], "action": "draft",
    });
    let path = "/planner/posts";
    let r = w.post(&w.member, path, base.clone()).await;
    let p = &r["posts"];
    assert_eq!(p[0]["values"]["text"], "Open!");
    assert_eq!(p[1]["values"]["text"], "We are open");
    assert_eq!(p[1]["values"]["labels"], json!(["Sale"]));
    assert_eq!(p[0]["values"]["status"], "draft");

    // Everything wrong is told at once, per network, and nothing is saved.
    let wrong = json!({ "title": "", "action": "schedule", "at": "2020-01-01T00:00:00Z", "labels": ["a".repeat(41)],
        "targets": [{ "network": "instagram" }, { "network": "instagram" }, { "network": "fax" }] });
    let bad = w
        .no(&w.owner, path, with(&base, &wrong), S::UNPROCESSABLE_ENTITY)
        .await;
    for k in ["title", "targets", "labels", "at", "fax.network"] {
        assert!(bad["fields"][k].is_string(), "{k}: {bad}");
    }
    for (more, field) in [
        (json!({ "action": "fax" }), "action"),
        (json!({ "at": "tomorrow" }), "at"),
        (json!({ "action": "schedule" }), "at"),
        (json!({ "targets": [] }), "targets"),
        (
            json!({ "action": "approval", "targets": [{ "network": "youtube" }] }),
            "youtube.mediaUrl",
        ),
    ] {
        let bad = w
            .no(&w.owner, path, with(&base, &more), S::UNPROCESSABLE_ENTITY)
            .await;
        assert!(bad["fields"][field].is_string(), "{field}: {bad}");
    }
    assert_eq!(w.rows("posts").await.len(), 2);

    let ask = with(&base, &json!({ "action": "approval", "at": later(2) }));
    let sent = w.post(&w.member, path, ask).await;
    assert_eq!(sent["posts"][0]["values"]["status"], "pending-approval");
    assert_eq!(w.rows("approvals").await.len(), 2);
    let now = with(&base, &json!({ "action": "now", "at": later(2) }));
    let now = w.post(&w.owner, path, now).await;
    assert_eq!(now["posts"][0]["values"]["status"], "queued");
    assert!(now["posts"][0]["values"]["scheduledAt"].is_null());

    // The list carries every post.
    let all = w.get(&w.member, path).await;
    assert_eq!(all["items"].as_array().unwrap().len(), 6);
    w.h.drop().await;
}

#[tokio::test]
async fn posts_wait_for_approval_and_for_the_stop_switch() {
    let w = world().await;
    let put = |who: String, body: Value, s: S| {
        let w = &w;
        async move {
            w.refused(&who, Method::PUT, "/planner", Some(body), s)
                .await
        }
    };
    put(w.member.clone(), json!({}), S::FORBIDDEN).await;
    let bad = put(
        w.owner.clone(),
        json!({ "minScore": 500 }),
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    assert!(bad["fields"]["minScore"].is_string());
    let s = w.planner(json!({ "approvalRequired": true, "times": [{ "weekday": 1, "time": "09:00" }, { "weekday": 4, "time": "18:00", "network": "x" }], "goals": { "x": 3 } })).await;
    assert_eq!(s["version"], 1);
    let old = serde_json::to_value(Planner::default()).unwrap();
    put(w.owner.clone(), old, S::CONFLICT).await;
    let free = w.get(&w.member, "/planner/times?network=x&count=2").await;
    assert_eq!(free["times"].as_array().unwrap().len(), 2);
    let o = w.get(&w.member, "/planner").await;
    assert_eq!(o["goals"][0]["goal"], 3);

    // A member sends for approval; an owner may publish at once. The generic forms follow the same rule.
    let id = w.draft("x").await;
    let go = format!("/planner/posts/{id}/do/publish");
    w.no(&w.member, &go, json!({}), S::FORBIDDEN).await;
    let row = w.h.records.get(ORG, "posts", &id).await.unwrap().unwrap();
    let mut v = row.values.clone();
    v.insert("status".into(), json!("queued"));
    let generic = format!("/m/posts/{id}");
    let write = json!({ "values": v, "version": row.version });
    let form = |who: String, body: Value, s: S| {
        let (w, generic) = (&w, &generic);
        async move { w.refused(&who, Method::PUT, generic, Some(body), s).await }
    };
    form(w.member.clone(), write.clone(), S::FORBIDDEN).await;
    v.insert("text".into(), json!("a".repeat(281)));
    let long = json!({ "values": v, "version": row.version });
    let bad = form(w.owner.clone(), long, S::UNPROCESSABLE_ENTITY).await;
    assert!(
        bad["fields"]["text"].as_str().unwrap().contains("280"),
        "{bad}"
    );

    // Stopped: nothing is queued by hand or by the clock, and an approved post waits.
    let guard = "/planner/guard";
    let stop = |on: bool, why: &str| json!({ "paused": on, "reason": why });
    w.no(&w.owner, guard, stop(true, " "), S::UNPROCESSABLE_ENTITY)
        .await;
    w.no(&w.member, guard, stop(true, "x"), S::FORBIDDEN).await;
    let g = w.post(&w.owner, guard, stop(true, "Wrong price")).await;
    assert_eq!(
        (&g["paused"], &g["by"]),
        (&json!(true), &json!("owner@acme.com"))
    );
    let no = w.no(&w.owner, &go, json!({}), S::CONFLICT).await;
    assert_eq!(no["error"], "Publishing is stopped: Wrong price");
    form(w.owner.clone(), write, S::CONFLICT).await;
    let due = w.seed("posts", json!({ "title": "Due", "network": "x", "text": "Hi", "status": "scheduled", "scheduledAt": later(-1) })).await;
    crate::jobs::publish_due(&w.h.records, ORG, now_ms())
        .await
        .unwrap();
    assert_eq!(w.post_status(&due).await, "scheduled");
    w.post(
        &w.member,
        &format!("/planner/posts/{id}/do/approval"),
        json!({}),
    )
    .await;
    let approvals =
        w.h.records
            .all(ORG, "approvals", &Map::new())
            .await
            .unwrap();
    let d = w
        .post(
            &w.owner,
            &format!("/approvals/{}/decide", approvals[0].id),
            json!({ "decision": "approved" }),
        )
        .await;
    assert_eq!(d["post"]["values"]["status"], "scheduled");
    w.post(&w.owner, guard, stop(false, "")).await;
    crate::jobs::publish_due(&w.h.records, ORG, now_ms() + 1000)
        .await
        .unwrap();
    assert_eq!(w.post_status(&due).await, "queued");
    assert_eq!(w.post_status(&id).await, "queued");
    w.h.drop().await;
}

#[tokio::test]
async fn a_post_changes_until_it_is_out() {
    let w = world().await;
    let id = w.draft("x").await;
    let path = format!("/planner/posts/{id}");
    let act = |a: &str| format!("{path}/do/{a}");
    let base =
        json!({ "title": "New", "text": "Better", "targets": [{ "network": "x" }], "action": "" });
    let edit = |more: Value| Some(with(&base, &more));
    let put = async |more: Value| w.ok(&w.owner, Method::PUT, &path, edit(more)).await;
    let wont =
        async |more: Value, s: S| w.refused(&w.owner, Method::PUT, &path, edit(more), s).await;
    let e = put(json!({})).await;
    assert_eq!(
        (&e["post"]["values"]["status"], &e["post"]["values"]["text"]),
        (&json!("draft"), &json!("Better"))
    );
    let two = json!({ "targets": [{ "network": "x" }, { "network": "threads" }] });
    wont(two, S::UNPROCESSABLE_ENTITY).await;
    // Asked for approval twice: one request; back to draft closes it.
    put(json!({ "action": "approval" })).await;
    let again = put(json!({ "action": "approval", "text": "Best" })).await;
    assert_eq!(again["post"]["values"]["status"], "pending-approval");
    wont(json!({ "text": "a".repeat(281) }), S::UNPROCESSABLE_ENTITY).await;
    w.no(&w.owner, &act("publish"), json!({}), S::CONFLICT)
        .await;
    assert_eq!(w.rows("approvals").await.len(), 1);
    put(json!({ "action": "draft" })).await;
    assert_eq!(w.rows("approvals").await[0]["status"], "changes-requested");
    w.post(&w.member, &act("approval"), json!({})).await;
    w.post(&w.member, &act("draft"), json!({})).await;
    put(json!({ "action": "schedule", "at": later(1) })).await;
    assert_eq!(w.post_status(&id).await, "scheduled");
    let no = wont(json!({}), S::UNPROCESSABLE_ENTITY).await;
    assert!(no["fields"]["at"].is_string());

    // The network said no: the error shows, and it can be sent again.
    let ev = |status: &str, more: Value| {
        let v = with(&json!({ "status": status }), &more);
        Envelope::new(
            "integrations.deliveries.updated",
            "integrations",
            ORG,
            "x@events",
            1,
            json!({ "id": "d1", "title": "x", "values": v, "changed": ["status"], "source": format!("marketing.posts:{id}") }),
        )
    };
    w.post(&w.owner, &act("publish"), json!({})).await;
    for a in ["publish", "delete"] {
        w.no(&w.owner, &act(a), json!({}), S::CONFLICT).await;
    }
    wont(json!({}), S::CONFLICT).await;
    w.h.send(ev("failed", json!({ "error": "Token expired" })))
        .await;
    let d = w.get(&w.member, &path).await;
    assert_eq!(d["post"]["values"]["error"], "Token expired");
    w.post(&w.owner, &act("publish"), json!({})).await;
    let v = w.values("posts", &id).await;
    assert_eq!(v["status"], "queued");
    assert!(v.get("error").is_none_or(Value::is_null));
    w.h.send(ev(
        "published",
        json!({ "link": "https://x.com/1", "sentAt": instant(now_ms()) }),
    ))
    .await;
    for a in ["publish", "draft"] {
        w.no(&w.owner, &act(a), json!({}), S::CONFLICT).await;
    }
    w.no(&w.owner, &act("dance"), json!({}), S::NOT_FOUND).await;
    let copy = w.post(&w.member, &act("copy"), json!({})).await;
    assert_eq!(copy["post"]["values"]["title"], "New (copy)");
    assert!(
        copy["post"]["values"]
            .get("postUrl")
            .is_none_or(Value::is_null)
    );
    let copy = format!("/planner/posts/{}", copy["post"]["id"].as_str().unwrap());
    w.post(&w.member, &format!("{copy}/do/approval"), json!({}))
        .await;
    w.post(&w.member, &format!("{copy}/do/delete"), json!({}))
        .await;
    w.refused(&w.member, Method::GET, &copy, None, S::NOT_FOUND)
        .await;
    // Nothing to say and nothing to show: it cannot go out or be reviewed.
    let empty = w.empty_draft().await;
    for a in ["publish", "approval"] {
        w.no(
            &w.owner,
            &format!("/planner/posts/{empty}/do/{a}"),
            json!({}),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    }
    w.h.drop().await;
}

#[tokio::test]
async fn many_posts_change_at_once() {
    let w = world().await;
    let (a, b) = (w.draft("x").await, w.draft("facebook").await);
    let empty = w.empty_draft().await;
    let bulk = async |who: &str, ids: Value, more: Value| {
        let body = with(&more, &json!({ "ids": ids }));
        w.post(who, "/planner/bulk", body).await
    };
    let first = now_ms() + 2 * DAY_MS;
    let spread = json!({ "action": "schedule", "at": instant(first), "gap_hours": 24 });
    let r = bulk(&w.owner, json!([a, b, empty]), spread).await;
    assert_eq!((&r["done"], &r["failed"]), (&json!(2), &json!(1)));
    assert!(
        r["results"][2]["message"]
            .as_str()
            .unwrap()
            .contains("Instagram")
    );
    let at = |v: &Map<String, Value>| parse_instant(v["scheduledAt"].as_str().unwrap()).unwrap();
    let (first_at, second) = (
        at(&w.values("posts", &a).await),
        at(&w.values("posts", &b).await),
    );
    assert_eq!(second - first_at, DAY_MS);
    let shift = json!({ "action": "shift", "amount": 2, "unit": "hours" });
    let r = bulk(&w.member, json!([a]), shift.clone()).await;
    assert_eq!(r["failed"], 1);
    bulk(&w.owner, json!([a]), shift).await;
    assert_eq!(at(&w.values("posts", &a).await) - first_at, 2 * HOUR_MS);
    bulk(
        &w.owner,
        json!([a, b]),
        json!({ "action": "labels", "add": ["New", "Sale"] }),
    )
    .await;
    bulk(
        &w.owner,
        json!([a]),
        json!({ "action": "labels", "remove": ["sale"] }),
    )
    .await;
    assert_eq!(w.values("posts", &a).await["labels"], json!(["New"]));
    let r = bulk(&w.owner, json!([a, "gone"]), json!({ "action": "draft" })).await;
    assert_eq!(
        (&r["done"], &r["results"][1]["ok"]),
        (&json!(1), &json!(false))
    );
    let soon = json!({ "action": "schedule", "at": "soon" });
    let r = bulk(&w.owner, json!([a]), soon).await;
    assert_eq!(r["results"][0]["message"], "Pick a day and a time.");
    for bad in [
        json!({ "ids": [], "action": "draft" }),
        json!({ "ids": [a], "action": "schedule", "gap_hours": 1000 }),
    ] {
        w.no(&w.owner, "/planner/bulk", bad, S::UNPROCESSABLE_ENTITY)
            .await;
    }
    w.h.drop().await;
}

#[tokio::test]
async fn ai_writes_checks_and_explains() {
    let w = world_of(true).await;
    let ask = async |path: &str, body: Value, answer: Result<Value, &str>| {
        let text = answer.map(|v| v.to_string());
        let (r, _) = tokio::join!(
            w.call(&w.member, Method::POST, path, Some(body)),
            w.h.ai_reply(ORG, text.as_deref().map_err(|e| *e), 10)
        );
        r
    };
    let captions = "/planner/captions";
    let answer = json!({ "captions": [
        { "network": "x", "text": "b".repeat(275), "hashtags": ["#a b", "sale", "toolongtofit"] },
        { "network": "facebook", "text": " Come by ", "hashtags": ["#Food"] },
    ] });
    let want = json!({ "brief": "We open", "networks": ["x", "facebook", "linkedin"] });
    let (s, c) = ask(captions, want, Ok(answer.clone())).await;
    assert_eq!(s, S::OK, "{c}");
    assert_eq!(c["captions"].as_array().unwrap().len(), 2);
    assert_eq!(c["captions"][0]["text"], "Come by");
    assert_eq!(c["captions"][1]["hashtags"], json!(["ab"]));
    let other = json!({ "brief": "We open", "networks": ["youtube"] });
    let (s, e) = ask(captions, other.clone(), Ok(answer)).await;
    assert_eq!(s, S::UNPROCESSABLE_ENTITY, "{e}");
    let (s, _) = ask(captions, other, Err("busy")).await;
    assert_eq!(s, S::BAD_GATEWAY);
    for bad in [
        json!({ "brief": " ", "networks": ["x"] }),
        json!({ "brief": "x", "networks": ["fax"] }),
    ] {
        w.no(&w.member, captions, bad, S::UNPROCESSABLE_ENTITY)
            .await;
    }

    w.planner(json!({ "voice": "Warm", "parameters": ["Hook", "Clear"] }))
        .await;
    w.seed(
        "content",
        json!({ "title": "Planned one", "status": "idea", "format": "blog-post", "channel": "website" }),
    )
    .await;
    let answer = json!({ "ideas": [{ "title": " Tour ", "brief": "Show it", "channel": "instagram" }, { "title": "", "brief": "", "channel": "" }, { "title": "B", "brief": "", "channel": "fax" }] });
    let topic = json!({ "topic": "Our cafe", "count": 3 });
    let (s, i) = ask("/planner/ideas", topic, Ok(answer)).await;
    assert_eq!(s, S::OK, "{i}");
    assert_eq!(
        i["ideas"],
        json!([{ "title": "Tour", "brief": "Show it", "channel": "instagram" }, { "title": "B", "brief": "", "channel": "" }])
    );

    // The check: the list decides the score, and a change makes it old.
    let id = w.draft("x").await;
    let check = "/planner/check";
    let answer = json!({ "points": [{ "parameter": "clear", "score": 8, "reason": "Short" }, { "parameter": "Other", "score": 20, "reason": "" }], "summary": "Good", "better_text": "Hi" });
    let (s, r) = ask(check, json!({ "ids": [id] }), Ok(answer)).await;
    assert_eq!(s, S::OK, "{r}");
    let report = &r["results"][0]["report"];
    // "Clear" has a point with its name; "Hook" has none, so it does not count.
    assert_eq!(
        (&report["score"], &report["low"]),
        (&json!(80), &json!(false)),
        "{report}"
    );
    let silent = json!({ "points": [], "summary": "", "better_text": "" });
    let (_, r) = ask(check, json!({ "ids": [id] }), Ok(silent)).await;
    assert_eq!(r["results"][0]["ok"], false);
    let wordless = w.empty_draft().await;
    let r = w.post(&w.member, check, json!({ "ids": [wordless] })).await;
    assert_eq!(r["results"][0]["message"], "Write the text first.");
    w.no(
        &w.member,
        check,
        json!({ "ids": [] }),
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    let list = w.get(&w.member, "/planner/posts").await;
    let rows = list["items"].as_array().unwrap();
    let row = rows.iter().find(|p| p["id"] == id.as_str()).unwrap();
    assert_eq!((&row["score"], &row["stale"]), (&json!(80), &json!(false)));

    // The report of what is not out yet: the average, the weak spots, and what still needs a check.
    let quality = "/planner/quality";
    let q = w.get(&w.member, quality).await;
    assert_eq!(
        (&q["checked"], &q["average"], &q["low"]),
        (&json!(1), &json!(80.0), &json!(0)),
        "{q}"
    );
    assert_eq!(
        q["byParameter"],
        json!([{ "name": "Clear", "average": 8.0, "posts": 1 }])
    );
    w.planner(json!({ "minScore": 90, "autoCheck": true }))
        .await;
    let fresh = w.draft("linkedin").await;
    let q = w.get(&w.member, quality).await;
    assert_eq!(
        (&q["low"], &q["checkNext"]),
        (&json!(1), &json!([fresh])),
        "{q}"
    );
    assert_eq!(q["improveFirst"][0]["weakest"]["reason"], "Short");
    assert_eq!(q["byNetwork"][0]["name"], "x");

    let path = format!("/planner/posts/{id}");
    let analysis = format!("{path}/analysis");
    w.no(&w.member, &analysis, json!({}), S::CONFLICT).await;
    let proof = json!({ "url": "https://x.com/1" });
    w.post(&w.member, &format!("{path}/posted"), proof).await;
    let answer = json!({ "score": 130, "summary": "Did well", "worked": ["Hook", " "], "improve": [], "try_next": ["Video"] });
    let (s, r) = ask(&analysis, json!({}), Ok(answer)).await;
    assert_eq!(s, S::OK, "{r}");
    assert_eq!(
        (&r["score"], &r["worked"]),
        (&json!(100.0), &json!(["Hook"]))
    );
    let d = w.get(&w.member, &path).await;
    assert_eq!(d["check"]["stale"], false);
    assert_eq!(d["analysis"]["report"]["summary"], "Did well");
    w.h.drop().await;
}

#[tokio::test]
async fn somebody_publishes_by_hand() {
    let w = world().await;
    let id = w.draft("instagram").await;
    let path = format!("/planner/posts/{id}");
    let (by_hand, posted) = (format!("{path}/by-hand"), format!("{path}/posted"));
    let task =
        |who: &str| json!({ "assignee": who, "due": "2027-01-05", "note": "Use the shop phone" });
    let proof = json!({ "url": "https://i.g/1" });
    w.no(&w.member, &by_hand, task("Sam"), S::UNPROCESSABLE_ENTITY)
        .await;
    w.post(&w.member, &format!("{path}/do/approval"), json!({}))
        .await;
    w.no(&w.member, &posted, proof.clone(), S::CONFLICT).await;
    let t = w.post(&w.member, &by_hand, task("Sam@acme.com")).await;
    assert_eq!(t["post"]["values"]["status"], "draft");
    assert_eq!(
        t["task"]["values"]["title"],
        "Publish on Instagram: On instagram"
    );
    let d = w.get(&w.member, &path).await;
    assert_eq!(d["tasks"].as_array().unwrap().len(), 1);
    let script = json!({ "url": "javascript:1" });
    w.no(&w.member, &posted, script, S::UNPROCESSABLE_ENTITY)
        .await;
    w.post(&w.member, &posted, proof.clone()).await;
    assert_eq!(w.post_status(&id).await, "published");
    assert_eq!(w.rows("tasks").await[0]["status"], "done");
    w.no(&w.member, &posted, proof, S::CONFLICT).await;
    w.no(&w.member, &by_hand, task("sam@acme.com"), S::CONFLICT)
        .await;
    let empty = format!("/planner/posts/{}/by-hand", w.empty_draft().await);
    let sam = task("sam@acme.com");
    w.no(&w.member, &empty, sam, S::UNPROCESSABLE_ENTITY).await;
    w.h.drop().await;
}

#[tokio::test]
async fn library_pictures_get_a_public_address() {
    let w = world().await;
    let upload = async |name: &str, bytes: &[u8]| {
        let path = format!("/api/o/{ORG}/files?module=media&field=file");
        let (s, f) = w.h.upload(&path, name, bytes, Some(&w.owner)).await;
        assert!(s.is_success(), "{f}");
        let file = json!({ "name": name, "kind": "photo", "file": f });
        w.seed("media", file).await
    };
    let photo = upload("my photo.png", PNG).await;
    let a = w
        .post(&w.member, &format!("/media/{photo}/address"), json!({}))
        .await;
    let url = a["url"].as_str().unwrap();
    assert!(url.ends_with("/my-photo.png"), "{url}");
    let path = &url[url.find("/api/").unwrap()..];
    let (s, h, _) = w.public(path, &[]).await;
    assert_eq!(
        (s, h["content-type"].to_str().unwrap()),
        (S::OK, "image/png")
    );
    let guess = format!("/api/p/{ORG}/media/{photo}/{}/x.png", "0".repeat(64));
    let (s, _, _) = w.public(&guess, &[]).await;
    assert_eq!(s, S::NOT_FOUND);
    // A PDF gets one too, to hand over in a message; it is saved, never shown as a page of this origin.
    let paper = upload("a.pdf", b"%PDF-1.4\n").await;
    let a = w
        .post(&w.member, &format!("/media/{paper}/address"), json!({}))
        .await;
    let url = a["url"].as_str().unwrap();
    let (s, h, _) = w.public(&url[url.find("/api/").unwrap()..], &[]).await;
    assert_eq!(
        (s, h["content-type"].to_str().unwrap()),
        (S::OK, "application/pdf")
    );
    assert_eq!(h["content-disposition"], "attachment");
    w.h.drop().await;
}

#[tokio::test]
async fn a_push_is_measured_tested_and_dead_devices_go() {
    let w = world_of(true).await;
    for c in [
        json!({ "name": "Asha", "email": "asha@example.com" }),
        json!({ "name": "Ben", "email": "ben@example.com" }),
        json!({ "name": "Cara" }),
    ] {
        w.seed("contacts", c).await;
    }
    let list = w
        .seed(
            "audiences",
            json!({ "name": "All", "kind": "segment", "mode": "live" }),
        )
        .await;
    let device = w.seed("push-devices", json!({ "title": "Phone", "person": "asha@example.com", "platform": "ios", "token": "t", "key": "k" })).await;
    w.seed(
        "push-devices",
        json!({ "title": "Web", "platform": "web", "token": "u", "key": "l" }),
    )
    .await;
    let reach = "/engagement/reach";
    let r = w.post(&w.member, reach, json!({ "audience": list })).await;
    assert_eq!(
        r,
        json!({ "people": 2, "leftOut": 1, "withDevice": 1, "devices": [{ "platform": "ios", "count": 1 }] })
    );
    let r = w.post(&w.member, reach, json!({ "platform": "web" })).await;
    assert_eq!((&r["people"], &r["withDevice"]), (&json!(0), &json!(0)));
    let gone = json!({ "audience": "gone" });
    w.no(&w.member, reach, gone, S::NOT_FOUND).await;

    let push = w
        .seed(
            "notifications",
            json!({ "title": "Sale", "kind": "push", "body": "Today only", "status": "draft" }),
        )
        .await;
    let path = format!("/notifications/{push}/test");
    let both = json!({ "to": ["asha@example.com", "ben@example.com"] });
    let t = w.post(&w.member, &path, both.clone()).await;
    assert_eq!(t["sent"], both["to"]);
    assert_eq!(t["withoutDevice"], json!(["ben@example.com"]));
    w.post(&w.member, &path, json!({})).await;
    let inbox = w.rows("customer-notifications").await;
    assert_eq!((inbox.len(), &inbox[0]["title"]), (3, &json!("Test: Sale")));
    assert_eq!(w.values("notifications", &push).await["status"], "draft");
    let many: Vec<String> = (0..11).map(|n| format!("a{n}@example.com")).collect();
    let many = json!({ "to": many });
    w.no(&w.member, &path, many, S::UNPROCESSABLE_ENTITY).await;
    let popup = w
        .seed(
            "notifications",
            json!({ "title": "Pop", "kind": "popup", "status": "draft" }),
        )
        .await;
    let path = format!("/notifications/{popup}/test");
    w.no(&w.member, &path, json!({}), S::UNPROCESSABLE_ENTITY)
        .await;

    // Integrations starts: it hears of both devices; then it says one is gone.
    let outbox =
        w.h.records
            .db
            .collection::<Document>(portal_engine::events::OUTBOX);
    let told = async || {
        outbox
            .count_documents(doc! { "routingKey": "marketing.push-devices.updated" })
            .await
            .unwrap()
    };
    let before = told().await;
    let ev = |kind: &str, source: &str, values: Value| {
        Envelope::new(
            kind,
            source,
            ORG,
            "x@events",
            0,
            json!({ "id": "e", "title": "x", "values": values, "changed": [] }),
        )
    };
    w.h.send(ev(crate::push::SNAPSHOT, "hr", json!({}))).await;
    assert_eq!(told().await, before);
    w.h.send(ev(crate::push::SNAPSHOT, "integrations", json!({})))
        .await;
    assert_eq!(told().await, before + 2);
    let dead = json!({ "device": device, "reason": "UNREGISTERED" });
    for values in [dead.clone(), dead, json!({})] {
        w.h.send(ev(crate::push::EXPIRED, "integrations", values))
            .await;
    }
    assert_eq!(w.rows("push-devices").await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn a_link_in_use_can_change() {
    let w = world().await;
    let campaign = w
        .seed(
            "campaigns",
            json!({ "name": "Spring Sale", "channel": "email" }),
        )
        .await;
    let body = json!({ "label": "Menu", "destination": "https://shop.example.com/a", "channel": "email", "medium": "email", "code": "menu", "campaign": campaign });
    let l = w.post(&w.member, "/links/new", body.clone()).await;
    let path = format!("/links/{}", l["link"]["id"].as_str().unwrap());
    assert_eq!(l["link"]["values"]["utmCampaign"], "spring_sale");
    let change = with(
        &body,
        &json!({ "destination": "https://shop.example.com/b", "channel": "instagram", "medium": "social", "code": "other", "active": false, "campaign": null }),
    );
    let e = w
        .ok(&w.member, Method::PUT, &path, Some(change.clone()))
        .await;
    let v = &e["link"]["values"];
    assert_eq!(
        (&v["code"], &v["utmSource"], &v["active"]),
        (&json!("menu"), &json!("instagram"), &json!(false))
    );
    assert!(v["campaign"].is_null() && v["utmCampaign"].is_null());
    let wrong = with(&change, &json!({ "label": "x", "campaign": "gone" }));
    let bad = w
        .refused(
            &w.member,
            Method::PUT,
            &path,
            Some(wrong),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(bad["fields"]["label"].is_string() && bad["fields"]["campaign"].is_string());
    w.h.drop().await;
}

#[tokio::test]
async fn steps_run_after_a_campaign_and_campaigns_compare() {
    let w = world().await;
    let (list, _) = w.audience().await;
    w.no_quiet(json!({})).await;
    let (c, other) = (w.email(&list).await, w.email(&list).await);
    let seq = w.seed("sequences", json!({ "name": "Second try", "steps": "[{\"kind\":\"email\",\"subject\":\"Hi\",\"body\":\"Again\"}]", "dailyLimit": 50, "quietStart": 21, "quietEnd": 9 })).await;
    let path = format!("/campaigns/{c}/followups");
    let base = json!({ "group": "not-opened", "hours": 24 });
    let step = |more: Value| with(&base, &more);
    let nothing = json!({ "group": "x" });
    let bad = w
        .no(&w.owner, &path, nothing, S::UNPROCESSABLE_ENTITY)
        .await;
    assert_eq!(bad["fields"].as_object().unwrap().len(), 3);
    for (action, field) in [
        ("sequence", "sequence"),
        ("audience", "name"),
        ("notification", "title"),
    ] {
        let s = step(json!({ "action": action }));
        let bad = w.no(&w.owner, &path, s, S::UNPROCESSABLE_ENTITY).await;
        assert!(bad["fields"][field].is_string());
    }
    let enroll = step(json!({ "action": "sequence", "sequence": seq }));
    w.no(&w.member, &path, enroll.clone(), S::FORBIDDEN).await;
    for s in [
        enroll,
        step(json!({ "action": "audience", "name": "Did not open" })),
        step(json!({ "action": "notification", "title": "Last day", "link": "/sale" })),
        step(json!({ "action": "audience", "name": "Clicked", "group": "clicked" })),
        step(json!({ "action": "sequence", "sequence": seq, "group": "opened" })),
        step(json!({ "action": "audience", "name": "Much later", "hours": 700 })),
    ] {
        w.post(&w.owner, &path, s).await;
    }
    let all = w.get(&w.member, &path).await;
    let last = format!("{path}/{}/remove", all["items"][5]["id"].as_str().unwrap());
    w.post(&w.owner, &last, json!({})).await;
    w.no(&w.owner, &last, json!({}), S::NOT_FOUND).await;

    let launch = |id: &str| format!("/campaigns/{id}/do/launch");
    w.post(&w.owner, &launch(&c), json!({})).await;
    let now = now_ms();
    w.pass(now).await;
    w.pass(now + 2 * 60_000).await;
    assert_eq!(w.status(&c).await, "completed");
    for task in w.h.records.all(ORG, "tasks", &Map::new()).await.unwrap() {
        w.say(
            &task.id,
            "updated",
            json!({ "status": "sent", "sentAt": instant(now) }),
        )
        .await;
    }
    let run = async |at: i64| {
        crate::followups::run(&w.h.records, ORG, at).await.unwrap();
    };
    run(now + HOUR_MS).await;
    assert!(w.rows("enrollments").await.is_empty());
    run(now + 25 * HOUR_MS).await;
    run(now + 25 * HOUR_MS).await;
    let all = w.get(&w.member, &path).await;
    let told: Vec<(&str, &str)> = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["status"].as_str().unwrap(), i["result"].as_str().unwrap()))
        .collect();
    assert_eq!(
        told,
        vec![
            (
                "done",
                "2 people enrolled, 0 left out (in it already or finished)"
            ),
            ("done", "2 people saved as a list"),
            ("done", "2 people notified"),
            (
                "failed",
                "Nobody is in this group, so there is no list to save."
            ),
            ("done", "Nobody was in this group"),
        ]
    );
    assert_eq!(w.rows("enrollments").await.len(), 2);
    assert_eq!(w.rows("customer-notifications").await.len(), 2);

    // A cancelled campaign has no steps any more; a social one has nobody to follow up.
    let path = format!("/campaigns/{other}/followups");
    let keep = step(json!({ "action": "audience", "name": "X" }));
    w.post(&w.owner, &path, keep.clone()).await;
    w.post(&w.owner, &launch(&other), json!({})).await;
    let cancel = format!("/campaigns/{other}/do/cancel");
    w.post(&w.owner, &cancel, json!({})).await;
    run(now + 25 * HOUR_MS).await;
    let all = w.get(&w.member, &path).await;
    assert_eq!(all["items"][0]["status"], "cancelled");
    w.no(&w.owner, &path, keep.clone(), S::CONFLICT).await;
    let social = w
        .seed("campaigns", json!({ "name": "S", "channel": "social" }))
        .await;
    let path = format!("/campaigns/{social}/followups");
    w.no(&w.owner, &path, keep, S::UNPROCESSABLE_ENTITY).await;

    let r = w
        .get(&w.member, &format!("/campaign-compare?ids={c},{other},{c}"))
        .await;
    assert_eq!(r["items"].as_array().unwrap().len(), 2);
    assert_eq!(
        (&r["items"][0]["reached"], &r["items"][0]["name"]),
        (&json!(2), &json!("Spring sale"))
    );
    w.refused(
        &w.member,
        Method::GET,
        &format!("/campaign-compare?ids={c}"),
        None,
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    w.h.drop().await;
}

#[tokio::test]
async fn the_planner_tools_do_the_same() {
    let w = world_of(true).await;
    let mut mcp = w.h.mcp().await;
    let args = |more: Value| with(&json!({ "org": ORG }), &more);
    let why = |more: Value| with(&args(more), &json!({ "reason": "Asked by the owner" }));
    let sure = |more: Value| with(&why(more), &json!({ "confirm": true }));
    let o = mcp.call("get_post_planner", args(json!({}))).await.unwrap();
    let times = json!({ "times": [{ "weekday": 1, "time": "09:00" }] });
    let settings = with(&o["settings"], &times);
    let save = "update_post_planner";
    mcp.call(save, sure(json!({ "settings": settings })))
        .await
        .unwrap();
    let e = mcp
        .call(save, sure(json!({ "settings": { "x": 1 } })))
        .await;
    assert!(e.unwrap_err().contains("Check the settings"));
    let t = mcp
        .call("find_posting_times", args(json!({})))
        .await
        .unwrap();
    assert_eq!(t["times"].as_array().unwrap().len(), 5);
    let post = json!({ "title": "A", "text": "Hi", "targets": [{ "network": "x" }], "action": "schedule", "at": t["times"][0] });
    let p = mcp.call("compose_social_post", sure(post)).await.unwrap();
    let id = p["posts"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(w.post_status(&id).await, "scheduled");
    let back = json!({ "ids": [id], "action": "draft" });
    mcp.call("change_social_posts", sure(back)).await.unwrap();
    let d = mcp
        .call("get_post_detail", args(json!({ "post_id": id })))
        .await
        .unwrap();
    assert_eq!(d["problems"], json!({}));
    let task = json!({ "post_id": id, "task": { "assignee": "sam@acme.com" } });
    mcp.call("ask_to_publish_by_hand", why(task)).await.unwrap();
    let proof = json!({ "post_id": id, "url": "https://x.com/1" });
    mcp.call("mark_post_published", why(proof)).await.unwrap();
    let g = mcp
        .call("stop_publishing", sure(json!({ "stop": true })))
        .await
        .unwrap();
    assert_eq!(g["reason"], "Asked by the owner");
    let gone = json!({ "media_id": "gone" });
    assert!(mcp.call("get_media_address", why(gone)).await.is_err());

    for (tool, a, answer) in [
        (
            "write_captions",
            json!({ "brief": "x", "networks": ["x"] }),
            json!({ "captions": [{ "network": "x", "text": "Hi", "hashtags": [] }] }),
        ),
        (
            "suggest_content_ideas",
            json!({ "topic": "x" }),
            json!({ "ideas": [] }),
        ),
        (
            "check_post_quality",
            json!({ "post_ids": [id] }),
            json!({ "points": [{ "parameter": "a", "score": 5, "reason": "" }], "summary": "", "better_text": "" }),
        ),
        (
            "analyse_post_results",
            json!({ "post_id": id }),
            json!({ "score": 50, "summary": "", "worked": [], "improve": [], "try_next": [] }),
        ),
    ] {
        let text = answer.to_string();
        let (r, _) = tokio::join!(mcp.call(tool, why(a)), w.h.ai_reply(ORG, Ok(&text), 5));
        r.unwrap_or_else(|e| panic!("{tool}: {e}"));
    }

    let push = w
        .seed(
            "notifications",
            json!({ "title": "Sale", "kind": "push", "body": "Today", "status": "draft" }),
        )
        .await;
    let r = mcp
        .call("estimate_push_reach", args(json!({})))
        .await
        .unwrap();
    assert_eq!(r["people"], 0);
    let to = json!({ "notification_id": push, "to": ["a@example.com"] });
    mcp.call("send_push_test", sure(to)).await.unwrap();
    let (list, _) = w.audience().await;
    let (a, b) = (w.email(&list).await, w.email(&list).await);
    let both = json!({ "campaign_ids": [a, b] });
    let r = mcp.call("compare_campaigns", args(both)).await.unwrap();
    assert_eq!(r["items"].as_array().unwrap().len(), 2);
    let step = json!({ "campaign_id": a, "step": { "group": "opened", "hours": 5, "action": "audience", "name": "Fans" } });
    let f = mcp.call("add_campaign_followup", sure(step)).await.unwrap();
    let step = json!({ "campaign_id": a, "step_id": f["items"][0]["id"] });
    let of = json!({ "campaign_id": a });
    let l = mcp.call("list_campaign_followups", args(of)).await.unwrap();
    assert_eq!(l["items"][0]["name"], "Fans");
    let left = mcp
        .call("remove_campaign_followup", why(step))
        .await
        .unwrap();
    assert_eq!(left, json!({ "left": [] }));
    w.h.drop().await;
}

#[tokio::test]
async fn each_network_gets_its_own_format_and_media() {
    let w = world().await;
    let clip = "https://cdn.example.com/a.mp4";
    let all = |t: &[&str]| -> Value { t.iter().map(|n| json!({ "network": n })).collect() };
    let base = json!({
        "title": "Tour", "text": "Look", "media_url": PICTURE, "media_urls": ["https://cdn.example.com/b.jpg", " "],
        "first_comment": " Book at our site ", "targets": all(&["instagram", "x", "facebook"]),
        "formats": { "facebook": "carousel" }, "action": "now",
        "alt_text": " A shop ", "collaborators": ["@ben", "Ben"],
    });
    let path = "/planner/posts";
    let made = w.post(&w.owner, path, base.clone()).await;
    let at = |n: usize| made["posts"][n]["values"].clone();
    for (n, network) in ["instagram", "x", "facebook"].iter().enumerate() {
        let v = at(n);
        assert_eq!(
            (&v["network"], &v["mediaUrls"], &v["firstComment"]),
            (
                &json!(network),
                &json!("https://cdn.example.com/b.jpg"),
                &json!("Book at our site")
            )
        );
    }
    assert_eq!(at(2)["format"], "carousel");
    // Only Instagram names who the post was made with.
    assert_eq!(
        (&at(0)["collaborators"], &at(0)["altText"]),
        (&json!(["ben"]), &json!("A shop"))
    );
    assert!(at(1).get("collaborators").is_none_or(Value::is_null));
    assert!(at(0).get("format").is_none_or(Value::is_null));

    // Each network says what does not fit; YouTube and stories go out without the comment.
    let wrong = json!({ "targets": all(&["facebook", "linkedin", "x"]), "media_urls": [clip], "formats": { "facebook": "reel", "x": "story" } });
    let bad = w
        .no(&w.owner, path, with(&base, &wrong), S::UNPROCESSABLE_ENTITY)
        .await;
    for k in ["facebook.mediaUrl", "linkedin.mediaUrls", "x.format"] {
        assert!(bad["fields"][k].is_string(), "{k}: {bad}");
    }
    let quiet = json!({ "targets": all(&["youtube", "facebook"]), "media_url": clip, "media_urls": [], "formats": { "facebook": "story" } });
    let made = w.post(&w.owner, path, with(&base, &quiet)).await;
    for p in made["posts"].as_array().unwrap() {
        assert!(p["values"].get("firstComment").is_none_or(Value::is_null));
    }
    // Whoever publishes by hand reads the comment in the task.
    let id = w
        .seed(
            "posts",
            json!({ "title": "Reel", "network": "instagram", "text": "Look", "format": "reel", "mediaUrls": clip, "firstComment": "Hi", "status": "draft",
                "altText": "Our shop", "collaborators": ["ben", "cafe.one"] }),
        )
        .await;
    let task = json!({ "assignee": "sam@acme.com" });
    let t = w
        .post(&w.member, &format!("{path}/{id}/by-hand"), task)
        .await;
    assert_eq!(
        (&t["task"]["values"]["body"], &t["task"]["values"]["link"]),
        (
            &json!(
                "Look\n\nFirst comment: Hi\n\nWhat the picture shows: Our shop\n\nPosted with: @ben, @cafe.one"
            ),
            &json!(clip)
        )
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_published_post_is_deleted_at_its_network() {
    let w = world_of(true).await;
    let seed = async |network: &str| {
        let v = json!({ "title": "Out", "network": network, "text": "Hi", "status": "published", "postUrl": "https://x.com/1" });
        w.seed("posts", v).await
    };
    let act = |id: &str, a: &str| format!("/planner/posts/{id}/do/{a}");
    let outbox =
        w.h.records
            .db
            .collection::<Document>(portal_engine::events::OUTBOX);
    let asked = async || {
        let f = doc! { "routingKey": "marketing.post-removals.created" };
        let last = outbox
            .find_one(f.clone())
            .sort(doc! { "createdAt": -1 })
            .await;
        let n = outbox.count_documents(f).await.unwrap();
        let body = last
            .unwrap()
            .map_or("null".into(), |d| d.get_str("body").unwrap().to_owned());
        (n, serde_json::from_str::<Value>(&body).unwrap())
    };
    let event = |kind: &str, source: &str, values: Value| {
        let data = json!({ "id": "d1", "title": "x", "values": values, "changed": ["status"], "source": source });
        Envelope::new(kind, "integrations", ORG, "x@events", 1, data)
    };
    let answer = |v: Value| event(crate::takedown::ANSWER, "marketing.post-removals:r1", v);
    let id = seed("x").await;
    let go = act(&id, "take-down");
    let source = format!("marketing.posts:{id}");

    // With approval on, a member asks an owner. Instagram allows it only in its app.
    w.planner(json!({ "approvalRequired": true })).await;
    let no = w.no(&w.member, &go, json!({}), S::FORBIDDEN).await;
    assert!(no["error"].as_str().unwrap().contains("owner or admin"));
    w.planner(json!({ "approvalRequired": false })).await;
    let insta = seed("instagram").await;
    let no = w
        .no(
            &w.owner,
            &act(&insta, "take-down"),
            json!({}),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(no["error"].as_str().unwrap().contains("in its app"));
    let draft = w.draft("x").await;
    w.no(&w.owner, &act(&draft, "take-down"), json!({}), S::CONFLICT)
        .await;
    assert_eq!(asked().await.0, 0);

    // Asked, refused by the network, asked again, deleted.
    let p = w.post(&w.member, &go, json!({})).await;
    assert_eq!(p["post"]["values"]["status"], "removing");
    let (n, body) = asked().await;
    assert_eq!(
        (n, &body["data"]["values"]),
        (1, &json!({ "status": "queued", "post": id }))
    );
    for a in ["publish", "delete", "draft"] {
        w.no(&w.owner, &act(&id, a), json!({}), S::CONFLICT).await;
    }
    let said = json!({ "status": "failed", "post": id, "error": "Not allowed" });
    w.h.send(answer(said.clone())).await;
    let v = w.values("posts", &id).await;
    assert_eq!(
        (&v["status"], &v["error"]),
        (&json!("published"), &json!("Not allowed"))
    );
    w.h.send(answer(json!({ "status": "failed", "post": id })))
        .await;
    assert_eq!(w.values("posts", &id).await["error"], "Not allowed");
    for _ in 0..2 {
        w.post(&w.owner, &go, json!({})).await;
    }
    assert_eq!(asked().await.0, 3);
    let delivery = "integrations.deliveries.updated";
    w.h.send(event(delivery, &source, json!({ "status": "removed" })))
        .await;
    assert_eq!(w.post_status(&id).await, "removed");
    // What comes late changes nothing, and it cannot go out again as the same post.
    w.h.send(answer(said)).await;
    w.h.send(event(delivery, &source, json!({ "status": "published" })))
        .await;
    assert_eq!(w.post_status(&id).await, "removed");
    for a in ["publish", "take-down"] {
        w.no(&w.owner, &act(&id, a), json!({}), S::CONFLICT).await;
    }
    let link = json!({ "url": "https://x.com/2" });
    let posted = format!("/planner/posts/{id}/posted");
    w.no(&w.owner, &posted, link, S::CONFLICT).await;

    // The answer alone is enough, and answers about nothing are left alone.
    let other = seed("facebook").await;
    w.post(&w.owner, &act(&other, "take-down"), json!({})).await;
    for v in [
        json!({}),
        json!({ "status": "completed", "post": "gone" }),
        json!({ "status": "completed", "post": other }),
    ] {
        w.h.send(answer(v)).await;
    }
    assert_eq!(w.post_status(&other).await, "removed");
    let third = seed("x").await;
    w.post(&w.owner, &act(&third, "take-down"), json!({})).await;
    w.h.send(answer(json!({ "status": "failed", "post": third })))
        .await;
    assert_eq!(
        w.values("posts", &third).await["error"],
        "The post could not be deleted."
    );

    // The generic form cannot pretend that the network deletes it.
    let row =
        w.h.records
            .get(ORG, "posts", &third)
            .await
            .unwrap()
            .unwrap();
    let mut v = row.values.clone();
    v.insert("status".into(), json!("removing"));
    let body = json!({ "values": v, "version": row.version });
    let path = format!("/m/posts/{third}");
    let bad = w
        .refused(
            &w.owner,
            Method::PUT,
            &path,
            Some(body),
            S::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert!(bad["fields"]["status"].is_string());

    // An AI app asks first.
    let mut mcp = w.h.mcp().await;
    let args = json!({ "org": ORG, "post_id": third, "reason": "Wrong price" });
    let tool = "delete_post_at_network";
    let err = mcp.call(tool, args.clone()).await;
    assert!(err.is_err(), "{err:?}");
    let done = mcp
        .call(tool, with(&args, &json!({ "confirm": true })))
        .await
        .unwrap();
    assert_eq!(done["post"]["values"]["status"], "removing");
    w.h.drop().await;
}

#[tokio::test]
async fn ai_plans_the_words_and_look_of_a_banner() {
    let w = world_of(true).await;
    let ask = async |body: Value, answer: Result<Value, &str>| {
        let text = answer.map(|v| v.to_string());
        let (r, _) = tokio::join!(
            w.call(&w.member, Method::POST, "/banners/design", Some(body)),
            w.h.ai_reply(ORG, text.as_deref().map_err(|e| *e), 10)
        );
        r
    };
    let said = json!({ "headline": "\"Evening classes start Friday, come and move with us this week\"", "button": "Book your place today", "look": "night", "text_at": "Bottom" });
    let (s, d) = ask(
        json!({ "brief": "Friday classes", "size": "story" }),
        Ok(said),
    )
    .await;
    assert_eq!(s, S::OK, "{d}");
    assert_eq!(d["size"], "story");
    assert_eq!(
        (&d["style"], &d["textAt"], &d["ctaText"]),
        (
            &json!("night"),
            &json!("bottom"),
            &json!("Book your place to")
        )
    );
    assert_eq!(d["headline"].as_str().unwrap().chars().count(), 60);
    // A look or place that is not on offer becomes the first one.
    let said = json!({ "headline": "Hi", "button": "", "look": "neon", "text_at": "left" });
    let (s, d) = ask(json!({ "brief": "Hello" }), Ok(said)).await;
    assert_eq!(s, S::OK, "{d}");
    assert_eq!(
        (&d["size"], &d["style"], &d["textAt"]),
        (&json!("portrait"), &json!("bold"), &json!("top"))
    );
    let (s, _) = ask(json!({ "brief": "Hello" }), Err("busy")).await;
    assert_eq!(s, S::BAD_GATEWAY);
    for bad in [
        json!({ "brief": " " }),
        json!({ "brief": "x", "size": "huge" }),
    ] {
        let (s, e) = w
            .call(&w.member, Method::POST, "/banners/design", Some(bad))
            .await;
        assert!(s.is_client_error(), "{e}");
    }
    // Somebody of another organization is not let in.
    let eve = w.eve().await;
    let (s, _) = w
        .call(
            &eve,
            Method::POST,
            "/banners/design",
            Some(json!({ "brief": "x" })),
        )
        .await;
    assert_eq!(s, S::FORBIDDEN);
    let mut mcp = w.h.mcp().await;
    let said = json!({ "headline": "Hi", "button": "Go", "look": "calm", "text_at": "middle" });
    let args = json!({ "org": ORG, "brief": "Hello", "size": "square", "reason": "A first draft" });
    let text = said.to_string();
    let (r, _) = tokio::join!(
        mcp.call("suggest_banner_design", args),
        w.h.ai_reply(ORG, Ok(&text), 5)
    );
    assert_eq!(r.unwrap()["textAt"], "middle");
    w.h.drop().await;
}
