//! Deleting a part of the tracking data for good: the events, the visits or both, between two days or of one source.
//! First a count of what would go, then the deletion of exactly that: when something changed in between, nothing is
//! deleted and the new count is asked for.

use crate::access::{Right, holder};
use crate::audit;
use crate::history::reason_of;
use crate::period::{DAY_MS, day_start, iso, parse_instant};
use crate::settings;
use crate::store::{self, EVENTS, SESSIONS, int, ms, s};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

const WHAT: &str = "deleting tracking data";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics/stored-sources", get(sources))
        .route("/o/{org}/analytics/bulk-delete/count", post(preview))
        .route("/o/{org}/analytics/bulk-delete", post(delete))
}

/// Which part is meant: at least a day or a source.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Part {
    /// The first day, YYYY-MM-DD, in the organization's time zone.
    pub from: String,
    /// The last day.
    pub to: String,
    /// A source's id.
    pub source: String,
    pub events: bool,
    pub visits: bool,
}

/// A part that was counted: what it held, and until when.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Counted {
    pub until: String,
    pub events: u64,
    pub visits: u64,
}

impl Part {
    /// The filters of the events and of the visits; None for what stays.
    fn filters(
        &self,
        org: &str,
        offset: i64,
        until: i64,
    ) -> Result<[Option<Document>; 2], FieldErrors> {
        let mut e = FieldErrors::new();
        let mut day = |key: &str, text: &str| {
            let text = text.trim();
            let at = day_start(text, offset);
            if !text.is_empty() && at.is_none() {
                e.insert(key.into(), "Use a day like 2026-12-31.".into());
            }
            at
        };
        let (from, to) = (day("from", &self.from), day("to", &self.to));
        if let (Some(a), Some(b)) = (from, to)
            && a > b
        {
            e.insert("to".into(), "The last day is before the first.".into());
        }
        let source = self.source.trim();
        if e.is_empty() && from.is_none() && to.is_none() && source.is_empty() {
            e.insert(
                "from".into(),
                "Choose a first day, a last day or a source.".into(),
            );
        }
        if !self.events && !self.visits {
            e.insert("events".into(), "Choose events, visits or both.".into());
        }
        if !e.is_empty() {
            return Err(e);
        }
        let mut span = doc! { "$lte": DateTime::from_millis(until) };
        if let Some(from) = from {
            span.insert("$gte", DateTime::from_millis(from));
        }
        if let Some(to) = to {
            span.insert("$lt", DateTime::from_millis(to + DAY_MS));
        }
        let of = |wanted: bool, field: &str| {
            wanted.then(|| {
                let mut f = doc! { "orgId": org };
                f.insert(field, span.clone());
                if !source.is_empty() {
                    f.insert("sourceId", source);
                }
                f
            })
        };
        Ok([of(self.events, "occurredAt"), of(self.visits, "startedAt")])
    }
}

async fn first_and_last(
    db: &Database,
    name: &str,
    field: &str,
    f: &Document,
) -> Result<Option<(i64, i64)>, mongodb::error::Error> {
    let mut ends = Vec::new();
    for order in [1, -1] {
        let mut sort = Document::new();
        sort.insert(field, order);
        let one = store::coll(db, name).find_one(f.clone()).sort(sort).await?;
        ends.extend(one.map(|d| ms(&d, field)));
    }
    Ok(ends.first().copied().zip(ends.last().copied()))
}

/// How much is in that part, and when the first and last of it happened; nothing is deleted.
pub async fn count_of(db: &Database, org: &str, part: &Part) -> ApiResult<Value> {
    let offset = settings::offset_for(db, org).await?;
    let until = store::now();
    let [events, visits] = part
        .filters(org, offset, until)
        .map_err(ApiError::invalid)?;
    let mut out =
        json!({ "until": iso(until), "events": 0, "visits": 0, "first": null, "last": null });
    let (mut first, mut last) = (i64::MAX, 0);
    for (key, name, field, f) in [
        ("events", EVENTS, "occurredAt", events),
        ("visits", SESSIONS, "startedAt", visits),
    ] {
        let Some(f) = f else { continue };
        out[key] = json!(store::coll(db, name).count_documents(f.clone()).await?);
        if let Some((a, b)) = first_and_last(db, name, field, &f).await? {
            first = first.min(a);
            last = last.max(b);
        }
    }
    if last > 0 {
        out["first"] = json!(iso(first));
        out["last"] = json!(iso(last));
    }
    Ok(out)
}

/// Deletes a counted part for good, with who and why in the audit trail.
pub async fn delete_of(
    records: &Records,
    org: &str,
    by: &str,
    part: &Part,
    counted: &Counted,
    reason: &str,
) -> ApiResult<Value> {
    let reason = reason_of(reason)?;
    let db = &records.db;
    let until = parse_instant(&counted.until)
        .filter(|at| *at <= store::now())
        .ok_or_else(|| ApiError::bad_request("Count what would be deleted first."))?;
    let offset = settings::offset_for(db, org).await?;
    let [events, visits] = part
        .filters(org, offset, until)
        .map_err(ApiError::invalid)?;
    let parts = [
        (EVENTS, events, counted.events),
        (SESSIONS, visits, counted.visits),
    ];
    let mut held = 0;
    for (name, f, said) in &parts {
        let now = match f {
            Some(f) => store::coll(db, name).count_documents(f.clone()).await?,
            None => 0,
        };
        if now != *said {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "This changed since it was counted. Count it again, then delete.",
            ));
        }
        held += now;
    }
    if held == 0 {
        return Err(ApiError::not_found("There is nothing like that to delete."));
    }
    let mut gone = [0, 0];
    for (i, (name, f, _)) in parts.into_iter().enumerate() {
        if let Some(f) = f {
            gone[i] = store::coll(db, name).delete_many(f).await?.deleted_count;
        }
    }
    let deleted = json!({ "events": gone[0], "visits": gone[1] });
    let told = json!({
        "from": part.from, "to": part.to, "source": part.source, "events": gone[0], "visits": gone[1], "reason": reason,
    });
    let about = ("bulk", "A part of the tracking data");
    audit::publish(records, org, by, "tracking-data.deleted", about, told).await;
    Ok(deleted)
}

/// Every source that has stored events, also the ones that were deleted since.
pub async fn sources_of(records: &Records, org: &str) -> ApiResult<Value> {
    let rows: Vec<Document> = store::coll(&records.db, EVENTS)
        .aggregate([
            doc! { "$match": { "orgId": org } },
            doc! { "$group": { "_id": "$sourceId", "events": { "$sum": 1_i64 } } },
            doc! { "$sort": { "events": -1 } },
        ])
        .await?
        .try_collect()
        .await?;
    let named: Vec<Document> = records
        .coll("sources")
        .find(doc! { "orgId": org })
        .await?
        .try_collect()
        .await?;
    let named: HashMap<String, String> = named
        .iter()
        .map(|d| {
            let name = d.get_document("values").map(|v| s(v, "name"));
            (s(d, "_id"), name.unwrap_or_default())
        })
        .collect();
    let list: Vec<Value> = rows
        .iter()
        .filter(|d| d.get_str("_id").is_ok_and(|id| !id.is_empty()))
        .map(|d| {
            let id = s(d, "_id");
            let name = named.get(&id).filter(|n| !n.is_empty());
            json!({ "id": id, "name": name.cloned().unwrap_or_else(|| format!("Deleted source {id}")), "events": int(d, "events") })
        })
        .collect();
    Ok(json!({ "sources": list }))
}

async fn sources(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    holder(&state, &headers, &org, Right::Delete, WHAT).await?;
    Ok(Json(sources_of(&state.records, &org).await?))
}

async fn preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(part): Json<Part>,
) -> ApiResult<Json<Value>> {
    holder(&state, &headers, &org, Right::Delete, WHAT).await?;
    Ok(Json(count_of(&state.records.db, &org, &part).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteBody {
    part: Part,
    counted: Counted,
    #[serde(default)]
    reason: String,
}

async fn delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<DeleteBody>,
) -> ApiResult<Json<Value>> {
    let user = holder(&state, &headers, &org, Right::Delete, WHAT).await?;
    let (by, records) = (&user.email, &state.records);
    Ok(Json(
        delete_of(records, &org, by, &b.part, &b.counted, &b.reason).await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_a_day_or_a_source_of_something() {
        let errors = |p: Part| {
            let e = p.filters("acme", 0, 5).unwrap_err();
            e.into_keys().collect::<Vec<_>>()
        };
        assert_eq!(errors(Part::default()), ["events", "from"]);
        let both = Part {
            events: true,
            visits: true,
            ..Part::default()
        };
        assert_eq!(errors(both.clone()), ["from"]);
        let typed = |from: &str, to: &str| Part {
            from: from.into(),
            to: to.into(),
            ..both.clone()
        };
        assert_eq!(errors(typed("12/01/2026", "x")), ["from", "to"]);
        assert_eq!(errors(typed("2026-12-02", "2026-12-01")), ["to"]);
        let [events, visits] = typed("2026-12-01", "2026-12-02")
            .filters("acme", 60, i64::MAX / 2)
            .unwrap();
        let span = events.unwrap().get_document("occurredAt").unwrap().clone();
        assert_eq!(iso(ms(&span, "$gte")), "2026-11-30T23:00:00Z");
        assert_eq!(iso(ms(&span, "$lt")), "2026-12-02T23:00:00Z");
        assert_eq!(visits.unwrap().get_str("orgId"), Ok("acme"));
        let one = Part {
            source: "s-1".into(),
            visits: true,
            ..Part::default()
        };
        let [events, visits] = one.filters("acme", 0, 5).unwrap();
        assert!(events.is_none());
        assert_eq!(visits.unwrap().get_str("sourceId"), Ok("s-1"));
    }
}
