//! Everything a network tells about one post: its figures, by day, where the people are, how old they are and how they
//! found it. Asked for when somebody looks at the post (`social.insights`); nothing of it is kept here.
//!
//! No network tells who liked a post from where. YouTube counts the likes of a video by country; Facebook tells the
//! minutes watched by region; Instagram tells where the people are who dealt with the account, not with the one post;
//! LinkedIn tells no place at all. `notes` says so, and what could not be read.

use crate::http::Ctx;
use crate::oauth::value_str;
use crate::ops::text;
use crate::pages::company;
use crate::social::{linked, sent};
use crate::social_read::{count, each, figure, get, graph, insta, linkedin_figures};
use crate::store::Conn;
use crate::{Integrations, social_sync};
use futures::future::join_all;
use mongodb::bson::DateTime;
use portal_engine::records::Records;
use serde_json::{Map, Value, json};

pub const KIND: &str = "social.insights";
const REPORTS: &str = "https://youtubeanalytics.googleapis.com/v2/reports";
/// YouTube knows cities from this day on.
const CITIES_SINCE: &str = "2022-01-01";
/// Before the first video there was.
const ALWAYS: &str = "2005-02-14";
const DAYS_MS: i64 = 28 * 86_400_000;
const PERMIT: &str = "Set \"Read figures and comments\" of this connection to yes in Integrations and press Authorize again.";

pub fn fits(slot: &str) -> bool {
    matches!(slot, "youtube" | "instagram" | "facebook" | "linkedin")
}

fn day(ms: i64) -> String {
    let at = DateTime::from_millis(ms).try_to_rfc3339_string();
    at.unwrap_or_default().chars().take(10).collect()
}

/// A refusal for want of a permission says how to give it.
fn explained(e: String) -> String {
    if e.starts_with("401 ") || e.starts_with("403 ") || e.contains("ermission") {
        format!("{e} {PERMIT}")
    } else {
        e
    }
}

/// The first of these figures that is known, under one name.
fn put(out: &mut Vec<Value>, key: &str, value: Option<f64>) {
    if let Some(value) = value {
        out.push(json!({ "key": key, "value": value }));
    }
}

#[allow(clippy::cast_precision_loss)]
fn whole(v: Option<i64>) -> Option<f64> {
    v.map(|n| n as f64)
}

/* ---------------------------------- YouTube --------------------------------- */

/// A report of a video: its name here, the first day, what is counted, and how it is split and sorted.
type Part<'a> = (&'a str, &'a str, &'a str, &'a [(&'a str, &'a str)]);

/// The rows of a report as objects, by the names of its columns.
fn table(v: &Value) -> Vec<Value> {
    let names: Vec<String> = each(&v["columnHeaders"])
        .iter()
        .map(|c| value_str(&c["name"]))
        .collect();
    let row = |r: &Value| {
        let cells = names.iter().cloned().zip(each(r).iter().cloned());
        Value::Object(cells.collect::<Map<_, _>>())
    };
    each(&v["rows"]).iter().map(row).collect()
}

/// One report of a video: `more` is what it is split by, how it is sorted and how long it is.
async fn report(
    ctx: &Ctx,
    token: &str,
    video: &str,
    since: &str,
    metrics: &str,
    more: &[(&str, &str)],
) -> Result<Vec<Value>, String> {
    let until = day(DateTime::now().timestamp_millis());
    let filter = format!("video=={video}");
    let mut q = vec![
        ("ids", "channel==MINE"),
        ("startDate", since),
        ("endDate", until.as_str()),
        ("metrics", metrics),
        ("filters", filter.as_str()),
    ];
    q.extend_from_slice(more);
    get(ctx, REPORTS, token, &q).await.map(|v| table(&v))
}

async fn youtube(ctx: &Ctx, token: &str, video: &str) -> Result<Value, String> {
    const ALL: &str = "views,likes,comments,shares,estimatedMinutesWatched,averageViewDuration,averageViewPercentage,subscribersGained";
    let total = report(ctx, token, video, ALWAYS, ALL, &[]).await?;
    let mut figures = Vec::new();
    for (key, name) in [
        ("views", "views"),
        ("likes", "likes"),
        ("comments", "comments"),
        ("shares", "shares"),
        ("minutes", "estimatedMinutesWatched"),
        ("averageSeconds", "averageViewDuration"),
        ("averagePercent", "averageViewPercentage"),
        ("followersGained", "subscribersGained"),
    ] {
        put(
            &mut figures,
            key,
            total.first().and_then(|t| t[name].as_f64()),
        );
    }
    let month = day(DateTime::now().timestamp_millis() - DAYS_MS);
    let parts: [Part; 6] = [
        (
            "days",
            &month,
            "views,likes",
            &[("dimensions", "day"), ("sort", "day")],
        ),
        (
            "countries",
            ALWAYS,
            "views,likes,comments,shares,estimatedMinutesWatched",
            &[
                ("dimensions", "country"),
                ("sort", "-views"),
                ("maxResults", "25"),
            ],
        ),
        (
            "cities",
            CITIES_SINCE,
            "views,estimatedMinutesWatched",
            &[
                ("dimensions", "city"),
                ("sort", "-views"),
                ("maxResults", "25"),
            ],
        ),
        (
            "ages",
            ALWAYS,
            "viewerPercentage",
            &[("dimensions", "ageGroup,gender")],
        ),
        (
            "sources",
            ALWAYS,
            "views,estimatedMinutesWatched",
            &[
                ("dimensions", "insightTrafficSourceType"),
                ("sort", "-views"),
            ],
        ),
        (
            "devices",
            ALWAYS,
            "views,estimatedMinutesWatched",
            &[("dimensions", "deviceType"), ("sort", "-views")],
        ),
    ];
    let asked = parts
        .iter()
        .map(|(_, since, metrics, more)| report(ctx, token, video, since, metrics, more));
    let mut out = json!({ "figures": figures });
    let mut notes = vec![
        "YouTube's figures are two to three days behind, and it leaves out places and ages with too few viewers.".to_owned(),
    ];
    for ((name, ..), rows) in parts.iter().zip(join_all(asked).await) {
        match rows {
            Ok(rows) => out[*name] = rows.iter().map(youtube_row).collect(),
            Err(e) => notes.push(format!("YouTube did not tell the {name}: {e}")),
        }
    }
    out["notes"] = json!(notes);
    Ok(out)
}

/// A row of any report under the names every network shares.
fn youtube_row(r: &Value) -> Value {
    let name = [
        "day",
        "country",
        "city",
        "insightTrafficSourceType",
        "deviceType",
    ]
    .iter()
    .map(|k| &r[*k])
    .find(|v| !v.is_null());
    if let Some(name) = name {
        json!({ "name": name, "views": r["views"], "likes": r["likes"], "comments": r["comments"], "shares": r["shares"],
            "minutes": r["estimatedMinutesWatched"] })
    } else {
        json!({ "name": value_str(&r["ageGroup"]).trim_start_matches("age"), "gender": r["gender"], "percent": r["viewerPercentage"] })
    }
}

/* --------------------------------- Instagram -------------------------------- */

fn named(v: &Value, name: &str) -> Option<i64> {
    each(&v["data"])
        .iter()
        .find(|m| m["name"] == *name)
        .and_then(figure)
}

async fn instagram(ctx: &Ctx, conn: &Conn, token: &str, post: &str) -> Result<Value, String> {
    let what = [("fields", "media_product_type")];
    let reel = get(ctx, &insta(conn, post), token, &what).await?["media_product_type"] == "REELS";
    let metrics = if reel {
        "views,reach,likes,comments,saved,shares,total_interactions,ig_reels_avg_watch_time,ig_reels_video_view_total_time"
    } else {
        "views,reach,likes,comments,saved,shares,total_interactions,profile_visits,follows"
    };
    let url = format!("{}/insights", insta(conn, post));
    let v = get(ctx, &url, token, &[("metric", metrics)]).await?;
    let of = |name: &str| whole(named(&v, name));
    let mut figures = Vec::new();
    for (key, name) in [
        ("views", "views"),
        ("reach", "reach"),
        ("likes", "likes"),
        ("comments", "comments"),
        ("shares", "shares"),
        ("saves", "saved"),
        ("interactions", "total_interactions"),
        ("profileVisits", "profile_visits"),
        ("followersGained", "follows"),
    ] {
        put(&mut figures, key, of(name));
    }
    // Instagram counts the time in thousandths of a second.
    let average = of("ig_reels_avg_watch_time").map(|ms| ms / 1000.0);
    put(&mut figures, "averageSeconds", average);
    let minutes = of("ig_reels_video_view_total_time").map(|ms| ms / 60_000.0);
    put(&mut figures, "minutes", minutes);
    let url = format!("{}/insights", insta(conn, "me"));
    let mut out = json!({ "figures": figures, "audience": {} });
    let mut notes = vec![
        "Instagram does not tell places and ages for one post. Below are the people who dealt with the whole account this month; it tells them from 100 people on.".to_owned(),
    ];
    for (part, by) in [
        ("countries", "country"),
        ("cities", "city"),
        ("ages", "age,gender"),
    ] {
        let q = [
            ("metric", "engaged_audience_demographics"),
            ("period", "lifetime"),
            ("metric_type", "total_value"),
            ("timeframe", "this_month"),
            ("breakdown", by),
        ];
        match get(ctx, &url, token, &q).await {
            Ok(v) => out["audience"][part] = people(&v),
            Err(e) => notes.push(format!("Instagram did not tell the {part}: {e}")),
        }
    }
    out["notes"] = json!(notes);
    Ok(out)
}

/// The people of an account by place or by age and gender, most first.
fn people(v: &Value) -> Value {
    let rows = each(&v["data"][0]["total_value"]["breakdowns"][0]["results"]);
    let mut rows: Vec<Value> = rows
        .iter()
        .map(|r| {
            let by = &r["dimension_values"];
            json!({ "name": by[0], "gender": by[1], "people": count(&r["value"]) })
        })
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r["people"].as_i64()));
    rows.truncate(25);
    json!(rows)
}

/* --------------------------------- Facebook --------------------------------- */

async fn facebook(ctx: &Ctx, token: &str, post: &str) -> Result<Value, String> {
    let q = [("fields", "attachments{media_type,target{id}}")];
    let v = get(ctx, &graph(post), token, &q).await?;
    let shown = &v["attachments"]["data"][0];
    let video = value_str(&shown["target"]["id"]);
    if video.is_empty() || !value_str(&shown["media_type"]).starts_with("video") {
        return Err("Facebook tells more than likes, comments and shares for videos only.".into());
    }
    let url = format!("{}/video_insights", graph(&video));
    let v = get(ctx, &url, token, &[]).await?;
    let first = |names: &[&str]| whole(names.iter().find_map(|n| named(&v, n)));
    let mut figures = Vec::new();
    for (key, names) in [
        ("views", ["blue_reels_play_count", "total_video_views"]),
        ("plays", ["fb_reels_total_plays", "total_video_play_count"]),
        (
            "reach",
            ["post_impressions_unique", "total_video_views_unique"],
        ),
    ] {
        put(&mut figures, key, first(&names));
    }
    let average = first(&[
        "post_video_avg_time_watched",
        "total_video_avg_time_watched",
    ]);
    put(
        &mut figures,
        "averageSeconds",
        average.map(|ms| ms / 1000.0),
    );
    let all = first(&["post_video_view_time", "total_video_view_total_time"]);
    put(&mut figures, "minutes", all.map(|ms| ms / 60_000.0));
    Ok(json!({
        "figures": figures,
        "regions": watched(&v, "_by_region_id"),
        "ages": watched(&v, "_by_age_bucket_and_gender"),
        "notes": ["Facebook tells the minutes watched by region, not the likes, and only from 100 people on."],
    }))
}

/// The minutes watched by region or by age and gender (`F.25-34`), most first; nothing while Facebook keeps it to itself.
#[allow(clippy::cast_precision_loss)]
fn watched(v: &Value, ending: &str) -> Vec<Value> {
    let metric = each(&v["data"])
        .iter()
        .find(|m| value_str(&m["name"]).ends_with(ending));
    let Some(Value::Object(by)) = metric.map(|m| &m["values"][0]["value"]) else {
        return Vec::new();
    };
    let mut rows: Vec<(&String, i64)> = by
        .iter()
        .filter_map(|(k, n)| Some((k, count(n)?)))
        .collect();
    rows.sort_by_key(|(_, ms)| std::cmp::Reverse(*ms));
    let row = |(name, ms): (&String, i64)| {
        let minutes = ms as f64 / 60_000.0;
        match name.split_once('.') {
            Some((g @ ("F" | "M" | "U"), age)) => {
                json!({ "name": age, "gender": g, "minutes": minutes })
            }
            _ => json!({ "name": name, "minutes": minutes }),
        }
    };
    rows.into_iter().take(25).map(row).collect()
}

/* --------------------------------- LinkedIn --------------------------------- */

async fn linkedin(ctx: &Ctx, conn: &Conn, token: &str, post: &str) -> Result<Value, String> {
    if !company(conn) {
        return Err("LinkedIn tells the figures of a company Page only. Let the connection post as a Page to see them.".into());
    }
    let all = linkedin_figures(ctx, conn, token, &[json!({ "id": post })]).await?;
    let f = all.get(post).unwrap_or(&Value::Null);
    let mut figures = Vec::new();
    for (key, name) in [
        ("impressions", "impressionCount"),
        ("reach", "uniqueImpressionsCount"),
        ("likes", "likeCount"),
        ("comments", "commentCount"),
        ("shares", "shareCount"),
        ("clicks", "clickCount"),
    ] {
        put(&mut figures, key, whole(count(&f[name])));
    }
    // A post without a video has none of these, which is no problem worth telling.
    for (key, kind, per) in [
        ("views", "VIDEO_VIEW", 1.0),
        ("viewers", "VIEWER", 1.0),
        ("minutes", "TIME_WATCHED", 60_000.0),
    ] {
        let url = format!(
            "https://api.linkedin.com/rest/videoAnalytics?q=entity&entity={}&type={kind}&aggregation=ALL",
            crate::storage::encode(post)
        );
        if let Ok(v) = sent(linked(conn, ctx.http.get(ctx.url(&url)), token)).await {
            let n = whole(count(&v["elements"][0]["value"]));
            put(&mut figures, key, n.map(|n| n / per));
        }
    }
    Ok(
        json!({ "figures": figures, "notes": ["LinkedIn does not tell where the people of a post are."] }),
    )
}

/// `{ post }`, the id the post has at its network.
pub async fn work(
    ext: &Integrations,
    records: &Records,
    conn: &mut Conn,
    args: &Value,
) -> Result<Value, String> {
    let post = text(args, "post");
    let fine = |c: char| c.is_ascii_alphanumeric() || "_-:".contains(c);
    if post.is_empty() || post.len() > 200 || !post.chars().all(fine) {
        return Err("Name the post by its id at the network.".into());
    }
    let token = social_sync::token(ext, records, conn).await?;
    read(&ext.ctx, conn, &token, &post).await
}

/// One post, with who tells it.
async fn read(ctx: &Ctx, conn: &Conn, token: &str, post: &str) -> Result<Value, String> {
    let told = match conn.provider.id.as_str() {
        "youtube" => youtube(ctx, token, post).await,
        "instagram" => instagram(ctx, conn, token, post).await,
        "facebook" => facebook(ctx, token, post).await,
        "linkedin" => linkedin(ctx, conn, token, post).await,
        _ => Err(format!("{} tells no more than this.", conn.provider.name)),
    };
    let mut v = told.map_err(explained)?;
    v["network"] = json!(conn.provider.id);
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_tests::{conn, mock, ok};

    fn figure_of(v: &Value, key: &str) -> Option<f64> {
        let all = v["figures"].as_array().unwrap();
        all.iter().find(|f| f["key"] == key)?["value"].as_f64()
    }

    #[tokio::test]
    async fn youtube_tells_likes_by_country() {
        // One mock answers every report, so each names all columns the test looks at.
        let columns = ["country", "views", "likes", "averageViewDuration"];
        let columns = columns.map(|n| json!({ "name": n }));
        let rows = json!([["IN", 90, 12, 21], ["US", 10, 1, 9]]);
        let (ctx, seen) = mock(vec![(
            "/v2/reports",
            ok(json!({ "columnHeaders": columns, "rows": rows })),
        )])
        .await;
        let c = conn("youtube", json!({}), json!({}));
        let v = read(&ctx, &c, "tok", "Da1zAXjMAVc").await.unwrap();
        assert_eq!(v["network"], "youtube");
        assert_eq!(figure_of(&v, "averageSeconds"), Some(21.0));
        assert_eq!(figure_of(&v, "minutes"), None);
        assert_eq!(
            (&v["countries"][0]["name"], &v["countries"][0]["likes"]),
            (&json!("IN"), &json!(12))
        );
        let asked = seen.lock().unwrap();
        assert_eq!(asked.len(), 7);
        assert!(asked.iter().all(|s| s.query.contains("Da1zAXjMAVc")));
        assert!(asked.iter().any(|s| s.query.contains("dimensions=country")));
    }

    #[test]
    fn ages_and_refusals_are_told_in_words() {
        let r = json!({ "ageGroup": "age25-34", "gender": "male", "viewerPercentage": 41.5 });
        let want = json!({ "name": "25-34", "gender": "male", "percent": 41.5 });
        assert_eq!(youtube_row(&r), want);
        assert!(explained("403 no".into()).ends_with(PERMIT));
        assert_eq!(explained("500 no".into()), "500 no");
        assert!(fits("youtube") && !fits("x"));
    }

    #[tokio::test]
    async fn a_part_that_fails_is_a_note() {
        let total = json!({ "columnHeaders": [{ "name": "views" }], "rows": [[5]] });
        let (ctx, _) = mock(vec![]).await;
        let c = conn("youtube", json!({}), json!({}));
        assert!(read(&ctx, &c, "tok", "v").await.is_err());
        assert_eq!(table(&total), [json!({ "views": 5 })]);
        let x = conn("x", json!({}), json!({}));
        assert!(
            read(&ctx, &x, "tok", "1")
                .await
                .unwrap_err()
                .contains("no more")
        );
    }

    #[tokio::test]
    async fn instagram_tells_the_post_and_the_accounts_people() {
        let one = |name: &str, n: i64| json!({ "name": name, "values": [{ "value": n }] });
        let by = |name: &str, n: i64| json!({ "dimension_values": [name], "value": n });
        let people = json!({ "data": [{ "total_value": { "breakdowns": [{ "results": [by("US", 3), by("IN", 140)] }] } }] });
        let figures = json!({ "data": [one("likes", 7), one("ig_reels_avg_watch_time", 4500), one("ig_reels_video_view_total_time", 120_000)] });
        let (ctx, seen) = mock(vec![
            ("/v27.0/m1", ok(json!({ "media_product_type": "REELS" }))),
            ("/v27.0/m2", ok(json!({ "media_product_type": "FEED" }))),
            ("/v27.0/m1/insights", ok(figures)),
            ("/v27.0/m2/insights", ok(json!({ "data": [] }))),
            ("/v27.0/me/insights", ok(people)),
        ])
        .await;
        let c = conn("instagram", json!({}), json!({}));
        let v = read(&ctx, &c, "tok", "m1").await.unwrap();
        assert_eq!(figure_of(&v, "likes"), Some(7.0));
        assert_eq!(figure_of(&v, "averageSeconds"), Some(4.5));
        assert_eq!(figure_of(&v, "minutes"), Some(2.0));
        let first = &v["audience"]["countries"][0];
        assert_eq!(
            (&first["name"], &first["people"]),
            (&json!("IN"), &json!(140))
        );
        let v = read(&ctx, &c, "tok", "m2").await.unwrap();
        assert_eq!(v["figures"], json!([]));
        assert!(
            seen.lock()
                .unwrap()
                .iter()
                .any(|s| s.query.contains("profile_visits"))
        );
    }

    #[tokio::test]
    async fn an_audience_instagram_keeps_is_a_note() {
        let (ctx, _) = mock(vec![
            ("/v27.0/m1", ok(json!({ "media_product_type": "REELS" }))),
            ("/v27.0/m1/insights", ok(json!({ "data": [] }))),
            (
                "/v27.0/me/insights",
                (
                    400,
                    json!({ "error": { "message": "Not enough users" } }),
                    vec![],
                ),
            ),
        ])
        .await;
        let c = conn("instagram", json!({}), json!({}));
        let v = read(&ctx, &c, "tok", "m1").await.unwrap();
        assert_eq!(v["notes"].as_array().unwrap().len(), 4);
    }

    #[tokio::test]
    async fn facebook_tells_minutes_by_region() {
        let post = |kind: &str| {
            ok(
                json!({ "attachments": { "data": [{ "media_type": kind, "target": { "id": "77" } }] } }),
            )
        };
        let told = |name: &str, v: Value| json!({ "name": name, "values": [{ "value": v }] });
        let insights = json!({ "data": [
            told("total_video_views", json!(50)), told("post_video_avg_time_watched", json!(3000)),
            told("total_video_view_time_by_region_id", json!({ "Delhi - India": 60_000, "Uttar Pradesh - India": 180_000 })),
            told("total_video_view_time_by_age_bucket_and_gender", json!({ "F.25-34": 60_000 })),
        ] });
        let (ctx, _) = mock(vec![
            ("/v27.0/9_1", post("video_inline")),
            ("/v27.0/9_2", post("photo")),
            ("/v27.0/77/video_insights", ok(insights)),
        ])
        .await;
        let c = conn("facebook", json!({}), json!({}));
        let v = read(&ctx, &c, "tok", "9_1").await.unwrap();
        assert_eq!(figure_of(&v, "views"), Some(50.0));
        assert_eq!(figure_of(&v, "averageSeconds"), Some(3.0));
        assert_eq!(
            v["regions"][0],
            json!({ "name": "Uttar Pradesh - India", "minutes": 3.0 })
        );
        assert_eq!(
            v["ages"][0],
            json!({ "name": "25-34", "gender": "F", "minutes": 1.0 })
        );
        let why = read(&ctx, &c, "tok", "9_2").await.unwrap_err();
        assert!(why.contains("videos only"), "{why}");
        assert!(watched(&json!({ "data": [] }), "_by_region_id").is_empty());
    }

    #[tokio::test]
    async fn linkedin_tells_a_page() {
        let urn = "urn:li:ugcPost:5";
        let stats = json!({ "elements": [{ "ugcPost": urn, "totalShareStatistics": { "impressionCount": 40, "clickCount": 4 } }] });
        let (ctx, _) = mock(vec![
            ("/rest/organizationalEntityShareStatistics", ok(stats)),
            (
                "/rest/videoAnalytics",
                ok(json!({ "elements": [{ "value": 120_000 }] })),
            ),
        ])
        .await;
        let member = conn("linkedin", json!({}), json!({}));
        let why = read(&ctx, &member, "tok", urn).await.unwrap_err();
        assert!(why.contains("company Page only"), "{why}");
        let mut page = conn("linkedin", json!({ "post_as": "page" }), json!({}));
        page.account.insert("id".into(), json!("7"));
        page.account.insert("kind".into(), json!("page"));
        let v = read(&ctx, &page, "tok", urn).await.unwrap();
        assert_eq!(figure_of(&v, "impressions"), Some(40.0));
        assert_eq!(figure_of(&v, "minutes"), Some(2.0));
    }
}
