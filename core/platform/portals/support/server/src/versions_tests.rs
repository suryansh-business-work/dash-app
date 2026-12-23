//! A learning in other languages, end to end against MongoDB: the checks, what is kept, the public player's list,
//! the video sent for a language and the MCP tools.

use crate::probe::tests::mp4;
use crate::tests::{ORG, World, world_with};
use axum::body::Body;
use axum::http::{Method, StatusCode, header};
use serde_json::{Value, json};

impl World {
    async fn heard_topic(&self) -> String {
        match self.all("learning-topics").await.first() {
            Some(t) => t["id"].as_str().unwrap().to_owned(),
            None => {
                self.seed(
                    "learning-topics",
                    json!({ "label": "Basics", "key": "basics", "active": true }),
                )
                .await
            }
        }
    }

    /// A published learning in English, 30 seconds long, with `versions`.
    async fn heard_in(&self, versions: Value) -> (StatusCode, Value) {
        let body = json!({
            "title": "Start", "topic": self.heard_topic().await, "language": "en", "status": "published",
            "videoUrl": "https://cdn.example.com/a.mp4", "durationSec": 30, "audioVersions": versions,
        });
        self.post("/learnings", body).await
    }

    async fn status_of(&self, path: &str, who: Option<&str>) -> StatusCode {
        self.h
            .raw(Method::GET, path, Body::empty(), None, who)
            .await
            .status()
    }
}

fn kept(learning: &Value) -> Value {
    serde_json::from_str(learning["values"]["audioVersions"].as_str().unwrap()).unwrap()
}

async fn open_world() -> World {
    let w = world_with(false).await;
    w.settings(json!({ "publicHelp": true, "helpExtras": ["learnings"] }))
        .await;
    w
}

#[tokio::test]
async fn other_languages_are_checked_kept_and_listed_for_the_player() {
    let w = open_world().await;
    // Every check, keyed by its row.
    let (s, e) = w
        .heard_in(json!([
            { "language": "en", "url": "https://cdn.example.com/en.mp3" },
            { "language": "xx", "url": "http://cdn.example.com/b.mp3" },
            { "language": "hi", "url": "https://cdn.example.com/b.avi" },
            { "language": "hi", "url": "" },
            { "language": "other", "url": "https://cdn.example.com/c.mp4", "durationSec": 40 },
        ]))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    let f = &e["fields"];
    assert_eq!(
        (
            &f["audioVersions.0.language"],
            &f["audioVersions.1.language"],
            &f["audioVersions.1.url"],
            &f["audioVersions.3.language"],
            &f["audioVersions.3.url"],
            &f["audioVersions.4.durationSec"],
        ),
        (
            &json!("Pick a language other than the video's"),
            &json!("Pick a language"),
            &json!("The link must be an https link"),
            &json!("This language is there already"),
            &json!("Add the link or send a video"),
            &json!("Use the same recording: at most 2 seconds longer or shorter than the video"),
        )
    );
    assert!(
        f["audioVersions.2.url"]
            .as_str()
            .unwrap()
            .starts_with("Format not allowed")
    );
    let six: Vec<Value> = (0..6)
        .map(|_| json!({ "language": "hi", "url": "https://cdn.example.com/a.mp3" }))
        .collect();
    let (_, e) = w.heard_in(json!(six)).await;
    assert_eq!(
        e["fields"]["audioVersions"],
        "Add at most 5 other languages"
    );

    // A sound track and a video, kept with their kind.
    let (s, made) = w
        .heard_in(json!([
            { "language": "hi", "url": "https://cdn.example.com/hi.mp3", "durationSec": 31 },
            { "language": "other", "url": "https://cdn.example.com/other.mp4" },
        ]))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let id = made["learning"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        kept(&made["learning"]),
        json!([
            { "language": "hi", "url": "https://cdn.example.com/hi.mp3", "file": null, "mime": null, "durationSec": 31.0, "kind": "audio" },
            { "language": "other", "url": "https://cdn.example.com/other.mp4", "file": null, "mime": null, "durationSec": 0.0, "kind": "video" },
        ])
    );
    let (_, v) = w.public(Method::GET, "/learnings", None).await;
    let item = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == id.as_str())
        .unwrap();
    assert_eq!(item["languageLabel"], "English");
    assert_eq!(
        item["audioVersions"],
        json!([
            { "language": "hi", "label": "Hindi", "url": "https://cdn.example.com/hi.mp3", "kind": "audio" },
            { "language": "other", "label": "Other", "url": "https://cdn.example.com/other.mp4", "kind": "video" },
        ])
    );
    // Without other languages nothing is kept.
    let (_, none) = w.heard_in(json!([])).await;
    assert_eq!(none["learning"]["values"]["audioVersions"], Value::Null);
}

#[tokio::test]
async fn a_video_sent_for_a_language_plays_and_goes_with_it() {
    let w = open_world().await;
    let (_, sent) = w.send_video("hindi.mp4", &mp4(720, 1280, false)).await;
    let key = sent["video"]["id"].as_str().unwrap().to_owned();
    let seconds = sent["durationSec"].clone();
    let (s, made) = w
        .heard_in(json!([{ "language": "hi", "url": "", "file": key, "durationSec": 999 }]))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{made}");
    // Its length is the file's own; the main video is made as long.
    let (s, made) = w
        .post(
            "/learnings",
            json!({
                "title": "Start", "topic": w.heard_topic().await, "language": "en", "status": "published",
                "videoUrl": "https://cdn.example.com/a.mp4", "durationSec": seconds,
                "audioVersions": [{ "language": "hi", "url": "", "file": key }],
            }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let id = made["learning"]["id"].as_str().unwrap().to_owned();
    let row = &kept(&made["learning"])[0];
    assert_eq!(
        (
            &row["file"],
            &row["mime"],
            &row["kind"],
            &row["durationSec"]
        ),
        (
            &json!(key),
            &json!("video/mp4"),
            &json!("video"),
            &json!(seconds.as_f64().unwrap())
        )
    );
    let public = format!("/api/public/o/{ORG}/support/learnings/{id}/video");
    let res =
        w.h.raw(
            Method::GET,
            &format!("{public}/hi"),
            Body::empty(),
            None,
            None,
        )
        .await;
    assert_eq!(
        (res.status(), res.headers()[header::CONTENT_TYPE].clone()),
        (StatusCode::OK, "video/mp4".parse().unwrap())
    );
    assert_eq!(
        w.status_of(&format!("{public}/other"), None).await,
        StatusCode::NOT_FOUND
    );
    let staff = format!("/api/o/{ORG}/support/learnings/{id}/video/hi");
    assert_eq!(
        w.status_of(&staff, Some(w.agent.as_str())).await,
        StatusCode::OK
    );
    let (_, v) = w.public(Method::GET, "/learnings", None).await;
    assert_eq!(
        v["items"][0]["audioVersions"][0]["url"],
        json!(format!("{public}/hi"))
    );
    // The same video cannot be used by another learning.
    let (s, e) = w
        .heard_in(json!([{ "language": "hi", "url": "", "file": key }]))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["audioVersions.0.file"],
        "This video belongs to another learning."
    );
    // Taking the language off lets its video go.
    let body = json!({
        "title": "Start", "topic": w.heard_topic().await, "language": "en", "status": "published",
        "videoUrl": "https://cdn.example.com/a.mp4", "durationSec": seconds, "audioVersions": [],
        "version": made["learning"]["version"],
    });
    let (s, changed) = w
        .call(
            &w.agent,
            Method::PUT,
            &format!("/learnings/{id}"),
            Some(body),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{changed}");
    assert_eq!(
        w.status_of(&format!("{public}/hi"), None).await,
        StatusCode::NOT_FOUND
    );
    assert!(
        crate::video::meta(&w.h.records, ORG, &key)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn mcp_reads_and_sets_the_other_languages() {
    let w = world_with(false).await;
    let (_, made) = w.heard_in(json!([])).await;
    let id = made["learning"]["id"].clone();
    let mut mcp = w.h.mcp().await;
    let r = mcp
        .call(
            "support_learning_languages",
            json!({ "org": ORG, "learning": id }),
        )
        .await
        .unwrap();
    assert_eq!(r, json!({ "language": "en", "versions": [] }));
    let set = |versions: Value| json!({ "org": ORG, "learning": id, "versions": versions, "reason": "Asked by the team" });
    let r = mcp
        .call(
            "support_set_learning_languages",
            set(json!([{ "language": "hi", "url": "https://cdn.example.com/hi.m4a", "durationSec": 29.5 }])),
        )
        .await
        .unwrap();
    assert_eq!(kept(&r["learning"])[0]["kind"], "audio");
    let r = mcp
        .call(
            "support_learning_languages",
            json!({ "org": ORG, "learning": id }),
        )
        .await
        .unwrap();
    assert_eq!(r["versions"][0]["language"], "hi");
    assert!(
        mcp.call(
            "support_set_learning_languages",
            set(json!([{ "language": "en", "url": "https://cdn.example.com/en.mp3" }]))
        )
        .await
        .is_err()
    );
    let r = mcp
        .call("support_set_learning_languages", set(json!([])))
        .await
        .unwrap();
    assert_eq!(r["learning"]["values"]["audioVersions"], Value::Null);
}
