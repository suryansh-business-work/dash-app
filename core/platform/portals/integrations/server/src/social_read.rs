//! What each network tells of an account, in one shape: the profile, the latest posts with their figures, the comments
//! under a post, direct messages, mentions, and the top posts of a hashtag. Only reading; `social_sync.rs` decides
//! when, and `social_work.rs` writes.

use crate::adapters::linkedin_page;
use crate::http::{Ctx, truncate};
use crate::oauth::{META, value_str};
use crate::pages::author;
use crate::social::{THREADS, linked as linked_in, sent};
use crate::store::Conn;
use mongodb::bson::DateTime;
use serde_json::{Value, json};
use std::collections::HashMap;

/// The latest posts of an account that are looked at.
const POSTS: &str = "25";
const COMMENTS: &str = "50";
/// Threads tells the figures of one post at a time.
const THREADS_FIGURES: usize = 10;
const TEXT: usize = 4000;
const YOUTUBE: &str = "https://www.googleapis.com/youtube/v3";
const X: &str = "https://api.x.com/2";
const LINKEDIN: &str = "https://api.linkedin.com/rest";

pub fn supported(provider: &str) -> bool {
    matches!(
        provider,
        "facebook" | "instagram" | "threads" | "youtube" | "x" | "linkedin"
    )
}

pub async fn get(
    ctx: &Ctx,
    url: &str,
    token: &str,
    query: &[(&str, &str)],
) -> Result<Value, String> {
    sent(ctx.http.get(ctx.url(url)).bearer_auth(token).query(query)).await
}

pub fn graph(id: &str) -> String {
    format!("https://graph.facebook.com/{META}/{id}")
}

pub fn insta(conn: &Conn, id: &str) -> String {
    if !unified(conn) {
        return format!("https://graph.instagram.com/{META}/{id}");
    }
    let me = conn.account("id");
    let id = if id == "me" { &me } else { id };
    format!("https://graph.facebook.com/{META}/{id}")
}

/// An Instagram app set up with Meta's "Unified login": it signs in through Facebook with a login configuration, is
/// asked at graph.facebook.com and knows the account only by its id, never as "me".
pub fn unified(conn: &Conn) -> bool {
    conn.provider.id == "instagram" && !conn.cfg("config_id").trim().is_empty()
}

pub fn each(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// A count, as a number or a text; nothing when the network keeps it to itself.
pub fn count(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.parse().ok())
}

/// Milliseconds from seconds, milliseconds or a written time ("…+0000" too).
pub fn instant(v: &Value) -> Option<i64> {
    let s = value_str(v);
    if let Ok(n) = s.parse::<i64>() {
        return Some(if n > 100_000_000_000 { n } else { n * 1000 });
    }
    let s = s
        .strip_suffix("+0000")
        .map_or_else(|| s.clone(), |t| format!("{t}Z"));
    DateTime::parse_rfc3339_str(s)
        .ok()
        .map(DateTime::timestamp_millis)
}

pub fn iso(v: &Value) -> Value {
    json!(instant(v).and_then(|ms| DateTime::from_millis(ms).try_to_rfc3339_string().ok()))
}

fn cut(v: &Value) -> String {
    truncate(value_str(v).trim(), TEXT)
}

/// Is it the account itself that wrote? By its id, or its name there.
pub fn own(conn: &Conn, id: &str, name: &str) -> bool {
    let bare = |s: &str| s.trim().trim_start_matches('@').to_lowercase();
    let same = |a: &str, b: &str| !a.is_empty() && bare(a) == bare(b);
    same(id, &conn.account("id"))
        // The name of a Page is no proof: anybody may be called like it.
        || conn.provider.id != "facebook"
            && (same(name, &conn.account("name")) || same(name, &conn.account("username")))
}

/// The figures of LinkedIn posts by their id. Shares and posts of the older kind are asked for apart.
pub async fn linkedin_figures(
    ctx: &Ctx,
    conn: &Conn,
    token: &str,
    posts: &[Value],
) -> Result<HashMap<String, Value>, String> {
    let mut all = HashMap::new();
    for (list, name) in [("shares", "share"), ("ugcPosts", "ugcPost")] {
        let of = |p: &Value| {
            Some(value_str(&p["id"])).filter(|id| id.starts_with(&format!("urn:li:{name}:")))
        };
        let ids: Vec<String> = posts
            .iter()
            .filter_map(of)
            .map(|id| crate::storage::encode(&id))
            .collect();
        if ids.is_empty() {
            continue;
        }
        // The brackets and commas of a list are LinkedIn's own way of writing one, so they stay as they are.
        let url = format!(
            "{LINKEDIN}/organizationalEntityShareStatistics?q=organizationalEntity&organizationalEntity={}&{list}=List({})",
            crate::storage::encode(&author(conn)),
            ids.join(",")
        );
        let v = sent(linked_in(conn, ctx.http.get(ctx.url(&url)), token)).await?;
        for e in each(&v["elements"]) {
            all.insert(value_str(&e[name]), e["totalShareStatistics"].clone());
        }
    }
    Ok(all)
}

/* ---------------------------------- profile --------------------------------- */

/// The account's name, figures and address there.
pub async fn profile(ctx: &Ctx, conn: &Conn, token: &str) -> Result<Value, String> {
    let me = conn.account("id");
    Ok(match conn.provider.id.as_str() {
        "facebook" => {
            let fields = "name,username,link,followers_count,fan_count,picture{url}";
            let v = get(ctx, &graph(&me), token, &[("fields", fields)]).await?;
            json!({ "name": v["name"], "handle": v["username"], "url": v["link"],
                "picture": v["picture"]["data"]["url"],
                "followers": count(&v["followers_count"]).or_else(|| count(&v["fan_count"])) })
        }
        "instagram" => {
            let fields =
                "username,name,profile_picture_url,followers_count,follows_count,media_count";
            let v = get(ctx, &insta(conn, "me"), token, &[("fields", fields)]).await?;
            let at = value_str(&v["username"]);
            json!({ "name": v["name"], "handle": at, "url": format!("https://www.instagram.com/{at}/"),
                "picture": v["profile_picture_url"], "followers": count(&v["followers_count"]),
                "following": count(&v["follows_count"]), "posts": count(&v["media_count"]) })
        }
        "threads" => {
            let fields = "id,username,name,threads_profile_picture_url";
            let v = get(ctx, &format!("{THREADS}/me"), token, &[("fields", fields)]).await?;
            // An account with few followers is not told its figures.
            let url = format!("{THREADS}/{me}/threads_insights");
            let f = get(ctx, &url, token, &[("metric", "followers_count")])
                .await
                .unwrap_or_default();
            let at = value_str(&v["username"]);
            json!({ "name": v["name"], "handle": at, "url": format!("https://www.threads.com/@{at}"),
                "picture": v["threads_profile_picture_url"], "followers": figure(&f["data"][0]) })
        }
        "youtube" => {
            let q = [
                ("part", "snippet,statistics,contentDetails"),
                ("mine", "true"),
            ];
            let v = get(ctx, &format!("{YOUTUBE}/channels"), token, &q).await?;
            let c = &v["items"][0];
            if !c.is_object() {
                return Err("This Google account has no YouTube channel.".into());
            }
            let s = &c["statistics"];
            json!({ "name": c["snippet"]["title"], "handle": c["snippet"]["customUrl"],
                "url": format!("https://www.youtube.com/channel/{}", value_str(&c["id"])),
                "picture": c["snippet"]["thumbnails"]["default"]["url"],
                "followers": (s["hiddenSubscriberCount"] != true).then(|| count(&s["subscriberCount"])).flatten(),
                "posts": count(&s["videoCount"]), "uploads": c["contentDetails"]["relatedPlaylists"]["uploads"] })
        }
        "x" => {
            let q = [("user.fields", "public_metrics,profile_image_url")];
            let v = get(ctx, &format!("{X}/users/me"), token, &q).await?;
            let u = &v["data"];
            let at = value_str(&u["username"]);
            json!({ "name": u["name"], "handle": at, "url": format!("https://x.com/{at}"),
                "picture": u["profile_image_url"], "followers": count(&u["public_metrics"]["followers_count"]),
                "following": count(&u["public_metrics"]["following_count"]),
                "posts": count(&u["public_metrics"]["tweet_count"]) })
        }
        "linkedin" => {
            let v = linkedin_page(ctx, conn, token, &me).await?;
            let url = format!(
                "{LINKEDIN}/networkSizes/{}",
                crate::storage::encode(&author(conn))
            );
            let edge = [("edgeType", "COMPANY_FOLLOWED_BY_MEMBER")];
            let f = sent(linked_in(
                conn,
                ctx.http.get(ctx.url(&url)).query(&edge),
                token,
            ))
            .await?;
            let at = value_str(&v["vanityName"]);
            json!({ "name": v["localizedName"], "handle": at, "url": format!("https://www.linkedin.com/company/{at}/"),
                "followers": count(&f["firstDegreeSize"]) })
        }
        _ => return Err(format!("{} tells nothing here.", conn.provider.name)),
    })
}

/// An insight: one value, or the total of several.
pub fn figure(v: &Value) -> Option<i64> {
    count(&v["total_value"]["value"]).or_else(|| count(&v["values"][0]["value"]))
}

/* ----------------------------------- posts ---------------------------------- */

/// The latest posts, newest first. `profile` is what [`profile`] answered.
pub async fn posts(
    ctx: &Ctx,
    conn: &Conn,
    token: &str,
    profile: &Value,
) -> Result<Vec<Value>, String> {
    let me = conn.account("id");
    Ok(match conn.provider.id.as_str() {
        "facebook" => {
            let fields = "id,message,created_time,permalink_url,full_picture,shares,\
                          reactions.summary(total_count).limit(0),comments.summary(total_count).limit(0)";
            let q = [("fields", fields), ("limit", POSTS)];
            let v = get(ctx, &format!("{}/posts", graph(&me)), token, &q).await?;
            each(&v["data"]).iter().map(|p| json!({
                "id": p["id"], "text": cut(&p["message"]), "url": p["permalink_url"], "at": iso(&p["created_time"]),
                "picture": p["full_picture"], "likes": count(&p["reactions"]["summary"]["total_count"]),
                "comments": count(&p["comments"]["summary"]["total_count"]),
                "shares": count(&p["shares"]["count"]).or(Some(0)) })).collect()
        }
        "instagram" => {
            let fields = "id,caption,media_type,media_url,thumbnail_url,permalink,timestamp,like_count,comments_count";
            let q = [("fields", fields), ("limit", POSTS)];
            let v = get(ctx, &format!("{}/media", insta(conn, "me")), token, &q).await?;
            each(&v["data"]).iter().map(media).collect()
        }
        "threads" => {
            let fields = "id,text,media_url,thumbnail_url,permalink,timestamp";
            let q = [("fields", fields), ("limit", POSTS)];
            let v = get(ctx, &format!("{THREADS}/{me}/threads"), token, &q).await?;
            let mut out = Vec::new();
            for (i, p) in each(&v["data"]).iter().enumerate() {
                let id = value_str(&p["id"]);
                let q = [("metric", "views,likes,replies,reposts,quotes")];
                let f = if i < THREADS_FIGURES {
                    get(ctx, &format!("{THREADS}/{id}/insights"), token, &q)
                        .await
                        .unwrap_or_default()
                } else {
                    Value::Null
                };
                let of = |name: &str| {
                    each(&f["data"])
                        .iter()
                        .find(|m| m["name"] == *name)
                        .and_then(figure)
                };
                let shares = of("reposts").map(|n| n + of("quotes").unwrap_or(0));
                out.push(json!({ "id": id, "text": cut(&p["text"]), "url": p["permalink"], "at": iso(&p["timestamp"]),
                    "picture": picture(p), "likes": of("likes"), "comments": of("replies"), "shares": shares,
                    "views": of("views") }));
            }
            out
        }
        "youtube" => {
            let list = value_str(&profile["uploads"]);
            if list.is_empty() {
                return Ok(Vec::new());
            }
            let q = [
                ("part", "contentDetails"),
                ("playlistId", &list),
                ("maxResults", POSTS),
            ];
            let v = match get(ctx, &format!("{YOUTUBE}/playlistItems"), token, &q).await {
                Ok(v) => v,
                // A channel that never uploaded has no list.
                Err(e) if e.starts_with("404 ") => return Ok(Vec::new()),
                Err(e) => return Err(e),
            };
            let ids: Vec<String> = each(&v["items"])
                .iter()
                .map(|i| value_str(&i["contentDetails"]["videoId"]))
                .collect();
            if ids.is_empty() {
                return Ok(Vec::new());
            }
            let ids = ids.join(",");
            let q = [("part", "snippet,statistics"), ("id", ids.as_str())];
            let v = get(ctx, &format!("{YOUTUBE}/videos"), token, &q).await?;
            each(&v["items"]).iter().map(|p| {
                let (s, id) = (&p["statistics"], value_str(&p["id"]));
                json!({ "id": id, "text": cut(&p["snippet"]["title"]), "url": format!("https://youtu.be/{id}"),
                    "at": iso(&p["snippet"]["publishedAt"]), "picture": p["snippet"]["thumbnails"]["medium"]["url"],
                    "likes": count(&s["likeCount"]), "comments": count(&s["commentCount"]), "views": count(&s["viewCount"]) })
            }).collect()
        }
        "x" => {
            let q = [
                ("max_results", POSTS),
                ("exclude", "replies,retweets"),
                ("tweet.fields", "public_metrics,created_at"),
            ];
            let v = get(ctx, &format!("{X}/users/{me}/tweets"), token, &q).await?;
            each(&v["data"]).iter().map(|p| {
                let (m, id) = (&p["public_metrics"], value_str(&p["id"]));
                json!({ "id": id, "text": cut(&p["text"]), "url": format!("https://x.com/i/web/status/{id}"),
                    "at": iso(&p["created_at"]), "likes": count(&m["like_count"]), "comments": count(&m["reply_count"]),
                    "shares": count(&m["retweet_count"]).map(|n| n + count(&m["quote_count"]).unwrap_or(0)),
                    "views": count(&m["impression_count"]) })
            }).collect()
        }
        "linkedin" => {
            let who = author(conn);
            let q = [
                ("q", "author"),
                ("author", who.as_str()),
                ("count", POSTS),
                ("sortBy", "CREATED"),
            ];
            let ask = ctx
                .http
                .get(ctx.url(&format!("{LINKEDIN}/posts")))
                .query(&q);
            let v = sent(linked_in(conn, ask, token)).await?;
            let figures = linkedin_figures(ctx, conn, token, each(&v["elements"])).await?;
            each(&v["elements"]).iter().map(|p| {
                let id = value_str(&p["id"]);
                // LinkedIn says nothing of a post nobody looked at.
                let f = figures.get(&id).unwrap_or(&Value::Null);
                let of = |k: &str| count(&f[k]).unwrap_or(0);
                json!({ "id": id, "text": cut(&p["commentary"]), "url": format!("https://www.linkedin.com/feed/update/{id}/"),
                    "at": iso(&p["publishedAt"]), "likes": of("likeCount"), "comments": of("commentCount"),
                    "shares": of("shareCount"), "views": of("impressionCount") })
            }).collect()
        }
        _ => Vec::new(),
    })
}

fn picture(p: &Value) -> Value {
    if p["thumbnail_url"].is_string() {
        p["thumbnail_url"].clone()
    } else {
        p["media_url"].clone()
    }
}

/// A post of Instagram, anybody's.
fn media(p: &Value) -> Value {
    json!({ "id": p["id"], "text": cut(&p["caption"]), "url": p["permalink"], "at": iso(&p["timestamp"]),
        "picture": picture(p), "author": p["username"], "likes": count(&p["like_count"]),
        "comments": count(&p["comments_count"]) })
}

/* --------------------------------- comments --------------------------------- */

/// The newest comments under a post, the account's own left out. X and its mentions: [`answers_on_x`].
pub async fn comments(
    ctx: &Ctx,
    conn: &Conn,
    token: &str,
    post: &str,
) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    let mut add = |c: &Value,
                   text: &Value,
                   who: (&Value, &Value),
                   at: &Value,
                   url: &Value,
                   parent: &Value| {
        let (id, handle) = (value_str(who.0), value_str(who.1));
        if !own(conn, &id, &handle) {
            out.push(json!({ "comment": c["id"], "post": post, "parent": parent, "text": cut(text), "authorId": id,
                "author": handle, "at": iso(at), "url": url }));
        }
    };
    match conn.provider.id.as_str() {
        "facebook" => {
            let q = [
                (
                    "fields",
                    "id,message,created_time,permalink_url,from{id,name},parent{id}",
                ),
                ("filter", "stream"),
                ("order", "reverse_chronological"),
                ("limit", COMMENTS),
            ];
            let v = get(ctx, &format!("{}/comments", graph(post)), token, &q).await?;
            for c in each(&v["data"]) {
                let who = (&c["from"]["id"], &c["from"]["name"]);
                add(
                    c,
                    &c["message"],
                    who,
                    &c["created_time"],
                    &c["permalink_url"],
                    &c["parent"]["id"],
                );
            }
        }
        "instagram" => {
            let q = [
                (
                    "fields",
                    "id,text,username,timestamp,from{id,username},replies{id,text,username,timestamp,from{id,username}}",
                ),
                ("limit", COMMENTS),
            ];
            let v = get(ctx, &format!("{}/comments", insta(conn, post)), token, &q).await?;
            for c in each(&v["data"]) {
                let who = |c: &Value| (c["from"]["id"].clone(), c["username"].clone());
                let w = who(c);
                add(
                    c,
                    &c["text"],
                    (&w.0, &w.1),
                    &c["timestamp"],
                    &Value::Null,
                    &Value::Null,
                );
                for r in each(&c["replies"]["data"]) {
                    let w = who(r);
                    add(
                        r,
                        &r["text"],
                        (&w.0, &w.1),
                        &r["timestamp"],
                        &Value::Null,
                        &c["id"],
                    );
                }
            }
        }
        "threads" => {
            let q = [
                ("fields", "id,text,username,timestamp,permalink"),
                ("reverse", "true"),
            ];
            let v = get(ctx, &format!("{THREADS}/{post}/replies"), token, &q).await?;
            for c in each(&v["data"]) {
                add(
                    c,
                    &c["text"],
                    (&Value::Null, &c["username"]),
                    &c["timestamp"],
                    &c["permalink"],
                    &Value::Null,
                );
            }
        }
        "youtube" => {
            let q = [
                ("part", "snippet"),
                ("videoId", post),
                ("maxResults", COMMENTS),
                ("order", "time"),
                ("textFormat", "plainText"),
            ];
            let v = match get(ctx, &format!("{YOUTUBE}/commentThreads"), token, &q).await {
                Ok(v) => v,
                Err(e) if e.starts_with("403 ") && e.contains("disabled comments") => Value::Null,
                Err(e) => return Err(e),
            };
            for c in each(&v["items"]) {
                let (top, s) = (
                    &c["snippet"]["topLevelComment"],
                    &c["snippet"]["topLevelComment"]["snippet"],
                );
                let url = json!(format!(
                    "https://www.youtube.com/watch?v={post}&lc={}",
                    value_str(&top["id"])
                ));
                let who = (&s["authorChannelId"]["value"], &s["authorDisplayName"]);
                add(
                    top,
                    &s["textDisplay"],
                    who,
                    &s["publishedAt"],
                    &url,
                    &Value::Null,
                );
            }
        }
        "linkedin" => {
            let at = crate::storage::encode(post);
            let ask = ctx
                .http
                .get(ctx.url(&format!("{LINKEDIN}/socialActions/{at}/comments")));
            let v = sent(linked_in(conn, ask.query(&[("count", COMMENTS)]), token)).await?;
            for c in each(&v["elements"]) {
                // LinkedIn does not say who wrote it, only the number of the member or Page.
                let actor = value_str(&c["actor"]);
                let page = actor.strip_prefix("urn:li:organization:");
                let name = if page.is_some() {
                    "A LinkedIn Page"
                } else {
                    "A LinkedIn member"
                };
                let id = json!(page.unwrap_or(&actor));
                let named = json!({ "id": c["commentUrn"] });
                let url = json!(format!("https://www.linkedin.com/feed/update/{post}/"));
                add(
                    &named,
                    &c["message"]["text"],
                    (&id, &json!(name)),
                    &c["created"]["time"],
                    &url,
                    &c["parentComment"],
                );
            }
        }
        _ => {}
    }
    Ok(out)
}

/// What people answered to the account on X, and where they named it: comments, and mentions.
pub async fn answers_on_x(
    ctx: &Ctx,
    conn: &Conn,
    token: &str,
) -> Result<(Vec<Value>, Vec<Value>), String> {
    let me = conn.account("id");
    let q = [
        ("max_results", COMMENTS),
        (
            "tweet.fields",
            "created_at,conversation_id,in_reply_to_user_id,referenced_tweets,public_metrics",
        ),
        ("expansions", "author_id"),
        ("user.fields", "username,name"),
    ];
    let v = get(ctx, &format!("{X}/users/{me}/mentions"), token, &q).await?;
    let (mut replies, mut named) = (Vec::new(), Vec::new());
    for t in each(&v["data"]) {
        let (id, by) = (value_str(&t["id"]), value_str(&t["author_id"]));
        let who = each(&v["includes"]["users"])
            .iter()
            .find(|u| u["id"] == t["author_id"])
            .cloned()
            .unwrap_or_default();
        if own(conn, &by, &value_str(&who["username"])) {
            continue;
        }
        let url = format!("https://x.com/i/web/status/{id}");
        if value_str(&t["in_reply_to_user_id"]) == me {
            let to = each(&t["referenced_tweets"])
                .iter()
                .find(|r| r["type"] == "replied_to");
            replies.push(json!({ "comment": id, "post": t["conversation_id"], "text": cut(&t["text"]), "authorId": by,
                "parent": to.map(|r| &r["id"]).filter(|r| **r != t["conversation_id"]), "author": who["username"],
                "name": who["name"], "at": iso(&t["created_at"]), "url": url }));
        } else {
            named.push(json!({ "id": id, "kind": "mention", "text": cut(&t["text"]), "author": who["username"],
                "url": url, "at": iso(&t["created_at"]), "likes": count(&t["public_metrics"]["like_count"]),
                "comments": count(&t["public_metrics"]["reply_count"]) }));
        }
    }
    Ok((replies, named))
}

/* ------------------------------ direct messages ----------------------------- */

/// One message of a chat as the portals get it; nothing for one that says nothing (a reaction, a deleted one).
pub fn direct(conn: &Conn, m: &Value, person: (&str, &str)) -> Option<Value> {
    let files: Vec<Value> = each(&m["attachments"]["data"])
        .iter()
        .take(10)
        .filter_map(|a| {
            let kinds = [("image_data", "image"), ("video_data", "video")];
            let found = kinds.iter().find(|(k, _)| a[*k]["url"].is_string());
            let (url, kind) = found.map_or((&a["file_url"], "file"), |(k, n)| (&a[*k]["url"], *n));
            url.is_string().then(|| json!({ "kind": kind, "url": url }))
        })
        .chain(
            m["story"]["reply_to"]["link"]
                .as_str()
                .map(|l| json!({ "kind": "story", "url": l })),
        )
        .collect();
    let text = cut(&m["message"]);
    if text.is_empty() && files.is_empty() {
        return None;
    }
    let from = value_str(&m["from"]["id"]);
    Some(
        json!({ "message": m["id"], "person": person.0, "handle": person.1, "text": text, "files": files,
        "out": !from.is_empty() && from != person.0, "own": from == conn.account("id"), "at": iso(&m["created_time"]) }),
    )
}

/// The latest messages of the chats that moved since then.
pub async fn chats(ctx: &Ctx, conn: &Conn, token: &str, since: i64) -> Result<Vec<Value>, String> {
    let me = conn.account("id");
    let (url, platform) = if conn.provider.id == "instagram" {
        (format!("{}/conversations", insta(conn, "me")), "instagram")
    } else {
        (format!("{}/conversations", graph(&me)), "messenger")
    };
    let fields = "participants,updated_time,messages.limit(20){id,message,from,created_time,attachments,story}";
    let q = [("platform", platform), ("fields", fields), ("limit", "25")];
    let v = get(ctx, &url, token, &q).await?;
    let mut out = Vec::new();
    for c in each(&v["data"]) {
        if instant(&c["updated_time"]).is_some_and(|at| at < since) {
            continue;
        }
        let people = each(&c["participants"]["data"]);
        let Some(p) = people
            .iter()
            .find(|p| !own(conn, &value_str(&p["id"]), &value_str(&p["username"])))
        else {
            continue;
        };
        let (id, handle) = (value_str(&p["id"]), value_str(&p["username"]));
        for m in each(&c["messages"]["data"]).iter().rev() {
            if let Some(mut d) = direct(conn, m, (&id, &handle)) {
                d["name"] = p["name"].clone();
                out.push(d);
            }
        }
    }
    Ok(out)
}

/// Who writes: the name and the picture, where the network tells them.
pub async fn person(ctx: &Ctx, conn: &Conn, token: &str, id: &str) -> Value {
    let (url, fields) = if conn.provider.id == "instagram" {
        (insta(conn, id), "name,username,profile_pic")
    } else {
        (graph(id), "first_name,last_name,profile_pic")
    };
    // A person may keep it to themselves; the chat works without.
    let v = get(ctx, &url, token, &[("fields", fields)])
        .await
        .unwrap_or_default();
    let name = if v["name"].is_string() {
        value_str(&v["name"])
    } else {
        format!(
            "{} {}",
            value_str(&v["first_name"]),
            value_str(&v["last_name"])
        )
        .trim()
        .to_owned()
    };
    json!({ "name": name, "handle": v["username"], "picture": v["profile_pic"] })
}

/* ---------------------------------- mentions -------------------------------- */

/// The Instagram account that belongs to a Page.
async fn linked(ctx: &Ctx, conn: &Conn, token: &str) -> Result<Option<String>, String> {
    let q = [("fields", "instagram_business_account{id,username}")];
    let v = get(ctx, &graph(&conn.account("id")), token, &q).await?;
    let id = value_str(&v["instagram_business_account"]["id"]);
    Ok((!id.is_empty()).then_some(id))
}

/// Posts that tag or mention the account.
pub async fn mentions(ctx: &Ctx, conn: &Conn, token: &str) -> Result<Vec<Value>, String> {
    if conn.provider.id == "threads" {
        let url = format!("{THREADS}/{}/mentions", conn.account("id"));
        let q = [
            (
                "fields",
                "id,text,username,permalink,timestamp,media_url,thumbnail_url",
            ),
            ("limit", POSTS),
        ];
        let v = get(ctx, &url, token, &q).await?;
        return Ok(each(&v["data"]).iter().map(|p| json!({ "id": p["id"], "kind": "mention", "text": cut(&p["text"]),
            "author": p["username"], "url": p["permalink"], "at": iso(&p["timestamp"]), "picture": picture(p) })).collect());
    }
    let page = graph(&conn.account("id"));
    let q = [
        (
            "fields",
            "id,message,from{name},permalink_url,created_time,full_picture",
        ),
        ("limit", POSTS),
    ];
    let v = get(ctx, &format!("{page}/tagged"), token, &q).await?;
    let mut out: Vec<Value> = each(&v["data"]).iter().map(|p| json!({ "id": p["id"], "kind": "tagged",
        "text": cut(&p["message"]), "author": p["from"]["name"], "url": p["permalink_url"], "at": iso(&p["created_time"]),
        "picture": p["full_picture"] })).collect();
    if let Some(ig) = linked(ctx, conn, token).await? {
        let fields = "id,caption,media_url,permalink,timestamp,username,like_count,comments_count";
        let q = [("fields", fields), ("limit", POSTS)];
        let v = get(ctx, &format!("{}/tags", graph(&ig)), token, &q).await?;
        for p in each(&v["data"]) {
            let mut m = media(p);
            m["kind"] = json!("tagged");
            m["network"] = json!("instagram");
            out.push(m);
        }
    }
    Ok(out)
}

/// The top posts of a hashtag on Instagram, through the account linked to a Page.
/// How many ad accounts of a person are read, and how many ads of each.
const AD_ACCOUNTS: usize = 5;
const ADS_EACH: &str = "200";

/// Every ad of the ad accounts of who authorised, boosted posts among them, with what was spent since it began.
/// Meta asks for the person's own token here, not the Page's.
pub async fn ads(ctx: &Ctx, token: &str) -> Result<Vec<Value>, String> {
    let mine = [("fields", "account_id,name,currency"), ("limit", "25")];
    let accounts = get(ctx, &graph("me/adaccounts"), token, &mine).await?;
    let fields = "name,effective_status,creative{effective_instagram_media_id,instagram_permalink_url,effective_object_story_id},insights.date_preset(maximum){spend,impressions,reach,clicks}";
    let mut all = Vec::new();
    for a in each(&accounts["data"]).iter().take(AD_ACCOUNTS) {
        let id = value_str(&a["account_id"]);
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let q = [("fields", fields), ("limit", ADS_EACH)];
        let found = get(ctx, &graph(&format!("act_{id}/ads")), token, &q).await?;
        for ad in each(&found["data"]) {
            let got = &ad["insights"]["data"][0];
            let creative = &ad["creative"];
            let story = value_str(&creative["effective_object_story_id"]);
            let link = Some(value_str(&creative["instagram_permalink_url"]))
                .filter(|l| !l.is_empty())
                .or_else(|| {
                    (!story.is_empty()).then(|| format!("https://www.facebook.com/{story}"))
                });
            let spend = value_str(&got["spend"]).parse::<f64>().unwrap_or(0.0);
            all.push(json!({
                "id": value_str(&ad["id"]), "name": cut(&ad["name"]), "status": value_str(&ad["effective_status"]),
                "adAccount": cut(&a["name"]), "currency": value_str(&a["currency"]), "spend": spend,
                "impressions": count(&got["impressions"]).unwrap_or(0), "reach": count(&got["reach"]).unwrap_or(0),
                "clicks": count(&got["clicks"]).unwrap_or(0), "url": link,
            }));
        }
    }
    Ok(all)
}

pub async fn hashtag(ctx: &Ctx, conn: &Conn, token: &str, tag: &str) -> Result<Vec<Value>, String> {
    if conn.provider.id != "facebook" {
        return Err(
            "Hashtags are read through a Facebook Page with a linked Instagram account.".into(),
        );
    }
    let ig = linked(ctx, conn, token)
        .await?
        .ok_or("No Instagram business account is linked to this Page.")?;
    let q = [("user_id", ig.as_str()), ("q", tag)];
    let found = get(ctx, &graph("ig_hashtag_search"), token, &q).await?;
    let id = value_str(&found["data"][0]["id"]);
    if id.is_empty() {
        return Err(format!("Instagram knows no hashtag \"{tag}\"."));
    }
    let fields = "id,caption,media_url,permalink,timestamp,like_count,comments_count";
    let q = [
        ("user_id", ig.as_str()),
        ("fields", fields),
        ("limit", "25"),
    ];
    let v = get(ctx, &format!("{}/top_media", graph(&id)), token, &q).await?;
    Ok(each(&v["data"]).iter().map(media).collect())
}

/// The comment or the post a webhook says the account was named in: it brings only the ids.
pub async fn named(
    ctx: &Ctx,
    conn: &Conn,
    token: &str,
    v: &Value,
) -> Result<Option<Value>, String> {
    let digits = |k: &str| {
        let s = value_str(&v[k]);
        (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then_some(s)
    };
    let me = conn.account("id");
    let base = if conn.provider.id == "instagram" {
        insta(conn, &me)
    } else {
        graph(&me)
    };
    let (field, fields, id) = if let Some(c) = digits("comment_id") {
        let f = format!(
            "mentioned_comment.comment_id({c}){{id,text,timestamp,username,media{{permalink}}}}"
        );
        ("mentioned_comment", f, c)
    } else if let Some(m) = digits("media_id") {
        let f = format!(
            "mentioned_media.media_id({m}){{id,caption,media_url,permalink,timestamp,username,like_count,comments_count}}"
        );
        ("mentioned_media", f, m)
    } else {
        return Ok(None);
    };
    let got = get(ctx, &base, token, &[("fields", &fields)]).await?;
    let x = &got[field];
    if !x.is_object() {
        return Ok(None);
    }
    let mut out = media(x);
    if field == "mentioned_comment" {
        out["text"] = json!(cut(&x["text"]));
        out["url"] = x["media"]["permalink"].clone();
    }
    out["id"] = json!(id);
    out["kind"] = json!("mention");
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_tests::conn;

    #[test]
    fn times_and_counts_come_in_many_shapes() {
        let at = Some(1_796_119_200_000);
        for v in [
            json!("2026-12-01T10:00:00+0000"),
            json!("2026-12-01T10:00:00Z"),
            json!("2026-12-01T10:00:00.000Z"),
            json!(1_796_119_200),
            json!("1796119200000"),
        ] {
            assert_eq!(instant(&v), at, "{v}");
        }
        assert_eq!(instant(&json!("soon")), None);
        assert_eq!(
            (count(&json!("12")), count(&json!(3)), count(&Value::Null)),
            (Some(12), Some(3), None)
        );
    }

    #[test]
    fn an_account_knows_itself() {
        let mut c = conn("instagram", json!({}), json!({}));
        c.account.insert("id".into(), json!("9"));
        c.account.insert("name".into(), json!("Acme"));
        assert!(
            own(&c, "9", "") && own(&c, "", "@acme") && !own(&c, "8", "asha") && !own(&c, "", "")
        );
        let mut page = conn("facebook", json!({}), json!({}));
        page.account.insert("name".into(), json!("Acme"));
        assert!(!own(&page, "8", "Acme"));
    }
}
