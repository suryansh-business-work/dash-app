//! The funnel of a part of the contacts: one lead type, one source, or both together.

use crate::analytics::{self, Journey, window};
use crate::common::{STAGE_MOVES, every, refuse, viewer};
use crate::util::{day_key, day_start, parse_instant, percent, text};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::calendar::{add_days, each_day};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// Contacts nobody gave a type or a source.
const NONE: &str = "none";

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Ask {
    /// The first day a contact was added, yyyy-MM-dd.
    from: String,
    /// The last day, yyyy-MM-dd; at most 366 days later.
    to: String,
    /// Minutes the days are ahead of UTC; the organization's clock when left out.
    tz: Option<i64>,
    /// One lead type as the CRM writes it, "none" for contacts without one, empty for all.
    lead_type: String,
    /// One source of the contact-origins list, "none" for contacts without one, empty for all.
    origin: String,
}

fn part(c: &RecordView, key: &str) -> String {
    text(&c.values, key).unwrap_or_else(|| NONE.into())
}

/// How many each group has and how many of them became customers, biggest first.
fn groups(cohort: &[&RecordView], key: &str) -> Vec<Value> {
    let mut by: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    for c in cohort {
        let e = by.entry(part(c, key)).or_default();
        e.0 += 1;
        e.1 += i64::from(text(&c.values, "stage").as_deref() == Some("converted"));
    }
    let mut rows: Vec<_> = by.into_iter().collect();
    rows.sort_by_key(|(_, (n, _))| std::cmp::Reverse(*n));
    rows.into_iter()
        .map(|(k, (n, won))| {
            json!({ "key": k, "contacts": n, "converted": won, "conversion": percent(won, n) })
        })
        .collect()
}

async fn funnel(records: &Records, org: &str, q: &Ask) -> ApiResult<Value> {
    window(&q.from, &q.to).map_err(refuse)?;
    let tz = match q.tz {
        Some(tz) => tz,
        None => crate::api_planner::clock(records, org).await?,
    };
    let at = |day: &str| day_start(day, tz).unwrap_or_default();
    let (start, end) = (at(&q.from), at(&add_days(&q.to, 1)));
    let contacts = every(records, org, "contacts").await?;
    let choices = |key: &str| {
        let mut all: Vec<String> = contacts.iter().map(|c| part(c, key)).collect();
        all.sort_by_key(|c| (c == NONE, c.to_lowercase()));
        all.dedup();
        all
    };
    let is = |want: &str, have: String| want.is_empty() || want == have;
    let cohort: Vec<&RecordView> = contacts
        .iter()
        .filter(|c| parse_instant(&c.created_at).is_some_and(|t| (start..end).contains(&t)))
        .filter(|c| is(&q.lead_type, part(c, "leadType")) && is(&q.origin, part(c, "origin")))
        .collect();
    let moves: Vec<Document> = records
        .db
        .collection::<Document>(STAGE_MOVES)
        .find(doc! { "orgId": org })
        .await?
        .try_collect()
        .await?;
    let mut by: HashMap<&str, Vec<&Document>> = HashMap::new();
    for m in &moves {
        let of = m.get_str("contact").unwrap_or_default();
        by.entry(of).or_default().push(m);
    }
    let of = |c: &RecordView| by.get(c.id.as_str()).map_or(&[][..], Vec::as_slice);
    let stage = |m: &'_ Document, k: &str| m.get_str(k).unwrap_or("new").to_owned();
    let passed: Vec<(String, Vec<(String, String)>)> = cohort
        .iter()
        .map(|c| {
            let moves = of(c).iter().map(|m| (stage(m, "from"), stage(m, "to")));
            let now = text(&c.values, "stage").unwrap_or_else(|| "new".into());
            (now, moves.collect())
        })
        .collect();
    let journeys: Vec<Journey> = passed
        .iter()
        .map(|(now, moves)| Journey {
            stage: now,
            moves: moves
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .collect(),
        })
        .collect();
    let hours: Vec<(String, f64)> = cohort
        .iter()
        .flat_map(|c| of(c))
        .filter_map(|m| Some((m.get_str("from").ok()?.to_owned(), m.get_f64("hours").ok()?)))
        .collect();
    let lost = journeys.iter().filter(|j| j.stage == "lost").count();
    let days = each_day(&q.from, &q.to);
    let mut daily: BTreeMap<&str, i64> = days.iter().map(|d| (d.as_str(), 0)).collect();
    for c in &cohort {
        let day = day_key(parse_instant(&c.created_at).unwrap_or_default(), tz);
        if let Some(n) = daily.get_mut(day.as_str()) {
            *n += 1;
        }
    }
    let stages: Vec<Value> = analytics::time_in_stage(&hours)
        .into_iter()
        .map(|(s, h)| json!({ "stage": s, "hours": h }))
        .collect();
    Ok(json!({
        "from": q.from, "to": q.to, "leadType": q.lead_type, "origin": q.origin, "contacts": cohort.len(), "lost": lost,
        "steps": analytics::funnel(&journeys), "timeInStage": stages, "byType": groups(&cohort, "leadType"),
        "bySource": groups(&cohort, "origin"), "days": days, "daily": daily.values().collect::<Vec<_>>(),
        "choices": { "leadTypes": choices("leadType"), "origins": choices("origin") },
    }))
}

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/analytics/funnel", get(route))
}

async fn route(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Ask>,
) -> ApiResult<Json<Value>> {
    viewer(&st, &h, &org).await?;
    Ok(Json(funnel(&st.records, &org, &q).await?))
}

pub fn tools() -> Vec<McpTool> {
    vec![McpTool::read(
        "get_contact_funnel",
        "How far the contacts added in a range of days got: the funnel's steps, the hours in each stage, and each lead type and source with its share of customers. Can be narrowed to one lead type, one source or both.",
        |c: ToolCall, q: Ask| async move { funnel(&c.state.records, &c.org, &q).await },
    )]
}
