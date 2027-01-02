//! Formats, first comments and removals of posts, against a local mock of the networks.

use crate::adapters::{Outbound, PostExtra, PostSettings, Sent};
use crate::dispatch;
use crate::health_tests::{ORG, OWNER, by, company};
use crate::inbound_tests::{harness_with, sent};
use crate::mock_tests::{Replies, Reply, Seen, answer, conn, mock, mock_live, ok, sent_through};
use crate::routes_tests::add;
use crate::store::{self, Conn};
use crate::{Integrations, adapters, oauth, sends};
use axum::http::{Method, StatusCode};
use mongodb::bson::doc;
use portal_engine::events::Envelope;
use portal_engine::records::Actor;
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const A: &str = "https://x.example/a.jpg";
const B: &str = "https://x.example/b.png";
const CLIP: &str = "https://x.example/c.mp4";
const COMMENT: &str = "Link in the bio";

fn post(format: &str, media: &[&str], comment: &str) -> Outbound {
    Outbound::Post {
        text: "We are open".into(),
        title: String::new(),
        media_url: None,
        link: None,
        extra: Box::new(PostExtra {
            format: format.into(),
            media: media.iter().map(|m| (*m).to_owned()).collect(),
            first_comment: comment.into(),
            ..PostExtra::default()
        }),
    }
}

/// The same post, with what its picture shows and the accounts it is shared with.
fn described(mut out: Outbound, alt: &str, with: &[&str]) -> Outbound {
    if let Outbound::Post { extra, .. } = &mut out {
        extra.alt_text = alt.into();
        extra.collaborators = with.iter().map(|w| (*w).to_owned()).collect();
    }
    out
}

fn account(id: &str) -> Conn {
    let keys = json!({ "access_token": "tok", "page_token": "ptok" });
    let mut c = conn(id, json!({ "client_id": "c" }), keys);
    c.account.insert("id".into(), json!("9"));
    c
}

fn form(seen: &Seen) -> Value {
    Value::Object(
        url::form_urlencoded::parse(seen.body.as_bytes())
            .map(|(k, v)| (k.into_owned(), json!(v)))
            .collect(),
    )
}

async fn go(
    network: &str,
    out: &Outbound,
    replies: Vec<(&'static str, Reply)>,
) -> (Sent, Vec<Seen>) {
    let (sent, seen) = sent_through(&mut account(network), out, replies).await;
    (sent.unwrap(), seen)
}

#[tokio::test]
async fn facebook_takes_every_format() {
    let photo = ("/v27.0/9/photos", ok(json!({ "id": "p1" })));
    let whole = (
        "/v27.0/9/photos",
        ok(json!({ "id": "p1", "post_id": "9_7" })),
    );
    let comment = ("/v27.0/9_7/comments", ok(json!({ "id": "c1" })));
    let (done, seen) = go("facebook", &post("", &[A], COMMENT), vec![whole, comment]).await;
    assert_eq!((done.reference.as_str(), done.detail), ("9_7", None));
    assert_eq!(
        form(&seen[0]),
        json!({ "message": "We are open", "url": A, "access_token": "ptok" })
    );
    assert_eq!(form(&seen[1])["message"], COMMENT);

    let video = ("/v27.0/9/videos", ok(json!({ "id": "v1" })));
    let (_, seen) = go("facebook", &post("post", &[CLIP], ""), vec![video]).await;
    assert_eq!(form(&seen[0])["file_url"], CLIP);

    let feed = ("/v27.0/9/feed", ok(json!({ "id": "9_8" })));
    let (done, seen) = go(
        "facebook",
        &post("carousel", &[A, B], ""),
        vec![photo.clone(), feed],
    )
    .await;
    assert_eq!(done.link.as_deref(), Some("https://www.facebook.com/9_8"));
    assert_eq!(form(&seen[0])["published"], "false");
    assert_eq!(
        form(&seen[2])["attached_media"],
        r#"[{"media_fbid":"p1"},{"media_fbid":"p1"}]"#
    );

    // A reel is fetched by Facebook from its address, between a start and an end.
    let opened =
        ok(json!({ "video_id": "v2", "upload_url": "https://rupload.facebook.com/up/v2" }));
    let (done, seen) = go(
        "facebook",
        &post("reel", &[CLIP], ""),
        vec![
            ("/v27.0/9/video_reels", opened),
            ("/up/v2", ok(json!({ "success": true }))),
        ],
    )
    .await;
    assert_eq!(
        done.link.as_deref(),
        Some("https://www.facebook.com/reel/v2")
    );
    assert_eq!(
        (seen[1].auth.as_str(), seen[1].header("file_url")),
        ("OAuth ptok", CLIP)
    );
    let end = form(&seen[2]);
    assert_eq!(
        (&end["upload_phase"], &end["video_state"], &end["video_id"]),
        (&json!("finish"), &json!("PUBLISHED"), &json!("v2"))
    );
    // The page's token goes nowhere else.
    let odd = ok(json!({ "video_id": "v2", "upload_url": "https://elsewhere.example/up" }));
    let (no, seen) = sent_through(
        &mut account("facebook"),
        &post("story", &[CLIP], ""),
        vec![("/v27.0/9/video_stories", odd)],
    )
    .await;
    assert!(no.unwrap_err().contains("did not open an upload") && seen.len() == 1);

    let story = (
        "/v27.0/9/photo_stories",
        ok(json!({ "post_id": "s1", "success": true })),
    );
    let (done, seen) = go("facebook", &post("story", &[A], ""), vec![photo, story]).await;
    assert_eq!(done.reference, "s1");
    assert_eq!(form(&seen[1])["photo_id"], "p1");
}

#[tokio::test]
async fn instagram_takes_every_format() {
    let replies = || {
        vec![
            ("/v27.0/9/media", ok(json!({ "id": "box" }))),
            ("/v27.0/box", ok(json!({ "status_code": "FINISHED" }))),
            ("/v27.0/9/media_publish", ok(json!({ "id": "ig1" }))),
            ("/v27.0/ig1/comments", ok(json!({ "id": "c1" }))),
        ]
    };
    let made = |seen: &[Seen]| -> Vec<Value> {
        let at = seen.iter().filter(|s| s.path == "/v27.0/9/media");
        at.map(form).collect()
    };
    // More than one picture is a carousel, also when nobody says so.
    for format in ["carousel", ""] {
        let (done, seen) = go("instagram", &post(format, &[A, CLIP], COMMENT), replies()).await;
        assert_eq!((done.reference.as_str(), done.detail), ("ig1", None));
        let m = made(&seen);
        assert_eq!(
            (&m[0]["image_url"], &m[0]["is_carousel_item"]),
            (&json!(A), &json!("true"))
        );
        assert_eq!(
            (&m[1]["video_url"], &m[1]["media_type"]),
            (&json!(CLIP), &json!("VIDEO"))
        );
        assert_eq!(
            (&m[2]["media_type"], &m[2]["children"], &m[2]["caption"]),
            (&json!("CAROUSEL"), &json!("box,box"), &json!("We are open"))
        );
        assert_eq!(form(seen.last().unwrap())["message"], COMMENT);
    }
    let (_, seen) = go("instagram", &post("", &[CLIP], ""), replies()).await;
    assert_eq!(made(&seen)[0]["media_type"], "REELS");
    let (_, seen) = go("instagram", &post("story", &[A], ""), replies()).await;
    let story = &made(&seen)[0];
    assert_eq!(
        (&story["media_type"], &story["image_url"], &story["caption"]),
        (&json!("STORIES"), &json!(A), &Value::Null)
    );
}

#[tokio::test]
async fn threads_takes_carousels_videos_and_answers_itself() {
    let replies = vec![
        ("/v1.0/9/threads", ok(json!({ "id": "box" }))),
        ("/v1.0/box", ok(json!({ "status": "FINISHED" }))),
        ("/v1.0/9/threads_publish", ok(json!({ "id": "th1" }))),
    ];
    let out = post("carousel", &[A, CLIP], COMMENT);
    let (done, seen) = go("threads", &out, replies).await;
    assert_eq!((done.reference.as_str(), done.detail), ("th1", None));
    let made: Vec<Value> = seen
        .iter()
        .filter(|s| s.path == "/v1.0/9/threads")
        .map(form)
        .collect();
    assert_eq!(made[1]["media_type"], "VIDEO");
    assert_eq!(
        (&made[2]["media_type"], &made[2]["children"]),
        (&json!("CAROUSEL"), &json!("box,box"))
    );
    assert_eq!(
        (&made[3]["reply_to_id"], &made[3]["text"]),
        (&json!("th1"), &json!(COMMENT))
    );
    let out = seen.iter().filter(|s| s.path == "/v1.0/9/threads_publish");
    assert_eq!(
        out.count(),
        2,
        "parts of a carousel are not published alone"
    );
}

/// LinkedIn taking a picture as a file and then the post.
fn linkedin() -> Vec<(&'static str, Reply)> {
    vec![
        (
            "/a.jpg",
            crate::mock_tests::text(200, "PICTURE", "image/jpeg"),
        ),
        (
            "/rest/images",
            ok(
                json!({ "value": { "uploadUrl": "https://www.linkedin.com/dms-uploads/1", "image": "urn:li:image:1" } }),
            ),
        ),
        ("/dms-uploads/1", ok(json!({}))),
        (
            "/rest/posts",
            (201, json!({}), vec![("x-restli-id", "urn:li:share:5")]),
        ),
        (
            "/rest/socialActions/urn%3Ali%3Ashare%3A5/comments",
            ok(json!({})),
        ),
    ]
}

#[tokio::test]
async fn linkedin_gets_pictures_as_files() {
    let (ctx, seen, _) = mock_live(linkedin()).await;
    let a = format!("{}/a.jpg", ctx.base.clone().unwrap());
    let mut c = account("linkedin");
    let done = adapters::send(&ctx, &mut c, &post("", &[&a], COMMENT)).await;
    assert_eq!(done.unwrap().detail, None);
    let first = seen.lock().unwrap().clone();
    assert_eq!(
        (first[2].method.as_str(), first[2].body.as_str()),
        ("PUT", "PICTURE")
    );
    assert_eq!(
        first[3].json()["content"],
        json!({ "media": { "id": "urn:li:image:1" } })
    );
    assert_eq!(first[4].json()["message"]["text"], COMMENT);
    let done = adapters::send(&ctx, &mut c, &post("carousel", &[&a, &a], "")).await;
    assert_eq!(done.unwrap().reference, "urn:li:share:5");
    let last = seen.lock().unwrap().last().unwrap().json();
    assert_eq!(
        last["content"]["multiImage"]["images"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // A picture that is not there stops the post.
    let gone = a.replace("a.jpg", "gone.jpg");
    let no = adapters::send(&ctx, &mut c, &post("", &[&gone], "")).await;
    assert!(no.unwrap_err().starts_with("Could not download"));
}

#[tokio::test]
async fn x_gets_the_video_in_pieces_before_the_post() {
    let file = |mime: &'static str| crate::mock_tests::text(200, "MOVIE", mime);
    let replies = vec![
        ("/c.mp4", file("application/octet-stream")),
        (
            "/2/media/upload/initialize",
            ok(json!({ "data": { "id": "501" } })),
        ),
        ("/2/media/upload/501/append", ok(json!({ "data": {} }))),
        (
            "/2/media/upload/501/finalize",
            ok(
                json!({ "data": { "processing_info": { "state": "pending", "check_after_secs": 0 } } }),
            ),
        ),
        (
            "/2/media/upload",
            ok(json!({ "data": { "processing_info": { "state": "succeeded" } } })),
        ),
        ("/2/tweets", ok(json!({ "data": { "id": "77" } }))),
    ];
    let (ctx, seen, live) = mock_live(replies).await;
    let clip = format!("{}/c.mp4", ctx.base.clone().unwrap());
    let mut c = account("x");
    let done = adapters::send(&ctx, &mut c, &post("reel", &[&clip], COMMENT)).await;
    let done = done.unwrap();
    assert_eq!((done.reference.as_str(), done.detail), ("77", None));
    let all = seen.lock().unwrap().clone();
    assert_eq!(
        all[1].json(),
        json!({ "media_type": "video/mp4", "total_bytes": 5, "media_category": "tweet_video" })
    );
    assert!(
        all[2]
            .header("content-type")
            .starts_with("multipart/form-data; boundary=")
    );
    assert!(
        all[2].body.contains("name=\"segment_index\"\r\n\r\n0\r\n")
            && all[2].body.contains("MOVIE")
    );
    assert!(all[4].query.contains("media_id=501"));
    assert_eq!(all[5].json()["media"], json!({ "media_ids": ["501"] }));
    assert_eq!(all[6].json()["reply"]["in_reply_to_tweet_id"], "77");

    // An account from before the upload permission is told what to do, and nothing is posted.
    answer(
        &live,
        "/2/media/upload/initialize",
        (403, json!({ "detail": "Forbidden" }), vec![]),
    );
    let before = seen.lock().unwrap().len();
    let no = adapters::send(&ctx, &mut c, &post("", &[&clip], "")).await;
    assert!(no.unwrap_err().contains("Authorize"));
    assert_eq!(seen.lock().unwrap().len(), before + 2);

    // A video X cannot read stops the post too.
    answer(
        &live,
        "/2/media/upload/initialize",
        ok(json!({ "data": { "id": "501" } })),
    );
    answer(
        &live,
        "/2/media/upload/501/finalize",
        ok(json!({ "data": { "processing_info": { "state": "failed" } } })),
    );
    let no = adapters::send(&ctx, &mut c, &post("", &[&clip], "")).await;
    assert!(no.unwrap_err().contains("could not process"));
}

#[tokio::test]
async fn what_did_not_come_along_is_told_with_the_post() {
    let replies = vec![
        (
            "/v27.0/9/photos",
            ok(json!({ "id": "p1", "post_id": "9_7" })),
        ),
        (
            "/v27.0/9_7/comments",
            (
                403,
                json!({ "error": { "message": "No permission" } }),
                vec![],
            ),
        ),
    ];
    let (done, _) = go("facebook", &post("", &[A], COMMENT), replies).await;
    assert_eq!(
        (done.status, done.detail.as_deref()),
        (
            "published",
            Some("The post is out, its first comment is not: 403 No permission")
        )
    );
}

#[tokio::test]
async fn a_format_a_network_lacks_is_refused_before_anything_is_sent() {
    let eleven = [A; 11];
    let same = ["https://x.example/a.jpg"];
    for (network, out, says) in [
        ("x", post("carousel", &[A, CLIP], ""), "pictures only"),
        ("x", post("carousel", &[A; 5], ""), "2 to 4"),
        ("x", post("story", &[A], ""), "takes no story"),
        ("threads", post("story", &[A], ""), "takes no story"),
        ("linkedin", post("reel", &[CLIP], ""), "takes no reel"),
        ("facebook", post("poll", &[A], ""), "Unknown format"),
        ("instagram", post("carousel", &same, ""), "2 to 10"),
        ("instagram", post("carousel", &eleven, ""), "2 to 10"),
        (
            "facebook",
            post("carousel", &[A, CLIP], ""),
            "pictures only",
        ),
        ("instagram", post("reel", &[A], ""), "address of a video"),
        ("facebook", post("story", &[], ""), "picture or a video"),
        ("instagram", post("story", &[A], COMMENT), "no comments"),
        ("instagram", post("", &["file.jpg"], ""), "https address"),
    ] {
        let (no, seen) = sent_through(&mut account(network), &out, vec![]).await;
        let why = no.unwrap_err();
        assert!(why.contains(says) && seen.is_empty(), "{network}: {why}");
    }
}

#[test]
fn the_event_says_the_format() {
    let v = json!({ "network": "instagram", "text": "Hi", "format": "carousel", "firstComment": COMMENT, "mediaUrls": [A, { "url": B }] });
    let p = dispatch::plan("marketing", "posts", v.as_object().unwrap()).unwrap();
    let Outbound::Post { extra, .. } = p.outbound else {
        panic!("a post")
    };
    assert_eq!(
        *extra,
        PostExtra {
            format: "carousel".into(),
            media: vec![A.into(), B.into()],
            first_comment: COMMENT.into(),
            ..PostExtra::default()
        }
    );
    let v = json!({ "network": "instagram", "mediaUrl": A, "altText": " Our shop ", "collaborators": ["@ben", "cafe.one", ""] });
    let p = dispatch::plan("marketing", "posts", v.as_object().unwrap()).unwrap();
    let Outbound::Post { extra, .. } = p.outbound else {
        panic!("a post")
    };
    assert_eq!(
        (extra.alt_text.as_str(), extra.collaborators.as_slice()),
        (
            "Our shop",
            ["ben".to_owned(), "cafe.one".to_owned()].as_slice()
        )
    );
}

const ALT: &str = "Our shop at night";

#[tokio::test]
async fn instagram_hears_what_a_picture_shows_and_who_shares_the_post() {
    let replies = || {
        vec![
            ("/v27.0/9/media", ok(json!({ "id": "box" }))),
            ("/v27.0/box", ok(json!({ "status_code": "FINISHED" }))),
            ("/v27.0/9/media_publish", ok(json!({ "id": "ig1" }))),
        ]
    };
    let made = |seen: &[Seen]| -> Vec<Value> {
        let at = seen.iter().filter(|s| s.path == "/v27.0/9/media");
        at.map(form).collect()
    };
    let with = ["ben", "cafe.one"];
    let names = json!(r#"["ben","cafe.one"]"#);
    let out = described(post("", &[A], ""), ALT, &with);
    let (_, seen) = go("instagram", &out, replies()).await;
    let one = &made(&seen)[0];
    assert_eq!(
        (&one["alt_text"], &one["collaborators"]),
        (&json!(ALT), &names)
    );
    // The words are about the first picture; the accounts share the whole post, not each part.
    let out = described(post("carousel", &[A, B], ""), ALT, &with);
    let (_, seen) = go("instagram", &out, replies()).await;
    let all = made(&seen);
    assert_eq!(
        (
            &all[0]["alt_text"],
            &all[1]["alt_text"],
            &all[2]["alt_text"]
        ),
        (&json!(ALT), &Value::Null, &Value::Null)
    );
    assert_eq!(
        (&all[0]["collaborators"], &all[2]["collaborators"]),
        (&Value::Null, &names)
    );
    // A reel is shared too, but Instagram takes no words about a video.
    let out = described(post("reel", &[CLIP], ""), ALT, &with);
    let (_, seen) = go("instagram", &out, replies()).await;
    let reel = &made(&seen)[0];
    assert_eq!(
        (&reel["alt_text"], &reel["collaborators"]),
        (&Value::Null, &names)
    );
}

#[tokio::test]
async fn the_other_networks_hear_what_a_picture_shows() {
    let words = |out| described(out, ALT, &[]);
    let photo = ("/v27.0/9/photos", ok(json!({ "id": "p1" })));
    let (_, seen) = go("facebook", &words(post("", &[A], "")), vec![photo.clone()]).await;
    assert_eq!(form(&seen[0])["alt_text_custom"], ALT);
    let feed = ("/v27.0/9/feed", ok(json!({ "id": "9_8" })));
    let out = words(post("carousel", &[A, B], ""));
    let (_, seen) = go("facebook", &out, vec![photo, feed]).await;
    assert_eq!(form(&seen[0])["alt_text_custom"], ALT);
    assert_eq!(form(&seen[1])["alt_text_custom"], Value::Null);

    let replies = || {
        vec![
            ("/v1.0/9/threads", ok(json!({ "id": "box" }))),
            ("/v1.0/box", ok(json!({ "status": "FINISHED" }))),
            ("/v1.0/9/threads_publish", ok(json!({ "id": "th1" }))),
        ]
    };
    for media in [&[A][..], &[A, B]] {
        let (_, seen) = go("threads", &words(post("", media, "")), replies()).await;
        assert_eq!(form(&seen[0])["alt_text"], ALT);
    }

    let (ctx, seen, _) = mock_live(linkedin()).await;
    let a = format!("{}/a.jpg", ctx.base.clone().unwrap());
    let mut c = account("linkedin");
    let picture = json!({ "id": "urn:li:image:1", "altText": ALT });
    for (media, content) in [
        (vec![a.as_str()], json!({ "media": picture })),
        (
            vec![a.as_str(), a.as_str()],
            json!({ "multiImage": { "images": [picture, { "id": "urn:li:image:1" }] } }),
        ),
    ] {
        let out = words(post("", &media, ""));
        adapters::send(&ctx, &mut c, &out).await.unwrap();
        let last = seen.lock().unwrap().last().unwrap().json();
        assert_eq!(last["content"], content);
    }
}

#[tokio::test]
async fn a_post_nobody_can_share_is_refused_before_it_is_sent() {
    let four = ["a", "b", "c", "d"];
    for (network, format, with, says) in [
        ("facebook", "", &["ben"][..], "shares no post"),
        ("instagram", "story", &["ben"], "shares no story"),
        ("instagram", "", &four, "up to 3"),
        ("instagram", "", &["not a name"], "up to 3"),
    ] {
        let out = described(post(format, &[A], ""), "", with);
        let (no, seen) = sent_through(&mut account(network), &out, vec![]).await;
        let why = no.unwrap_err();
        assert!(why.contains(says) && seen.is_empty(), "{network}: {why}");
    }
    let out = described(post("", &[A], ""), &"a".repeat(1001), &[]);
    let (no, _) = sent_through(&mut account("instagram"), &out, vec![]).await;
    assert!(no.unwrap_err().contains("1,000"));
}

#[test]
fn more_permissions_are_asked_only_when_switched_on() {
    let ask = |id: &str, on: &str| {
        let config = json!({ "client_id": "c", "manage_posts": on });
        let url = oauth::authorize_url(
            &conn(id, config, json!({})),
            "https://r.example",
            "s",
            Some("v"),
        );
        url.unwrap()
    };
    for (id, scope) in [
        ("facebook", "pages_manage_engagement"),
        ("instagram", "instagram_business_manage_comments"),
        ("threads", "threads_delete"),
        ("youtube", "youtube.force-ssl"),
    ] {
        assert!(ask(id, "yes").contains(scope), "{id}");
        assert!(!ask(id, "no").contains(scope), "{id}");
    }
    assert!(!ask("linkedin", "yes").contains("manage"));
}

/* ---------------------------------- removal --------------------------------- */

/// A connected account of a network with one published post.
async fn published(h: &Harness, vault: &crate::vault::Vault, id: &str, network: &str, post: &str) {
    let coll = store::coll(&h.records.db);
    let d = coll.find_one(doc! { "_id": id }).await.unwrap().unwrap();
    let mut c = store::open(vault, &d).unwrap();
    let org = c.org.clone();
    c.secrets.insert("access_token".into(), json!("tok-secret"));
    c.secrets.insert("page_token".into(), json!("ptok-secret"));
    c.account.insert("id".into(), json!("9"));
    store::save_secrets(&h.records.db, vault, &c).await.unwrap();
    let set = doc! { "$set": { "status": "connected" } };
    coll.update_one(doc! { "_id": id }, set).await.unwrap();
    let v = json!({ "summary": "We are open", "channel": "post", "recipient": network, "status": "published",
        "provider": network, "connectionId": id, "requestedBy": "Marketing", "reference": format!("{network}-1") });
    h.records
        .create(
            &org,
            "deliveries",
            v.as_object().unwrap(),
            Some(format!("marketing.posts:{post}")),
            &Actor::person("integrations@events"),
        )
        .await
        .unwrap();
}

fn please(post: &str, status: &str) -> Envelope {
    Envelope::new(
        "marketing.post-removals.created",
        "marketing",
        "demo",
        "asha@example.com",
        0,
        json!({ "id": format!("r-{post}"), "title": "Remove", "changed": [], "source": null, "values": { "status": status, "post": post } }),
    )
}

async fn delivery(h: &Harness, post: &str) -> Value {
    let source = format!("marketing.posts:{post}");
    let d = h
        .records
        .find_by_source("demo", "deliveries", &source)
        .await;
    json!(d.unwrap().unwrap().values)
}

async fn world(
    replies: Vec<(&'static str, Reply)>,
) -> (Harness, Arc<Integrations>, Arc<Mutex<Vec<Seen>>>, Replies) {
    let (ctx, seen, live) = mock_live(replies).await;
    let (h, ext) = harness_with(ctx).await;
    (h, ext, seen, live)
}

#[tokio::test]
async fn a_post_is_taken_down_where_the_network_allows() {
    let (h, ext, seen, live) = world(vec![
        ("/v27.0/facebook-1", ok(json!({ "success": true }))),
        ("/v1.0/threads-1", ok(json!({ "success": true }))),
        ("/rest/posts/linkedin-1", ok(json!({}))),
        (
            "/2/tweets/x-1",
            (403, json!({ "detail": "Not yours" }), vec![]),
        ),
    ])
    .await;
    let keys = json!({ "client_id": "c", "client_secret": "s" });
    for network in [
        "facebook",
        "threads",
        "linkedin",
        "x",
        "youtube",
        "instagram",
    ] {
        let id = add(&h, network, network, keys.clone()).await;
        published(&h, &ext.vault, &id, network, network).await;
        h.send(please(network, "queued")).await;
    }
    let asked = seen.lock().unwrap().clone();
    assert!(asked.iter().all(|s| s.method == "DELETE"));
    assert_eq!(asked[0].auth, "Bearer ptok-secret");
    // YouTube has no such video any more: that is what was asked for.
    for network in ["facebook", "threads", "linkedin", "youtube"] {
        let d = delivery(&h, network).await;
        assert_eq!(
            (&d["status"], &d["error"]),
            (&json!("removed"), &Value::Null),
            "{network}"
        );
    }
    for (network, why) in [("x", "403 Not yours"), ("instagram", "in its app")] {
        let d = delivery(&h, network).await;
        assert_eq!(d["status"], "published", "{network}");
        assert!(d["error"].as_str().unwrap().contains(why), "{d}");
    }
    let told = sent(&h, "integrations.post-removal-answers.created").await;
    assert_eq!(told.len(), 6);
    assert_eq!(
        told[0]["data"]["values"],
        json!({ "status": "completed", "post": "facebook", "error": null })
    );
    assert_eq!(
        told[0]["data"]["source"],
        "marketing.post-removals:r-facebook"
    );
    assert_eq!(told[3]["data"]["values"]["status"], "failed");
    assert!(!json!(told).to_string().contains("secret"));

    // A second try may work. Asked again, a removed post is not deleted twice.
    answer(
        &live,
        "/2/tweets/x-1",
        ok(json!({ "data": { "deleted": true } })),
    );
    let before = seen.lock().unwrap().len();
    h.send(please("x", "queued")).await;
    h.send(please("x", "queued")).await;
    assert_eq!(delivery(&h, "x").await["status"], "removed");
    assert_eq!(seen.lock().unwrap().len(), before + 1);

    // Not asked yet, and a post nobody sent from here.
    h.send(please("facebook", "draft")).await;
    h.send(please("unknown", "queued")).await;
    let told = sent(&h, "integrations.post-removal-answers.created").await;
    assert_eq!(told.len(), 9);
    assert!(told[8].to_string().contains("did not publish this post"));
    h.drop().await;
}

#[tokio::test]
async fn an_agent_of_the_owner_removes_a_post() {
    let (ctx, _) = mock(vec![("/v27.0/facebook-1", ok(json!({})))]).await;
    let h = company(ctx).await;
    let vault = crate::vault::Vault::from_base64(portal_engine::seal::DEV_KEY).unwrap();
    let body = json!({ "provider": "facebook", "name": "Page", "values": { "client_id": "c", "client_secret": "s" } });
    let path = format!("/api/o/{ORG}/connections");
    let (s, c) = by(&h, OWNER, Method::POST, &path, Some(body)).await;
    assert_eq!(s, StatusCode::CREATED);
    let id = c["id"].as_str().unwrap();
    published(&h, &vault, id, "facebook", "p1").await;
    let source = "marketing.posts:p1";
    let d = h.records.find_by_source(ORG, "deliveries", source).await;
    let d = d.unwrap().unwrap().id;
    let ask = |org: &str, d: &str| json!({ "org": org, "delivery": d, "reason": "A wrong price.", "confirm": true });
    let mut mcp = h.mcp_as(ORG, OWNER, true).await;
    for (org, d) in [("other", d.as_str()), (ORG, "nothing")] {
        assert!(
            mcp.call("remove_published_post", ask(org, d))
                .await
                .is_err()
        );
    }
    let now = mcp.call("remove_published_post", ask(ORG, &d)).await;
    assert_eq!(now.unwrap()["status"], "removed");
    h.drop().await;
}

/// A picture goes out at once; what a network reads for minutes goes on the side, and tells of a missing comment.
#[tokio::test]
async fn a_post_stays_published_without_its_first_comment() {
    let (h, ext, _, _) = world(vec![(
        "/v27.0/9/photos",
        ok(json!({ "id": "p1", "post_id": "9_7" })),
    )])
    .await;
    let keys = json!({ "client_id": "c", "client_secret": "s" });
    let id = add(&h, "facebook", "Page", keys).await;
    published(&h, &ext.vault, &id, "facebook", "old").await;
    let values = json!({ "status": "queued", "network": "facebook", "text": "Hi", "mediaUrl": A, "firstComment": COMMENT });
    let ev = Envelope::new(
        "marketing.posts.created",
        "marketing",
        "demo",
        "asha@example.com",
        0,
        json!({ "id": "new", "title": "Hi", "changed": ["status"], "source": null, "values": values }),
    );
    h.send(ev).await;
    sends::sweep(&ext, &h.records).await.unwrap();
    let d = delivery(&h, "new").await;
    assert_eq!(d["status"], "published", "{d}");
    assert!(
        d["error"]
            .as_str()
            .unwrap()
            .contains("first comment is not"),
        "{d}"
    );
    h.drop().await;
}

/// LinkedIn taking a video of eight bytes in two parts. `named` is where the video is.
fn linkedin_film(named: &'static str, state: Value) -> Vec<(&'static str, Reply)> {
    let part = |n: u32, first: u32, last: u32| json!({ "uploadUrl": format!("https://www.linkedin.com/dms-uploads/v{n}"), "firstByte": first, "lastByte": last });
    let mut all = linkedin();
    all.extend([
        (
            named,
            crate::mock_tests::text(200, "THE FILM", "video/mp4"),
        ),
        (
            "/rest/videos",
            ok(json!({ "value": { "video": "urn:li:video:7", "uploadToken": "", "uploadInstructions": [part(1, 0, 4), part(2, 5, 7)] } })),
        ),
        (
            "/dms-uploads/v1",
            (200, json!({}), vec![("etag", "/ambry/one.bin")]),
        ),
        (
            "/dms-uploads/v2",
            (200, json!({}), vec![("etag", "/ambry/two.bin")]),
        ),
        ("/rest/videos/urn%3Ali%3Avideo%3A7", ok(state)),
    ]);
    all
}

#[tokio::test]
async fn linkedin_gets_a_video_in_parts() {
    // One address says that it is a video, the other does not.
    for named in ["/reel.mp4", "/api/f/key"] {
        let (ctx, seen, _) =
            mock_live(linkedin_film(named, json!({ "status": "AVAILABLE" }))).await;
        let film = format!("{}{named}", ctx.base.clone().unwrap());
        let mut c = account("linkedin");
        let done = adapters::send(&ctx, &mut c, &post("", &[&film], ""))
            .await
            .unwrap();
        assert_eq!(done.detail, None, "nothing is left out");
        let seen = seen.lock().unwrap().clone();
        let at = |path: &str| seen.iter().filter(|s| s.path == path).collect::<Vec<_>>();
        let (start, end) = (at("/rest/videos")[0], at("/rest/videos")[1]);
        assert_eq!(start.json()["initializeUploadRequest"]["fileSizeBytes"], 8);
        assert_eq!(start.query, "action=initializeUpload");
        assert_eq!(at("/dms-uploads/v1")[0].body, "THE F");
        assert_eq!(at("/dms-uploads/v2")[0].body, "ILM");
        assert!(at("/dms-uploads/v1")[0].auth.is_empty());
        assert_eq!(
            end.json()["finalizeUploadRequest"],
            json!({ "video": "urn:li:video:7", "uploadToken": "", "uploadedPartIds": ["/ambry/one.bin", "/ambry/two.bin"] })
        );
        let out = at("/rest/posts")[0].json();
        assert_eq!(out["content"]["media"]["id"], "urn:li:video:7");
    }
}

#[tokio::test]
async fn a_video_linkedin_cannot_use_is_not_posted() {
    let broken = json!({ "status": "PROCESSING_FAILED", "processingFailureReason": "TOO_SHORT" });
    let (ctx, seen, replies) = mock_live(linkedin_film("/reel.mp4", broken)).await;
    let film = format!("{}/reel.mp4", ctx.base.clone().unwrap());
    let mut c = account("linkedin");
    let out = post("", &[&film], "");
    let why = adapters::send(&ctx, &mut c, &out).await.unwrap_err();
    assert!(why.contains("TOO_SHORT"), "{why}");
    crate::mock_tests::answer(&replies, "/dms-uploads/v2", (500, json!({}), vec![]));
    let why = adapters::send(&ctx, &mut c, &out).await.unwrap_err();
    assert!(why.contains("did not take the video"), "{why}");
    crate::mock_tests::answer(&replies, "/rest/videos", ok(json!({ "value": {} })));
    let why = adapters::send(&ctx, &mut c, &out).await.unwrap_err();
    assert!(why.contains("did not open an upload"), "{why}");
    assert!(seen.lock().unwrap().iter().all(|s| s.path != "/rest/posts"));
}

fn set(mut out: Outbound) -> Outbound {
    if let Outbound::Post { extra, .. } = &mut out {
        extra.settings = PostSettings {
            ai_generated: true,
            who_can_reply: "following".into(),
            topic: "Cars".into(),
            spoiler: true,
            paid_partnership: true,
            reels_tab_only: true,
            linkedin_visibility: "connections".into(),
            no_reshare: true,
            youtube_visibility: "unlisted".into(),
            made_for_kids: true,
            video_tags: vec!["ev".into()],
            quiet_upload: true,
        };
    }
    out
}

#[tokio::test]
async fn each_network_is_told_the_settings_of_the_post() {
    let reel = vec![
        (
            "/v27.0/9/video_reels",
            ok(json!({ "video_id": "v1", "upload_url": "https://rupload.facebook.com/up/v1" })),
        ),
        ("/up/v1", ok(json!({ "success": true }))),
    ];
    let (_, seen) = go("facebook", &set(post("reel", &[CLIP], "")), reel).await;
    assert_eq!(form(seen.last().unwrap())["is_ai_generated"], "true");

    let instagram = || {
        vec![
            ("/v27.0/9/media", ok(json!({ "id": "box" }))),
            ("/v27.0/box", ok(json!({ "status_code": "FINISHED" }))),
            ("/v27.0/9/media_publish", ok(json!({ "id": "ig1" }))),
        ]
    };
    for (format, media, off_feed) in [("reel", CLIP, json!("false")), ("story", A, Value::Null)] {
        let (_, seen) = go("instagram", &set(post(format, &[media], "")), instagram()).await;
        let made = form(&seen[0]);
        assert_eq!(made["is_ai_generated"], "true", "{format}");
        assert_eq!(made["share_to_feed"], off_feed, "{format}");
    }

    let threads = vec![
        ("/v1.0/9/threads", ok(json!({ "id": "box" }))),
        ("/v1.0/box", ok(json!({ "status": "FINISHED" }))),
        ("/v1.0/9/threads_publish", ok(json!({ "id": "th1" }))),
    ];
    let (_, seen) = go("threads", &set(post("", &[A], "")), threads).await;
    let made = form(&seen[0]);
    for (key, is) in [
        ("is_made_with_ai", "true"),
        ("is_spoiler_media", "true"),
        ("topic_tag", "Cars"),
        ("reply_control", "accounts_you_follow"),
    ] {
        assert_eq!(made[key], is, "{key}");
    }

    let (ctx, seen, _) = mock_live(linkedin()).await;
    adapters::send(&ctx, &mut account("linkedin"), &set(post("", &[], "")))
        .await
        .unwrap();
    let body = seen.lock().unwrap().last().unwrap().json();
    assert_eq!(
        (&body["visibility"], &body["isReshareDisabledByAuthor"]),
        (&json!("CONNECTIONS"), &json!(true))
    );

    let tweets = vec![("/2/tweets", ok(json!({ "data": { "id": "77" } })))];
    let (_, seen) = go("x", &set(post("", &[], "")), tweets).await;
    let body = seen[0].json();
    assert_eq!(
        (
            &body["made_with_ai"],
            &body["paid_partnership"],
            &body["reply_settings"]
        ),
        (&json!(true), &json!(true), &json!("following"))
    );

    let (ctx, seen, replies) = mock_live(vec![
        (
            "/clip.mp4",
            crate::mock_tests::text(200, "MOVIE", "video/mp4"),
        ),
        ("/session", ok(json!({ "id": "yt-1" }))),
    ])
    .await;
    let base = ctx.base.clone().unwrap();
    let session: &'static str = Box::leak(format!("{base}/session").into_boxed_str());
    let open = (200, json!({}), vec![("location", session)]);
    answer(&replies, "/upload/youtube/v3/videos", open);
    let out = set(post("", &[&format!("{base}/clip.mp4")], ""));
    adapters::send(&ctx, &mut account("youtube"), &out)
        .await
        .unwrap();
    let start = seen.lock().unwrap()[1].clone();
    assert!(
        start.query.contains("paidProductPlacementDetails")
            && start.query.contains("notifySubscribers=false"),
        "{}",
        start.query
    );
    let body = start.json();
    assert_eq!(
        body["status"],
        json!({ "privacyStatus": "unlisted", "containsSyntheticMedia": true, "selfDeclaredMadeForKids": true })
    );
    assert_eq!(body["snippet"]["tags"], json!(["ev"]));
    assert_eq!(
        body["paidProductPlacementDetails"]["hasPaidProductPlacement"],
        true
    );
}

#[test]
fn unified_login_reaches_instagram_through_facebook() {
    let mut c = conn("instagram", json!({}), json!({}));
    c.account.insert("id".into(), json!("9"));
    assert_eq!(
        crate::social_read::insta(&c, "me"),
        "https://graph.instagram.com/v27.0/me"
    );
    c.config.insert("config_id".into(), json!("cfg-1"));
    assert_eq!(
        crate::social_read::insta(&c, "me"),
        "https://graph.facebook.com/v27.0/9"
    );
    assert_eq!(
        crate::social_read::insta(&c, "m1/comments"),
        "https://graph.facebook.com/v27.0/m1/comments"
    );
}
