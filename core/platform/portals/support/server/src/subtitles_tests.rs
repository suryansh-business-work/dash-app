//! Subtitles of learnings, end to end against MongoDB, with AI and the speech service answered by hand.

use crate::tests::{ORG, World, world_with};
use axum::http::{Method, StatusCode, header};
use portal_engine::testing::{member_event, org_event, sso};
use serde_json::{Value, json};

const VTT: &str = "WEBVTT\n\n00:01.000 --> 00:02.000\n<b>Open</b> the app\n\n00:02.000 --> 00:04.000\nPress Save\n";

impl World {
    async fn learning(&self, title: &str) -> String {
        let topic = self
            .seed(
                "learning-topics",
                json!({ "label": title, "key": "basics", "active": true }),
            )
            .await;
        self.seed(
            "learnings",
            json!({ "title": title, "topic": topic, "language": "en", "videoUrl": "https://cdn.example.com/a.mp4", "durationSec": 30, "status": "draft" }),
        )
        .await
    }
    async fn put(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(&self.agent, Method::PUT, path, Some(body)).await
    }
}

#[tokio::test]
async fn a_learning_has_one_track_per_language() {
    let w = world_with(false).await;
    let id = w.learning("Start").await;
    let at = format!("/learnings/{id}/subtitles");
    let (s, v) = w.get(&at).await;
    assert_eq!((s, &v["items"]), (StatusCode::OK, &json!([])), "{v}");

    let (s, v) = w.put(&format!("{at}/en"), json!({ "file": VTT })).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let en = v["items"][0].clone();
    assert_eq!(
        en["cues"][0],
        json!({ "start": 1000, "end": 2000, "text": "Open the app" })
    );
    assert_eq!(
        (&en["madeBy"], &en["checked"], &en["videoChanged"]),
        (&json!("person"), &json!(true), &json!(false))
    );

    let edit =
        json!({ "cues": [{ "start": 0, "end": 900, "text": "Hi" }], "version": en["version"] });
    let (s, v) = w.put(&format!("{at}/en"), edit.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["items"].as_array().unwrap().len(), 1);
    assert_eq!(v["items"][0]["cues"][0]["text"], "Hi");
    // The same version again is somebody who did not see the change.
    assert_eq!(
        w.put(&format!("{at}/en"), edit).await.0,
        StatusCode::CONFLICT
    );

    for (path, body, field) in [
        ("en", json!({ "file": "hello" }), "file"),
        ("en", json!({ "cues": [] }), "cues"),
        ("English", json!({ "file": VTT }), "language"),
    ] {
        let (s, v) = w.put(&format!("{at}/{path}"), body).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["fields"][field].is_string(), "{v}");
    }

    // Two people add the same language at once: one track.
    let path = format!("{at}/fr");
    let (a, b) = tokio::join!(
        w.put(&path, json!({ "file": VTT })),
        w.put(&path, json!({ "file": VTT }))
    );
    assert!(
        a.0 == StatusCode::OK || b.0 == StatusCode::OK,
        "{a:?} {b:?}"
    );
    let (_, v) = w.get(&at).await;
    assert_eq!(v["items"].as_array().unwrap().len(), 2, "{v}");

    // What the player loads.
    let full = format!("/api/o/{ORG}/support{at}/fr/file");
    let (s, v) = w
        .call(&w.agent, Method::GET, &format!("{at}/de/file"), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    let answer =
        w.h.raw(
            Method::GET,
            &full,
            axum::body::Body::empty(),
            None,
            Some(&w.agent),
        )
        .await;
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(
        answer.headers()[header::CONTENT_TYPE],
        "text/vtt; charset=utf-8"
    );

    // Another video: the old times are marked.
    let records = &w.h.records;
    let learning = records.get(ORG, "learnings", &id).await.unwrap().unwrap();
    let body = json!({ "title": "Start", "topic": learning.values["topic"], "videoUrl": "https://cdn.example.com/b.mp4",
        "durationSec": 30, "version": learning.version });
    let (s, v) = w.put(&format!("/learnings/{id}"), body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(w.get(&at).await.1["items"][0]["videoChanged"], true);

    let (s, v) = w
        .call(&w.agent, Method::DELETE, &format!("{at}/fr"), None)
        .await;
    assert_eq!(
        (s, v["items"].as_array().unwrap().len()),
        (StatusCode::OK, 1)
    );
    assert_eq!(
        w.call(&w.agent, Method::DELETE, &format!("{at}/fr"), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // The learning goes, and its subtitles with it.
    assert_eq!(
        w.call(&w.agent, Method::DELETE, &format!("/learnings/{id}"), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert!(w.all("learning-subtitles").await.is_empty());
    w.h.drop().await;
}

#[tokio::test]
async fn subtitles_stay_in_their_organization() {
    let w = world_with(false).await;
    let id = w.learning("Start").await;
    let at = format!("/learnings/{id}/subtitles");
    w.put(&format!("{at}/en"), json!({ "file": VTT })).await;
    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "stranger@other.com",
        "owner",
        &["support"],
        1,
    ))
    .await;
    for (method, rest, body) in [
        (Method::GET, "", None),
        (Method::PUT, "/en", Some(json!({ "file": VTT }))),
        (Method::DELETE, "/en", None),
        (Method::GET, "/en/file", None),
        (Method::POST, "/en/translate", Some(json!({ "to": "fr" }))),
        (Method::POST, "/listen", None),
    ] {
        w.closed_to_others(method.clone(), &format!("{at}{rest}"), body.clone())
            .await;
        // Asked through their own organization, the learning does not exist.
        let path = format!("/api/o/other/support{at}{rest}");
        let (s, v) =
            w.h.call(method, &path, body, Some(&sso("stranger@other.com", false)))
                .await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path} {v}");
    }
    assert_eq!(w.all("learning-subtitles").await.len(), 1);
    w.h.drop().await;
}

#[tokio::test]
async fn machines_write_first_and_people_have_the_last_word() {
    let w = world_with(true).await;
    let id = w.learning("Start").await;
    let at = format!("/learnings/{id}/subtitles");
    w.h.connect_lookups(ORG, &["transcript"]);
    assert_eq!(w.get(&at).await.1["canListen"], true);

    let listen = format!("{at}/listen");
    let heard = json!({ "text": "Open the app. Press Save.", "language": "en", "seconds": 10.0 });
    let ((s, v), asked) =
        tokio::join!(w.post(&listen, json!({})), w.h.lookup_reply(ORG, Ok(heard)));
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (&asked["kind"], &asked["query"]),
        (
            &json!("transcript"),
            &json!("https://cdn.example.com/a.mp4")
        )
    );
    let en = &v["items"][0];
    assert_eq!(
        (&en["madeBy"], &en["checked"]),
        (&json!("speech"), &json!(false))
    );
    assert_eq!(en["cues"][1]["end"], 10_000);

    let to = format!("{at}/en/translate");
    let lines = json!({ "lines": ["Ouvrez l'application.", "Appuyez sur <b>Enregistrer</b>."] })
        .to_string();
    let ((s, v), _) = tokio::join!(
        w.post(&to, json!({ "to": "fr" })),
        w.h.ai_reply(ORG, Ok(&lines), 10)
    );
    assert_eq!(s, StatusCode::OK, "{v}");
    let fr = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["language"] == "fr")
        .unwrap()
        .clone();
    assert_eq!(fr["madeBy"], "translation");
    assert_eq!(fr["cues"][1]["text"], "Appuyez sur Enregistrer.");
    assert_eq!(fr["cues"][1]["start"], v["items"][0]["cues"][1]["start"]);

    let short = json!({ "lines": ["Un"] }).to_string();
    let ((s, v), _) = tokio::join!(
        w.post(&to, json!({ "to": "de" })),
        w.h.ai_reply(ORG, Ok(&short), 10)
    );
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert_eq!(
        w.post(&to, json!({ "to": "en" })).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // Checked by a person: no machine writes over it.
    let body = json!({ "cues": fr["cues"], "version": fr["version"] });
    assert_eq!(w.put(&format!("{at}/fr"), body).await.0, StatusCode::OK);
    let (s, v) = w.post(&to, json!({ "to": "fr" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let ((s, v), _) = tokio::join!(
        w.post(&listen, json!({})),
        w.h.lookup_reply(ORG, Err((400, "No sound")))
    );
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["error"].as_str().unwrap().contains("No sound"), "{v}");

    let mut mcp = w.h.mcp_as(ORG, "owner@acme.com", true).await;
    let save =
        json!({ "learning": id, "language": "es", "file": VTT, "reason": "Spanish viewers" });
    let v = mcp.call("support_save_subtitles", save).await.unwrap();
    assert_eq!(v["items"].as_array().unwrap().len(), 3);
    let gone = json!({ "learning": id, "language": "es", "reason": "Not needed", "confirm": true });
    mcp.call("support_delete_subtitles", gone).await.unwrap();
    let v = mcp
        .call("support_list_subtitles", json!({ "learning": id }))
        .await
        .unwrap();
    assert_eq!(v["items"].as_array().unwrap().len(), 2);
    w.h.drop().await;
}
