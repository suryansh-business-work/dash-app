//! Marketing analytics (overview, funnel, content, social, contacts, automation) and the dashboard's insights.

use crate::analytics::{self, Facts, Journey};
use crate::api_links::{clicks_by_link, link_titles};
use crate::common::{RUNS, SNAPSHOTS, STAGE_MOVES, every, refuse, viewer};
use crate::util::{
    DAY_MS, day_key, day_start, hour_of, int, list, now_ms, num, parse_instant, percent, text,
};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::calendar::{add_days, each_day, weekday};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics", get(analytics_route))
        .route("/o/{org}/insights", get(insights_route))
}

#[derive(Deserialize)]
struct AnalyticsQuery {
    from: String,
    to: String,
    /// Comma separated; empty means every network.
    networks: Option<String>,
    tz: Option<i64>,
}

fn engagement(p: &RecordView) -> f64 {
    ["likes", "comments", "shares"]
        .iter()
        .map(|k| num(&p.values, k).unwrap_or(0.0))
        .sum()
}

fn tally<'a>(items: impl Iterator<Item = String> + 'a) -> Vec<Value> {
    let mut m: BTreeMap<String, i64> = BTreeMap::new();
    for i in items {
        *m.entry(i).or_default() += 1;
    }
    let mut v: Vec<(String, i64)> = m.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.into_iter()
        .map(|(k, n)| json!({ "key": k, "count": n }))
        .collect()
}

async fn docs(records: &Records, coll: &str, filter: Document) -> ApiResult<Vec<Document>> {
    Ok(records
        .db
        .collection::<Document>(coll)
        .find(filter)
        .limit(100_000)
        .await?
        .try_collect()
        .await?)
}

#[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
async fn analytics_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<AnalyticsQuery>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let days = analytics::window(&q.from, &q.to).map_err(refuse)?;
    let tz = q.tz.unwrap_or(330);
    let records = &state.records;
    let nets: Vec<String> = q
        .networks
        .as_deref()
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .collect();
    let on_net = |n: Option<String>| nets.is_empty() || n.is_some_and(|n| nets.contains(&n));
    let start = day_start(&q.from, tz).unwrap_or(0);
    let end = day_start(&add_days(&q.to, 1), tz).unwrap_or(i64::MAX);
    let day_of = |s: &str| {
        parse_instant(s)
            .filter(|ms| (start..end).contains(ms))
            .map(|ms| day_key(ms, tz))
    };
    let range = each_day(&q.from, &q.to);
    let index: HashMap<&str, usize> = range
        .iter()
        .enumerate()
        .map(|(i, d)| (d.as_str(), i))
        .collect();

    // Social: accounts, posts and engagement.
    let accounts: Vec<RecordView> = every(records, &org, "channels")
        .await?
        .into_iter()
        .filter(|a| text(&a.values, "network").is_some() && on_net(text(&a.values, "network")))
        .collect();
    let followers: f64 = accounts
        .iter()
        .map(|a| num(&a.values, "followers").unwrap_or(0.0))
        .sum();
    let snaps = docs(records, SNAPSHOTS, doc! { "orgId": &org }).await?;
    let mut growth = 0.0;
    let mut account_rows = Vec::new();
    let all_posts = every(records, &org, "posts").await?;
    let posts: Vec<(String, &RecordView)> = all_posts
        .iter()
        .filter(|p| {
            text(&p.values, "status").as_deref() == Some("published")
                && on_net(text(&p.values, "network"))
        })
        .filter_map(|p| {
            text(&p.values, "publishedAt")
                .and_then(|d| day_of(&d))
                .map(|d| (d, p))
        })
        .collect();
    for a in &accounts {
        let s: Vec<(String, f64)> = snaps
            .iter()
            .filter(|d| d.get_str("account") == Ok(a.id.as_str()))
            .filter_map(|d| {
                Some((
                    d.get_str("day").ok()?.to_owned(),
                    d.get_f64("followers").ok()?,
                ))
            })
            .collect();
        let g = analytics::follower_growth(&s, &q.from, &q.to);
        growth += g;
        let mine: Vec<&RecordView> = posts
            .iter()
            .filter(|(_, p)| text(&p.values, "account").as_deref() == Some(a.id.as_str()))
            .map(|(_, p)| *p)
            .collect();
        let e: f64 = mine.iter().map(|p| engagement(p)).sum();
        let f = num(&a.values, "followers").unwrap_or(0.0);
        account_rows.push(json!({
            "id": a.id, "name": text(&a.values, "name"), "network": text(&a.values, "network"), "handle": text(&a.values, "handle"),
            "followers": f, "growth": g, "history": analytics::followers_daily(&s, &range), "posts": mine.len(), "engagement": e,
            "engagementRate": analytics::engagement_rate(e, i64::try_from(mine.len()).unwrap_or(0), f), "status": text(&a.values, "status"),
        }));
    }
    let total_engagement: f64 = posts.iter().map(|(_, p)| engagement(p)).sum();
    let views: f64 = posts
        .iter()
        .map(|(_, p)| num(&p.values, "views").unwrap_or(0.0))
        .sum();
    let mut daily_engagement = vec![0.0; range.len()];
    let mut daily_posts = vec![0_i64; range.len()];
    for (d, p) in &posts {
        if let Some(i) = index.get(d.as_str()) {
            daily_engagement[*i] += engagement(p);
            daily_posts[*i] += 1;
        }
    }
    let mut by_network: BTreeMap<String, (i64, f64)> = BTreeMap::new();
    for (_, p) in &posts {
        let e = by_network
            .entry(text(&p.values, "network").unwrap_or_default())
            .or_default();
        e.0 += 1;
        e.1 += engagement(p);
    }
    let network_rows: Vec<Value> = by_network
        .iter()
        .map(|(n, (count, e))| {
            let f: f64 = accounts.iter().filter(|a| text(&a.values, "network").as_deref() == Some(n.as_str())).map(|a| num(&a.values, "followers").unwrap_or(0.0)).sum();
            json!({ "network": n, "posts": count, "engagement": e, "engagementRate": analytics::engagement_rate(*e, *count, f) })
        })
        .collect();
    let mut top: Vec<&(String, &RecordView)> = posts.iter().collect();
    top.sort_by(|a, b| engagement(b.1).total_cmp(&engagement(a.1)));
    let top_posts: Vec<Value> = top
        .iter()
        .take(10)
        .map(|(d, p)| {
            let f = accounts.iter().find(|a| text(&p.values, "account").as_deref() == Some(a.id.as_str())).and_then(|a| num(&a.values, "followers")).unwrap_or(0.0);
            json!({ "id": p.id, "title": text(&p.values, "title"), "network": text(&p.values, "network"), "day": d, "engagement": engagement(p), "rate": analytics::post_rate(engagement(p), f), "views": num(&p.values, "views"), "postUrl": text(&p.values, "postUrl") })
        })
        .collect();
    let hours: Vec<(usize, f64)> = posts
        .iter()
        .filter_map(|(_, p)| {
            text(&p.values, "publishedAt")
                .and_then(|s| parse_instant(&s))
                .map(|ms| (hour_of(ms, tz) as usize, engagement(p)))
        })
        .collect();
    let weekdays: Vec<(usize, f64)> = posts
        .iter()
        .filter_map(|(d, p)| weekday(d).map(|w| (w as usize, engagement(p))))
        .collect();
    let (by_hour, best_hour) = analytics::best_slot(&hours, 24);
    let (by_weekday, best_weekday) = analytics::best_slot(&weekdays, 7);
    let inbox = every(records, &org, "inbox").await?;
    let inbox_window: Vec<&RecordView> = inbox
        .iter()
        .filter(|i| {
            on_net(text(&i.values, "network"))
                && text(&i.values, "receivedAt")
                    .and_then(|d| day_of(&d))
                    .is_some()
        })
        .collect();
    let flagged = inbox_window
        .iter()
        .filter(|i| i.values.get("flagged") == Some(&Value::Bool(true)))
        .count();

    // Content.
    let content = every(records, &org, "content").await?;
    let content_window: Vec<&RecordView> = content
        .iter()
        .filter(|c| text(&c.values, "publishDate").is_some_and(|d| q.from <= d && d <= q.to))
        .collect();

    // Links.
    let (clicks, per_link) = clicks_by_link(records, &org, start, end).await?;
    let titles = link_titles(records, &org).await?;
    let mut busiest: Vec<(&String, &i64)> = per_link.iter().collect();
    busiest.sort_by(|a, b| b.1.cmp(a.1));
    let mut daily_clicks = vec![0_i64; range.len()];
    for c in &clicks {
        if let Some(i) = index.get(day_key(c.at, tz).as_str()) {
            daily_clicks[*i] += 1;
        }
    }

    // Contacts and the funnel.
    let contacts = every(records, &org, "contacts").await?;
    let cohort: Vec<&RecordView> = contacts
        .iter()
        .filter(|c| day_of(&c.created_at).is_some())
        .collect();
    let mut daily_contacts = vec![0_i64; range.len()];
    for c in &cohort {
        if let Some(i) = day_of(&c.created_at).and_then(|d| index.get(d.as_str()).copied()) {
            daily_contacts[i] += 1;
        }
    }
    let moves = docs(records, STAGE_MOVES, doc! { "orgId": &org }).await?;
    let mut by_contact: HashMap<&str, Vec<(&str, &str)>> = HashMap::new();
    for m in &moves {
        if let (Ok(c), Ok(to)) = (m.get_str("contact"), m.get_str("to")) {
            by_contact
                .entry(c)
                .or_default()
                .push((m.get_str("from").unwrap_or("new"), to));
        }
    }
    let journeys: Vec<Journey> = cohort
        .iter()
        .map(|c| Journey {
            stage: c
                .values
                .get("stage")
                .and_then(Value::as_str)
                .unwrap_or("new"),
            moves: by_contact.get(c.id.as_str()).cloned().unwrap_or_default(),
        })
        .collect();
    let stage_hours: Vec<(String, f64)> = moves
        .iter()
        .filter(|m| m.get_i64("at").is_ok_and(|at| (start..end).contains(&at)))
        .filter_map(|m| Some((m.get_str("from").ok()?.to_owned(), m.get_f64("hours").ok()?)))
        .collect();
    let converted = cohort
        .iter()
        .filter(|c| text(&c.values, "stage").as_deref() == Some("converted"))
        .count();

    // Automation.
    let run_docs = docs(
        records,
        RUNS,
        doc! { "orgId": &org, "startedAt": { "$gte": start, "$lt": end } },
    )
    .await?;
    let count = |s: &str| {
        i64::try_from(
            run_docs
                .iter()
                .filter(|r| r.get_str("status") == Ok(s))
                .count(),
        )
        .unwrap_or(0)
    };
    let (completed, partial, failed) = (count("completed"), count("partial"), count("failed"));
    let enrollments = every(records, &org, "enrollments").await?;
    let tasks = every(records, &org, "tasks").await?;
    let tasks_window: Vec<&RecordView> = tasks
        .iter()
        .filter(|t| day_of(&t.created_at).is_some())
        .collect();
    let campaigns = every(records, &org, "campaigns").await?;
    let sum = |k: &str| {
        campaigns
            .iter()
            .map(|c| int(&c.values, k).unwrap_or(0))
            .sum::<i64>()
    };
    let (recipients, opens, camp_clicks) = (sum("recipients"), sum("opens"), sum("clicks"));

    let empty = posts.is_empty()
        && cohort.is_empty()
        && clicks.is_empty()
        && run_docs.is_empty()
        && content_window.is_empty();
    Ok(Json(json!({
        "from": q.from, "to": q.to, "days": days, "empty": empty, "series": { "days": range, "engagement": daily_engagement, "posts": daily_posts, "clicks": daily_clicks, "contacts": daily_contacts },
        "overview": {
            "followers": followers, "followerGrowth": growth, "posts": posts.len(), "engagement": total_engagement,
            "engagementRate": analytics::engagement_rate(total_engagement, i64::try_from(posts.len()).unwrap_or(0), followers),
            "views": views, "linkClicks": clicks.len(), "newContacts": cohort.len(), "converted": converted, "flaggedComments": flagged,
            "emailOpenRate": percent(opens, recipients), "emailClickRate": percent(camp_clicks, recipients),
        },
        "funnel": { "steps": analytics::funnel(&journeys), "timeInStage": analytics::time_in_stage(&stage_hours).into_iter().map(|(s, h)| json!({ "stage": s, "hours": h })).collect::<Vec<_>>() },
        "content": {
            "topPosts": top_posts, "byNetwork": network_rows,
            "byHour": by_hour, "bestHour": best_hour, "byWeekday": by_weekday, "bestWeekday": best_weekday,
            "byStatus": tally(content_window.iter().map(|c| text(&c.values, "status").unwrap_or_default())),
            "byFormat": tally(content_window.iter().map(|c| text(&c.values, "format").unwrap_or_default())),
        },
        "social": {
            "accounts": account_rows,
            "sentiment": tally(inbox_window.iter().map(|i| text(&i.values, "sentiment").unwrap_or_else(|| "unknown".into()))),
            "inboxByStatus": tally(inbox_window.iter().map(|i| text(&i.values, "status").unwrap_or_default())),
        },
        "contacts": {
            "byOrigin": tally(cohort.iter().map(|c| text(&c.values, "origin").unwrap_or_else(|| "other".into()))),
            "byStage": tally(contacts.iter().map(|c| text(&c.values, "stage").unwrap_or_else(|| "new".into()))),
            "byCity": tally(cohort.iter().filter_map(|c| text(&c.values, "city"))).into_iter().take(10).collect::<Vec<_>>(),
            "total": contacts.len(),
            "withEmail": contacts.iter().filter(|c| text(&c.values, "email").is_some()).count(),
            "withPhone": contacts.iter().filter(|c| text(&c.values, "phone").is_some()).count(),
            "optedOut": contacts.iter().filter(|c| !list(&c.values, "optedOut").is_empty()).count(),
        },
        "automation": {
            "runs": run_docs.len(), "completed": completed, "partial": partial, "failed": failed,
            "successRate": analytics::success_rate(completed, partial, failed),
            "ai": crate::spend::report(records, &org, start, end).await?,
            "byWorkflow": tally(run_docs.iter().map(|r| r.get_str("workflow").unwrap_or_default().to_owned())),
            "enrollments": tally(enrollments.iter().map(|e| text(&e.values, "status").unwrap_or_default())),
            "tasks": tally(tasks_window.iter().map(|t| format!("{}:{}", text(&t.values, "kind").unwrap_or_default(), text(&t.values, "status").unwrap_or_default()))),
        },
        "links": busiest.iter().take(5).map(|(id, n)| json!({ "id": id, "label": titles.get(*id), "clicks": n })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
struct InsightsQuery {
    tz: Option<i64>,
}

/// The dashboard's "worth acting on" list, the publishing pipeline and the busiest links of the last 30 days.
async fn insights_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<InsightsQuery>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&state, &headers, &org).await?;
    let records = &state.records;
    let tz = q.tz.unwrap_or(330);
    let now = now_ms();
    let posts = every(records, &org, "posts").await?;
    let accounts = every(records, &org, "channels").await?;
    let inbox = every(records, &org, "inbox").await?;
    let open: Vec<&RecordView> = inbox
        .iter()
        .filter(|i| text(&i.values, "status").as_deref() == Some("open"))
        .collect();
    let campaigns = every(records, &org, "campaigns").await?;
    let status_of = |p: &RecordView| text(&p.values, "status").unwrap_or_default();
    let today = day_key(now, tz);
    let from = add_days(&today, -29);
    let range = each_day(&from, &today);
    let index: HashMap<&str, usize> = range
        .iter()
        .enumerate()
        .map(|(i, d)| (d.as_str(), i))
        .collect();
    let mut daily = vec![0.0; range.len()];
    let mut by_network: BTreeMap<String, f64> = BTreeMap::new();
    for p in posts.iter().filter(|p| status_of(p) == "published") {
        if let Some(i) = text(&p.values, "publishedAt")
            .and_then(|s| parse_instant(&s))
            .and_then(|ms| index.get(day_key(ms, tz).as_str()).copied())
        {
            daily[i] += engagement(p);
            *by_network
                .entry(network_name(
                    &text(&p.values, "network").unwrap_or_default(),
                ))
                .or_default() += engagement(p);
        }
    }
    let n = |v: usize| i64::try_from(v).unwrap_or(0);
    let facts = Facts {
        failed_posts: n(posts.iter().filter(|p| status_of(p) == "failed").count()),
        accounts_attention: n(accounts
            .iter()
            .filter(|a| {
                matches!(
                    text(&a.values, "status").as_deref(),
                    Some("reconnect" | "error")
                )
            })
            .count()),
        connected_accounts: n(accounts
            .iter()
            .filter(|a| {
                text(&a.values, "network").is_some()
                    && text(&a.values, "status").as_deref() == Some("connected")
            })
            .count()),
        campaigns_failed: n(campaigns
            .iter()
            .filter(|c| text(&c.values, "status").as_deref() == Some("failed"))
            .count()),
        approvals_waiting: n(every(records, &org, "approvals")
            .await?
            .iter()
            .filter(|a| text(&a.values, "status").as_deref() == Some("pending"))
            .count()),
        inbox_flagged: n(open
            .iter()
            .filter(|i| i.values.get("flagged") == Some(&Value::Bool(true)))
            .count()),
        inbox_unassigned: n(open
            .iter()
            .filter(|i| text(&i.values, "assignee").is_none())
            .count()),
        inbox_mine: n(open
            .iter()
            .filter(|i| {
                text(&i.values, "assignee").is_some_and(|a| a.eq_ignore_ascii_case(&who.email))
            })
            .count()),
        upcoming_posts: n(posts
            .iter()
            .filter(|p| {
                status_of(p) == "scheduled"
                    && text(&p.values, "scheduledAt")
                        .and_then(|s| parse_instant(&s))
                        .is_some_and(|t| t > now)
            })
            .count()),
        engagement_daily: daily,
        recipients: campaigns
            .iter()
            .map(|c| int(&c.values, "recipients").unwrap_or(0))
            .sum(),
        opens: campaigns
            .iter()
            .map(|c| int(&c.values, "opens").unwrap_or(0))
            .sum(),
        clicks: campaigns
            .iter()
            .map(|c| int(&c.values, "clicks").unwrap_or(0))
            .sum(),
        by_network: by_network.into_iter().collect(),
        days: 30,
    };
    let pipeline = [
        "draft",
        "pending-approval",
        "scheduled",
        "queued",
        "published",
        "failed",
    ]
    .map(|s| json!({ "status": s, "count": posts.iter().filter(|p| status_of(p) == s).count() }));
    let (_, per_link) = clicks_by_link(records, &org, now - 30 * DAY_MS, now + 1).await?;
    let titles = link_titles(records, &org).await?;
    let mut busiest: Vec<(&String, &i64)> = per_link.iter().collect();
    busiest.sort_by(|a, b| b.1.cmp(a.1));
    Ok(Json(json!({
        "insights": analytics::insights(&facts),
        "pipeline": pipeline,
        "links": busiest.iter().take(5).map(|(id, n)| json!({ "id": id, "label": titles.get(*id), "clicks": n })).collect::<Vec<_>>(),
    })))
}

pub fn network_name(n: &str) -> String {
    match n {
        "instagram" => "Instagram",
        "facebook" => "Facebook",
        "threads" => "Threads",
        "youtube" => "YouTube",
        "linkedin" => "LinkedIn",
        "x" => "X",
        other => other,
    }
    .to_owned()
}
