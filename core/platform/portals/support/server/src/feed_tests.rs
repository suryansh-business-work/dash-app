//! The learning videos of the public help page, end to end against MongoDB: what visitors see, what they do with a
//! video, and that every count lands where the staff look.

use crate::probe::tests::mp4;
use crate::tests::{ORG, World, world_with};
use axum::body::Body;
use axum::http::{Method, StatusCode, header};
use serde_json::{Value, json};

const ME: &str = "visitor-key-aaaaaaaaaa";
const YOU: &str = "visitor-key-bbbbbbbbbb";

impl World {
    async fn feed(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.public(method, &format!("/learnings{path}"), body)
            .await
    }

    async fn video_of_help(&self, title: &str, extra: Value) -> String {
        let topic = match self.all("learning-topics").await.first() {
            Some(t) => t["id"].as_str().unwrap().to_owned(),
            None => {
                self.seed(
                    "learning-topics",
                    json!({ "label": "Basics", "key": "basics", "active": true }),
                )
                .await
            }
        };
        let mut v = json!({ "title": title, "description": "How to start", "topic": topic, "language": "en", "videoUrl": "https://cdn.example.com/a.mp4", "durationSec": 30, "status": "published" });
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        self.seed("learnings", v).await
    }

    async fn counted(&self, id: &str, metric: &str) -> Value {
        let found = self
            .all("learnings")
            .await
            .into_iter()
            .find(|l| l["id"] == id)
            .unwrap();
        found["values"][metric].clone()
    }
}

async fn open_world() -> World {
    let w = world_with(false).await;
    w.settings(json!({ "publicHelp": true, "helpExtras": ["learnings"] }))
        .await;
    w
}

#[tokio::test]
async fn the_feed_shows_published_videos_to_anyone() {
    let w = open_world().await;
    let a = w
        .video_of_help("Start here", json!({ "sortOrder": 1, "language": "hi" }))
        .await;
    let b = w
        .video_of_help(
            "Pay a bill",
            json!({ "sortOrder": 0, "description": "Cards and UPI" }),
        )
        .await;
    w.video_of_help("Draft", json!({ "status": "draft" })).await;
    let (s, v) = w.feed(Method::GET, "", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let ids: Vec<&Value> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| &i["id"])
        .collect();
    assert_eq!(ids, [&json!(b), &json!(a)]);
    assert_eq!(
        (&v["total"], &v["hasMore"], &v["topics"][0]["label"]),
        (&json!(2), &json!(false), &json!("Basics"))
    );
    assert_eq!(v["items"][0]["topicLabel"], "Basics");
    assert_eq!(v["items"][0]["liked"], false);
    assert_eq!(
        v["rules"],
        json!({ "comments": true, "share": true, "save": true, "rating": true })
    );

    // Search, language, topic, and pages.
    let at = |q: &str| format!("?{q}");
    let (_, v) = w.feed(Method::GET, &at("q=upi"), None).await;
    assert_eq!(v["total"], 1);
    let (_, v) = w.feed(Method::GET, &at("language=hi"), None).await;
    assert_eq!(v["items"][0]["id"], json!(a));
    let (_, v) = w.feed(Method::GET, &at("topic=nothing"), None).await;
    assert_eq!(v["total"], 0);
    let (_, v) = w.feed(Method::GET, &at("pageSize=1&page=2"), None).await;
    assert_eq!(
        (v["items"][0]["id"].clone(), v["hasMore"].clone()),
        (json!(a), json!(false))
    );
    let (_, v) = w
        .feed(Method::GET, &at(&format!("pageSize=1&focus={a}")), None)
        .await;
    assert_eq!(
        (v["items"][0]["id"].clone(), v["hasMore"].clone()),
        (json!(a), json!(true))
    );
    // A key that is not one.
    let (s, _) = w.feed(Method::GET, "?visitor=short", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_page_is_closed_until_settings_open_it() {
    let w = world_with(false).await;
    w.video_of_help("Start", json!({})).await;
    assert_eq!(w.feed(Method::GET, "", None).await.0, StatusCode::NOT_FOUND);
    w.settings(json!({ "publicHelp": true, "helpExtras": ["chat"] }))
        .await;
    assert_eq!(w.feed(Method::GET, "", None).await.0, StatusCode::NOT_FOUND);
    w.settings(json!({ "helpExtras": ["learnings", "bogus"] }))
        .await;
    assert_eq!(w.feed(Method::GET, "", None).await.0, StatusCode::OK);
    let (_, info) = w.public(Method::GET, "", None).await;
    assert_eq!(info["extras"], json!(["learnings"]));
}

#[tokio::test]
async fn likes_and_saves_switch_and_count_for_the_staff() {
    let w = open_world().await;
    let id = w.video_of_help("Start", json!({})).await;
    let like = async |who: &str| {
        w.feed(
            Method::POST,
            &format!("/{id}/like"),
            Some(json!({ "visitor": who })),
        )
        .await
    };
    let (s, v) = like(ME).await;
    assert_eq!(
        (s, &v["on"], &v["count"]),
        (StatusCode::OK, &json!(true), &json!(1)),
        "{v}"
    );
    let (_, v) = like(YOU).await;
    assert_eq!(v["count"], 2);
    // Mine shows as liked to me and not to you; the staff see the activity under a made-up address.
    let (_, mine) = w.feed(Method::GET, &format!("?visitor={ME}"), None).await;
    assert_eq!(mine["items"][0]["liked"], true);
    let (_, none) = w
        .feed(Method::GET, "?visitor=visitor-key-cccccccccc", None)
        .await;
    assert_eq!(none["items"][0]["liked"], false);
    let rows = w.all("learning-activity").await;
    assert_eq!(rows.len(), 2);
    assert!(
        rows[0]["values"]["viewer"]
            .as_str()
            .unwrap()
            .ends_with("@viewers.invalid")
    );
    let (_, v) = like(ME).await;
    assert_eq!((&v["on"], &v["count"]), (&json!(false), &json!(1)));
    assert_eq!(w.all("learning-activity").await.len(), 1);
    assert_eq!(w.counted(&id, "likes").await, 1);

    // Saving is for the saver; the saved list holds only theirs.
    let save = async |who: &str| {
        w.feed(
            Method::POST,
            &format!("/{id}/save"),
            Some(json!({ "visitor": who })),
        )
        .await
    };
    assert_eq!(save(ME).await.1["on"], true);
    let other = w.video_of_help("Other", json!({})).await;
    let (_, saved) = w
        .feed(Method::GET, &format!("?visitor={ME}&saved=1"), None)
        .await;
    assert_eq!(
        (
            saved["total"].clone(),
            saved["items"][0]["id"].clone(),
            saved["items"][0]["saved"].clone()
        ),
        (json!(1), json!(id), json!(true))
    );
    let _ = other;
    // No key, an unknown action, a closed one.
    assert_eq!(
        w.feed(Method::POST, &format!("/{id}/like"), Some(json!({})))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        w.feed(
            Method::POST,
            &format!("/{id}/dance"),
            Some(json!({ "visitor": ME }))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    w.settings(json!({ "learningSave": false })).await;
    assert_eq!(save(ME).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    let draft = w
        .video_of_help("Hidden", json!({ "status": "draft" }))
        .await;
    assert_eq!(
        w.feed(
            Method::POST,
            &format!("/{draft}/like"),
            Some(json!({ "visitor": ME }))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn ratings_plays_shares_and_links_are_counted_once() {
    let w = open_world().await;
    let id = w.video_of_help("Start", json!({})).await;
    let rate = async |h: Value| {
        w.feed(
            Method::POST,
            &format!("/{id}/rate"),
            Some(json!({ "visitor": ME, "helpful": h })),
        )
        .await
    };
    let (_, v) = rate(json!(true)).await;
    assert_eq!((&v["helpful"], &v["notHelpful"]), (&json!(1), &json!(0)));
    let (_, v) = rate(json!(false)).await;
    assert_eq!((&v["helpful"], &v["notHelpful"]), (&json!(0), &json!(1)));
    let (_, mine) = w.feed(Method::GET, &format!("?visitor={ME}"), None).await;
    assert_eq!(mine["items"][0]["rating"], false);
    let (_, v) = rate(Value::Null).await;
    assert_eq!((&v["rating"], &v["notHelpful"]), (&Value::Null, &json!(0)));
    assert_eq!(w.all("learning-activity").await.len(), 0);

    // A play a day, one view ever; finishing marks the view.
    let play = async |done: bool| {
        w.feed(
            Method::POST,
            &format!("/{id}/play"),
            Some(json!({ "visitor": ME, "completed": done })),
        )
        .await
    };
    assert_eq!(play(false).await.0, StatusCode::NO_CONTENT);
    assert_eq!(play(false).await.0, StatusCode::NO_CONTENT);
    assert_eq!(
        (w.counted(&id, "plays").await, w.counted(&id, "views").await),
        (json!(1), json!(1))
    );
    assert_eq!(play(true).await.0, StatusCode::NO_CONTENT);
    assert_eq!(play(true).await.0, StatusCode::NO_CONTENT);
    let views: Vec<Value> = w
        .all("learning-activity")
        .await
        .into_iter()
        .filter(|a| a["values"]["kind"] == "view")
        .collect();
    assert_eq!(
        (views.len(), &views[0]["values"]["completed"]),
        (1, &json!(true))
    );

    // Sharing hands back the page's own link, once a day for the count.
    let (s, v) = w
        .feed(
            Method::POST,
            &format!("/{id}/share"),
            Some(json!({ "visitor": ME })),
        )
        .await;
    assert_eq!(
        (s, v["path"].as_str().unwrap().contains(&id)),
        (StatusCode::OK, true)
    );
    w.feed(
        Method::POST,
        &format!("/{id}/share"),
        Some(json!({ "visitor": ME })),
    )
    .await;
    assert_eq!(w.counted(&id, "shares").await, 1);
    // Opening the page from that link counts as a click, once for the visitor.
    for _ in 0..2 {
        w.feed(
            Method::GET,
            &format!("?visitor={YOU}&focus={id}&ref=share"),
            None,
        )
        .await;
    }
    assert_eq!(w.counted(&id, "linkClicks").await, 1);
    w.settings(json!({ "learningShare": false, "learningRating": false }))
        .await;
    assert_eq!(
        w.feed(
            Method::POST,
            &format!("/{id}/share"),
            Some(json!({ "visitor": ME }))
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(rate(json!(true)).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    // The insights count it all, and link clicks are among them.
    let day = |ms: i64| crate::rules::iso(crate::rules::now_ms() + ms)[..10].to_owned();
    let (s, report) = w
        .get(&format!(
            "/insights?from={}&to={}",
            day(-86_400_000),
            day(86_400_000)
        ))
        .await;
    assert_eq!(s, StatusCode::OK, "{report}");
    assert_eq!(report["linkClicks"], 1);
}

#[tokio::test]
async fn comments_are_short_named_and_removed_by_their_writer() {
    let w = open_world().await;
    let id = w.video_of_help("Start", json!({})).await;
    let at = format!("/{id}/comments");
    let say = async |who: &str, name: &str, text: &str| {
        w.feed(
            Method::POST,
            &at,
            Some(json!({ "visitor": who, "name": name, "text": text })),
        )
        .await
    };
    let (s, v) = say(ME, "Asha", "  Thank you!  ").await;
    assert_eq!(
        (
            s,
            &v["comment"]["author"],
            &v["comment"]["text"],
            &v["comment"]["mine"]
        ),
        (
            StatusCode::CREATED,
            &json!("Asha"),
            &json!("Thank you!"),
            &json!(true)
        ),
        "{v}"
    );
    let line = v["comment"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        say(YOU, "", "Same here").await.1["comment"]["author"],
        "Visitor"
    );
    let (_, all) = w
        .feed(Method::GET, &format!("{at}?visitor={YOU}"), None)
        .await;
    let mine: Vec<bool> = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["mine"].as_bool().unwrap())
        .collect();
    assert_eq!(
        (
            all["items"].as_array().unwrap().len(),
            mine.iter().filter(|m| **m).count()
        ),
        (2, 1)
    );
    assert_eq!(w.counted(&id, "comments").await, 2);
    for (name, text) in [
        ("Asha", ""),
        ("Asha", &"x".repeat(501)[..]),
        (&"n".repeat(61)[..], "Hi"),
    ] {
        assert_eq!(
            say(ME, name, text).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    // Only the writer takes a comment back.
    let remove = async |who: &str| {
        let path =
            format!("/api/public/o/{ORG}/support/learnings/{id}/comments/{line}?visitor={who}");
        w.h.raw(Method::DELETE, &path, Body::empty(), None, None)
            .await
    };
    assert_eq!(remove(YOU).await.status(), StatusCode::NOT_FOUND);
    assert_eq!(remove(ME).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(w.counted(&id, "comments").await, 1);
    w.settings(json!({ "learningComments": false })).await;
    assert_eq!(
        w.feed(Method::GET, &at, None).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        say(ME, "Asha", "Hi").await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[tokio::test]
async fn the_media_of_a_video_is_public_only_when_it_is() {
    let w = open_world().await;
    let (_, sent) = w.send_video("start.mp4", &mp4(720, 1280, false)).await;
    let id = w.video_of_help("Start", json!({ "videoFile": sent["video"]["id"], "videoUrl": "", "videoMime": "video/mp4", "videoWidth": 720, "videoHeight": 1280 })).await;
    crate::video::attach(&w.h.records, sent["video"]["id"].as_str().unwrap(), &id)
        .await
        .unwrap();
    let (_, v) = w.feed(Method::GET, "", None).await;
    let item = &v["items"][0];
    assert_eq!(
        (&item["videoUrl"], &item["vertical"], &item["thumbnail"]),
        (
            &json!(format!("/api/public/o/{ORG}/support/learnings/{id}/video")),
            &json!(true),
            &Value::Null
        )
    );
    let get = async |path: String| w.h.raw(Method::GET, &path, Body::empty(), None, None).await;
    let at = format!("/api/public/o/{ORG}/support/learnings/{id}");
    let res = get(format!("{at}/video")).await;
    assert_eq!(
        (res.status(), res.headers()[header::CONTENT_TYPE].clone()),
        (StatusCode::OK, "video/mp4".parse().unwrap())
    );
    assert_eq!(
        get(format!("{at}/thumbnail")).await.status(),
        StatusCode::NOT_FOUND
    );
    // Subtitles in a language, once there are some.
    let (s, _) = w
        .call(
            &w.agent,
            Method::PUT,
            &format!("/learnings/{id}/subtitles/en"),
            Some(json!({ "file": "WEBVTT\n\n00:01.000 --> 00:02.000\nOpen the app\n" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (_, v) = w.feed(Method::GET, "", None).await;
    assert_eq!(v["items"][0]["subtitles"], json!(["en"]));
    let res = get(format!("{at}/subtitles/en")).await;
    let body = axum::body::to_bytes(res.into_body(), 1 << 16)
        .await
        .unwrap();
    assert!(String::from_utf8_lossy(&body).contains("Open the app"));
    assert_eq!(
        get(format!("{at}/subtitles/fr")).await.status(),
        StatusCode::NOT_FOUND
    );
    // A draft has no public media.
    let draft = w
        .video_of_help("Hidden", json!({ "status": "draft" }))
        .await;
    let path = format!("/api/public/o/{ORG}/support/learnings/{draft}/video");
    assert_eq!(get(path).await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_team_takes_a_comment_off_with_a_reason() {
    let w = open_world().await;
    let id = w.video_of_help("Start", json!({})).await;
    let at = format!("/{id}/comments");
    let mut lines = Vec::new();
    for text in ["Buy my shoes", "Buy my hats"] {
        let said = json!({ "visitor": ME, "name": "Troll", "text": text });
        let (_, v) = w.feed(Method::POST, &at, Some(said)).await;
        lines.push(v["comment"]["id"].as_str().unwrap().to_owned());
    }
    let team = format!("/learnings/{id}/comments");
    let (s, v) = w.get(&team).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["items"].as_array().unwrap().len(), 2);
    assert_eq!(v["items"][0]["author"], "Troll");
    let remove = format!("{team}/{}/remove", lines[0]);
    for reason in ["", &"x".repeat(501)] {
        let (s, _) = w.post(&remove, json!({ "reason": reason })).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let why = json!({ "reason": "Advert" });
    let other = w.video_of_help("Other", json!({})).await;
    let elsewhere = format!("/learnings/{other}/comments/{}/remove", lines[0]);
    let (s, _) = w.post(&elsewhere, why.clone()).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.closed_to_others(Method::GET, &team, None).await;
    w.closed_to_others(Method::POST, &remove, Some(why.clone()))
        .await;
    let (s, v) = w.post(&remove, why.clone()).await;
    assert_eq!(
        (s, v["items"].as_array().unwrap().len()),
        (StatusCode::OK, 1)
    );
    assert_eq!(w.post(&remove, why).await.0, StatusCode::NOT_FOUND);
    let (_, seen) = w.feed(Method::GET, &at, None).await;
    assert_eq!(seen["items"].as_array().unwrap().len(), 1);
    assert_eq!(w.counted(&id, "comments").await, 1);
    let gone = w.h.records.get(ORG, "learning-activity", &lines[0]).await;
    assert_eq!(gone.unwrap().unwrap().values["removedWhy"], "Advert");

    let mut mcp = w.h.mcp().await;
    let list = json!({ "org": ORG, "learning": id });
    let v = mcp.call("support_learning_comments", list).await.unwrap();
    assert_eq!(v["items"][0]["id"], json!(lines[1]));
    let take = json!({ "org": ORG, "reason": "Asked by the team", "confirm": true, "learning": id, "comment": lines[1], "why": "Advert" });
    let done = mcp.call("support_remove_learning_comment", take).await;
    assert_eq!(done.unwrap()["removed"], true);
    assert_eq!(w.counted(&id, "comments").await, 0);
    w.h.drop().await;
}
