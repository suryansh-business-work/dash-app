//! Captions of videos, end to end: written through Integrations (answered here by `asks::serve`), changed by a person,
//! read by visitors and put on the site's players.

use crate::captions::LINE;
use crate::tests::{ORG, world_with};
use axum::http::{Method, StatusCode};
use portal_engine::asks::serve;
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const REFUSED: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const MISSING: StatusCode = StatusCode::NOT_FOUND;

fn heard() -> Value {
    json!({
        "text": "Welcome to the shop. We open at nine.", "provider": "OpenAI", "language": "en",
        "segments": [
            { "start": 0, "end": 1800, "text": "Welcome to the shop." },
            { "start": 2000, "end": 3500, "text": "We open at nine." }
        ],
    })
}

#[tokio::test]
async fn captions_are_written_changed_and_shown_on_the_players() {
    let w = world_with(true).await;
    let site = w
        .seed(
            "sites",
            json!({ "name": "Main", "key": "main", "domains": ["www.acme.com"] }),
        )
        .await;
    let home = w
        .seed(
            "pages",
            json!({ "title": "Home", "site": site, "path": "/", "kind": "page" }),
        )
        .await;
    let film = w
        .seed(
            "videos",
            json!({ "title": "Tour", "kind": "video", "url": "https://cdn.acme.com/tour.mp4", "status": "published" }),
        )
        .await;
    let tube = w
        .seed(
            "videos",
            json!({ "title": "Tube", "kind": "video", "url": "https://youtu.be/dQw4w9WgXcQ", "status": "published" }),
        )
        .await;
    let at = |id: &str| format!("/videos/{id}/captions");
    let film_at = at(&film);

    // Nothing yet; the languages to choose from come along.
    let (s, v) = w.call(&w.member, Method::GET, &at(&film), None).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(
        (v["video"]["file"].clone(), v["captions"].clone()),
        (json!(true), json!([]))
    );
    assert_eq!(
        v["languages"][1],
        json!({ "value": "hi", "label": "Hindi" })
    );

    // Integrations writes them down from the file.
    let work = w.call(
        &w.member,
        Method::POST,
        &film_at,
        Some(json!({ "language": "EN" })),
    );
    let ((s, v), asked) = serve(&LINE, &w.h, ORG, work, |_| Ok(heard())).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(asked[0]["kind"], "stt.transcribe");
    assert_eq!(
        asked[0]["args"],
        json!({ "url": "https://cdn.acme.com/tour.mp4", "language": "en" })
    );
    assert_eq!(
        (&v["status"], &v["source"], &v["label"]),
        (&json!("ready"), &json!("auto"), &json!("English"))
    );
    assert_eq!(
        v["cues"][1],
        json!({ "start": 2000, "end": 3500, "text": "We open at nine." })
    );
    assert_eq!(v["provider"], "OpenAI");

    // What Integrations says goes on the captions; nothing heard is said too.
    let work = w.call(
        &w.member,
        Method::POST,
        &film_at,
        Some(json!({ "language": "hi" })),
    );
    let ((s, v), _) = serve(&LINE, &w.h, ORG, work, |_| {
        Err("No connection makes a transcript: add OpenAI (or ElevenLabs) in Integrations.".into())
    })
    .await;
    assert_eq!((s, v["status"].clone()), (OK, json!("failed")), "{v}");
    assert!(v["error"].as_str().unwrap().contains("add OpenAI"), "{v}");
    let work = w.call(
        &w.member,
        Method::POST,
        &film_at,
        Some(json!({ "language": "hi" })),
    );
    let ((_, v), _) = serve(&LINE, &w.h, ORG, work, |_| Ok(json!({ "segments": [] }))).await;
    assert_eq!(
        v["error"],
        "Nobody speaks in this video, or it could not be heard."
    );

    // YouTube makes its own; a language must be one; a video must be there.
    let (s, v) = w
        .call(
            &w.member,
            Method::POST,
            &at(&tube),
            Some(json!({ "language": "en" })),
        )
        .await;
    assert_eq!(s, REFUSED);
    assert!(
        v["error"].as_str().unwrap_or_default().contains("YouTube"),
        "{v}"
    );
    let (s, v) = w
        .call(
            &w.member,
            Method::POST,
            &at(&film),
            Some(json!({ "language": "English" })),
        )
        .await;
    assert_eq!(
        (s, v["fields"]["language"].clone()),
        (REFUSED, json!("Choose a language"))
    );
    let (s, _) = w.call(&w.member, Method::GET, &at("nope"), None).await;
    assert_eq!(s, MISSING);

    // A person changes the lines; mistakes are named by line.
    let line = format!("{}/en", at(&film));
    let wrong = json!({ "cues": [{ "start": 0, "end": 900, "text": "Hi" }, { "start": 500, "end": 400, "text": " " }] });
    let (s, v) = w.call(&w.member, Method::PUT, &line, Some(wrong)).await;
    assert_eq!(s, REFUSED);
    assert_eq!(
        v["fields"]["cues.1.start"],
        "Start after the line before ends"
    );
    assert_eq!(v["fields"]["cues.1.text"], "Write what is said");
    let right = json!({ "cues": [{ "start": 0, "end": 1500, "text": " Welcome in! " }, { "start": 1500, "end": 3000, "text": "We open at 9." }] });
    let (s, v) = w.call(&w.member, Method::PUT, &line, Some(right)).await;
    assert_eq!(s, OK, "{v}");
    assert_eq!(
        (&v["source"], &v["cues"][0]["text"]),
        (&json!("edited"), &json!("Welcome in!"))
    );
    let tube_line = format!("{}/en", at(&tube));
    let (s, _) = w
        .call(
            &w.member,
            Method::PUT,
            &tube_line,
            Some(json!({ "cues": [] })),
        )
        .await;
    assert_eq!(s, REFUSED);
    let (_, v) = w.call(&w.member, Method::GET, &at(&film), None).await;
    let langs: Vec<&str> = v["captions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["language"].as_str().unwrap())
        .collect();
    assert_eq!(langs, ["en", "hi"]);

    // Visitors read the ready ones of a published video, as WebVTT or JSON.
    let public = |file: &str| format!("/api/public/o/{ORG}/videos/{film}/captions/{file}");
    let res =
        w.h.raw(
            Method::GET,
            &public("en.vtt"),
            axum::body::Body::empty(),
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), OK);
    assert_eq!(res.headers()["content-type"], "text/vtt; charset=utf-8");
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert!(
        text.starts_with("WEBVTT\n\n1\n00:00:00.000 --> 00:00:01.500\nWelcome in!"),
        "{text}"
    );
    let (s, v) = w.h.call(Method::GET, &public("en.json"), None, None).await;
    assert_eq!(
        (s, v["cues"][1]["text"].clone()),
        (OK, json!("We open at 9."))
    );
    for file in ["hi.vtt", "en.srt", "en", "english.vtt"] {
        let (s, _) = w.h.call(Method::GET, &public(file), None, None).await;
        assert_eq!(s, MISSING, "{file}");
    }

    // The site's video list puts them on the player, with the script that shows them.
    let block = crate::live::tag("videos", &json!({}));
    w.publish("pages", &home, &block).await;
    let (s, page) = w.public(Method::GET, "/sites/main/page?path=/", None).await;
    assert_eq!(s, OK, "{page}");
    let html = page["html"].as_str().unwrap();
    assert_eq!(html.matches("data-cms-captions=").count(), 1, "{html}");
    assert!(html.contains("captions/en.json"), "{html}");
    assert!(page["js"].as_str().unwrap().contains("addTextTrack"));
    let (_, list) = w.public(Method::GET, "/videos", None).await;
    let tour = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["title"] == "Tour")
        .unwrap()
        .clone();
    assert_eq!(tour["captions"][0]["label"], "English");
    assert!(
        tour["captions"][0]["vtt"]
            .as_str()
            .unwrap()
            .ends_with("/captions/en.vtt")
    );

    // AI apps do the same.
    let mut mcp = w.h.mcp().await;
    let v = mcp
        .call("list_video_captions", json!({ "org": ORG, "video": film }))
        .await
        .unwrap();
    assert_eq!(v["captions"].as_array().unwrap().len(), 2);
    let tool = mcp.call(
        "make_video_captions",
        json!({ "org": ORG, "video": film, "language": "hi", "reason": "Hindi too.", "confirm": true }),
    );
    let (v, _) = serve(&LINE, &w.h, ORG, tool, |_| Ok(heard())).await;
    assert_eq!(v.unwrap()["status"], "ready");
    let cues = json!([{ "start": 0, "end": 1000, "text": "Namaste" }]);
    let v = mcp
        .call(
            "save_video_captions",
            json!({ "org": ORG, "video": film, "language": "hi", "cues": cues, "reason": "Fix.", "confirm": true }),
        )
        .await
        .unwrap();
    assert_eq!(v["cues"][0]["text"], "Namaste");
    let gone = json!({ "org": ORG, "video": film, "language": "hi", "reason": "Not needed.", "confirm": true });
    mcp.call("delete_video_captions", gone.clone())
        .await
        .unwrap();
    assert!(mcp.call("delete_video_captions", gone).await.is_err());
    let (s, _) = w
        .call(
            &w.member,
            Method::DELETE,
            &format!("{}/hi", at(&film)),
            None,
        )
        .await;
    assert_eq!(s, MISSING);

    // Captions being made are not made twice, nor changed meanwhile; a stopped server leaves them failed.
    let db = &w.h.records.db;
    let rows = db.collection::<mongodb::bson::Document>(crate::captions::CAPTIONS);
    let busy = mongodb::bson::doc! { "$set": { "status": "pending", "at": mongodb::bson::DateTime::now().timestamp_millis() } };
    let id = format!("{ORG}|{film}|en");
    rows.update_one(mongodb::bson::doc! { "_id": &id }, busy)
        .await
        .unwrap();
    let (s, _) = w
        .call(
            &w.member,
            Method::POST,
            &at(&film),
            Some(json!({ "language": "en" })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = w
        .call(&w.member, Method::PUT, &line, Some(json!({ "cues": [] })))
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let old = mongodb::bson::doc! { "$set": { "at": 1_i64 } };
    rows.update_one(mongodb::bson::doc! { "_id": &id }, old)
        .await
        .unwrap();
    let (_, v) = w.call(&w.member, Method::GET, &at(&film), None).await;
    assert_eq!(v["captions"][0]["status"], "failed");
    assert_eq!(
        v["captions"][0]["error"],
        "It took too long. Make the captions again."
    );
    // Visitors see only ready captions.
    let (s, _) = w.h.call(Method::GET, &public("en.json"), None, None).await;
    assert_eq!(s, MISSING);
    w.h.drop().await;
}
