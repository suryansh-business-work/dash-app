//! Reading social accounts, Meta's webhooks and work on comments and chats, against MongoDB and a local mock of the
//! networks.

use crate::health_tests::{MEMBER, ORG, OWNER, STRANGER, by, company};
use crate::inbound_tests::{harness_with, outside, sent, sign};
use crate::mock_tests::{Replies, Reply, Seen, answer, conn, mock, mock_live, ok};
use crate::routes_tests::LIST;
use crate::{Integrations, oauth, social, social_read, social_sync, store};
use axum::http::{Method, StatusCode};
use mongodb::bson::{DateTime, doc};
use portal_engine::events::Envelope;
use portal_engine::records::Actor;
use portal_engine::testing::Harness;
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Seens = Arc<Mutex<Vec<Seen>>>;
const ACCOUNTS: &str = "integrations.social-accounts.updated";
const POSTS: &str = "integrations.social-posts.updated";
const COMMENTS: &str = "integrations.social-comments.created";
const CHATS: &str = "integrations.social-messages.created";
const NAMED: &str = "integrations.social-mentions.created";
const ANSWERS: &str = "integrations.social-answers.created";

/// A time `hours` ago, as the networks write it.
fn ago(hours: i64) -> String {
    let at = DateTime::from_millis(DateTime::now().timestamp_millis() - hours * 3_600_000);
    at.try_to_rfc3339_string().unwrap()
}

async fn world(
    replies: Vec<(&'static str, Reply)>,
) -> (Harness, Arc<Integrations>, Seens, Replies) {
    let (ctx, seen, replies) = mock_live(replies).await;
    let (h, ext) = harness_with(ctx).await;
    (h, ext, seen, replies)
}

/// A connected account "9", named acme, with everything switched on unless `values` says otherwise.
async fn account(h: &Harness, ext: &Integrations, provider: &str, values: Value) -> String {
    let mut all = json!({ "client_id": "cid", "client_secret": "shh" });
    let has = crate::providers::provider(provider).unwrap();
    for s in [
        "manage_posts",
        "read_social",
        "direct_messages",
        "read_mentions",
    ] {
        if has.field(s).is_some() {
            all[s] = json!("yes");
        }
    }
    for (k, v) in values.as_object().unwrap() {
        all[k] = v.clone();
    }
    let n = values.to_string().len();
    let id = crate::routes_tests::add(h, provider, &format!("Acme {provider} {n}"), all).await;
    let coll = store::coll(&h.records.db);
    let d = coll.find_one(doc! { "_id": &id }).await.unwrap().unwrap();
    let mut c = store::open(&ext.vault, &d).unwrap();
    c.secrets.insert("access_token".into(), json!("tok-secret"));
    c.secrets.insert("page_token".into(), json!("ptok-secret"));
    c.account.insert("id".into(), json!("9"));
    c.account.insert("name".into(), json!("acme"));
    store::save_secrets(&h.records.db, &ext.vault, &c)
        .await
        .unwrap();
    let set = doc! { "$set": { "status": "connected" } };
    coll.update_one(doc! { "_id": &id }, set).await.unwrap();
    id
}

async fn run(h: &Harness, ext: &Integrations) {
    let now = doc! { "$set": { "social.nextAt": DateTime::now() } };
    let had = doc! { "social.nextAt": { "$exists": true } };
    store::coll(&h.records.db)
        .update_many(had, now)
        .await
        .unwrap();
    social_sync::sweep(ext, &h.records).await.unwrap();
}

async fn values(h: &Harness, kind: &str) -> Vec<Value> {
    sent(h, kind)
        .await
        .iter()
        .map(|e| e["data"]["values"].clone())
        .collect()
}

fn paths(seen: &Seens) -> Vec<String> {
    seen.lock()
        .unwrap()
        .iter()
        .map(|s| s.path.clone())
        .collect()
}

fn instagram() -> Vec<(&'static str, Reply)> {
    vec![
        (
            "/v27.0/me",
            ok(
                json!({ "username": "acme", "name": "Acme", "followers_count": 120, "follows_count": 3,
            "media_count": 2, "profile_picture_url": "https://cdn.example/p.jpg" }),
            ),
        ),
        (
            "/v27.0/me/media",
            ok(json!({ "data": [
            { "id": "m1", "caption": "Winter menu", "permalink": "https://www.instagram.com/p/a/", "timestamp": ago(5),
              "like_count": 10, "comments_count": 3, "media_url": "https://cdn.example/a.jpg" },
            { "id": "m2", "caption": "Quiet", "timestamp": ago(9), "like_count": 1, "comments_count": 0 }] })),
        ),
        (
            "/v27.0/m1/comments",
            ok(json!({ "data": [
            { "id": "c1", "text": "Do you deliver?", "username": "asha", "timestamp": ago(2), "from": { "id": "71" },
              "replies": { "data": [
                { "id": "c2", "text": "Yes!", "username": "acme", "timestamp": ago(1), "from": { "id": "9" } },
                { "id": "c3", "text": "Great", "username": "ravi", "timestamp": ago(1), "from": { "id": "72" } }] } },
            { "id": "c0", "text": "From last year", "username": "old", "timestamp": ago(24 * 60) }] })),
        ),
        (
            "/v27.0/me/conversations",
            ok(json!({ "data": [
            { "updated_time": ago(1), "participants": { "data": [{ "id": "9", "username": "acme" }, { "id": "71", "username": "asha" }] },
              "messages": { "data": [
                { "id": "d2", "message": "Hello Asha", "from": { "id": "9" }, "created_time": ago(1) },
                { "id": "d1", "message": "", "from": { "id": "71" }, "created_time": ago(2),
                  "attachments": { "data": [{ "image_data": { "url": "https://cdn.example/d.jpg" } }] } },
                { "id": "d0", "message": "", "from": { "id": "71" }, "created_time": ago(3) }] } },
            { "updated_time": ago(24 * 30), "participants": { "data": [{ "id": "73" }] } }] })),
        ),
        (
            "/v27.0/71",
            ok(
                json!({ "name": "Asha Rao", "username": "asha", "profile_pic": "https://cdn.example/asha.jpg" }),
            ),
        ),
    ]
}

#[test]
fn each_switch_asks_for_its_own_permission_once() {
    let all = |id: &str, on: &[&str]| {
        let config: Map<String, Value> =
            on.iter().map(|s| ((*s).to_owned(), json!("yes"))).collect();
        social::scopes(&conn(id, Value::Object(config), json!({})))
    };
    assert!(all("instagram", &[]).is_empty());
    assert_eq!(
        all("instagram", &["manage_posts", "read_social"]),
        [
            "instagram_business_manage_comments",
            "instagram_business_manage_insights"
        ]
    );
    assert_eq!(
        all(
            "facebook",
            &["read_social", "direct_messages", "read_mentions"]
        ),
        [
            "pages_read_user_content",
            "pages_manage_metadata",
            "read_insights",
            "pages_messaging",
            "instagram_basic",
            "instagram_manage_comments"
        ]
    );
    assert_eq!(
        all("x", &["manage_posts", "direct_messages"]),
        ["tweet.moderate.write"]
    );
    let c = conn(
        "threads",
        json!({ "client_id": "c", "read_social": "yes" }),
        json!({}),
    );
    let url = oauth::authorize_url(&c, "https://x.example/cb", "s", None).unwrap();
    assert!(
        url.contains("threads_read_replies") && url.contains("threads_manage_insights"),
        "{url}"
    );
}

#[tokio::test]
async fn an_account_is_read_and_everything_is_told_once() {
    let (h, ext, seen, replies) = world(instagram()).await;
    let id = account(&h, &ext, "instagram", json!({})).await;
    let post = json!({ "summary": "Winter menu", "channel": "post", "recipient": "instagram", "status": "published",
        "provider": "instagram", "connectionId": id, "requestedBy": "Marketing", "reference": "m1" });
    let source = Some("marketing.posts:p7".to_owned());
    let by = Actor::person("integrations@events");
    h.records
        .create("demo", "deliveries", post.as_object().unwrap(), source, &by)
        .await
        .unwrap();
    run(&h, &ext).await;

    let a = &values(&h, ACCOUNTS).await[0];
    assert_eq!(
        json!([
            a["connection"],
            a["network"],
            a["handle"],
            a["followers"],
            a["status"],
            a["error"],
            a["can"]["reply"],
            a["can"]["hashtags"],
            a["webhooks"]["possible"],
            a["webhooks"]["signed"],
            a["webhooks"]["address"]
        ]),
        json!([
            id,
            "instagram",
            "acme",
            120,
            "connected",
            "",
            true,
            false,
            true,
            true,
            false
        ])
    );
    let posts = &values(&h, POSTS).await[0]["posts"];
    assert_eq!(
        json!([
            posts[0]["id"],
            posts[0]["likes"],
            posts[0]["comments"],
            posts[0]["record"],
            posts[1]["record"]
        ]),
        json!(["m1", 10, 3, "p7", null])
    );
    // Not the account's own answer, and nothing from before the first week.
    let c = values(&h, COMMENTS).await;
    let texts: Vec<&Value> = c.iter().map(|c| &c["text"]).collect();
    assert_eq!(json!(texts), json!(["Do you deliver?", "Great"]));
    assert_eq!(
        json!([
            c[0]["author"],
            c[0]["postText"],
            c[0]["post"],
            c[1]["parent"]
        ]),
        json!(["asha", "Winter menu", "m1", "c1"])
    );
    let d = values(&h, CHATS).await;
    assert_eq!(
        json!([
            d[0]["message"],
            d[0]["out"],
            d[0]["name"],
            d[0]["files"][0]["url"],
            d[1]["out"],
            d[1]["text"]
        ]),
        json!([
            "d1",
            false,
            "Asha Rao",
            "https://cdn.example/d.jpg",
            true,
            "Hello Asha"
        ])
    );
    let asked = paths(&seen);
    assert!(
        !asked.contains(&"/v27.0/m2/comments".to_owned()),
        "no comments, nothing to read"
    );

    // The same again: nobody hears of it twice, and the comments are not even asked for.
    seen.lock().unwrap().clear();
    run(&h, &ext).await;
    let count = async |k| sent(&h, k).await.len();
    assert_eq!(
        (
            count(ACCOUNTS).await,
            count(POSTS).await,
            count(COMMENTS).await,
            count(CHATS).await
        ),
        (1, 1, 2, 2)
    );
    assert!(!paths(&seen).contains(&"/v27.0/m1/comments".to_owned()));

    // A network that fails: the account says why, and asks for a new sign-in when the key is refused.
    let fail = |status, why: &str| (status, json!({ "error": { "message": why } }), vec![]);
    answer(&replies, "/v27.0/m1/comments", fail(500, "Try later"));
    let more = json!({ "data": [{ "id": "m1", "like_count": 11, "comments_count": 4, "timestamp": ago(5) }] });
    answer(&replies, "/v27.0/me/media", ok(more));
    run(&h, &ext).await;
    let a = values(&h, ACCOUNTS).await;
    assert_eq!(a[1]["status"], "connected");
    assert!(
        a[1]["error"].as_str().unwrap().contains("Try later"),
        "{}",
        a[1]
    );
    assert_eq!(values(&h, POSTS).await[1]["posts"][0]["likes"], 11);
    answer(
        &replies,
        "/v27.0/me",
        fail(400, "Error validating access token: expired"),
    );
    run(&h, &ext).await;
    assert_eq!(values(&h, ACCOUNTS).await[2]["status"], "reconnect");
    let (_, list) = h.get(LIST).await;
    let social = &list["connections"][0]["social"];
    assert!(
        social["error"].as_str().unwrap().contains("expired"),
        "{social}"
    );

    // Marketing starts again: everything current is told anew, comments are not.
    answer(&replies, "/v27.0/me", instagram()[0].1.clone());
    social_sync::retell(&h.records).await.unwrap();
    run(&h, &ext).await;
    assert_eq!(
        (
            count(ACCOUNTS).await,
            count(POSTS).await,
            count(COMMENTS).await
        ),
        (4, 3, 2)
    );
    // Removed: the account is told as switched off.
    let d = store::coll(&h.records.db)
        .find_one(doc! { "_id": &id })
        .await
        .unwrap()
        .unwrap();
    social_sync::changed(&ext, &h.records, &d, "updated").await;
    assert_eq!(count(ACCOUNTS).await, 4, "nothing changed for it");
    social_sync::changed(&ext, &h.records, &d, "deleted").await;
    assert_eq!(values(&h, ACCOUNTS).await[4]["status"], "off");
    h.drop().await;
}

#[tokio::test]
async fn an_account_that_is_only_posted_to_is_told_once() {
    let (h, ext, seen, _) = world(vec![]).await;
    let off = json!({ "read_social": "no", "manage_posts": "no" });
    let id = account(&h, &ext, "youtube", off).await;
    let coll = store::coll(&h.records.db);
    let lasts = doc! { "$set": { "tokenExpiresAt": DateTime::now() } };
    coll.update_one(doc! { "_id": &id }, lasts).await.unwrap();
    run(&h, &ext).await;
    run(&h, &ext).await;
    let told = values(&h, ACCOUNTS).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        (&told[0]["status"], &told[0]["name"], &told[0]["network"]),
        (&json!("connected"), &json!("acme"), &json!("youtube"))
    );
    assert!(told[0]["expiresAt"].is_string(), "it cannot renew itself");
    assert!(paths(&seen).is_empty(), "nothing is asked of the network");
    // It stops working: Marketing hears that too.
    let set = doc! { "$set": { "status": "error", "statusMessage": "Sign in again" } };
    coll.update_one(doc! { "_id": &id }, set).await.unwrap();
    let d = coll.find_one(doc! { "_id": &id }).await.unwrap().unwrap();
    social_sync::changed(&ext, &h.records, &d, "updated").await;
    let told = values(&h, ACCOUNTS).await;
    assert_eq!(
        (&told[1]["status"], &told[1]["error"]),
        (&json!("reconnect"), &json!("Sign in again"))
    );
    h.drop().await;
}

#[tokio::test]
async fn every_network_is_read_in_its_own_way() {
    let at = ago(1);
    let (h, ext, _, _) = world(vec![
        // Facebook
        ("/v27.0/9", ok(json!({ "name": "Acme", "username": "acmepage", "link": "https://www.facebook.com/acme",
            "fan_count": 40, "instagram_business_account": { "id": "88", "username": "acme" } }))),
        ("/v27.0/9/posts", ok(json!({ "data": [{ "id": "9_1", "message": "Open", "created_time": at.replace('Z', "+0000"),
            "shares": { "count": 2 }, "reactions": { "summary": { "total_count": 5 } },
            "comments": { "summary": { "total_count": 2 } } }] }))),
        ("/v27.0/9_1/comments", ok(json!({ "data": [
            { "id": "f1", "message": "Nice", "created_time": at, "from": { "id": "5", "name": "acme" } },
            { "id": "f2", "message": "Thanks", "created_time": at, "from": { "id": "9", "name": "Acme" }, "parent": { "id": "f1" } }] }))),
        ("/v27.0/9/conversations", ok(json!({ "data": [{ "updated_time": at,
            "participants": { "data": [{ "id": "5", "name": "Asha" }, { "id": "9" }] },
            "messages": { "data": [{ "id": "fm1", "message": "Hi", "from": { "id": "5" }, "created_time": at }] } }] }))),
        ("/v27.0/5", ok(json!({ "first_name": "Asha", "last_name": "Rao" }))),
        ("/v27.0/9/tagged", ok(json!({ "data": [{ "id": "t1", "message": "At Acme", "from": { "name": "Ravi" }, "created_time": at }] }))),
        ("/v27.0/88/tags", ok(json!({ "data": [{ "id": "t2", "caption": "@acme lunch", "username": "ravi", "timestamp": at, "like_count": 7 }] }))),
        // Threads
        ("/v1.0/me", ok(json!({ "username": "acme", "name": "Acme" }))),
        ("/v1.0/9/threads_insights", ok(json!({ "data": [{ "name": "followers_count", "total_value": { "value": 300 } }] }))),
        ("/v1.0/9/threads", ok(json!({ "data": [{ "id": "th1", "text": "Hello", "timestamp": at }] }))),
        ("/v1.0/th1/insights", ok(json!({ "data": [{ "name": "likes", "values": [{ "value": 4 }] },
            { "name": "replies", "values": [{ "value": 1 }] }, { "name": "reposts", "values": [{ "value": 1 }] },
            { "name": "quotes", "values": [{ "value": 2 }] }] }))),
        ("/v1.0/th1/replies", ok(json!({ "data": [{ "id": "tr1", "text": "Hi", "username": "asha", "timestamp": at },
            { "id": "tr2", "text": "x", "username": "ACME" }] }))),
        ("/v1.0/9/mentions", ok(json!({ "data": [{ "id": "tm1", "text": "@acme!", "username": "ravi", "timestamp": at }] }))),
        // YouTube
        ("/youtube/v3/channels", ok(json!({ "items": [{ "id": "UC1", "snippet": { "title": "Acme TV" },
            "statistics": { "subscriberCount": "55", "videoCount": "2" },
            "contentDetails": { "relatedPlaylists": { "uploads": "UU1" } } }] }))),
        ("/youtube/v3/playlistItems", ok(json!({ "items": [{ "contentDetails": { "videoId": "v1" } }, { "contentDetails": { "videoId": "v2" } }] }))),
        ("/youtube/v3/videos", ok(json!({ "items": [{ "id": "v1", "snippet": { "title": "Tour", "publishedAt": at },
            "statistics": { "viewCount": "900", "commentCount": "1" } }] }))),
        ("/youtube/v3/commentThreads", ok(json!({ "items": [{ "snippet": { "topLevelComment": { "id": "yc1", "snippet": {
            "textDisplay": "Wow", "authorDisplayName": "@asha", "authorChannelId": { "value": "UC7" }, "publishedAt": at } } } }] }))),
        // X
        ("/2/users/me", ok(json!({ "data": { "username": "acme", "name": "Acme", "public_metrics": { "followers_count": 12 } } }))),
        ("/2/users/9/tweets", ok(json!({ "data": [{ "id": "x1", "text": "Hi", "created_at": at,
            "public_metrics": { "reply_count": 1, "retweet_count": 1, "quote_count": 1 } }] }))),
        ("/2/users/9/mentions", ok(json!({ "data": [
            { "id": "x2", "author_id": "5", "text": "@acme price?", "conversation_id": "x1", "in_reply_to_user_id": "9",
              "created_at": at, "referenced_tweets": [{ "type": "replied_to", "id": "x1" }] },
            { "id": "x3", "author_id": "5", "text": "go to @acme", "conversation_id": "x3", "created_at": at },
            { "id": "x4", "author_id": "9", "text": "me" }],
            "includes": { "users": [{ "id": "5", "username": "asha", "name": "Asha" }] } }))),
    ])
    .await;
    for id in ["facebook", "threads", "youtube", "x"] {
        account(&h, &ext, id, json!({})).await;
    }
    run(&h, &ext).await;
    let sorted = |mut all: Vec<Value>| {
        all.sort_by_key(Value::to_string);
        json!(all)
    };
    let told = values(&h, ACCOUNTS).await;
    let told = told
        .iter()
        .map(|a| json!([a["network"], a["followers"], a["error"]]))
        .collect();
    assert_eq!(
        sorted(told),
        json!([
            ["facebook", 40, ""],
            ["threads", 300, ""],
            ["x", 12, ""],
            ["youtube", 55, ""]
        ])
    );
    let all = values(&h, POSTS).await;
    let posts = all.iter().map(|p| (&p["network"], &p["posts"][0]));
    let posts = posts
        .map(|(n, p)| json!([n, p["id"], p["comments"], p["shares"], p["views"]]))
        .collect();
    assert_eq!(
        sorted(posts),
        json!([
            ["facebook", "9_1", 2, 2, null],
            ["threads", "th1", 1, 3, null],
            ["x", "x1", 1, 2, null],
            ["youtube", "v1", 1, null, 900]
        ])
    );
    // A person may be named like the Page; only the id says who wrote.
    let c = values(&h, COMMENTS)
        .await
        .iter()
        .map(|c| c["comment"].clone())
        .collect();
    assert_eq!(sorted(c), json!(["f1", "tr1", "x2", "yc1"]));
    let m = values(&h, NAMED).await;
    let m = m
        .iter()
        .map(|m| json!([m["id"], m["kind"], m["network"]]))
        .collect();
    assert_eq!(
        sorted(m),
        json!([
            ["t1", "tagged", "facebook"],
            ["t2", "tagged", "instagram"],
            ["tm1", "mention", "threads"],
            ["x3", "mention", "x"]
        ])
    );
    assert_eq!(values(&h, CHATS).await[0]["name"], "Asha Rao");
    h.drop().await;
}

/// The public address of a connection, without the host.
async fn address(h: &Harness, id: &str) -> (String, Value) {
    let (s, a) = h.post(&format!("{LIST}/{id}/inbound"), json!({})).await;
    assert_eq!(s, StatusCode::OK, "{a}");
    let url = a["url"].as_str().unwrap();
    (url[url.find("/api/").unwrap()..].to_owned(), a)
}

#[tokio::test]
async fn what_meta_posts_is_checked_and_told_once() {
    let named = json!({ "id": "44", "text": "ask @acme", "username": "ravi", "timestamp": ago(0),
        "media": { "permalink": "https://www.instagram.com/p/z/" } });
    let (h, ext, seen, _) = world(vec![
        ("/v27.0/9", ok(json!({ "mentioned_comment": named }))),
        (
            "/v27.0/71",
            ok(json!({ "name": "Asha Rao", "username": "asha" })),
        ),
        ("/v27.0/me/subscribed_apps", ok(json!({ "success": true }))),
    ])
    .await;
    let id = account(&h, &ext, "instagram", json!({})).await;
    let (path, a) = address(&h, &id).await;
    assert_eq!(
        (&a["social"], &a["signed"]),
        (&json!(true), &json!(true)),
        "{a}"
    );
    let token = a["verifyToken"].as_str().unwrap();
    let hello = format!("{path}?hub.mode=subscribe&hub.challenge=42&hub.verify_token={token}");
    assert_eq!(
        outside(&h, Method::GET, &hello, "", None).await,
        (StatusCode::OK, "42".to_owned())
    );

    let now = DateTime::now().timestamp_millis();
    let chat = |from: &str, to: &str, more: Value| {
        let mut m =
            json!({ "sender": { "id": from }, "recipient": { "id": to }, "timestamp": now });
        for (k, v) in more.as_object().unwrap() {
            m[k] = v.clone();
        }
        m
    };
    let body = json!({ "object": "instagram", "entry": [
        { "id": "9", "time": now, "messaging": [
            chat("71", "9", json!({ "message": { "mid": "d1", "text": "Open today?" } })),
            chat("9", "71", json!({ "message": { "mid": "d2", "text": "Yes", "is_echo": true } })),
            chat("71", "9", json!({ "postback": { "mid": "d3", "title": "Prices" } })),
            chat("71", "9", json!({ "message": { "mid": "d4", "is_deleted": true } })),
            chat("71", "9", json!({ "read": { "mid": "d2" } }))],
          "changes": [
            { "field": "comments", "value": { "id": "c9", "text": "Nice", "from": { "id": "71", "username": "asha" }, "media": { "id": "m1" } } },
            { "field": "comments", "value": { "id": "c8", "text": "Thanks", "from": { "id": "9", "username": "acme" }, "media": { "id": "m1" } } },
            { "field": "mentions", "value": { "media_id": "33", "comment_id": "44" } },
            { "field": "mentions", "value": { "media_id": "33; drop" } }] },
        { "id": "somebody else", "changes": [{ "field": "comments", "value": { "id": "c7", "text": "x", "from": { "id": "1" } } }] }] })
    .to_string();
    let post = async |sign: Option<&str>| outside(&h, Method::POST, &path, &body, sign).await.0;
    assert_eq!(post(None).await, StatusCode::FORBIDDEN);
    assert_eq!(post(Some("sha256=00")).await, StatusCode::FORBIDDEN);
    assert!(values(&h, CHATS).await.is_empty());
    let good = sign(&body);
    assert_eq!(post(Some(&good)).await, StatusCode::OK);
    assert_eq!(post(Some(&good)).await, StatusCode::OK);
    let d = values(&h, CHATS).await;
    let d: Vec<Value> = d
        .iter()
        .map(|d| json!([d["message"], d["person"], d["out"], d["text"], d["name"]]))
        .collect();
    assert_eq!(
        json!(d),
        json!([
            ["d1", "71", false, "Open today?", "Asha Rao"],
            ["d2", "71", true, "Yes", "Asha Rao"],
            ["d3", "71", false, "Prices", "Asha Rao"]
        ])
    );
    let c = values(&h, COMMENTS).await;
    assert_eq!(
        json!([c.len(), c[0]["comment"], c[0]["authorId"]]),
        json!([1, "c9", "71"])
    );
    let m = values(&h, NAMED).await;
    assert_eq!(
        json!([m.len(), m[0]["text"], m[0]["url"]]),
        json!([1, "ask @acme", "https://www.instagram.com/p/z/"])
    );

    // The log shows the refused ones and what each post held, without what people wrote.
    let (_, log) = h.get("/api/o/demo/webhooks").await;
    let text = log.to_string();
    assert!(
        text.contains("\"refused\"") && text.contains("\"kind\":\"social\""),
        "{log}"
    );
    assert!(
        text.contains("unknown account") && !text.contains("Open today"),
        "{log}"
    );

    let (s, done) = h
        .post(&format!("{LIST}/{id}/social/subscribe"), json!({}))
        .await;
    assert_eq!(s, StatusCode::OK, "{done}");
    assert_eq!(
        done["fields"],
        json!([
            "comments",
            "live_comments",
            "messages",
            "messaging_postbacks"
        ])
    );
    assert!(
        seen.lock()
            .unwrap()
            .last()
            .unwrap()
            .body
            .contains("subscribed_fields=comments")
    );
    let x = account(&h, &ext, "x", json!({})).await;
    let (s, _) = h
        .post(&format!("{LIST}/{x}/social/subscribe"), json!({}))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    h.drop().await;
}

#[tokio::test]
async fn one_address_serves_the_accounts_of_one_app_and_a_switch_stops_it() {
    let (h, ext, _, _) = world(vec![("/v27.0/5", ok(json!({ "first_name": "Asha" })))]).await;
    let main = account(&h, &ext, "facebook", json!({})).await;
    let second = account(&h, &ext, "facebook", json!({ "read_social": "no" })).await;
    let other = doc! { "$set": { "account.id": "10" } };
    store::coll(&h.records.db)
        .update_one(doc! { "_id": &second }, other)
        .await
        .unwrap();
    let (path, _) = address(&h, &main).await;
    let at = DateTime::now().timestamp_millis() / 1000;
    let feed = |id: &str, verb: &str| {
        json!({ "field": "feed", "value": { "item": "comment", "verb": verb, "comment_id": id, "post_id": "9_1",
            "parent_id": "9_1", "message": "How much?", "from": { "id": "5", "name": "Asha" }, "created_time": at } })
    };
    let body = json!({ "object": "page", "entry": [
        { "id": "9", "changes": [feed("f1", "add"), feed("f2", "remove"),
            { "field": "mention", "value": { "post_id": "7_7", "sender_name": "Ravi", "message": "at @Acme", "verb": "add", "created_time": at } }] },
        { "id": "10", "changes": [feed("f3", "add")], "messaging": [
            { "sender": { "id": "5" }, "recipient": { "id": "10" }, "timestamp": at * 1000, "message": { "mid": "p1",
              "attachments": [{ "type": "image", "payload": { "url": "https://cdn.example/x.jpg" } }],
              "reply_to": { "story": { "url": "https://cdn.example/s.jpg" } } } }] }] })
    .to_string();
    let (s, _) = outside(&h, Method::POST, &path, &body, Some(&sign(&body))).await;
    assert_eq!(s, StatusCode::OK);
    let c = values(&h, COMMENTS).await;
    assert_eq!(
        json!([c.len(), c[0]["comment"], c[0]["connection"], c[0]["parent"]]),
        json!([1, "f1", main, null])
    );
    let d = values(&h, CHATS).await;
    assert_eq!(
        json!([d[0]["connection"], d[0]["files"][1]["kind"]]),
        json!([second, "story"])
    );
    assert_eq!(
        values(&h, NAMED).await[0]["url"],
        "https://www.facebook.com/7_7"
    );
    h.drop().await;
}

fn please(id: &str, org: &str, values: Value) -> Envelope {
    let mut v = json!({ "status": "queued" });
    for (k, x) in values.as_object().unwrap() {
        v[k] = x.clone();
    }
    let data = json!({ "id": id, "title": "Social", "changed": [], "source": null, "values": v });
    Envelope::new(
        "marketing.social-requests.created",
        "marketing",
        org,
        "asha@example.com",
        0,
        data,
    )
}

/// Waits for the answer to a request.
async fn answered(h: &Harness, id: &str) -> Value {
    let source = json!(format!("marketing.social-requests:{id}"));
    for _ in 0..600 {
        let all = sent(h, ANSWERS).await;
        if let Some(a) = all.iter().find(|a| a["data"]["source"] == source) {
            return a["data"]["values"].clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no answer to {id}");
}

pub async fn ask(h: &Harness, id: &str, values: Value) -> Value {
    h.send(please(id, "demo", values)).await;
    answered(h, id).await
}

#[tokio::test]
async fn replies_reach_the_comment_and_bad_ones_are_taken_down() {
    let (h, ext, seen, _) = world(vec![
        ("/v27.0/c1/replies", ok(json!({ "id": "r1" }))),
        ("/v27.0/c1", ok(json!({ "success": true }))),
        ("/v27.0/f1/comments", ok(json!({ "id": "r2" }))),
        ("/v1.0/9/threads", ok(json!({ "id": "box" }))),
        ("/v1.0/box", ok(json!({ "status": "FINISHED" }))),
        ("/v1.0/9/threads_publish", ok(json!({ "id": "r3" }))),
        ("/v1.0/t1/manage_reply", ok(json!({ "success": true }))),
        ("/youtube/v3/comments", ok(json!({ "id": "r4" }))),
        ("/youtube/v3/comments/setModerationStatus", ok(json!({}))),
        ("/2/tweets", ok(json!({ "data": { "id": "r5" } }))),
        (
            "/2/tweets/x2/hidden",
            ok(json!({ "data": { "hidden": true } })),
        ),
    ])
    .await;
    let mut of = std::collections::HashMap::new();
    for id in [
        "instagram",
        "facebook",
        "threads",
        "youtube",
        "x",
        "linkedin",
    ] {
        of.insert(id, account(&h, &ext, id, json!({})).await);
    }
    let last = || seen.lock().unwrap().last().cloned().unwrap();
    let first = json!({ "kind": "reply", "connection": of["instagram"], "target": "c1", "text": "Yes, we do" });
    let a = ask(&h, "1", first.clone()).await;
    assert_eq!(
        json!([a["status"], a["reference"]]),
        json!(["completed", "r1"]),
        "{a}"
    );
    assert!(last().body.contains("message=Yes"));
    // The same event once more does nothing.
    let calls = seen.lock().unwrap().len();
    h.send(please("1", "demo", first)).await;
    let replies = [
        ("facebook", "f1", "r2"),
        ("threads", "t1", "r3"),
        ("youtube", "y1", "r4"),
        ("x", "x2", "r5"),
    ];
    for (network, target, reference) in replies {
        let v =
            json!({ "kind": "reply", "connection": of[network], "target": target, "text": "Hi" });
        let a = ask(&h, &format!("r-{network}"), v).await;
        assert_eq!(
            json!([a["reference"], a["error"]]),
            json!([reference, ""]),
            "{network}"
        );
    }
    assert_eq!(sent(&h, ANSWERS).await.len(), 5);
    assert_eq!(seen.lock().unwrap().len(), calls + 6);

    let hide = async |network: &str, target: &str, kind: &str| {
        let v = json!({ "kind": kind, "connection": of[network], "target": target });
        let a = ask(&h, &format!("{kind}-{network}"), v).await;
        (
            a["status"] == "completed",
            a["error"].as_str().unwrap().to_owned(),
            last(),
        )
    };
    let (done, _, call) = hide("instagram", "c1", "hide").await;
    assert!(done && call.body.contains("hide=true"));
    let (done, _, call) = hide("instagram", "c1", "delete").await;
    assert!(done && call.method == "DELETE");
    assert!(
        hide("facebook", "gone", "delete").await.0,
        "gone already is fine"
    );
    assert!(hide("threads", "t1", "hide").await.0);
    assert!(
        hide("threads", "t1", "delete")
            .await
            .1
            .contains("hide it instead")
    );
    let (done, _, call) = hide("youtube", "y1", "delete").await;
    assert!(done && call.query.contains("moderationStatus=rejected"));
    let (done, _, call) = hide("youtube", "y1", "unhide").await;
    assert!(done && call.query.contains("published"));
    let (done, _, call) = hide("x", "x2", "hide").await;
    assert!(done && call.method == "PUT" && call.json()["hidden"] == true);
    assert!(
        hide("linkedin", "urn:li:comment:1", "hide")
            .await
            .1
            .contains("use its app")
    );
    h.drop().await;
}

#[tokio::test]
async fn direct_messages_go_out_within_the_rules_of_meta() {
    let (h, ext, seen, replies) = world(vec![
        ("/v27.0/me/messages", ok(json!({ "message_id": "o1" }))),
        ("/v27.0/9/messages", ok(json!({ "message_id": "o2" }))),
    ])
    .await;
    let ig = account(&h, &ext, "instagram", json!({})).await;
    let fb = account(&h, &ext, "facebook", json!({ "manage_posts": "no" })).await;
    let body = |n: usize| seen.lock().unwrap()[n].json();
    let write =
        |text: &str| json!({ "kind": "message", "connection": ig, "person": "71", "text": text });
    let mut both = write("Here");
    both["picture"] = json!("https://x.example/a.jpg");
    let a = ask(&h, "1", both).await;
    assert_eq!(
        json!([a["status"], a["reference"], a["found"]["ids"]]),
        json!(["completed", "o1", ["o1", "o1"]])
    );
    assert_eq!(
        body(0)["message"]["attachment"]["payload"]["url"],
        "https://x.example/a.jpg"
    );
    assert_eq!(
        body(1),
        json!({ "recipient": { "id": "71" }, "message": { "text": "Here" }, "messaging_type": "RESPONSE" })
    );
    ask(
        &h,
        "2",
        json!({ "kind": "message", "connection": fb, "person": "5", "text": "Late", "late": true }),
    )
    .await;
    assert_eq!(
        json!([body(2)["messaging_type"], body(2)["tag"]]),
        json!(["MESSAGE_TAG", "HUMAN_AGENT"])
    );
    ask(
        &h,
        "3",
        json!({ "kind": "private-reply", "connection": ig, "target": "c1", "text": "Price list" }),
    )
    .await;
    assert_eq!(
        body(3),
        json!({ "recipient": { "comment_id": "c1" }, "message": { "text": "Price list" } })
    );
    // Refused by the network, and by a switch.
    let no = json!({ "error": { "message": "outside the allowed window" } });
    answer(&replies, "/v27.0/me/messages", (400, no, vec![]));
    let a = ask(&h, "4", write("x")).await;
    assert!(
        a["error"]
            .as_str()
            .unwrap()
            .contains("outside the allowed window")
    );
    let a = ask(
        &h,
        "5",
        json!({ "kind": "reply", "connection": fb, "target": "f1", "text": "x" }),
    )
    .await;
    assert!(
        a["error"]
            .as_str()
            .unwrap()
            .contains("Comment, reply and hide"),
        "{a}"
    );
    // Another organization cannot use the account, an old request stays unsent, and an unknown work is none.
    let calls = seen.lock().unwrap().len();
    h.send(please("6", "other", write("x"))).await;
    assert!(
        answered(&h, "6").await["error"]
            .as_str()
            .unwrap()
            .contains("no longer in Integrations")
    );
    let mut old = please("7", "demo", write("x"));
    old.occurred_at = ago(1);
    h.send(old).await;
    assert!(
        answered(&h, "7").await["error"]
            .as_str()
            .unwrap()
            .contains("waited too long")
    );
    let a = ask(&h, "8", json!({ "kind": "dance", "connection": ig })).await;
    assert!(a["error"].as_str().unwrap().contains("Unknown work"));
    assert_eq!(seen.lock().unwrap().len(), calls);
    h.drop().await;
}

#[tokio::test]
async fn hashtags_are_looked_up_through_the_linked_account() {
    let top = json!({ "data": [{ "id": "a", "caption": "Yum", "like_count": 900, "timestamp": ago(2) }, { "id": "b", "caption": "Hidden counts" }] });
    let (ctx, seen) = mock(vec![
        (
            "/v27.0/9",
            ok(json!({ "instagram_business_account": { "id": "88" } })),
        ),
        (
            "/v27.0/ig_hashtag_search",
            ok(json!({ "data": [{ "id": "777" }] })),
        ),
        ("/v27.0/777/top_media", ok(top)),
    ])
    .await;
    let mut c = conn("facebook", json!({}), json!({}));
    c.account.insert("id".into(), json!("9"));
    let found = social_read::hashtag(&ctx, &c, "t", "coffee").await.unwrap();
    assert_eq!(
        json!([found[0]["likes"], found[1]["likes"], found[1]["text"]]),
        json!([900, null, "Hidden counts"])
    );
    assert!(seen.lock().unwrap()[1].query.contains("q=coffee"));
    c.account.insert("id".into(), json!("10"));
    assert!(social_read::hashtag(&ctx, &c, "t", "coffee").await.is_err());
    let ig = conn("instagram", json!({}), json!({}));
    let no = social_read::hashtag(&ctx, &ig, "t", "coffee")
        .await
        .unwrap_err();
    assert!(no.contains("Facebook Page"), "{no}");
}

#[tokio::test]
async fn only_managers_read_an_account_by_hand() {
    let (ctx, _) = mock(instagram()).await;
    let h = company(ctx).await;
    let values = json!({ "client_id": "c", "client_secret": "s" });
    let path = format!("/api/o/{ORG}/connections");
    let new = json!({ "provider": "instagram", "name": "Shop", "values": values });
    let (s, c) = by(&h, OWNER, Method::POST, &path, Some(new)).await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    let read = format!("{path}/{}/social", c["id"].as_str().unwrap());
    let all = [
        (MEMBER, StatusCode::FORBIDDEN),
        (STRANGER, StatusCode::FORBIDDEN),
        (OWNER, StatusCode::BAD_REQUEST),
    ];
    for (who, want) in all {
        let (s, _) = by(&h, who, Method::POST, &read, None).await;
        assert_eq!(s, want, "{who}");
        let (s, _) = by(&h, who, Method::POST, &format!("{read}/subscribe"), None).await;
        assert_eq!(s, want, "{who}");
    }
    h.drop().await;
}

#[tokio::test]
async fn an_ai_app_reads_an_account_and_subscribes_after_a_yes() {
    let (h, ext, seen, replies) = world(instagram()).await;
    let id = account(&h, &ext, "instagram", json!({})).await;
    let fine = ok(json!({ "success": true }));
    answer(&replies, "/v27.0/me/subscribed_apps", fine);
    let mut mcp = h.mcp().await;
    let one = json!({ "org": "demo", "connection": id, "reason": "The owner asked." });
    let v = mcp.call("read_social_account", one.clone()).await.unwrap();
    assert!(v["told"].as_u64().unwrap() > 0, "{v}");
    assert!(!values(&h, COMMENTS).await.is_empty());
    let e = mcp.call("subscribe_social_webhooks", one.clone()).await;
    assert!(e.unwrap_err().contains("confirm"));
    let mut yes = one;
    yes["confirm"] = json!(true);
    let v = mcp.call("subscribe_social_webhooks", yes).await.unwrap();
    assert!(v.to_string().contains("comments"), "{v}");
    let asked = paths(&seen);
    assert!(
        asked.iter().any(|p| p.contains("subscribed_apps")),
        "{asked:?}"
    );
    h.drop().await;
}

#[tokio::test]
async fn what_boosted_posts_cost_is_told_when_it_changes() {
    let ads = |spend: &str| {
        ok(
            json!({ "data": [{ "id": "a1", "name": "Boost", "effective_status": "ACTIVE",
            "creative": { "effective_object_story_id": "9_7" },
            "insights": { "data": [{ "spend": spend, "impressions": "900", "reach": "700", "clicks": "12" }] } }] }),
        )
    };
    let replies = vec![
        (
            "/v27.0/9",
            ok(json!({ "name": "Acme", "followers_count": 4 })),
        ),
        (
            "/v27.0/me/adaccounts",
            ok(
                json!({ "data": [{ "account_id": "5", "name": "Acme ads", "currency": "INR" }, { "account_id": "../x" }] }),
            ),
        ),
        ("/v27.0/act_5/ads", ads("120.50")),
    ];
    let (h, ext, seen, live) = world(replies).await;
    let off = json!({ "manage_posts": "no", "read_social": "no", "direct_messages": "no", "read_mentions": "no", "read_ads": "yes" });
    account(&h, &ext, "facebook", off).await;
    run(&h, &ext).await;
    run(&h, &ext).await;
    let told = values(&h, "integrations.social-ads.updated").await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        told[0]["ads"],
        json!([{ "id": "a1", "name": "Boost", "status": "ACTIVE", "adAccount": "Acme ads", "currency": "INR",
            "spend": 120.5, "impressions": 900, "reach": 700, "clicks": 12, "url": "https://www.facebook.com/9_7" }])
    );
    // The person's token is used, not the Page's.
    let all = seen.lock().unwrap().clone();
    let asked = all.iter().find(|s| s.path == "/v27.0/act_5/ads").unwrap();
    assert_eq!(asked.auth, "Bearer tok-secret");
    answer(&live, "/v27.0/act_5/ads", ads("300"));
    run(&h, &ext).await;
    let told = values(&h, "integrations.social-ads.updated").await;
    assert_eq!(told.len(), 2);
    assert_eq!(told[1]["ads"][0]["spend"], 300.0);
    h.drop().await;
}
