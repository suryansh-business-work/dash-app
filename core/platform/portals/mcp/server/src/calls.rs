//! The log of calls: every portal tells each tool call (`<portal>.mcp-calls.created`) with who, app, tool and outcome,
//! never its arguments or its answer, at most how long those were.

use crate::prices::{self, Prices, tokens};
use crate::store::{CALLS, KEEP_CALLS_DAYS, USED, coll, iso};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::calendar::{add_days, each_day};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::http::{AppState, limited};
use portal_engine::records::Records;
use portal_engine::tenancy::ORGS;
use serde_json::{Value, json};
use std::collections::HashMap;

pub const LAST_PAGE: u64 = 100_000;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/mcp/calls", get(list))
        .route("/o/{org}/mcp/usage", get(usage))
}

/// Keeps one call, and remembers when its connection was last used.
pub async fn keep(records: &Records, ev: &Envelope) -> Result<(), String> {
    let db = &records.db;
    let fail = |e: mongodb::error::Error| e.to_string();
    // The operator's client may name an organization that does not exist.
    if coll(db, ORGS)
        .find_one(doc! { "_id": &ev.org_id })
        .await
        .map_err(fail)?
        .is_none()
    {
        return Ok(());
    }
    let v = &ev.data["values"];
    let text = |k: &str| {
        v[k].as_str()
            .map_or(Bson::Null, |s| Bson::String(s.to_owned()))
    };
    let at = DateTime::parse_rfc3339_str(&ev.occurred_at).unwrap_or_else(|_| DateTime::now());
    coll(db, CALLS)
        .update_one(
            doc! { "_id": &ev.id },
            doc! { "$setOnInsert": {
                "org": &ev.org_id, "at": at, "portal": &ev.source, "email": &ev.actor, "tool": text("tool"),
                "kind": text("kind"), "module": text("module"), "reason": text("reason"), "error": text("error"),
                "client": text("client"), "connection": text("connection"), "ok": v["ok"] == true,
                "operator": v["operator"] == true, "ms": v["ms"].as_i64().unwrap_or(0),
                "askedChars": v["askedChars"].as_i64(), "answerChars": v["answerChars"].as_i64(),
            } },
        )
        .upsert(true)
        .await
        .map_err(fail)?;
    if let Some(connection) = v["connection"].as_str() {
        coll(db, USED)
            .update_one(
                doc! { "_id": connection },
                doc! { "$max": { "at": at }, "$set": { "org": &ev.org_id } },
            )
            .upsert(true)
            .await
            .map_err(fail)?;
    }
    Ok(())
}

/// Which calls a question is about.
#[derive(Debug, Default, Clone)]
pub struct Ask {
    /// Only this person's: a plain member, or an owner looking at one person.
    pub email: Option<String>,
    pub portal: Option<String>,
    pub tool: Option<String>,
    pub connection: Option<String>,
    /// Only calls that worked (`true`) or failed.
    pub ok: Option<bool>,
    /// read, write or confirm.
    pub kind: Option<String>,
}

impl Ask {
    fn filter(&self, org: &str) -> Document {
        let mut f = doc! { "org": org };
        for (k, v) in [
            ("email", &self.email),
            ("portal", &self.portal),
            ("tool", &self.tool),
            ("connection", &self.connection),
            ("kind", &self.kind),
        ] {
            if let Some(v) = v {
                f.insert(k, v);
            }
        }
        if let Some(ok) = self.ok {
            f.insert("ok", ok);
        }
        f
    }
}

/// One page of calls, newest first, with how many there are.
pub async fn page(
    records: &Records,
    org: &str,
    ask: &Ask,
    page: u64,
    size: i64,
) -> ApiResult<(Vec<Value>, u64)> {
    let filter = ask.filter(org);
    let calls = coll(&records.db, CALLS);
    let total = calls.count_documents(filter.clone()).await?;
    let rows: Vec<Document> = calls
        .find(filter)
        .sort(doc! { "at": -1, "_id": 1 })
        .skip((page.max(1) - 1).saturating_mul(size.unsigned_abs()))
        .limit(size)
        .await?
        .try_collect()
        .await?;
    let items = rows
        .iter()
        .map(|d| {
            let s = |k: &str| d.get_str(k).ok();
            json!({ "id": s("_id"), "at": d.get_datetime("at").ok().map(|t| iso(*t)), "portal": s("portal"),
                "person": s("email"), "client": s("client"), "connection": s("connection"), "tool": s("tool"),
                "kind": s("kind"), "module": s("module"), "reason": s("reason"), "error": s("error"),
                "ok": d.get_bool("ok").unwrap_or(false), "operator": d.get_bool("operator").unwrap_or(false),
                "ms": d.get_i64("ms").unwrap_or(0) })
        })
        .collect();
    Ok((items, total))
}

/// Who asks: the signed-in person, and whether they see everyone's calls.
async fn viewer(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<(String, bool)> {
    let (user, access) = state.org(headers, org).await?;
    let all = !limited(&user, &access);
    Ok((user.email, all))
}

fn ask(q: &HashMap<String, String>, me: String, all: bool) -> Ask {
    let get = |k: &str| q.get(k).filter(|v| !v.is_empty()).cloned();
    Ask {
        email: if all { get("person") } else { Some(me) },
        portal: get("portal"),
        tool: get("tool"),
        connection: get("connection"),
        ok: match q.get("result").map(String::as_str) {
            Some("ok") => Some(true),
            Some("failed") => Some(false),
            _ => None,
        },
        kind: get("kind"),
    }
}

async fn list(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let (me, all) = viewer(&state, &headers, &org).await?;
    let number = |k: &str| q.get(k).and_then(|v| v.parse::<u64>().ok());
    let size = match number("pageSize") {
        Some(10) => 10,
        Some(50) => 50,
        Some(100) => 100,
        _ => 25,
    };
    let at = number("page").unwrap_or(1).clamp(1, LAST_PAGE);
    let (items, total) = page(&state.records, &org, &ask(&q, me, all), at, size).await?;
    Ok(Json(
        json!({ "items": items, "total": total, "page": at, "pageSize": size, "all": all, "keptDays": KEEP_CALLS_DAYS }),
    ))
}

/// The days a question is over: 7, 30 or 90.
pub fn span(days: i64) -> i64 {
    if matches!(days, 7 | 90) { days } else { 30 }
}

async fn usage(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let (me, all) = viewer(&state, &headers, &org).await?;
    let days = span(q.get("days").and_then(|d| d.parse().ok()).unwrap_or(30));
    let mut v = figures(&state.records, &org, &ask(&q, me, all), days).await?;
    v["all"] = json!(all);
    Ok(Json(v))
}

/// A group of calls as the pipeline counts it. `read` and `written` are about how many tokens the model read (the
/// answers) and wrote (the arguments) in the `measured` calls: those whose portal told their length.
fn counted(d: &Document, prices: &Prices) -> Value {
    let count = |k: &str| d.get_i64(k).unwrap_or(0);
    let (read, written) = (tokens(count("answer")), tokens(count("asked")));
    json!({ "calls": count("calls"), "failed": count("failed"), "ms": d.get_f64("ms").unwrap_or(0.0).round(),
        "measured": count("measured"), "read": read, "written": written, "cost": prices.cost(read, written) })
}

fn group(by: impl Into<Bson>, top: i64) -> Bson {
    let failed = doc! { "$cond": ["$ok", 0_i64, 1_i64] };
    let sum = |field: &str| doc! { "$sum": { "$ifNull": [field, 0_i64] } };
    let measured = doc! { "$cond": [{ "$gte": ["$answerChars", 0_i64] }, 1_i64, 0_i64] };
    let stages: [Document; 3] = [
        doc! { "$group": { "_id": by.into(), "calls": { "$sum": 1_i64 }, "failed": { "$sum": failed },
        "ms": { "$avg": "$ms" }, "asked": sum("$askedChars"), "answer": sum("$answerChars"),
        "measured": { "$sum": measured } } },
        doc! { "$sort": { "calls": -1, "_id": 1 } },
        doc! { "$limit": top },
    ];
    Bson::Array(stages.into_iter().map(Bson::Document).collect())
}

/// Calls, failures, people and time over the last `days` days (UTC), per day and by tool, person, portal and app.
pub async fn figures(records: &Records, org: &str, ask: &Ask, days: i64) -> ApiResult<Value> {
    let today: String = iso(DateTime::now()).chars().take(10).collect();
    let from = add_days(&today, 1 - days);
    let since = DateTime::parse_rfc3339_str(format!("{from}T00:00:00Z"))
        .unwrap_or_else(|_| DateTime::now());
    let mut filter = ask.filter(org);
    filter.insert("at", doc! { "$gte": since });
    let day = doc! { "$dateToString": { "format": "%Y-%m-%d", "date": "$at" } };
    let facets: Vec<Document> = coll(&records.db, CALLS)
        .aggregate([
            doc! { "$match": filter },
            doc! { "$facet": {
                "all": group(Bson::Null, 1),
                "days": group(day, 100),
                "tools": group(doc! { "portal": "$portal", "tool": "$tool" }, 10),
                "people": group("$email", 10),
                "portals": group("$portal", 30),
                "clients": group("$client", 10),
                "everyone": [{ "$group": { "_id": "$email" } }, { "$count": "n" }],
            } },
        ])
        .await?
        .try_collect()
        .await?;
    let prices = prices::of(records, org).await?;
    let counted = |d: &Document| counted(d, &prices);
    let rows = |k: &str| -> Vec<Document> {
        let list = facets.first().and_then(|f| f.get_array(k).ok());
        list.into_iter()
            .flatten()
            .filter_map(Bson::as_document)
            .cloned()
            .collect()
    };
    let named = |k: &str| -> Vec<Value> {
        rows(k)
            .iter()
            .map(|d| {
                let mut v = counted(d);
                v["name"] = json!(d.get_str("_id").unwrap_or("Unknown"));
                v
            })
            .collect()
    };
    let by_day = rows("days");
    let per_day: Vec<Value> = each_day(&from, &today)
        .iter()
        .map(|day| {
            let row = by_day.iter().find(|d| d.get_str("_id") == Ok(day));
            let mut v = counted(row.unwrap_or(&Document::new()));
            v["day"] = json!(day);
            v
        })
        .collect();
    let mut total = counted(rows("all").first().unwrap_or(&Document::new()));
    let people = rows("everyone")
        .first()
        .and_then(|d| d.get_i32("n").ok())
        .unwrap_or(0);
    total["people"] = json!(people);
    let tools: Vec<Value> = rows("tools")
        .iter()
        .map(|d| {
            let mut v = counted(d);
            let id = d.get_document("_id").cloned().unwrap_or_default();
            v["portal"] = json!(id.get_str("portal").ok());
            v["name"] = json!(id.get_str("tool").ok());
            v
        })
        .collect();
    Ok(
        json!({ "days": days, "total": total, "perDay": per_day, "tools": tools, "people": named("people"),
        "portals": named("portals"), "clients": named("clients"), "currency": prices.currency }),
    )
}
