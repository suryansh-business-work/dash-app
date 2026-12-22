//! A learning's video from a device, end to end against MongoDB: sending it in pieces, what is read from the file, the
//! Settings rules, the learning that keeps it and the player's requests for ranges.

use crate::probe::tests::{mp4, webm};
use crate::tests::{ORG, World, world_with};
use crate::video::{self, PART_BYTES};
use axum::body::Body;
use axum::http::{Method, StatusCode, header};
use portal_engine::testing::org_event;
use serde_json::{Value, json};

impl World {
    async fn topic(&self) -> String {
        self.seed(
            "learning-topics",
            json!({ "label": "Basics", "key": "basics", "active": true }),
        )
        .await
    }

    async fn change(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(&self.agent, Method::PUT, path, Some(body)).await
    }

    /// Sends a whole video; what the server said at the end (or at the start).
    pub async fn send_video(&self, name: &str, bytes: &[u8]) -> (StatusCode, Value) {
        let (s, v) = self
            .post(
                "/learnings/video",
                json!({ "name": name, "size": bytes.len() }),
            )
            .await;
        if s != StatusCode::CREATED {
            return (s, v);
        }
        let key = v["upload"].as_str().unwrap().to_owned();
        assert_eq!(v["partBytes"], PART_BYTES);
        for (n, piece) in bytes
            .chunks(usize::try_from(PART_BYTES).unwrap())
            .enumerate()
        {
            let res = self.piece(&key, n, piece, &self.agent).await;
            assert_eq!(res, StatusCode::NO_CONTENT);
        }
        self.post(&format!("/learnings/video/{key}/done"), json!({}))
            .await
    }

    async fn piece(&self, key: &str, n: usize, bytes: &[u8], who: &str) -> StatusCode {
        let path = format!("/api/o/{ORG}/support/learnings/video/{key}/{n}");
        self.h
            .raw(
                Method::POST,
                &path,
                Body::from(bytes.to_vec()),
                None,
                Some(who),
            )
            .await
            .status()
    }

    async fn learning_with(&self, extra: Value) -> (StatusCode, Value) {
        let mut body =
            json!({ "title": "Start", "topic": self.topic_id().await, "language": "en" });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        self.post("/learnings", body).await
    }

    async fn topic_id(&self) -> String {
        match self.all("learning-topics").await.first() {
            Some(t) => t["id"].as_str().unwrap().to_owned(),
            None => self.topic().await,
        }
    }

    async fn videos(&self) -> (u64, u64) {
        let db = &self.h.records.db;
        let count = |name: &'static str| async move {
            db.collection::<mongodb::bson::Document>(name)
                .count_documents(mongodb::bson::doc! {})
                .await
                .unwrap()
        };
        (
            count("_learning_videos").await,
            count("_learning_video_parts").await,
        )
    }
}

/// A file of about `n` bytes: the MP4 with a media box padded, its moov still last.
fn big_mp4(n: usize) -> Vec<u8> {
    let small = mp4(720, 1280, false);
    let cut = small.windows(4).position(|w| w == b"mdat").unwrap() - 4;
    let mut file = small[..cut].to_vec();
    file.extend(crate::probe::tests::mp4_box(b"mdat", &vec![9; n]));
    file.extend(&small[small.len() - moov_len(&small)..]);
    file
}

fn moov_len(file: &[u8]) -> usize {
    let at = file.windows(4).position(|w| w == b"moov").unwrap() - 4;
    file.len() - at
}

#[tokio::test]
async fn a_video_is_sent_read_and_kept_by_its_learning() {
    let w = world_with(false).await;
    let file = big_mp4(450_000);
    let (s, done) = w.send_video("Start.MP4", &file).await;
    assert_eq!(s, StatusCode::OK, "{done}");
    assert_eq!(
        (
            &done["durationSec"],
            &done["width"],
            &done["height"],
            &done["vertical"],
            &done["video"]["mime"]
        ),
        (
            &json!(13),
            &json!(720),
            &json!(1280),
            &json!(true),
            &json!("video/mp4")
        )
    );
    assert_eq!(w.videos().await, (1, 3));
    let key = done["video"]["id"].clone();

    // The length is the file's own, whatever the form said.
    let (s, made) = w
        .learning_with(json!({ "videoFile": key, "durationSec": 5, "videoUrl": "" }))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{made}");
    let v = &made["learning"]["values"];
    assert_eq!(
        (
            &v["durationSec"],
            &v["videoFile"],
            &v["videoWidth"],
            &v["videoBytes"]
        ),
        (&json!(13), &key, &json!(720), &json!(file.len()))
    );
    let id = made["learning"]["id"].as_str().unwrap().to_owned();
    // It no longer expires, and nobody else can take it for another learning.
    let (s, again) = w.learning_with(json!({ "videoFile": key })).await;
    assert_eq!(
        (s, &again["fields"]["videoFile"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("This video belongs to another learning.")
        ),
        "{again}"
    );

    // Played whole, and by ranges.
    let path = format!("/api/o/{ORG}/support/learnings/{id}/video");
    let res =
        w.h.raw(Method::GET, &path, Body::empty(), None, Some(&w.agent))
            .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::ACCEPT_RANGES], "bytes");
    let body = axum::body::to_bytes(res.into_body(), 1 << 24)
        .await
        .unwrap();
    assert_eq!(&body[..], &file[..body.len()]);
    assert_eq!(body.len(), file.len().min(4 << 20));
    let meta = video::meta(&w.h.records, ORG, key.as_str().unwrap())
        .await
        .unwrap()
        .unwrap();
    let part = video::serve(&w.h.records, &meta, Some("bytes=200000-200099"), true)
        .await
        .unwrap();
    assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        part.headers()[header::CONTENT_RANGE],
        format!("bytes 200000-200099/{}", file.len()).as_str()
    );
    let bytes = axum::body::to_bytes(part.into_body(), 1 << 20)
        .await
        .unwrap();
    assert_eq!(&bytes[..], &file[200_000..200_100]);
    let tail = video::serve(&w.h.records, &meta, Some("bytes=-10"), true)
        .await
        .unwrap();
    let bytes = axum::body::to_bytes(tail.into_body(), 1 << 20)
        .await
        .unwrap();
    assert_eq!(&bytes[..], &file[file.len() - 10..]);
    let past = video::serve(&w.h.records, &meta, Some("bytes=99999999-"), true).await;
    assert_eq!(past.unwrap_err().status, StatusCode::RANGE_NOT_SATISFIABLE);

    // A link instead takes the video away; deleting the learning does too.
    let (s, with_link) = w
        .change(&format!("/learnings/{id}"), json!({ "title": "Start", "topic": w.topic_id().await, "videoUrl": "https://cdn.example.com/a.mp4", "durationSec": 20, "version": made["learning"]["version"] }))
        .await;
    assert_eq!(s, StatusCode::OK, "{with_link}");
    assert_eq!(with_link["learning"]["values"]["videoFile"], Value::Null);
    assert_eq!(w.videos().await, (0, 0));
    let res =
        w.h.raw(Method::GET, &path, Body::empty(), None, Some(&w.agent))
            .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    let (_, one) = w.send_video("two.mp4", &mp4(720, 1280, false)).await;
    let (_, made) = w
        .learning_with(json!({ "videoFile": one["video"]["id"] }))
        .await;
    let id = made["learning"]["id"].as_str().unwrap();
    let res = w
        .call(&w.agent, Method::DELETE, &format!("/learnings/{id}"), None)
        .await;
    assert_eq!(res.0, StatusCode::NO_CONTENT);
    assert_eq!(w.videos().await, (0, 0));
}

#[tokio::test]
async fn a_webm_is_read_too_and_the_rules_hold() {
    let w = world_with(false).await;
    let (s, done) = w.send_video("clip.webm", &webm(640, 1136)).await;
    assert_eq!(s, StatusCode::OK, "{done}");
    assert_eq!(
        (&done["durationSec"], &done["video"]["mime"]),
        (&json!(9), &json!("video/webm"))
    );

    // Before anything is sent: format, emptiness and size.
    for (name, size, said) in [
        (
            "clip.avi",
            10,
            "Video format not allowed (allowed: mp4, mov, webm, m4v)",
        ),
        ("clip.mp4", 0, "This file is empty."),
        (
            "clip.mp4",
            101 * 1024 * 1024,
            "Use a video of at most 100 MB",
        ),
    ] {
        let (s, v) = w
            .post("/learnings/video", json!({ "name": name, "size": size }))
            .await;
        assert_eq!(
            (s, v["fields"]["video"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(said)),
            "{v}"
        );
    }

    // After: what the bytes are, and the rules about length and shape.
    let (s, v) = w
        .send_video("fake.mp4", b"%PDF-1.7 not a video at all")
        .await;
    assert_eq!(
        (s, v["fields"]["video"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("This is not a video the portal can play. Use MP4, MOV or WebM.")
        )
    );
    let (s, v) = w.send_video("a.mov", &mp4(720, 1280, false)).await;
    // The name says QuickTime, the bytes say MP4.
    assert_eq!(
        (s, v["fields"]["video"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("Video format not allowed (allowed: mp4, mov, webm, m4v)")
        )
    );
    w.settings(
        json!({ "learningVertical": true, "learningMinSeconds": 5, "learningMaxSeconds": 20 }),
    )
    .await;
    let (s, v) = w.send_video("wide.mp4", &mp4(1280, 720, false)).await;
    assert_eq!(
        (s, v["fields"]["video"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("The video must be vertical (taller than it is wide)")
        )
    );
    // A phone's sideways picture with a turn in it is upright.
    let (s, v) = w.send_video("phone.mp4", &mp4(1920, 1080, true)).await;
    assert_eq!(
        (s, v["vertical"].clone()),
        (StatusCode::OK, json!(true)),
        "{v}"
    );
    w.settings(json!({ "learningMaxSeconds": 10 })).await;
    let (s, v) = w.send_video("long.mp4", &mp4(720, 1280, false)).await;
    assert_eq!(
        (s, v["fields"]["video"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("The video is too long (at most 10 seconds)")
        )
    );
    // What was refused is gone.
    assert_eq!(w.videos().await.0, 2);
}

#[tokio::test]
async fn pieces_belong_to_who_sent_them_and_all_must_come() {
    let w = world_with(false).await;
    let file = big_mp4(300_000);
    let (_, v) = w
        .post(
            "/learnings/video",
            json!({ "name": "a.mp4", "size": file.len() }),
        )
        .await;
    let key = v["upload"].as_str().unwrap();
    let step = usize::try_from(PART_BYTES).unwrap();
    // Not the owner, a piece of the wrong size, and past the end.
    assert_eq!(
        w.piece(key, 0, &file[..step], &w.owner).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.piece(key, 0, &file[..10], &w.agent).await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        w.piece(key, 9, &file[..step], &w.agent).await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        w.piece(key, 0, &file[..step], &w.agent).await,
        StatusCode::NO_CONTENT
    );
    // A piece sent again replaces the first; one is still missing.
    assert_eq!(
        w.piece(key, 0, &file[..step], &w.agent).await,
        StatusCode::NO_CONTENT
    );
    let (s, v) = w
        .post(&format!("/learnings/video/{key}/done"), json!({}))
        .await;
    assert_eq!(
        (s, v["fields"]["video"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("The video did not arrive completely. Add it again.")
        )
    );
    assert_eq!(w.videos().await, (0, 0));
    assert_eq!(
        w.post(&format!("/learnings/video/{key}/done"), json!({}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // Nobody reads another person's learning video, and a missing one is not found.
    let (s, _) = w.get("/learnings/nothing/video").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_learning_checks_the_video_it_names() {
    let w = world_with(false).await;
    let (s, v) = w
        .learning_with(json!({ "videoFile": "never-sent-0000000000" }))
        .await;
    assert_eq!(
        (s, v["fields"]["videoFile"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("The video is no longer there. Send it again.")
        )
    );
    let (s, v) = w.learning_with(json!({})).await;
    assert_eq!(
        (s, v["fields"]["videoUrl"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("Add the video link or send a video")
        )
    );
    // The rules may change after the video was sent: the learning is held to them as they are now.
    let (_, one) = w.send_video("one.mp4", &mp4(1280, 720, false)).await;
    w.settings(json!({ "learningVertical": true })).await;
    let (s, v) = w
        .learning_with(json!({ "videoFile": one["video"]["id"] }))
        .await;
    assert_eq!(
        (s, v["fields"]["videoFile"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("The video must be vertical (taller than it is wide)")
        )
    );
    // A video of another organization is not there for this one.
    w.h.send(org_event("other", 1, "Other")).await;
    let stolen =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>("_learning_videos");
    stolen
        .update_one(
            mongodb::bson::doc! { "_id": one["video"]["id"].as_str().unwrap() },
            mongodb::bson::doc! { "$set": { "orgId": "other" } },
        )
        .await
        .unwrap();
    let (s, _) = w
        .learning_with(json!({ "videoFile": one["video"]["id"] }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    w.closed_to_others(
        Method::POST,
        "/learnings/video",
        Some(json!({ "name": "a.mp4", "size": 5 })),
    )
    .await;
}
