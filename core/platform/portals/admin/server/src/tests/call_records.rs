//! Recording a team call: only while everyone in it agreed, heard and read only by them, and written down through
//! Integrations.

use super::*;
use crate::call_records::{self, RECORDINGS};
use crate::chat::coll;
use crate::signup::LINE;
use axum::body::Body;
use mongodb::bson::{DateTime, doc};
use portal_engine::asks::serve;
use portal_engine::blobs;
use std::time::Duration;

const WEBM: &[u8] = b"\x1a\x45\xdf\xa3\x9f\x42\x82\x84webm....";

impl World {
    async fn rec(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.call(who, method, &format!("/chat{path}"), body).await
    }

    /// Owner, member and admin in one channel; the first two are in a call.
    async fn talking(&self) -> String {
        let c = json!({ "name": "standup", "members": ["member@acme.com", "admin@acme.com"], "private": true });
        let (_, t) = self
            .rec(&self.owner, Method::POST, "/channels", Some(c))
            .await;
        let start = json!({ "thread": t["id"], "video": false });
        let (_, call) = self
            .rec(&self.owner, Method::POST, "/calls", Some(start))
            .await;
        let id = call["id"].as_str().unwrap().to_owned();
        self.step(&self.member, &id, "join").await;
        id
    }

    async fn step(&self, who: &str, call: &str, what: &str) -> Value {
        let (s, v) = self
            .rec(who, Method::POST, &format!("/calls/{call}/{what}"), None)
            .await;
        assert_eq!(s, StatusCode::OK, "{what}: {v}");
        v
    }

    async fn recording(&self, who: &str, call: &str, action: &str) -> (StatusCode, Value) {
        let body = Some(json!({ "action": action }));
        self.rec(who, Method::POST, &format!("/calls/{call}/recording"), body)
            .await
    }

    async fn uploads(&self, who: &str, id: &str, query: &str, bytes: &[u8]) -> (StatusCode, Value) {
        let path = format!("/api/o/{ORG}/admin/chat/recordings/{id}/file{query}");
        self.h.upload(&path, "call.webm", bytes, Some(who)).await
    }

    async fn sound(&self, path: &str, who: Option<&str>) -> StatusCode {
        self.h
            .raw(Method::GET, path, Body::empty(), None, who)
            .await
            .status()
    }

    /// The first recording of the first call of `who`'s list.
    async fn listed(&self, who: &str) -> Value {
        let (_, v) = self.rec(who, Method::GET, "/calls", None).await;
        v["items"][0]["recordings"].clone()
    }

    /// Waits until what was said is written down, or cannot be.
    async fn written(&self, who: &str, id: &str) -> Value {
        for _ in 0..200 {
            let (_, v) = self
                .rec(who, Method::GET, &format!("/recordings/{id}"), None)
                .await;
            if v["words"] != "writing" {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("never written down");
    }
}

#[tokio::test]
async fn a_call_is_recorded_only_while_everyone_agrees() {
    let w = world().await;
    let call = w.talking().await;
    let (s, _) = w.recording(&w.admin, &call, "ask").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "not in the call");
    let (s, _) = w.recording(&w.member, &call, "agree").await;
    assert_eq!(s, StatusCode::CONFLICT, "nobody asked");
    let (s, _) = w.recording(&w.member, &call, "listen").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let (s, v) = w.recording(&w.owner, &call, "ask").await;
    assert_eq!(
        (s, &v["recording"]["status"]),
        (StatusCode::OK, &json!("asking"))
    );
    let id = v["recording"]["id"].as_str().unwrap().to_owned();
    let (s, _) = w.recording(&w.member, &call, "ask").await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = w.uploads(&w.owner, &id, "?seconds=3", WEBM).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "nobody else agreed yet");

    let (_, v) = w.recording(&w.member, &call, "agree").await;
    assert_eq!(v["recording"]["status"], "on");
    // Somebody joins: it waits for them.
    let v = w.step(&w.admin, &call, "join").await;
    assert_eq!(v["recording"]["status"], "asking");
    let v = w.step(&w.admin, &call, "leave").await;
    assert_eq!(v["recording"]["status"], "on");
    w.step(&w.admin, &call, "join").await;
    let (_, v) = w.recording(&w.admin, &call, "refuse").await;
    assert_eq!(
        (&v["recording"]["status"], &v["recording"]["refusedBy"]),
        (&json!("refused"), &json!("admin@acme.com"))
    );

    // Another one, that ends when who asked leaves.
    let (_, v) = w.recording(&w.member, &call, "ask").await;
    assert_eq!(v["recording"]["refusedBy"], Value::Null);
    let v = w.step(&w.member, &call, "leave").await;
    assert_eq!(v["recording"]["status"], "done");
    let (_, v) = w.recording(&w.owner, &call, "ask").await;
    assert_eq!(v["recording"]["status"], "asking");
    let (_, v) = w.recording(&w.admin, &call, "stop").await;
    assert_eq!(v["recording"]["status"], "done", "anyone stops it");
    w.h.drop().await;
}

#[tokio::test]
async fn a_recording_is_heard_and_read_by_who_agreed() {
    let w = world_with(true).await;
    let call = w.talking().await;
    let (_, v) = w.recording(&w.owner, &call, "ask").await;
    let id = v["recording"]["id"].as_str().unwrap().to_owned();
    w.recording(&w.member, &call, "agree").await;
    w.step(&w.owner, &call, "leave").await;

    let (s, _) = w.uploads(&w.member, &id, "?seconds=3", WEBM).await;
    assert_eq!(
        s,
        StatusCode::NOT_FOUND,
        "only the browser of who asked has it"
    );
    for (query, bytes) in [
        ("", WEBM),
        ("?seconds=5411", WEBM),
        ("?seconds=3", b"%PDF-1.7".as_slice()),
    ] {
        let (s, v) = w.uploads(&w.owner, &id, query, bytes).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    }
    assert_eq!(w.listed(&w.owner).await, json!([]), "nothing is kept yet");

    let brain = |_: &Value| {
        Ok(
            json!({ "text": "Hi", "segments": [{ "start": 900, "end": 1500, "text": "Hi", "speaker": "1" }] }),
        )
    };
    let work = async {
        let (s, v) = w
            .uploads(&w.owner, &id, "?seconds=61.5&peaks=5,90", WEBM)
            .await;
        assert_eq!(
            (s, &v["words"]),
            (StatusCode::CREATED, &json!("writing")),
            "{v}"
        );
        let path = format!("/recordings/{id}/words");
        let (s, _) = w.rec(&w.member, Method::POST, &path, None).await;
        assert_eq!(s, StatusCode::CONFLICT, "it is being written down");
        w.written(&w.member, &id).await
    };
    let (v, asked) = serve(&LINE, &w.h, ORG, work, brain).await;
    assert_eq!(
        v["lines"],
        json!([{ "at": 900, "text": "Hi", "speaker": "1" }])
    );
    assert_eq!(
        (&v["seconds"], &v["peaks"]),
        (&json!(61.5), &json!([5, 90]))
    );
    assert_eq!(asked[0]["kind"], "stt.transcribe");
    let url = asked[0]["args"]["url"].as_str().unwrap();
    let link = &url[url.find("/api/public/chat/media/").unwrap()..];
    assert_eq!(w.sound(link, None).await, StatusCode::OK);
    let wrong = format!("/api/public/chat/media/{}", "x".repeat(32));
    assert_eq!(w.sound(&wrong, None).await, StatusCode::NOT_FOUND);
    let (s, _) = w.uploads(&w.owner, &id, "?seconds=3", WEBM).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "it is kept once");

    // The admin was rung and manages the organization, but was not in the call.
    assert_eq!(w.listed(&w.member).await[0]["id"], id);
    assert_eq!(w.listed(&w.admin).await, json!([]));
    let sound = format!("/api/o/{ORG}/admin/chat/recordings/{id}/sound");
    assert_eq!(w.sound(&sound, Some(&w.member)).await, StatusCode::OK);
    assert_eq!(w.sound(&sound, Some(&w.admin)).await, StatusCode::NOT_FOUND);
    let one = format!("/recordings/{id}");
    for (method, path) in [
        (Method::GET, one.clone()),
        (Method::DELETE, one.clone()),
        (Method::POST, format!("{one}/words")),
    ] {
        let (s, _) = w.rec(&w.admin, method, &path, None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}");
    }

    let (s, _) = w.rec(&w.member, Method::DELETE, &one, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w.rec(&w.owner, Method::DELETE, &one, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        w.sound(&sound, Some(&w.member)).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(w.sound(link, None).await, StatusCode::NOT_FOUND);
    let (_, v) = w.rec(&w.member, Method::GET, &one, None).await;
    assert_eq!(
        (&v["deletedBy"], &v["lines"]),
        (&json!("owner@acme.com"), &json!([]))
    );
    let (s, _) = w.rec(&w.owner, Method::DELETE, &one, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn words_are_asked_for_again_and_old_recordings_go() {
    let w = world().await;
    let call = w.talking().await;
    let (_, v) = w.recording(&w.owner, &call, "ask").await;
    let id = v["recording"]["id"].as_str().unwrap().to_owned();
    w.recording(&w.member, &call, "agree").await;
    w.recording(&w.member, &call, "stop").await;
    w.uploads(&w.owner, &id, "?seconds=3", WEBM).await;
    let v = w.written(&w.owner, &id).await;
    assert_eq!(v["words"], "failed");
    assert!(v["why"].as_str().unwrap().contains("Integrations"), "{v}");
    let path = format!("/recordings/{id}/words");
    let (s, v) = w.rec(&w.member, Method::POST, &path, None).await;
    assert_eq!((s, &v["words"]), (StatusCode::OK, &json!("writing")));
    w.written(&w.owner, &id).await;

    // One that nothing came of goes after a day, a kept one with its call.
    w.recording(&w.owner, &call, "ask").await;
    let now = DateTime::now().timestamp_millis();
    let day = 86_400_000;
    assert_eq!(call_records::sweep(&w.h.records, now).await.unwrap(), 0);
    assert_eq!(
        call_records::sweep(&w.h.records, now + 2 * day)
            .await
            .unwrap(),
        1
    );
    let row = coll(&w.h.records.db, RECORDINGS)
        .find_one(doc! { "_id": &id })
        .await
        .unwrap()
        .unwrap();
    let blob = row.get_str("blob").unwrap();
    assert!(
        blobs::meta(&w.h.records.db, ORG, blob)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(
        call_records::sweep(&w.h.records, now + 401 * day)
            .await
            .unwrap(),
        1
    );
    assert!(
        blobs::meta(&w.h.records.db, ORG, blob)
            .await
            .unwrap()
            .is_none()
    );
    w.h.drop().await;
}
