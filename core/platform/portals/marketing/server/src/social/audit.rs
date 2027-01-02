//! Two questions an AI client is asked every day, each answered in one read: how is an account doing, and what needs
//! a person now. Only what Integrations read from the networks and what the planner holds; nothing is guessed.

use super::accounts::{Account, Post};
use crate::analytics::engagement_rate;
use crate::common::{SNAPSHOTS, every};
use crate::planner::weekday;
use crate::store;
use crate::util::{DAY_MS, day_key, hour_of, instant, now_ms, parse_instant, round1, round2, text};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Posts listed as the best and the weakest, and posts listed for each problem of the planner.
const FEW: usize = 3;
const LISTED: usize = 10;

/// What people did with a post.
fn done(p: &Post) -> i64 {
    [p.likes, p.comments, p.shares].into_iter().flatten().sum()
}

#[allow(clippy::cast_precision_loss)]
fn average(posts: &[&Post], of: impl Fn(&Post) -> i64) -> f64 {
    if posts.is_empty() {
        return 0.0;
    }
    round1(posts.iter().map(|p| of(p)).sum::<i64>() as f64 / posts.len() as f64)
}

fn shown(p: &Post) -> Value {
    let words: String = p.text.chars().take(120).collect();
    json!({ "text": words, "url": p.url, "at": instant(p.at), "likes": p.likes, "comments": p.comments,
        "shares": p.shares, "views": p.views })
}

/// The hours of the week whose posts did best: at least two posts in the hour.
fn best_hours(posts: &[&Post], offset: i64) -> Vec<Value> {
    let mut by: BTreeMap<(i64, u32), Vec<&Post>> = BTreeMap::new();
    for p in posts {
        let slot = (weekday(p.at, offset), hour_of(p.at, offset));
        by.entry(slot).or_default().push(p);
    }
    let mut rows: Vec<((i64, u32), usize, f64)> = by
        .into_iter()
        .filter(|(_, all)| all.len() >= 2)
        .map(|(slot, all)| (slot, all.len(), average(&all, done)))
        .collect();
    rows.sort_by(|a, b| b.2.total_cmp(&a.2));
    rows.into_iter()
        .take(FEW)
        .map(|((day, hour), posts, engagement)| {
            json!({ "weekday": day, "time": format!("{hour:02}:00"), "posts": posts, "engagement": engagement })
        })
        .collect()
}

/// What is wrong, in sentences a person can act on.
fn findings(a: &Account, current: &[&Post], earlier: &[&Post], days: i64, now: i64) -> Vec<String> {
    let mut out = Vec::new();
    if a.status != "connected" {
        out.push(format!(
            "The connection is not working ({}). {} Authorize it again in Integrations.",
            a.status, a.error
        ));
    }
    let Some(newest) = current.iter().map(|p| p.at).max() else {
        out.push(format!("No post of the last {days} days was read."));
        return out;
    };
    let quiet = (now - newest) / DAY_MS;
    if quiet >= 7 {
        out.push(format!("The newest post is {quiet} days old."));
    }
    if i64::try_from(current.len())
        .unwrap_or(i64::MAX)
        .saturating_mul(7)
        < days.saturating_mul(3)
    {
        out.push("Fewer than 3 posts a week went out.".into());
    }
    let (is, was) = (average(current, done), average(earlier, done));
    if !earlier.is_empty() && is < was * 0.8 {
        out.push(format!(
            "Engagement per post fell from {was} to {is} compared with the {days} days before."
        ));
    }
    if current.iter().filter(|p| done(p) == 0).count() * 2 > current.len() {
        out.push("More than half the posts got no like, comment or share.".into());
    }
    out
}

/// The followers at the first and the last count noted in the window.
async fn followers_change(
    records: &Records,
    org: &str,
    channel: Option<&str>,
    since: &str,
) -> ApiResult<Option<f64>> {
    let Some(channel) = channel else {
        return Ok(None);
    };
    let filter = doc! { "orgId": org, "account": channel, "day": { "$gte": since } };
    let snapshots = records.db.collection::<Document>(SNAPSHOTS);
    let found = snapshots.find(filter);
    let rows: Vec<Document> = found.sort(doc! { "day": 1 }).await?.try_collect().await?;
    let count = |d: &Document| match d.get("followers") {
        Some(Bson::Double(n)) => Some(*n),
        Some(Bson::Int64(n)) => i32::try_from(*n).ok().map(f64::from),
        Some(Bson::Int32(n)) => Some(f64::from(*n)),
        _ => None,
    };
    let first = rows.first().and_then(count);
    Ok(first.zip(rows.last().and_then(count)).map(|(a, b)| b - a))
}

/// How the connected accounts did in the last `days` days, beside the same days before them.
pub async fn audit(
    records: &Records,
    org: &str,
    network: &str,
    days: i64,
    now: i64,
) -> ApiResult<Value> {
    let days = days.clamp(7, 180);
    let offset = crate::api_planner::clock(records, org).await?;
    let since = now - days * DAY_MS;
    let mut accounts = Vec::new();
    for a in store::find::<Account>(records, org, doc! {}).await? {
        let a = a.data;
        if !network.is_empty() && a.network != network {
            continue;
        }
        let which =
            doc! { "data.connection": &a.connection, "data.at": { "$gte": since - days * DAY_MS } };
        let rows = store::find::<Post>(records, org, which).await?;
        let (mut current, earlier): (Vec<&Post>, Vec<&Post>) =
            rows.iter().map(|r| &r.data).partition(|p| p.at >= since);
        current.sort_by_key(|p| std::cmp::Reverse(done(p)));
        let total: i64 = current.iter().map(|p| done(p)).sum();
        #[allow(clippy::cast_precision_loss)]
        let (per_week, rate) = (
            round1(current.len() as f64 * 7.0 / days as f64),
            engagement_rate(
                total as f64,
                i64::try_from(current.len()).unwrap_or(0),
                a.followers.unwrap_or(0) as f64,
            ),
        );
        let weakest: Vec<Value> = current
            .iter()
            .rev()
            .take(current.len().saturating_sub(FEW).min(FEW))
            .map(|p| shown(p))
            .collect();
        let from = day_key(since, offset);
        let change = followers_change(records, org, a.channel.as_deref(), &from);
        accounts.push(json!({
            "network": a.network, "name": a.title(), "status": a.status,
            "followers": a.followers, "followersChange": change.await?.map(round2),
            "posts": current.len(), "postsBefore": earlier.len(), "postsPerWeek": per_week,
            "averageLikes": average(&current, |p| p.likes.unwrap_or(0)),
            "averageComments": average(&current, |p| p.comments.unwrap_or(0)),
            "averageViews": average(&current, |p| p.views.unwrap_or(0)),
            "engagementRatePercent": rate,
            "best": current.iter().take(FEW).map(|p| shown(p)).collect::<Vec<_>>(),
            "weakest": weakest,
            "bestHours": best_hours(&current, offset),
            "findings": findings(&a, &current, &earlier, days, now),
        }));
    }
    let note = accounts
        .is_empty()
        .then_some("No such account is connected. Connect it in Integrations.");
    Ok(json!({ "days": days, "accounts": accounts, "note": note }))
}

fn brief(p: &RecordView) -> Value {
    let v = |k: &str| text(&p.values, k);
    json!({ "id": p.id, "title": v("title"), "network": v("network"), "status": v("status"),
        "scheduledAt": v("scheduledAt"), "error": v("error") })
}

/// What needs a person now: accounts that stopped working, posts that failed or will not go out by themselves, what
/// goes out in the next two days and what waits for an answer.
pub async fn monitor(records: &Records, org: &str, now: i64) -> ApiResult<Value> {
    let offset = crate::api_planner::clock(records, org).await?;
    let soon = day_key(now + 7 * DAY_MS, offset);
    let accounts: Vec<Value> = store::find::<Account>(records, org, doc! {})
        .await?
        .into_iter()
        .map(|r| r.data)
        .filter(|a| {
            let ending = a.expires.as_deref().is_some_and(|e| e <= soon.as_str());
            a.status != "connected" || !a.error.is_empty() || ending
        })
        .map(|a| {
            json!({ "network": a.network, "name": a.title(), "status": a.status, "error": a.error,
                "accessExpires": a.expires })
        })
        .collect();
    let posts = every(records, org, "posts").await?;
    let is = |p: &RecordView, any: &[&str]| {
        text(&p.values, "status").is_some_and(|s| any.contains(&s.as_str()))
    };
    let at = |p: &RecordView| {
        text(&p.values, "scheduledAt")
            .as_deref()
            .and_then(parse_instant)
    };
    let window = now - 3 * DAY_MS..=now + 2 * DAY_MS;
    let some = |all: Vec<&RecordView>| json!({ "count": all.len(), "first": all.into_iter().take(LISTED).map(brief).collect::<Vec<_>>() });
    let failed = posts.iter().filter(|p| is(p, &["failed"])).collect();
    let next = posts
        .iter()
        .filter(|p| is(p, &["scheduled", "queued"]) && at(p).is_none_or(|t| t <= now + 2 * DAY_MS))
        .collect();
    // A time on a draft is only a plan: nothing sends it.
    let stuck = posts
        .iter()
        .filter(|p| {
            is(p, &["draft", "pending-approval"]) && at(p).is_some_and(|t| window.contains(&t))
        })
        .collect();
    let mut unanswered: BTreeMap<String, i64> = BTreeMap::new();
    for m in every(records, org, "inbox").await? {
        if text(&m.values, "status").as_deref() == Some("open") {
            *unanswered
                .entry(text(&m.values, "network").unwrap_or_default())
                .or_default() += 1;
        }
    }
    let guard = crate::api_planner::publishing(records, org).await?;
    Ok(json!({
        "publishingStopped": guard.paused.then_some(guard.reason),
        "accountsToFix": accounts,
        "failedPosts": some(failed),
        "goingOutWithin48Hours": some(next),
        "timedButWillNotGoOut": some(stuck),
        "unansweredByNetwork": unanswered,
    }))
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct AuditArgs {
    /// "instagram", "facebook", "threads", "linkedin", "x" or "youtube"; left out: every connected account.
    #[serde(default)]
    network: String,
    /// The last how many days, from 7 to 180; 30 when left out.
    #[serde(default)]
    days: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Nothing {}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "audit_social_account",
            "An audit of the connected social accounts (for example \"audit my Instagram\"): followers and their change, how often they post, average likes, comments and views, engagement rate, the best and weakest posts, the best hours and what is wrong, beside the same number of days before. The best posts are the ones worth boosting; Marketing cannot start a paid boost.",
            |c: ToolCall, a: AuditArgs| async move {
                let (records, days) = (&c.state.records, a.days.unwrap_or(30));
                audit(records, &c.org, &a.network, days, now_ms()).await
            },
        ),
        McpTool::read(
            "monitor_marketing",
            "What needs a person now: accounts to reconnect, failed posts, posts going out within 48 hours, posts that have a time but are still drafts and will not go out, unanswered comments and messages, and whether publishing is stopped.",
            |c: ToolCall, _: Nothing| async move { monitor(&c.state.records, &c.org, now_ms()).await },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{ORG, world};

    #[tokio::test]
    async fn an_account_is_audited_and_what_waits_is_listed() {
        let w = world().await;
        let records = &w.h.records;
        let now = now_ms();
        let channel = w
            .seed(
                "channels",
                json!({ "name": "Acme", "type": "social", "status": "connected" }),
            )
            .await;
        let account = Account {
            connection: "c1".into(),
            network: "instagram".into(),
            name: "acme".into(),
            status: "reconnect".into(),
            followers: Some(100),
            channel: Some(channel.clone()),
            expires: Some("2000-01-01".into()),
            ..Account::default()
        };
        store::once(records, ORG, "c1", account, "test")
            .await
            .unwrap();
        let post = |n: i64, ago: i64, likes: i64| Post {
            connection: "c1".into(),
            network: "instagram".into(),
            post: n.to_string(),
            at: now - ago * DAY_MS,
            likes: Some(likes),
            ..Post::default()
        };
        // Two posts now that did badly, one before that did well; then enough to tell the weakest apart.
        for (n, ago, likes) in [(1, 10, 0), (2, 10, 0), (3, 11, 0), (4, 12, 1), (5, 40, 50)] {
            store::once(records, ORG, &n.to_string(), post(n, ago, likes), "test")
                .await
                .unwrap();
        }
        let snapshots = records.db.collection::<Document>(SNAPSHOTS);
        for (id, ago, followers) in [("a", 20, Bson::Double(90.0)), ("b", 1, Bson::Int64(100))] {
            snapshots
                .insert_one(doc! { "_id": id, "orgId": ORG, "account": &channel,
                "day": day_key(now - ago * DAY_MS, 0), "followers": followers })
                .await
                .unwrap();
        }
        let v = audit(records, ORG, "instagram", 30, now).await.unwrap();
        let a = &v["accounts"][0];
        assert_eq!((&a["posts"], &a["postsBefore"]), (&json!(4), &json!(1)));
        assert_eq!(a["followersChange"], 10.0);
        assert_eq!(a["best"][0]["likes"], 1);
        assert_eq!(a["weakest"].as_array().unwrap().len(), 1);
        assert_eq!(a["bestHours"][0]["posts"], 2);
        assert_eq!(a["findings"].as_array().unwrap().len(), 5, "{a}");
        let none = audit(records, ORG, "x", 30, now).await.unwrap();
        assert!(none["note"].is_string());
        // Nothing posted in a short window is said as such.
        let quiet = audit(records, ORG, "", 7, now).await.unwrap();
        assert_eq!(
            quiet["accounts"][0]["findings"].as_array().unwrap().len(),
            2
        );

        let soon = instant(now + DAY_MS);
        for (title, status) in [
            ("Lost", "failed"),
            ("Next", "scheduled"),
            ("Forgotten", "draft"),
        ] {
            w.seed("posts", json!({ "title": title, "network": "x", "text": "Hi", "status": status, "scheduledAt": soon }))
                .await;
        }
        w.seed(
            "inbox",
            json!({ "message": "Price?", "kind": "comment", "network": "instagram", "status": "open" }),
        )
        .await;
        let m = monitor(records, ORG, now).await.unwrap();
        assert_eq!(m["accountsToFix"][0]["name"], "acme");
        assert_eq!(m["failedPosts"]["first"][0]["title"], "Lost");
        assert_eq!(m["goingOutWithin48Hours"]["count"], 1);
        assert_eq!(m["timedButWillNotGoOut"]["first"][0]["title"], "Forgotten");
        assert_eq!(m["unansweredByNetwork"]["instagram"], 1);

        w.seed(
            "campaigns",
            json!({ "name": "Diwali", "channel": "social", "status": "completed",
            "spend": 1500, "budget": 2000, "startDate": day_key(now, 0) }),
        )
        .await;
        w.seed(
            "campaigns",
            json!({ "name": "Sent", "channel": "email", "status": "completed",
            "spend": 5, "sentAt": instant(now) }),
        )
        .await;
        let c = crate::spend::costs(records, ORG, 5, now).await.unwrap();
        assert_eq!(c["months"].as_array().unwrap().len(), 5);
        assert_eq!(c["totalCampaignSpendInr"], 1505.0);

        let mut mcp = w.h.mcp().await;
        for tool in [
            "audit_social_account",
            "monitor_marketing",
            "get_marketing_costs",
        ] {
            let v = mcp.call(tool, json!({ "org": ORG })).await.unwrap();
            assert!(v.is_object(), "{tool}");
        }
        w.h.drop().await;
    }
}
