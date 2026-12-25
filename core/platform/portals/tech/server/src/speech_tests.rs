//! The transcription studio end to end: recordings kept, written down through Integrations (answered here by
//! `asks::serve`), edited, exported, tried again, stopped and deleted, by people and by AI apps.

use crate::Tech;
use crate::connect::LINE;
use crate::tests::{ORG, World, world_with};
use axum::body::{Body, to_bytes};
use axum::http::{Method, StatusCode};
use portal_engine::asks::serve;
use serde_json::{Value, json};
use std::time::Duration;

const JOBS: &str = "/api/o/acme/speech/jobs";

fn heard() -> Value {
    json!({
        "text": "Hello there. Bye.", "language": "en", "seconds": 4.25, "provider": "Deepgram", "model": "nova-3",
        "segments": [
            { "start": 0, "end": 1500, "text": "Hello there.", "speaker": "Speaker 1" },
            { "start": 2000, "end": 4250, "text": "Bye.", "speaker": "Speaker 2" }
        ],
    })
}

impl World {
    async fn send_file(
        &self,
        query: &str,
        mime: Option<&str>,
        bytes: &'static [u8],
    ) -> (StatusCode, Value) {
        let res = self
            .h
            .raw(
                Method::POST,
                &format!("{JOBS}{query}"),
                Body::from(bytes),
                mime,
                Some(&self.dev),
            )
            .await;
        let status = res.status();
        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    async fn job(&self, id: &str) -> Value {
        let (s, v) = self
            .h
            .call(Method::GET, &format!("{JOBS}/{id}"), None, Some(&self.dev))
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    /// Follows a job until the speech service is done with it.
    async fn done(&self, id: &str) -> Value {
        loop {
            let v = self.job(id).await;
            if v["status"] != "transcribing" {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn text_of(&self, path: &str, who: Option<&str>) -> (StatusCode, String, String) {
        let res = self
            .h
            .raw(Method::GET, path, Body::empty(), None, who)
            .await;
        let status = res.status();
        let kind = res
            .headers()
            .get("content-type")
            .map(|v| v.to_str().unwrap().to_owned())
            .unwrap_or_default();
        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, kind, String::from_utf8_lossy(&body).into_owned())
    }
}

#[tokio::test]
async fn recordings_are_written_down_edited_and_exported() {
    let w = world_with(Tech::default(), true).await;

    // A recording is kept and written down while the page follows it.
    let work = async {
        let (s, v) = w
            .send_file(
                "?name=Standup.mp3&language=EN",
                Some("audio/mpeg"),
                b"ID3 sound",
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(
            (&v["status"], &v["attempts"]),
            (&json!("transcribing"), &json!(1))
        );
        w.done(v["id"].as_str().unwrap()).await
    };
    let (v, asked) = serve(&LINE, &w.h, ORG, work, |_| Ok(heard())).await;
    assert_eq!(asked[0]["kind"], "stt.transcribe");
    assert_eq!(asked[0]["args"]["language"], "en");
    let link = asked[0]["args"]["url"].as_str().unwrap().to_owned();
    assert!(link.contains("/api/public/speech/media/"), "{link}");
    assert_eq!(v["status"], "completed", "{v}");
    assert_eq!(
        (&v["durationMs"], &v["provider"], &v["heard"]),
        (&json!(4250), &json!("Deepgram"), &json!("en"))
    );
    assert_eq!(v["text"], "Speaker 1: Hello there.\nSpeaker 2: Bye.");
    let id = v["id"].as_str().unwrap().to_owned();

    // Integrations reads the file over the link, nobody else needs a sign-in for it; a wrong link finds nothing.
    let path = &link[link.find("/api/").unwrap()..];
    let (s, kind, body) = w.text_of(path, None).await;
    assert_eq!(
        (s, kind.as_str(), body.as_str()),
        (StatusCode::OK, "audio/mpeg", "ID3 sound")
    );
    let (s, _, _) = w.text_of("/api/public/speech/media/nope", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, kind, _) = w.text_of(&format!("{JOBS}/{id}/media"), Some(&w.dev)).await;
    assert_eq!((s, kind.as_str()), (StatusCode::OK, "audio/mpeg"));

    // Exports.
    let export = |f: &str| format!("{JOBS}/{id}/export/{f}");
    let (_, kind, body) = w.text_of(&export("srt"), Some(&w.dev)).await;
    assert!(kind.starts_with("application/x-subrip"));
    assert!(
        body.starts_with("1\n00:00:00,000 --> 00:00:01,500\nSpeaker 1: Hello there."),
        "{body}"
    );
    let (_, _, body) = w.text_of(&export("vtt"), Some(&w.dev)).await;
    assert!(body.contains("<v Speaker 2>Bye."), "{body}");
    let (_, _, body) = w.text_of(&export("timestamped"), Some(&w.dev)).await;
    assert!(body.starts_with("[00:00:00.000] Speaker 1"), "{body}");
    let (_, _, body) = w.text_of(&export("txt"), Some(&w.dev)).await;
    assert_eq!(body, "Speaker 1: Hello there.\nSpeaker 2: Bye.");
    let res =
        w.h.raw(
            Method::GET,
            &export("json"),
            Body::empty(),
            None,
            Some(&w.dev),
        )
        .await;
    assert_eq!(
        res.headers()["content-disposition"],
        "attachment; filename=\"Standup.json\""
    );
    let (s, _, _) = w.text_of(&export("doc"), Some(&w.dev)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // A person changes the lines; mistakes are named by line.
    let lines = format!("{JOBS}/{id}/lines");
    let wrong = json!({ "lines": [{ "start": 500, "end": 400, "text": " " }, { "start": 100, "end": 900, "text": &"x".repeat(1001) }] });
    let (s, v) =
        w.h.call(Method::PUT, &lines, Some(wrong), Some(&w.dev))
            .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["fields"]["lines.0.text"], "Write what is said");
    assert_eq!(v["fields"]["lines.0.end"], "End after the start");
    assert_eq!(v["fields"]["lines.1.text"], "At most 1000 characters");
    assert_eq!(
        v["fields"]["lines.1.start"],
        "Start after the line before starts"
    );
    let right = json!({ "lines": [{ "start": 0, "end": 1500, "text": " Hello, team. ", "speaker": "Asha" }] });
    let (s, v) =
        w.h.call(Method::PUT, &lines, Some(right), Some(&w.dev))
            .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["edited"], &v["text"]),
        (&json!(true), &json!("Asha: Hello, team."))
    );

    // A finished one is not tried again nor stopped.
    let (s, _) =
        w.h.call(
            Method::POST,
            &format!("{JOBS}/{id}/retry"),
            None,
            Some(&w.dev),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) =
        w.h.call(
            Method::POST,
            &format!("{JOBS}/{id}/cancel"),
            None,
            Some(&w.dev),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);

    // A failure says why; it is tried again; one stopped meanwhile stays stopped.
    let work = async {
        let (_, v) = w
            .send_file(
                "?name=Call.webm&session=live-1&part=2",
                Some("audio/webm;codecs=opus"),
                b"webm",
            )
            .await;
        w.done(v["id"].as_str().unwrap()).await
    };
    let (v, asked) = serve(&LINE, &w.h, ORG, work, |_| {
        Err("No connection makes a transcript.".into())
    })
    .await;
    assert!(asked[0]["args"].get("language").is_none());
    assert_eq!(
        (&v["status"], &v["error"]),
        (
            &json!("failed"),
            &json!("No connection makes a transcript.")
        )
    );
    let failed = v["id"].as_str().unwrap().to_owned();
    let (s, v) =
        w.h.call(
            Method::PUT,
            &format!("{JOBS}/{failed}/lines"),
            Some(json!({ "lines": [] })),
            Some(&w.dev),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let (s, v) =
        w.h.call(
            Method::POST,
            &format!("{JOBS}/{failed}/retry"),
            None,
            Some(&w.dev),
        )
        .await;
    assert_eq!((s, v["attempts"].clone()), (StatusCode::OK, json!(2)));
    let (s, v) =
        w.h.call(
            Method::POST,
            &format!("{JOBS}/{failed}/cancel"),
            None,
            Some(&w.dev),
        )
        .await;
    assert_eq!(
        (s, v["status"].clone()),
        (StatusCode::OK, json!("cancelled"))
    );
    // The answer comes after; the job stays stopped.
    let work = async {
        tokio::time::sleep(Duration::from_millis(800)).await;
        w.job(&failed).await
    };
    let (v, _) = serve(&LINE, &w.h, ORG, work, |_| Ok(heard())).await;
    assert_eq!(
        (&v["status"], &v["lines"]),
        (&json!("cancelled"), &json!([]))
    );

    // The list, by status and by live session with its words.
    let (_, v) = w.h.call(Method::GET, JOBS, None, Some(&w.dev)).await;
    assert_eq!(v["jobs"].as_array().unwrap().len(), 2);
    assert_eq!(v["counts"], json!({ "completed": 1, "cancelled": 1 }));
    let (_, v) =
        w.h.call(
            Method::GET,
            &format!("{JOBS}?status=completed"),
            None,
            Some(&w.dev),
        )
        .await;
    assert_eq!(v["jobs"][0]["lines"], 1);
    let (_, v) =
        w.h.call(
            Method::GET,
            &format!("{JOBS}?session=live-1"),
            None,
            Some(&w.dev),
        )
        .await;
    assert_eq!(
        (&v["jobs"][0]["part"], &v["jobs"][0]["text"]),
        (&json!(2), &json!(""))
    );

    // What is not a recording, or too much, or the wrong session, is refused.
    for (query, mime, bytes, why) in [
        (
            "",
            Some("text/plain"),
            &b"x"[..],
            "Send a sound or video file.",
        ),
        ("", None, &b"x"[..], "Send a sound or video file."),
        ("", Some("audio/mpeg"), &b""[..], "The file is empty."),
        ("?session=bad%20one", Some("audio/mpeg"), &b"x"[..], ""),
        ("?language=english", Some("audio/mpeg"), &b"x"[..], ""),
    ] {
        let (s, v) = w.send_file(query, mime, bytes).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{query}: {v}");
        if !why.is_empty() {
            assert_eq!(v["error"], why);
        }
    }
    let big: &'static [u8] =
        Box::leak(vec![0u8; portal_engine::blobs::MAX_BYTES + 1].into_boxed_slice());
    let (s, v) = w.send_file("", Some("audio/mpeg"), big).await;
    assert!(
        s == StatusCode::UNPROCESSABLE_ENTITY || s == StatusCode::PAYLOAD_TOO_LARGE,
        "{s} {v}"
    );

    // A job still running after a quarter of an hour counts as failed.
    let rows =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>(crate::speech::JOBS);
    let stale = mongodb::bson::doc! { "$set": { "status": "transcribing", "startedAt": 1_i64 } };
    rows.update_one(mongodb::bson::doc! { "_id": &failed }, stale)
        .await
        .unwrap();
    let v = w.job(&failed).await;
    assert_eq!(
        (&v["status"], &v["error"]),
        (&json!("failed"), &json!("It took too long. Try again."))
    );

    // AI apps do the same; a retry through a tool answers when it is done.
    let mut mcp = w.h.mcp().await;
    let v = mcp
        .call("list_transcriptions", json!({ "org": ORG }))
        .await
        .unwrap();
    assert_eq!(v["jobs"].as_array().unwrap().len(), 2);
    let v = mcp
        .call("get_transcription", json!({ "org": ORG, "id": id }))
        .await
        .unwrap();
    assert_eq!(v["lines"][0]["speaker"], "Asha");
    let v = mcp
        .call(
            "export_transcription",
            json!({ "org": ORG, "id": id, "format": "vtt" }),
        )
        .await
        .unwrap();
    assert_eq!(v["file"], "Standup.vtt");
    let tool = mcp.call(
        "retry_transcription",
        json!({ "org": ORG, "id": failed, "reason": "Again.", "confirm": true }),
    );
    let (v, _) = serve(&LINE, &w.h, ORG, tool, |_| Ok(heard())).await;
    assert_eq!(v.unwrap()["status"], "completed");
    let edit = json!({ "org": ORG, "id": failed, "lines": [{ "start": 0, "end": 10, "text": "Yes" }], "reason": "Fix.", "confirm": true });
    assert_eq!(
        mcp.call("edit_transcription", edit).await.unwrap()["text"],
        "Yes"
    );
    let gone = json!({ "org": ORG, "id": failed, "reason": "Old.", "confirm": true });
    mcp.call("delete_transcription", gone.clone())
        .await
        .unwrap();
    assert!(mcp.call("delete_transcription", gone).await.is_err());
    let stop = json!({ "org": ORG, "id": id, "reason": "Stop." });
    assert!(mcp.call("cancel_transcription", stop).await.is_err());
    // Another organization sees none of it.
    let (s, _) =
        w.h.call(
            Method::GET,
            &format!("/api/o/other/speech/jobs/{id}"),
            None,
            Some(&w.dev),
        )
        .await;
    assert_ne!(s, StatusCode::OK);
    w.h.drop().await;
}

#[tokio::test]
async fn a_conversation_is_reviewed_and_a_manager_corrects_the_score() {
    let w = world_with(Tech::default(), true).await;
    let sent = w.send_file("?name=Call", Some("audio/mpeg"), b"sound");
    let ((s, j), _) = serve(&LINE, &w.h, ORG, sent, |_| Ok(heard())).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_str().unwrap().to_owned();
    let (done, _) = serve(&LINE, &w.h, ORG, w.done(&id), |_| Ok(heard())).await;
    assert_eq!(done["status"], "completed", "{done}");
    let path = format!("{JOBS}/{id}/review");
    let ask = async |method: Method, body: Option<Value>, who: &str| {
        w.h.call(method, &path, body, Some(who)).await
    };
    let (s, v) = ask(Method::GET, None, &w.dev).await;
    assert_eq!((s, &v["review"]), (StatusCode::OK, &Value::Null), "{v}");
    assert_eq!(v["canManage"], false);
    assert_eq!(v["figures"]["speakers"].as_array().unwrap().len(), 2);
    let fix = |score: Value, why: &str| {
        Some(json!({ "criterion": "closing", "score": score, "why": why }))
    };
    let (s, _) = ask(Method::PUT, fix(json!(80), "It ended well"), &w.owner).await;
    assert_eq!(s, StatusCode::CONFLICT);

    let answer = json!({
        "summary": "A greeting.", "commitments": ["", "Call back"], "objections": [], "next_steps": ["Write"],
        "scores": [{ "criterion": "closing", "score": 40, "why": "Short", "quote": "Bye." }],
    })
    .to_string();
    let ((s, v), _) = tokio::join!(
        ask(Method::POST, None, &w.dev),
        w.h.ai_reply(ORG, Ok(&answer), 60)
    );
    assert_eq!(s, StatusCode::OK, "{v}");
    let r = &v["review"];
    assert_eq!(
        (&r["overall"], &r["commitments"], &r["outdated"]),
        (&json!(40.0), &json!(["Call back"]), &json!(false))
    );
    assert_eq!(r["scores"][0]["quote"], "Bye.");
    assert!(r.get("org").is_none());

    let (s, _) = ask(Method::PUT, fix(json!(80), "It ended well"), &w.dev).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    for (body, field) in [
        (fix(json!(101), "x"), "score"),
        (fix(json!(80), " "), "why"),
        (
            Some(json!({ "criterion": "charm", "score": 1 })),
            "criterion",
        ),
    ] {
        let (_, v) = ask(Method::PUT, body, &w.owner).await;
        assert!(v["fields"][field].is_string(), "{field}: {v}");
    }
    let (_, v) = ask(Method::PUT, fix(json!(80), "It ended well"), &w.owner).await;
    let s = &v["review"]["scores"][0];
    assert_eq!(
        (&v["review"]["overall"], &s["ai"], &s["corrected"]["by"]),
        (&json!(80.0), &json!(40), &json!("olga@acme.com"))
    );
    let (_, v) = ask(Method::PUT, fix(Value::Null, ""), &w.owner).await;
    assert_eq!(v["review"]["overall"], 40.0);

    // Lines that change make the review an old one; an empty transcript has none; it goes with its recording.
    let one = format!("{JOBS}/{id}");
    let lines = json!({ "lines": [{ "start": 0, "end": 10, "text": "Yes" }] });
    let edit = format!("{one}/lines");
    w.h.call(Method::PUT, &edit, Some(lines), Some(&w.dev))
        .await;
    let mut mcp = w.h.mcp().await;
    let args = json!({ "org": ORG, "id": id });
    let v = mcp.call("get_conversation_review", args).await.unwrap();
    assert_eq!(v["review"]["outdated"], true);
    let again = json!({ "org": ORG, "id": id, "reason": "The lines changed.", "confirm": true });
    let (v, _) = tokio::join!(
        mcp.call("review_conversation", again),
        w.h.ai_reply(ORG, Ok(&answer), 60)
    );
    let v = v.unwrap();
    assert_eq!(
        (&v["review"]["outdated"], &v["review"]["scores"][0]["quote"]),
        (&json!(false), &json!(""))
    );
    let edit_to = json!({ "lines": [] });
    w.h.call(Method::PUT, &edit, Some(edit_to), Some(&w.dev))
        .await;
    let (s, _) = ask(Method::POST, None, &w.dev).await;
    assert_eq!(s, StatusCode::CONFLICT);
    w.h.call(Method::DELETE, &one, None, Some(&w.dev)).await;
    let kept =
        w.h.records
            .db
            .collection::<mongodb::bson::Document>(crate::speech_review::REVIEWS);
    assert_eq!(
        kept.count_documents(mongodb::bson::doc! {}).await.unwrap(),
        0
    );
    let (s, _) = ask(Method::GET, None, &w.dev).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}
