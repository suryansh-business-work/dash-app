//! The reel studio end to end against MongoDB: projects, versions, variants, media, voice, AI, checks, results and exports.

use crate::tests::{ORG, World, world, world_of};
use axum::http::{Method, StatusCode};
use portal_engine::events::Envelope;
use serde_json::{Value, json};

const BAD: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const CLASH: StatusCode = StatusCode::CONFLICT;
const GONE: StatusCode = StatusCode::NOT_FOUND;
const MOVIE: &str = "https://cdn.example.com/a.mp4";

fn timeline(seconds: i64) -> Value {
    json!({
        "aspect": "9:16",
        "tracks": [
            { "id": "t-video", "kind": "video", "name": "Video", "clips": [
                { "id": "c1", "kind": "video", "label": "Opening", "start": 0, "duration": seconds * 1000, "volume": 1.0,
                  "source": { "kind": "url", "url": MOVIE, "name": "a.mp4", "mime": "video/mp4", "ms": 60_000 } },
            ] },
            { "id": "t-text", "kind": "text", "name": "Text", "clips": [
                { "id": "c2", "kind": "text", "text": "Hello", "start": 0, "duration": 2000, "x": 50.0, "y": 80.0, "size": 48.0, "color": "#ffffff" },
            ] },
        ],
    })
}

impl World {
    async fn reel(&self, v: Value) -> Value {
        self.ok(&self.member, Method::POST, "/reels", Some(v)).await
    }

    async fn open(&self, id: &str) -> Value {
        self.ok(&self.member, Method::GET, &format!("/reels/{id}"), None)
            .await
    }

    async fn save(&self, id: &str, t: Value, rev: Value) -> Value {
        let body = json!({ "timeline": t, "rev": rev, "note": "Cut it" });
        self.ok(
            &self.member,
            Method::PUT,
            &format!("/reels/{id}/timeline"),
            Some(body),
        )
        .await
    }

    async fn said(&self, kind: &str, id: &str, data: Value) {
        let data = json!({ "id": id, "title": id, "values": data });
        self.h
            .send(Envelope::new(kind, "uploads", ORG, "", 0, data))
            .await;
    }
}

fn id(v: &Value) -> String {
    v["reel"]["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_reel_is_made_renamed_listed_and_saved_as_versions() {
    let w = world().await;
    w.refused(
        &w.member,
        Method::POST,
        "/reels",
        Some(json!({ "name": " " })),
        BAD,
    )
    .await;
    w.refused(
        &w.member,
        Method::POST,
        "/reels",
        Some(json!({ "name": "A", "aspect": "3:2" })),
        BAD,
    )
    .await;
    w.refused(
        &w.member,
        Method::POST,
        "/reels",
        Some(json!({ "name": "A", "platform": "tiktok" })),
        BAD,
    )
    .await;
    let made = w
        .reel(json!({ "name": " Spring ", "platform": "instagram", "caption": "Hello" }))
        .await;
    let a = id(&made);
    assert_eq!(made["reel"]["values"]["name"], "Spring");
    assert_eq!(made["reel"]["values"]["revision"], 1);
    assert_eq!(made["timeline"]["aspect"], "9:16");
    w.reel(json!({ "name": "Square", "aspect": "1:1" })).await;

    let seen = w.ok(&w.member, Method::GET, "/reels?q=spr", None).await;
    assert_eq!(seen["total"], 1);
    assert_eq!(seen["items"][0]["variants"], 0);
    assert_eq!(
        w.ok(&w.member, Method::GET, "/reels?status=ready", None)
            .await["total"],
        0
    );
    assert_eq!(
        w.ok(&w.member, Method::GET, "/reels", None).await["total"],
        2
    );

    let r = w
        .ok(
            &w.member,
            Method::PUT,
            &format!("/reels/{a}"),
            Some(json!({ "name": "Summer", "status": "ready", "caption": " Hi " })),
        )
        .await;
    assert_eq!(r["reel"]["values"]["name"], "Summer");
    assert_eq!(r["reel"]["values"]["status"], "ready");
    assert_eq!(r["reel"]["values"]["caption"], "Hi");
    w.refused(
        &w.member,
        Method::PUT,
        &format!("/reels/{a}"),
        Some(json!({ "status": "gone" })),
        BAD,
    )
    .await;
    w.refused(
        &w.member,
        Method::PUT,
        &format!("/reels/{a}"),
        Some(json!({ "post": "nope" })),
        BAD,
    )
    .await;

    let saved = w.save(&a, timeline(10), json!(1)).await;
    assert_eq!(saved["reel"]["values"]["revision"], 2);
    assert_eq!(saved["reel"]["values"]["durationMs"], 10_000);
    let stale = w
        .refused(
            &w.member,
            Method::PUT,
            &format!("/reels/{a}/timeline"),
            Some(json!({ "timeline": timeline(5), "rev": 1 })),
            CLASH,
        )
        .await;
    assert!(
        stale["error"].as_str().unwrap_or_default().len() > 3,
        "{stale}"
    );
    w.refused(&w.member, Method::PUT, &format!("/reels/{a}/timeline"), Some(json!({ "timeline": { "tracks": [{ "id": "t", "kind": "film", "clips": [] }] }, "rev": 2 })), BAD).await;
    w.save(&a, timeline(8), json!(2)).await;

    let d = w.open(&a).await;
    let numbers: Vec<i64> = d["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["number"].as_i64().unwrap())
        .collect();
    assert_eq!(numbers, [3, 2, 1]);
    assert_eq!(d["versions"][0]["note"], "Cut it");
    assert_eq!(d["timeline"]["tracks"][0]["clips"][0]["duration"], 8000);
    assert_eq!(d["reel"]["values"]["timeline"], Value::Null);

    let two = d["versions"][1]["id"].as_str().unwrap();
    let back = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/reels/{a}/versions/{two}/restore"),
            Some(json!({})),
        )
        .await;
    assert_eq!(
        back["timeline"]["tracks"][0]["clips"][0]["duration"],
        10_000
    );
    assert_eq!(back["reel"]["values"]["revision"], 4);
    w.refused(
        &w.member,
        Method::POST,
        &format!("/reels/{a}/versions/nope/restore"),
        Some(json!({})),
        GONE,
    )
    .await;
    w.refused(&w.member, Method::GET, "/reels/nope", None, GONE)
        .await;
    w.h.drop().await;
}

#[tokio::test]
async fn only_fifty_versions_are_kept_and_a_variant_goes_its_own_way() {
    let w = world().await;
    let a = id(&w.reel(json!({ "name": "Long story" })).await);
    for n in 1..=52 {
        w.save(&a, timeline(5), json!(n)).await;
    }
    assert_eq!(w.open(&a).await["versions"].as_array().unwrap().len(), 50);

    let v = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/reels/{a}/variants"),
            Some(json!({ "label": "Square", "aspect": "1:1", "platform": "threads" })),
        )
        .await;
    let b = id(&v);
    assert_eq!(v["reel"]["values"]["name"], "Long story (Square)");
    assert_eq!(v["reel"]["values"]["aspect"], "1:1");
    assert_eq!(v["reel"]["values"]["variantOf"], a);
    assert_eq!(v["timeline"]["aspect"], "1:1");
    assert_eq!(v["timeline"]["tracks"][0]["clips"][0]["id"], "c1");
    let parent = w.open(&a).await;
    assert_eq!(parent["variants"][0]["id"], b);
    assert_eq!(w.open(&b).await["parent"]["id"], a);
    assert_eq!(
        w.ok(&w.member, Method::GET, "/reels", None).await["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == a.as_str())
            .unwrap()["variants"],
        1
    );
    w.refused(
        &w.member,
        Method::POST,
        &format!("/reels/{a}/variants"),
        Some(json!({ "aspect": "2:1" })),
        BAD,
    )
    .await;
    w.h.drop().await;
}

#[tokio::test]
async fn the_library_follows_uploads_and_media_comes_from_stock_and_addresses() {
    let w = world_of(true).await;
    w.said("uploads.files.created", "f1", json!({ "name": "Shop.png", "mime": "image/png", "size": 10, "width": 40, "height": 30, "url": "https://files.example.com/shop.png" })).await;
    w.said("uploads.files.created", "f2", json!({ "name": "Clip.mp4", "mime": "video/mp4", "url": "https://files.example.com/clip.mp4" })).await;
    w.said("uploads.files.created", "f3", json!({ "name": "Private", "mime": "image/png", "url": "http://insecure.example.com/x.png" })).await;
    w.h.send(Envelope::new(
        "uploads.files.created",
        "uploads",
        ORG,
        "",
        0,
        json!({ "values": {} }),
    ))
    .await;
    let all = w.ok(&w.member, Method::GET, "/reels/library", None).await;
    assert_eq!(
        (all["total"].clone(), all["told"].clone()),
        (json!(2), json!(true))
    );
    let one = w
        .ok(&w.member, Method::GET, "/reels/library?kind=video", None)
        .await;
    assert_eq!(
        one["items"][0]["source"]["url"],
        "https://files.example.com/clip.mp4"
    );
    assert_eq!(one["items"][0]["source"]["kind"], "upload");
    assert_eq!(
        w.ok(&w.member, Method::GET, "/reels/library?q=SHOP", None)
            .await["total"],
        1
    );
    assert_eq!(
        w.ok(&w.member, Method::GET, "/reels/library?q=sh(", None)
            .await["total"],
        0
    );
    w.said("uploads.files.updated", "f2", json!({ "name": "Renamed.mp4", "mime": "video/mp4", "url": "https://files.example.com/clip.mp4" })).await;
    assert_eq!(
        w.ok(&w.member, Method::GET, "/reels/library?q=renamed", None)
            .await["total"],
        1
    );
    w.said("uploads.files.deleted", "f1", json!({})).await;
    assert_eq!(
        w.ok(&w.member, Method::GET, "/reels/library", None).await["total"],
        1
    );

    let good = json!({ "url": "https://cdn.example.com/b.png", "name": "Banner" });
    let s = w
        .ok(&w.member, Method::POST, "/reels/source-url", Some(good))
        .await;
    assert_eq!(
        (s["source"]["mime"].clone(), s["source"]["thumb"].clone()),
        (json!("image/png"), json!("https://cdn.example.com/b.png"))
    );
    for url in [
        "http://cdn.example.com/b.png",
        "https://cdn.example.com/page",
        "nonsense",
        "https://cdn.example.com/b.exe",
    ] {
        w.refused(
            &w.member,
            Method::POST,
            "/reels/source-url",
            Some(json!({ "url": url })),
            BAD,
        )
        .await;
    }

    w.refused(
        &w.member,
        Method::POST,
        "/reels/stock",
        Some(json!({ "query": "tea", "kind": "photos" })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    w.h.connect_lookups(ORG, &["stock-photos", "stock-videos"]);
    w.refused(
        &w.member,
        Method::POST,
        "/reels/stock",
        Some(json!({ "query": " ", "kind": "photos" })),
        BAD,
    )
    .await;
    w.refused(
        &w.member,
        Method::POST,
        "/reels/stock",
        Some(json!({ "query": "tea", "kind": "gifs" })),
        BAD,
    )
    .await;
    let body = json!({ "query": "tea", "kind": "videos" });
    let found = json!({ "items": [
        { "title": "Pour", "author": "Ann", "license": "free", "link": "https://stock.example.com/1", "url": "https://stock.example.com/1.mp4", "thumb": "https://stock.example.com/1.jpg", "seconds": 7.5 },
        { "title": "Insecure", "url": "http://stock.example.com/2.mp4" },
    ] });
    let (got, asked) = tokio::join!(
        w.ok(&w.member, Method::POST, "/reels/stock", Some(body)),
        w.h.lookup_reply(ORG, Ok(found))
    );
    assert_eq!(asked["query"], "tea");
    assert_eq!(got["items"].as_array().unwrap().len(), 1);
    assert_eq!(got["items"][0]["source"]["ms"], 7500);
    assert_eq!(got["items"][0]["source"]["kind"], "stock");
    w.h.drop().await;
}

#[tokio::test]
async fn a_voiceover_script_becomes_subtitles() {
    let w = world().await;
    let a = id(&w.reel(json!({ "name": "Talk" })).await);
    w.save(&a, timeline(20), json!(1)).await;
    let script = "Welcome to our shop. Today we show how a good cup of tea is made, from the leaf to the cup, step by step.";
    let v = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/reels/{a}/voice"),
            Some(json!({ "script": script, "wpm": 120 })),
        )
        .await;
    let cues = v["timeline"]["subtitles"].as_array().unwrap();
    assert!(cues.len() >= 2, "{cues:?}");
    assert_eq!(v["timeline"]["voice"]["script"], script);
    assert_eq!(v["timeline"]["voice"]["wpm"], 120);
    assert_eq!(cues[0]["start"], 0);
    assert!(
        cues.windows(2)
            .all(|p| p[0]["end"].as_i64() <= p[1]["start"].as_i64())
    );
    assert_eq!(v["reel"]["values"]["revision"], 3);
}

#[tokio::test]
async fn ai_plans_a_reel_and_edits_it_by_chat() {
    let w = world_of(true).await;
    let plan = json!({ "name": "Tea story", "caption": "Our tea, from leaf to cup.", "scenes": [
        { "label": "The leaf", "text": "Fresh leaves", "narration": "It starts with the leaf.", "seconds": 4.0 },
        { "label": "The cup", "text": "", "narration": "", "seconds": 40.0 },
    ] })
    .to_string();
    let ask = json!({ "prompt": "A short film about our tea", "aspect": "9:16", "seconds": 20, "platform": "instagram" });
    let (made, _) = tokio::join!(
        w.ok(&w.member, Method::POST, "/reels/ai-create", Some(ask)),
        w.h.ai_reply(ORG, Ok(&plan), 50)
    );
    let a = id(&made);
    assert_eq!(made["reel"]["values"]["name"], "Tea story");
    assert_eq!(
        made["reel"]["values"]["caption"],
        "Our tea, from leaf to cup."
    );
    let t = &made["timeline"];
    assert_eq!(t["tracks"][0]["clips"].as_array().unwrap().len(), 2);
    assert_eq!(t["tracks"][0]["clips"][1]["start"], 4000);
    assert_eq!(t["tracks"][0]["clips"][1]["duration"], 15_000);
    assert_eq!(t["tracks"][2]["clips"].as_array().unwrap().len(), 1);
    assert_eq!(t["subtitles"][0]["text"], "It starts with the leaf.");
    assert_eq!(w.open(&a).await["versions"][0]["origin"], "ai-create");
    w.refused(
        &w.member,
        Method::POST,
        "/reels/ai-create",
        Some(json!({ "prompt": " " })),
        BAD,
    )
    .await;
    w.refused(
        &w.member,
        Method::POST,
        "/reels/ai-create",
        Some(json!({ "prompt": "x", "seconds": 2 })),
        BAD,
    )
    .await;

    // A new plan can go into a reel that exists, as a new version.
    let ask = json!({ "prompt": "Again", "reel": a });
    let (again, _) = tokio::join!(
        w.ok(&w.member, Method::POST, "/reels/ai-create", Some(ask)),
        w.h.ai_reply(ORG, Ok(&plan), 50)
    );
    assert_eq!(id(&again), a);
    assert_eq!(again["reel"]["values"]["revision"], 2);

    let edit = json!({ "summary": "Shorter opening, a title and a new shape", "ops": [
        { "op": "update_clip", "id": "c1", "duration": 2000 },
        { "op": "add_clip", "track": "text", "text": "Welcome", "start": 0, "duration": 1500 },
    ] })
    .to_string();
    let chat = format!("/reels/{a}/chat");
    let asked = w.ok(
        &w.member,
        Method::POST,
        &chat,
        Some(json!({ "message": "Shorten the start" })),
    );
    let (p, _) = tokio::join!(asked, w.h.ai_reply(ORG, Ok(&edit), 30));
    assert_eq!(p["rev"], 2);
    assert!(
        p["changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["kind"] == "add"),
        "{p}"
    );
    assert_eq!(w.open(&a).await["reel"]["values"]["revision"], 2);
    let ops = json!([{ "op": "update_clip", "id": "c1", "duration": 2000 }, { "op": "add_clip", "track": "text", "text": "Welcome", "start": 0, "duration": 1500 }]);
    let ok = w
        .ok(
            &w.member,
            Method::POST,
            &format!("/reels/{a}/chat/accept"),
            Some(json!({ "ops": ops, "rev": 2 })),
        )
        .await;
    assert_eq!(ok["timeline"]["tracks"][0]["clips"][0]["duration"], 2000);
    assert_eq!(ok["reel"]["values"]["revision"], 3);
    assert_eq!(w.open(&a).await["versions"][0]["origin"], "chat-edit");
    w.refused(
        &w.member,
        Method::POST,
        &format!("/reels/{a}/chat/accept"),
        Some(json!({ "ops": ops, "rev": 2 })),
        CLASH,
    )
    .await;
    w.refused(
        &w.member,
        Method::POST,
        &format!("/reels/{a}/chat/accept"),
        Some(json!({ "ops": [{ "op": "fly" }], "rev": 3 })),
        BAD,
    )
    .await;
    w.refused(
        &w.member,
        Method::POST,
        &format!("/reels/{a}/chat"),
        Some(json!({ "message": "" })),
        BAD,
    )
    .await;
    w.h.drop().await;
}

#[tokio::test]
async fn a_reel_is_checked_before_it_is_exported() {
    let w = world().await;
    let a = id(&w
        .reel(json!({ "name": "Check me", "platform": "instagram" }))
        .await);
    let r = w
        .ok(&w.member, Method::GET, &format!("/reels/{a}/checks"), None)
        .await;
    assert_eq!(r["ok"], false);
    assert_eq!(r["issues"][0]["code"], "empty");
    w.refused(
        &w.member,
        Method::POST,
        &format!("/reels/{a}/exports"),
        Some(json!({})),
        BAD,
    )
    .await;

    let mut t = timeline(10);
    t["tracks"][0]["clips"][0]["source"] = Value::Null;
    w.save(&a, t, json!(1)).await;
    let r = w
        .ok(&w.member, Method::GET, &format!("/reels/{a}/checks"), None)
        .await;
    let codes: Vec<&str> = r["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["code"].as_str().unwrap())
        .collect();
    assert!(
        codes.contains(&"missing-media")
            && codes.contains(&"no-subtitles")
            && codes.contains(&"no-caption"),
        "{codes:?}"
    );
    assert_eq!(
        r["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["code"] == "missing-media")
            .unwrap()["clip"],
        "c1"
    );
    let why = w
        .refused(
            &w.member,
            Method::POST,
            &format!("/reels/{a}/exports"),
            Some(json!({})),
            BAD,
        )
        .await;
    assert!(
        why["error"]
            .as_str()
            .unwrap()
            .starts_with("Fix this before exporting"),
        "{why}"
    );

    w.save(&a, timeline(200), json!(2)).await;
    let r = w
        .ok(&w.member, Method::GET, &format!("/reels/{a}/checks"), None)
        .await;
    assert!(
        r["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["code"] == "too-long"),
        "{r}"
    );
    w.h.drop().await;
}

#[tokio::test]
async fn results_come_from_the_post_a_reel_is_linked_to() {
    let w = world().await;
    let a = id(&w.reel(json!({ "name": "One" })).await);
    let b = id(&w.reel(json!({ "name": "Two" })).await);
    assert_eq!(
        w.ok(&w.member, Method::GET, &format!("/reels/{a}/results"), None)
            .await["linked"],
        false
    );
    let post = |views: i64| json!({ "title": "Reel post", "network": "instagram", "text": "Hi", "status": "published", "views": views, "likes": 10, "comments": 4, "shares": 1 });
    let p1 = w.seed("posts", post(100)).await;
    let p2 = w.seed("posts", post(300)).await;
    w.ok(
        &w.member,
        Method::PUT,
        &format!("/reels/{a}"),
        Some(json!({ "post": p1 })),
    )
    .await;
    let r = w
        .ok(&w.member, Method::GET, &format!("/reels/{a}/results"), None)
        .await;
    assert_eq!(r["linked"], true);
    assert_eq!(r["metrics"]["views"], 100.0);
    assert_eq!(r["metrics"]["rate"], 15.0);
    assert!(r["average"].is_null());
    w.ok(
        &w.member,
        Method::PUT,
        &format!("/reels/{b}"),
        Some(json!({ "post": p2 })),
    )
    .await;
    let r = w
        .ok(&w.member, Method::GET, &format!("/reels/{a}/results"), None)
        .await;
    assert_eq!(r["others"], 1);
    assert_eq!(r["average"]["views"], 300.0);
    let all = w.ok(&w.member, Method::GET, "/reels/results", None).await;
    assert_eq!(
        (all["count"].clone(), all["total"]["views"].clone()),
        (json!(2), json!(400.0))
    );
    w.ok(
        &w.member,
        Method::PUT,
        &format!("/reels/{a}"),
        Some(json!({ "post": "" })),
    )
    .await;
    assert_eq!(
        w.ok(&w.member, Method::GET, &format!("/reels/{a}/results"), None)
            .await["linked"],
        false
    );
    w.h.drop().await;
}

#[tokio::test]
async fn an_export_is_queued_once_and_a_renderer_reports_on_it() {
    let w = world_of(true).await;
    let a = id(&w.reel(json!({ "name": "Out" })).await);
    w.save(&a, timeline(10), json!(1)).await;
    let path = format!("/reels/{a}/exports");
    w.refused(
        &w.member,
        Method::POST,
        &path,
        Some(json!({ "format": "avi" })),
        BAD,
    )
    .await;
    w.refused(
        &w.member,
        Method::POST,
        &path,
        Some(json!({ "resolution": "4k" })),
        BAD,
    )
    .await;
    let job = w
        .ok(
            &w.member,
            Method::POST,
            &path,
            Some(json!({ "format": "webm", "resolution": "720p" })),
        )
        .await;
    let j = job["id"].as_str().unwrap().to_owned();
    assert_eq!(
        (job["status"].clone(), job["versionNumber"].clone()),
        (json!("queued"), json!(2))
    );
    assert_eq!(
        w.ok(
            &w.member,
            Method::POST,
            &path,
            Some(json!({ "format": "webm", "resolution": "720p" }))
        )
        .await["id"],
        j
    );
    let other = w.ok(&w.member, Method::POST, &path, Some(json!({}))).await;
    assert_ne!(other["id"], j.as_str());
    assert_eq!(
        w.ok(&w.member, Method::GET, &path, None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let told = w.h.told("marketing.reel-exports.created").await;
    assert_eq!(told.len(), 2);
    assert_eq!(told[0]["status"], "queued");
    assert_eq!(w.open(&a).await["exports"].as_array().unwrap().len(), 2);

    let put = format!("/reels/exports/{j}");
    w.refused(
        &w.member,
        Method::PUT,
        &put,
        Some(json!({ "status": "rendering" })),
        StatusCode::FORBIDDEN,
    )
    .await;
    w.refused(
        &w.owner,
        Method::PUT,
        &put,
        Some(json!({ "status": "done", "fileUrl": MOVIE })),
        CLASH,
    )
    .await;
    let r = w
        .ok(
            &w.owner,
            Method::PUT,
            &put,
            Some(json!({ "status": "rendering", "progress": 40 })),
        )
        .await;
    assert_eq!(
        (r["status"].clone(), r["progress"].clone()),
        (json!("rendering"), json!(40))
    );
    w.refused(
        &w.owner,
        Method::PUT,
        &put,
        Some(json!({ "status": "done", "fileUrl": "http://x.example.com/a.mp4" })),
        BAD,
    )
    .await;
    let r = w
        .ok(
            &w.owner,
            Method::PUT,
            &put,
            Some(json!({ "status": "done", "fileUrl": "https://out.example.com/a.webm" })),
        )
        .await;
    assert_eq!(
        (r["status"].clone(), r["fileUrl"].clone()),
        (json!("done"), json!("https://out.example.com/a.webm"))
    );
    assert_eq!(w.open(&a).await["reel"]["values"]["status"], "exported");
    w.refused(
        &w.owner,
        Method::PUT,
        &put,
        Some(json!({ "status": "failed" })),
        CLASH,
    )
    .await;
    w.refused(
        &w.owner,
        Method::PUT,
        "/reels/exports/nope",
        Some(json!({ "status": "failed" })),
        GONE,
    )
    .await;
    let o = other["id"].as_str().unwrap();
    let r = w
        .ok(
            &w.owner,
            Method::PUT,
            &format!("/reels/exports/{o}"),
            Some(json!({ "status": "failed", "error": "No encoder" })),
        )
        .await;
    assert_eq!(r["error"], "No encoder");
    assert_eq!(w.h.told("marketing.reel-exports.updated").await.len(), 3);
    w.h.drop().await;
}

/// The reel renderer's side: the internal route it reads a job from, and its reports by event.
#[tokio::test]
async fn the_renderer_reads_a_job_inside_and_reports_by_event() {
    use portal_engine::internal::{ACTOR, SERVICE, TEST_TOKEN};
    let w = world_of(true).await;
    let a = id(&w.reel(json!({ "name": "Spring sale" })).await);
    w.save(&a, timeline(4), json!(1)).await;
    let path = format!("/reels/{a}/exports");
    let job = w
        .ok(
            &w.member,
            Method::POST,
            &path,
            Some(json!({ "subtitles": false })),
        )
        .await;
    assert_eq!(job["subtitles"], false);
    let with = w.ok(&w.member, Method::POST, &path, Some(json!({}))).await;
    assert_ne!(with["id"], job["id"], "with subtitles is another job");
    assert_eq!(with["subtitles"], true);
    let j = job["id"].as_str().unwrap().to_owned();
    let told = w.h.told("marketing.reel-exports.created").await;
    assert!(
        told[0]["timeline"].is_null(),
        "the bus does not carry timelines"
    );
    assert_eq!(told[0]["status"], "queued");

    let inside = format!("/api/internal/reel-exports/{ORG}/{j}");
    let bearer = format!("Bearer {TEST_TOKEN}");
    let call = |path: String, headers: Vec<(&'static str, String)>| {
        let h = &w.h;
        async move {
            let pairs: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
            h.call_with(Method::GET, &path, None, None, &pairs).await
        }
    };
    let signed = || {
        vec![
            ("authorization", bearer.clone()),
            (SERVICE, "reel-render".to_owned()),
            (ACTOR, "sam@acme.com".to_owned()),
        ]
    };
    let (s, v) = call(inside.clone(), signed()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (
            v["title"].clone(),
            v["status"].clone(),
            v["aspect"].clone(),
            v["subtitles"].clone()
        ),
        (
            json!("Spring sale"),
            json!("queued"),
            json!("9:16"),
            json!(false)
        )
    );
    let t: Value = serde_json::from_str(v["timeline"].as_str().unwrap()).unwrap();
    assert_eq!(t["tracks"][0]["clips"][0]["source"]["url"], MOVIE);
    let (s, _) = call(inside.clone(), vec![]).await;
    assert_eq!(s, GONE, "not there for anyone else");
    let mut forged = signed();
    forged[0].1 = "Bearer not-the-token-of-the-platform".into();
    assert_eq!(
        call(inside.clone(), forged).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (s, _) = call(format!("/api/internal/reel-exports/{ORG}/nope"), signed()).await;
    assert_eq!(s, GONE);

    let report = |data: Value| {
        Envelope::new(
            "reel-render.exports.updated",
            "reel-render",
            ORG,
            "sam@acme.com",
            1,
            data,
        )
    };
    w.h.send(report(
        json!({ "id": j, "status": "rendering", "progress": 30 }),
    ))
    .await;
    let r = w.ok(&w.member, Method::GET, &path, None).await;
    let mine = r["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == j.as_str())
        .unwrap()
        .clone();
    assert_eq!(
        (mine["status"].clone(), mine["progress"].clone()),
        (json!("rendering"), json!(30))
    );
    // Reports that no longer fit are noted, not failed: a done job stays done, an unknown one is ignored.
    let file = "https://uploads.dashapp.cloud/api/o/acme/library/files/f1/content";
    w.h.send(report(
        json!({ "id": j, "status": "done", "progress": 100, "fileUrl": file }),
    ))
    .await;
    w.h.send(report(
        json!({ "id": j, "status": "failed", "error": "late" }),
    ))
    .await;
    w.h.send(report(json!({ "id": "nope", "status": "failed" })))
        .await;
    let (_, v) = call(inside, signed()).await;
    assert_eq!(
        (v["status"].clone(), v["fileUrl"].clone()),
        (json!("done"), json!(file))
    );
    assert_eq!(w.open(&a).await["reel"]["values"]["status"], "exported");
    let updated = w.h.told("marketing.reel-exports.updated").await;
    assert_eq!(updated.len(), 2);
    assert!(updated.iter().all(|u| u["timeline"].is_null()));
    w.h.drop().await;
}

#[tokio::test]
async fn another_organization_cannot_reach_a_reel() {
    let w = world().await;
    let a = id(&w.reel(json!({ "name": "Ours" })).await);
    for (m, p, b) in [
        (Method::GET, format!("/reels/{a}"), json!(null)),
        (Method::PUT, format!("/reels/{a}"), json!({ "name": "x" })),
        (Method::POST, format!("/reels/{a}/exports"), json!({})),
    ] {
        w.foreign(m, &p, b).await;
    }
    w.h.drop().await;
}

#[tokio::test]
async fn an_ai_client_works_a_reel_through_its_tools() {
    let w = world_of(true).await;
    let mut mcp = w.h.mcp().await;
    let with = |more: Value| {
        let mut v = json!({ "org": ORG });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let act = |more: Value| {
        let mut v = json!({ "org": ORG, "reason": "Asked by the owner" });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let made = mcp
        .call(
            "create_reel",
            act(json!({ "name": "By tool", "platform": "instagram" })),
        )
        .await
        .unwrap();
    let a = id(&made);
    assert!(
        mcp.call("create_reel", act(json!({ "name": "" })))
            .await
            .is_err()
    );
    assert_eq!(
        mcp.call("list_reels", with(json!({}))).await.unwrap()["total"],
        1
    );
    assert_eq!(
        mcp.call("get_reel", with(json!({ "id": a })))
            .await
            .unwrap()["reel"]["id"],
        a
    );
    let r = mcp
        .call(
            "update_reel",
            act(json!({ "id": a, "caption": "Hello", "status": "ready" })),
        )
        .await
        .unwrap();
    assert_eq!(r["reel"]["values"]["status"], "ready");
    let t = mcp
        .call(
            "save_reel_timeline",
            act(json!({ "id": a, "timeline": timeline(10), "rev": 1 })),
        )
        .await
        .unwrap();
    assert_eq!(t["reel"]["values"]["revision"], 2);
    let words = mcp
        .call(
            "write_reel_voiceover",
            act(json!({ "id": a, "script": "Hello there, welcome to the shop." })),
        )
        .await
        .unwrap();
    assert!(
        !words["timeline"]["subtitles"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let c = mcp
        .call("check_reel", with(json!({ "id": a })))
        .await
        .unwrap();
    assert_eq!(c["errors"], 0, "{c}");
    let job = mcp
        .call("export_reel", act(json!({ "id": a })))
        .await
        .unwrap();
    assert_eq!(job["status"], "queued");
    assert_eq!(
        mcp.call("list_reel_exports", with(json!({ "id": a })))
            .await
            .unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let up = mcp
        .call(
            "update_reel_export",
            act(json!({ "id": job["id"], "status": "rendering", "progress": 10 })),
        )
        .await;
    assert!(up.is_ok() || up.unwrap_err().contains("confirm"));
    let v = mcp
        .call(
            "duplicate_reel_as_variant",
            act(json!({ "id": a, "label": "Wide", "aspect": "16:9" })),
        )
        .await
        .unwrap();
    assert_eq!(v["reel"]["values"]["aspect"], "16:9");
    let versions = w.open(&a).await["versions"].clone();
    let first = versions.as_array().unwrap().last().unwrap()["id"].clone();
    let back = mcp
        .call(
            "restore_reel_version",
            act(json!({ "id": a, "version": first })),
        )
        .await
        .unwrap();
    assert_eq!(
        back["timeline"]["tracks"][0]["clips"]
            .as_array()
            .map_or(0, Vec::len),
        0
    );
    assert!(
        mcp.call("list_reel_library", with(json!({})))
            .await
            .unwrap()["items"]
            .is_array()
    );
    assert!(
        mcp.call("make_reel_source_from_url", with(json!({ "url": MOVIE })))
            .await
            .unwrap()["source"]["mime"]
            == "video/mp4"
    );
    assert!(
        mcp.call(
            "search_reel_stock",
            act(json!({ "query": "tea", "kind": "photos" }))
        )
        .await
        .is_err()
    );
    assert_eq!(
        mcp.call("get_reel_results", with(json!({ "id": a })))
            .await
            .unwrap()["linked"],
        false
    );
    w.h.drop().await;
}

#[tokio::test]
async fn the_script_is_read_aloud_and_pictures_are_made_through_integrations() {
    use super::made::LINE;
    use portal_engine::asks::serve;
    let w = crate::tests::world_of(true).await;
    let a = id(&w.reel(json!({ "name": "Talk" })).await);
    w.save(&a, timeline(20), json!(1)).await;
    let speak = format!("/reels/{a}/voice/speak");
    // Nothing to read yet.
    let (s, v) = w
        .call(&w.member, Method::POST, &speak, Some(json!({})))
        .await;
    assert_eq!(s, BAD, "{v}");
    let script = "Fresh bread every morning. Come early.";
    w.ok(
        &w.member,
        Method::POST,
        &format!("/reels/{a}/voice"),
        Some(json!({ "script": script })),
    )
    .await;
    let (s, v) = w
        .call(&w.member, Method::POST, &speak, Some(json!({ "speed": 3 })))
        .await;
    assert_eq!(s, BAD, "{v}");

    let sound = json!({ "file": { "name": "speech.mp3", "mime": "audio/mpeg", "size": 5, "data": "c291bmQ=" },
        "ms": 4200, "provider": "OpenAI" });
    let body = json!({ "voice": "nova", "speed": 1.1, "rev": 3 });
    let work = w.call(&w.member, Method::POST, &speak, Some(body));
    let ((s, v), asked) = serve(&LINE, &w.h, ORG, work, |_| Ok(sound.clone())).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(asked[0]["kind"], "tts.speak");
    assert_eq!(
        asked[0]["args"],
        json!({ "text": script, "voice": "nova", "language": "en", "speed": 1.1 })
    );
    assert_eq!(v["voice"]["ms"], 4200);
    assert_eq!(v["timeline"]["voice"]["voice"], "nova");
    let audio = v["timeline"]["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "audio")
        .unwrap()["clips"]
        .clone();
    assert_eq!(audio.as_array().unwrap().len(), 1, "{audio}");
    let src = &audio[0]["source"];
    assert_eq!(
        (&src["kind"], &audio[0]["duration"]),
        (&json!("voice"), &json!(4200))
    );
    let url = src["url"].as_str().unwrap().to_owned();
    assert!(url.starts_with("/api/o/acme/reels/files/"), "{url}");
    let subs = v["timeline"]["subtitles"].as_array().unwrap();
    assert_eq!(subs.last().unwrap()["end"], 4200);
    // Members open the file; another organization does not.
    let file = url.trim_start_matches("/api/o/acme");
    let (s, _) = w.call(&w.member, Method::GET, file, None).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = w
        .call(&w.member, Method::GET, "/reels/files/nothing", None)
        .await;
    assert_eq!(s, GONE);
    w.foreign(Method::GET, file, Value::Null).await;

    // A second reading takes the place of the first; a stale version is refused.
    let work = w.call(&w.member, Method::POST, &speak, Some(json!({})));
    let ((s, v), asked) = serve(&LINE, &w.h, ORG, work, |_| {
        Ok(json!({ "file": { "mime": "audio/mpeg", "data": "c291bmQ=" } }))
    })
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(asked[0]["args"]["voice"], "alloy");
    // Without a length from the provider, the words at the script's speed decide it.
    assert_eq!(v["voice"]["ms"], 6 * 60_000 / 150);
    let tracks = v["timeline"]["tracks"].to_string();
    assert_eq!(tracks.matches("\"voice\"").count(), 1, "{tracks}");
    let work = w.call(&w.member, Method::POST, &speak, Some(json!({ "rev": 1 })));
    let ((s, _), _) = serve(&LINE, &w.h, ORG, work, |_| Ok(sound.clone())).await;
    assert_eq!(s, CLASH);
    // What Integrations says goes to the person.
    let work = w.call(&w.member, Method::POST, &speak, Some(json!({})));
    let ((s, v), _) = serve(&LINE, &w.h, ORG, work, |_| {
        Err("No connection makes a speech: add OpenAI (or ElevenLabs) in Integrations.".into())
    })
    .await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert!(
        v["error"]
            .as_str()
            .unwrap_or_default()
            .contains("add OpenAI"),
        "{v}"
    );
    let work = w.call(&w.member, Method::POST, &speak, Some(json!({})));
    let ((s, _), _) = serve(&LINE, &w.h, ORG, work, |_| Ok(json!({ "file": {} }))).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);

    // A picture from words, in the reel's shape or the one asked for.
    let picture = format!("/reels/{a}/picture");
    let png = json!({ "file": { "name": "picture.png", "mime": "image/png", "data": "iVBORw0KGgo=" }, "revisedPrompt": "Bread" });
    let work = w.call(
        &w.member,
        Method::POST,
        &picture,
        Some(json!({ "prompt": "Warm bread on a table" })),
    );
    let ((s, v), asked) = serve(&LINE, &w.h, ORG, work, |_| Ok(png.clone())).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(asked[0]["kind"], "image.generate");
    assert_eq!(
        asked[0]["args"],
        json!({ "prompt": "Warm bread on a table", "size": "1024x1536" })
    );
    assert_eq!(
        (&v["source"]["kind"], &v["source"]["mime"]),
        (&json!("ai"), &json!("image/png"))
    );
    assert_eq!(v["source"]["thumb"], v["source"]["url"]);
    assert_eq!(v["revisedPrompt"], "Bread");
    let work = w.call(
        &w.member,
        Method::POST,
        &picture,
        Some(json!({ "prompt": "Bread", "shape": "landscape" })),
    );
    let ((_, _), asked) = serve(&LINE, &w.h, ORG, work, |_| Ok(png.clone())).await;
    assert_eq!(asked[0]["args"]["size"], "1536x1024");
    for body in [
        json!({ "prompt": " " }),
        json!({ "prompt": "Bread", "shape": "round" }),
    ] {
        let (s, v) = w.call(&w.member, Method::POST, &picture, Some(body)).await;
        assert_eq!(s, BAD, "{v}");
    }

    // AI clients do the same through tools.
    let mut mcp = w.h.mcp().await;
    let tool = mcp.call(
        "make_reel_picture",
        json!({ "org": ORG, "id": a, "prompt": "Bread", "shape": "square", "reason": "A cover." }),
    );
    let (v, asked) = serve(&LINE, &w.h, ORG, tool, |_| Ok(png.clone())).await;
    assert_eq!(v.unwrap()["source"]["kind"], "ai");
    assert_eq!(asked[0]["args"]["size"], "1024x1024");
    let tool = mcp.call(
        "read_reel_voiceover_aloud",
        json!({ "org": ORG, "id": a, "voice": "echo", "reason": "Voice it." }),
    );
    let (v, _) = serve(&LINE, &w.h, ORG, tool, |_| Ok(sound.clone())).await;
    assert_eq!(v.unwrap()["timeline"]["voice"]["voice"], "echo");
    w.h.drop().await;
}

/// A person's own AI app plans the reel: no AI provider is asked, so an organization without a key can do it.
#[tokio::test]
async fn an_ai_app_hands_over_its_own_plan() {
    let w = world_of(true).await;
    let mut mcp = w.h.mcp().await;
    let args = |more: Value| {
        let mut v = json!({ "org": ORG, "reason": "Asked by the owner", "name": "What is MCP", "caption": "One plug for every tool", "platform": "instagram" });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let scene = |more: Value| {
        let mut v = json!({ "label": "A plug", "seconds": 3 });
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let scenes = json!([
        scene(
            json!({ "text": "One plug", "narration": "MCP is one plug for every tool.", "media_url": "https://uploads.dashapp.cloud/plug.png" })
        ),
        scene(json!({ "label": "A film", "seconds": 4, "media_url": MOVIE })),
        scene(json!({ "label": "Still to film" })),
    ]);
    let made = mcp
        .call("create_reel_from_plan", args(json!({ "scenes": scenes })))
        .await
        .unwrap();
    let clips = made["timeline"]["tracks"][0]["clips"].as_array().unwrap();
    let kinds: Vec<_> = clips.iter().map(|c| c["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["image", "video", "video"]);
    assert_eq!(clips[1]["source"]["url"], MOVIE);
    assert_eq!(
        (clips[1]["start"].clone(), clips[2]["source"].clone()),
        (json!(3000), Value::Null)
    );
    assert_eq!(
        made["timeline"]["tracks"][2]["clips"][0]["text"],
        "One plug"
    );
    assert_eq!(
        made["timeline"]["voice"]["script"],
        "MCP is one plug for every tool."
    );
    assert_eq!(made["reel"]["values"]["caption"], "One plug for every tool");
    for bad in [
        json!({ "scenes": [] }),
        json!({ "scenes": [scene(json!({ "seconds": 40 }))] }),
        json!({ "scenes": [scene(json!({ "media_url": "http://example.com/a.png" }))] }),
        json!({ "scenes": [scene(json!({ "media_url": "https://example.com/a.mp3" }))] }),
        json!({ "scenes": [scene(json!({}))], "aspect": "2:1" }),
        json!({ "scenes": [scene(json!({}))], "platform": "nowhere" }),
    ] {
        assert!(
            mcp.call("create_reel_from_plan", args(bad.clone()))
                .await
                .is_err(),
            "{bad}"
        );
    }
    w.h.drop().await;
}
