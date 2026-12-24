//! Files of team chat: only the people of the conversation read them, and they go when the message does.

use super::*;
use crate::chat_files;
use axum::body::Body;
use mongodb::bson::DateTime;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n....";

impl World {
    async fn adds_file(
        &self,
        who: &str,
        thread: &str,
        name: &str,
        bytes: &[u8],
    ) -> (StatusCode, Value) {
        let path = format!("/api/o/{ORG}/admin/chat/threads/{thread}/files");
        self.h.upload(&path, name, bytes, Some(who)).await
    }

    async fn file_of(&self, who: &str, file: &str) -> (StatusCode, axum::http::HeaderMap) {
        let path = format!("/api/o/{ORG}/admin/chat/files/{file}");
        let res = self
            .h
            .raw(Method::GET, &path, Body::empty(), None, Some(who))
            .await;
        (res.status(), res.headers().clone())
    }

    async fn talk_of(&self, a: &str, b: &str) -> String {
        let body = Some(json!({ "email": b }));
        let (_, v) = self.call(a, Method::POST, "/chat/direct", body).await;
        v["id"].as_str().unwrap().to_owned()
    }
}

#[tokio::test]
async fn files_go_with_a_message_to_the_people_of_the_conversation_only() {
    let w = world().await;
    let t = w.talk_of(&w.owner, "member@acme.com").await;
    let path = format!("/chat/threads/{t}/messages");
    let (s, photo) = w.adds_file(&w.owner, &t, "../desk.png", PNG).await;
    assert_eq!(s, StatusCode::CREATED, "{photo}");
    assert_eq!(
        (photo["name"].as_str(), photo["mime"].as_str()),
        (Some("desk.png"), Some("image/png"))
    );
    let id = photo["id"].as_str().unwrap();

    // Not sent yet: only who added it reads it, and nobody else sends it.
    assert_eq!(w.file_of(&w.owner, id).await.0, StatusCode::OK);
    assert_eq!(w.file_of(&w.member, id).await.0, StatusCode::NOT_FOUND);
    let body = json!({ "text": "", "files": [id] });
    let (s, _) = w
        .call(&w.member, Method::POST, &path, Some(body.clone()))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let (s, m) = w.call(&w.owner, Method::POST, &path, Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{m}");
    assert_eq!(m["files"][0]["id"], id);
    let (s, h) = w.file_of(&w.member, id).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h["content-type"], "image/png");
    assert!(
        h["content-disposition"]
            .to_str()
            .unwrap()
            .starts_with("inline")
    );
    assert_eq!(w.file_of(&w.admin, id).await.0, StatusCode::NOT_FOUND);
    // The address of record files does not know it.
    let (s, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/{ORG}/files/{id}"),
            None,
            Some(&w.owner),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (_, all) = w.call(&w.member, Method::GET, "/chat", None).await;
    assert_eq!(all["threads"][0]["lastText"], "File: desk.png");
    let (_, found) = w
        .call(&w.member, Method::GET, "/chat/search?q=desk", None)
        .await;
    assert_eq!(found["items"].as_array().unwrap().len(), 1);
    let (_, out) = w
        .call(
            &w.member,
            Method::GET,
            &format!("/chat/threads/{t}/export"),
            None,
        )
        .await;
    assert!(out["text"].as_str().unwrap().contains(": [file: desk.png]"));

    // A sent file is not taken off by itself; it goes with its message.
    let own = format!("/chat/files/{id}");
    let (s, _) = w.call(&w.owner, Method::DELETE, &own, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let mid = m["id"].as_str().unwrap();
    let (_, gone) = w
        .call(
            &w.owner,
            Method::DELETE,
            &format!("/chat/messages/{mid}"),
            None,
        )
        .await;
    assert_eq!(gone["files"], json!([]));
    assert_eq!(w.file_of(&w.owner, id).await.0, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn what_may_be_added_and_what_is_cleaned_up() {
    let w = world().await;
    let t = w.talk_of(&w.owner, "member@acme.com").await;
    let (s, v) = w.adds_file(&w.owner, &t, "run.exe", b"MZ\x90\0").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let (s, _) = w.adds_file(&w.owner, &t, "empty.txt", b"").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = w.adds_file(&w.admin, &t, "a.txt", b"hello").await;
    assert_eq!(s, StatusCode::NOT_FOUND, "not their conversation");

    let (_, pdf) = w.adds_file(&w.owner, &t, "plan.pdf", b"%PDF-1.7 hi").await;
    let (_, h) = w.file_of(&w.owner, pdf["id"].as_str().unwrap()).await;
    assert!(
        !h["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("sandbox")
    );
    let (_, text) = w.adds_file(&w.owner, &t, "a.txt", b"hello").await;
    let tid = text["id"].as_str().unwrap();
    let (_, h) = w.file_of(&w.owner, tid).await;
    assert!(
        h["content-disposition"]
            .to_str()
            .unwrap()
            .starts_with("attachment")
    );

    let too_many: Vec<String> = (0..11).map(|i| format!("f{i}")).collect();
    let path = format!("/chat/threads/{t}/messages");
    let body = json!({ "text": "x", "files": too_many });
    let (s, _) = w.call(&w.owner, Method::POST, &path, Some(body)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let own = format!("/chat/files/{tid}");
    let (s, _) = w.call(&w.member, Method::DELETE, &own, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = w.call(&w.owner, Method::DELETE, &own, None).await;
    assert_eq!(s, StatusCode::OK);

    // What nobody sent goes; what was sent stays.
    let (_, kept) = w.adds_file(&w.owner, &t, "b.txt", b"stay").await;
    let kept = kept["id"].as_str().unwrap();
    w.call(
        &w.owner,
        Method::POST,
        &path,
        Some(json!({ "text": "Here", "files": [kept] })),
    )
    .await;
    let later = DateTime::from_millis(DateTime::now().timestamp_millis() + 1000);
    assert_eq!(chat_files::sweep(&w.h.records, later).await.unwrap(), 1);
    assert_eq!(w.file_of(&w.member, kept).await.0, StatusCode::OK);
    w.h.drop().await;
}

#[tokio::test]
async fn a_voice_note_keeps_its_length_and_waveform() {
    let w = world().await;
    let t = w.talk_of(&w.owner, "member@acme.com").await;
    let at = |q: &str| format!("/api/o/{ORG}/admin/chat/threads/{t}/files?{q}");
    let sound = b"\x1a\x45\xdf\xa3\x9f\x42\x82\x84webm sound";
    let (s, _) =
        w.h.upload(&at("seconds=400"), "v.webm", sound, Some(&w.owner))
            .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "too long");
    let (s, _) =
        w.h.upload(&at("seconds=4"), "v.webm", PNG, Some(&w.owner))
            .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "not a sound");
    let (s, v) =
        w.h.upload(
            &at("seconds=4.5&peaks=1,50,100"),
            "v.webm",
            sound,
            Some(&w.owner),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let note = json!({ "seconds": 4.5, "peaks": [1, 50, 100] });
    assert_eq!(
        (&v["voice"], v["mime"].as_str()),
        (&note, Some("audio/webm"))
    );

    let id = v["id"].as_str().unwrap();
    let path = format!("/chat/threads/{t}/messages");
    let (_, m) = w
        .call(
            &w.owner,
            Method::POST,
            &path,
            Some(json!({ "files": [id] })),
        )
        .await;
    assert_eq!(m["files"][0]["voice"], note);
    let (_, h) = w.file_of(&w.member, id).await;
    assert_eq!(h["content-type"], "audio/webm");
    let (_, all) = w.call(&w.member, Method::GET, "/chat", None).await;
    assert_eq!(all["threads"][0]["lastText"], "Voice note");
    w.h.drop().await;
}
