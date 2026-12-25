//! What the kept email checks say: figures for a period next to the period before it, and the log with its filters.

use crate::email;
use crate::routes::{manager, member, str_of, today};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get};
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::{civil_from_days, days_from_civil, parse_date};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};

const MODULE: &str = "email-validations";
const PAGE_SIZES: [usize; 4] = [10, 25, 50, 100];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/admin/email-validations/stats", get(stats_route))
        .route("/o/{org}/admin/email-validations/log", get(log_route))
        .route(
            "/o/{org}/admin/email-validations/statuses",
            get(statuses_route),
        )
}

/// Most addresses one question may ask about (a page of a table).
const MOST_ASKED: usize = 200;

/// What the latest check of each address says, `verified`, `risky`, `invalid` or `unknown`; an address nobody checked is
/// left out. `wanted` are the addresses, in any letters.
pub async fn statuses(records: &Records, org: &str, wanted: &[String]) -> ApiResult<Value> {
    if wanted.len() > MOST_ASKED {
        return Err(ApiError::bad_request(format!(
            "Ask about at most {MOST_ASKED} addresses at a time."
        )));
    }
    let emails: Vec<Bson> = wanted
        .iter()
        .map(|e| Bson::String(e.trim().to_lowercase()))
        .collect();
    let found = doc! { "orgId": org, "deletedAt": Bson::Null, "values.email": { "$in": emails } };
    let mut checks = records
        .coll(MODULE)
        .find(found)
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .await?;
    let mut out = Map::new();
    while checks.advance().await? {
        let d: Document = checks.deserialize_current()?;
        let values = d.get_document("values").cloned().unwrap_or_default();
        let (Ok(email), Ok(status)) = (values.get_str("email"), values.get_str("status")) else {
            continue;
        };
        // The newest check is the last one read.
        out.insert(email.to_lowercase(), json!({ "status": status }));
    }
    Ok(json!({ "statuses": out }))
}

#[derive(Deserialize)]
struct Asked {
    #[serde(default)]
    emails: String,
}

async fn statuses_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Asked>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    let wanted: Vec<String> = q
        .emails
        .split(',')
        .filter(|e| !e.trim().is_empty())
        .map(str::to_owned)
        .collect();
    Ok(Json(statuses(&state.records, &org, &wanted).await?))
}

/// The portal a check was asked in; one without is the CRM's (where checks ran first).
fn portal_of(values: &Map<String, Value>) -> &str {
    match str_of(values, "portal") {
        "" => "crm",
        p => p,
    }
}

/// Where a verdict is counted: valid, risky, anything else invalid.
fn slot(values: &Map<String, Value>) -> usize {
    match str_of(values, "verdict") {
        "valid" => 0,
        "risky" => 1,
        _ => 2,
    }
}

/// How many checks a period had, how they went and how many different addresses they were about.
#[derive(Default)]
struct Period<'a> {
    verdicts: [u64; 3],
    addresses: HashSet<&'a str>,
}

impl<'a> Period<'a> {
    fn count(&mut self, values: &'a Map<String, Value>) {
        self.verdicts[slot(values)] += 1;
        self.addresses.insert(str_of(values, "email"));
    }

    fn json(&self) -> Value {
        let [valid, risky, invalid] = self.verdicts;
        json!({ "total": valid + risky + invalid, "unique": self.addresses.len(),
            "verdicts": { "valid": valid, "risky": risky, "invalid": invalid } })
    }
}

/// Figures over the `days` up to `today`, with the same figures for as many days before that (`previous`). Portals
/// come with the busiest first.
pub fn summarize(rows: &[(String, Map<String, Value>)], today: &str, days: i64) -> Value {
    let end = parse_date(today).map_or(0, |(y, m, d)| days_from_civil(y, m, d));
    let start = end - days + 1;
    let day_keys: Vec<String> = (start..=end).map(civil_from_days).collect();
    let (from, before) = (civil_from_days(start), civil_from_days(start - days));
    let mut per_day: BTreeMap<&str, [u64; 3]> = BTreeMap::new();
    let mut portals: BTreeMap<&str, [u64; 3]> = BTreeMap::new();
    let mut failing: BTreeMap<&'static str, u64> = BTreeMap::new();
    let (mut now, mut previous) = (Period::default(), Period::default());
    for (day, values) in rows {
        let day = day.as_str();
        if (before.as_str()..from.as_str()).contains(&day) {
            previous.count(values);
        }
        if !(from.as_str()..=today).contains(&day) {
            continue;
        }
        now.count(values);
        per_day.entry(day).or_default()[slot(values)] += 1;
        portals.entry(portal_of(values)).or_default()[slot(values)] += 1;
        for (key, passed) in email::checks_of(&email::flags_of(values)) {
            if passed == Some(false) {
                *failing.entry(key).or_default() += 1;
            }
        }
    }
    let series = |i: usize| -> Vec<u64> {
        day_keys
            .iter()
            .map(|d| per_day.get(d.as_str()).map_or(0, |c| c[i]))
            .collect()
    };
    let mut board: Vec<Value> = portals
        .iter()
        .map(|(p, c)| json!({ "portal": p, "valid": c[0], "risky": c[1], "invalid": c[2], "total": c.iter().sum::<u64>() }))
        .collect();
    board.sort_by_key(|p| std::cmp::Reverse(p["total"].as_u64()));
    let mut out = now.json();
    out["from"] = json!(from);
    out["to"] = json!(today);
    out["previous"] = previous.json();
    out["days"] = json!(day_keys);
    out["trend"] = json!({ "valid": series(0), "risky": series(1), "invalid": series(2) });
    out["portals"] = json!(board);
    out["failing"] = email::CHECK_KEYS
        .iter()
        .map(|k| json!({ "key": k, "count": failing.get(k).copied().unwrap_or(0) }))
        .collect();
    out
}

#[derive(Deserialize)]
struct StatsQuery {
    days: Option<i64>,
    today: Option<String>,
}

/// The figures of the last `days` (7 to 365, default 30) up to `until`.
pub async fn stats(
    records: &Records,
    org: &str,
    days: Option<i64>,
    until: Option<&str>,
) -> ApiResult<Value> {
    let until = until
        .filter(|t| parse_date(t).is_some())
        .map_or_else(today, str::to_owned);
    let rows: Vec<(String, Map<String, Value>)> = records
        .all(org, MODULE, &Map::new())
        .await?
        .into_iter()
        .map(|r| (day_of(&r).to_owned(), r.values))
        .collect();
    Ok(summarize(&rows, &until, days.unwrap_or(30).clamp(7, 365)))
}

async fn stats_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<StatsQuery>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let out = stats(&state.records, &org, q.days, q.today.as_deref()).await?;
    Ok(Json(out))
}

// ---- The log ----

/// What the log is narrowed to; an empty value does not narrow.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LogQuery {
    /// Part of the address, or of who checked it.
    pub q: String,
    /// The verdict, single or bulk, and the portal: one of each, or more with a comma between.
    pub verdict: String,
    pub mode: String,
    pub portal: String,
    /// First and last day, like 2026-12-31 (UTC, as the figures count days).
    pub from: String,
    pub to: String,
    pub page: usize,
    pub page_size: usize,
}

fn day_of(r: &RecordView) -> &str {
    r.created_at.get(..10).unwrap_or_default()
}

impl LogQuery {
    fn check(&self) -> ApiResult<()> {
        for day in [&self.from, &self.to] {
            if !day.is_empty() && parse_date(day).is_none() {
                return Err(ApiError::bad_request("Write days like 2026-12-31."));
            }
        }
        if !self.from.is_empty() && !self.to.is_empty() && self.from > self.to {
            return Err(ApiError::bad_request("The first day is after the last."));
        }
        if self.page_size != 0 && !PAGE_SIZES.contains(&self.page_size) {
            return Err(ApiError::bad_request("pageSize must be 10, 25, 50 or 100."));
        }
        Ok(())
    }

    fn keeps(&self, r: &RecordView) -> bool {
        let v = &r.values;
        let is = |wanted: &str, has: &str| wanted.is_empty() || wanted.split(',').any(|w| w == has);
        let q = self.q.trim().to_lowercase();
        let found = |key: &str| str_of(v, key).to_lowercase().contains(&q);
        let mode = match str_of(v, "mode") {
            "" => "single",
            m => m,
        };
        (q.is_empty() || found("email") || found("checkedBy"))
            && is(&self.verdict, str_of(v, "verdict"))
            && is(&self.mode, mode)
            && is(&self.portal, portal_of(v))
            && (self.from.is_empty() || self.from.as_str() <= day_of(r))
            && (self.to.is_empty() || day_of(r) <= self.to.as_str())
    }
}

/// A page of the checks, newest first, with every portal that asked for one (to filter by).
pub async fn log(records: &Records, org: &str, query: &LogQuery) -> ApiResult<Value> {
    query.check()?;
    let all = records.all(org, MODULE, &Map::new()).await?;
    let portals: BTreeSet<&str> = all.iter().map(|r| portal_of(&r.values)).collect();
    let found: Vec<&RecordView> = all.iter().rev().filter(|r| query.keeps(r)).collect();
    let size = if query.page_size == 0 {
        25
    } else {
        query.page_size
    };
    let page = query.page.max(1);
    let items: Vec<Value> = found
        .iter()
        .skip((page - 1).saturating_mul(size))
        .take(size)
        .map(|r| r.json())
        .collect();
    Ok(
        json!({ "items": items, "total": found.len(), "page": page, "pageSize": size, "portals": portals }),
    )
}

async fn log_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<LogQuery>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(log(&state.records, &org, &q).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(day: &str, email: &str, verdict: &str, portal: &str) -> (String, Map<String, Value>) {
        let ok = verdict != "invalid";
        let values = json!({ "email": email, "verdict": verdict, "portal": portal, "validSyntax": ok, "acceptsMail": ok,
            "smtpConnected": ok, "deliverable": verdict == "valid" });
        (day.to_owned(), values.as_object().unwrap().clone())
    }

    #[test]
    fn summarizes_a_period_and_the_one_before() {
        let rows = vec![
            row("2026-12-12", "a@x.com", "valid", "admin"),
            row("2026-12-12", "b@x.com", "invalid", "crm"),
            row("2026-12-10", "a@x.com", "risky", ""),
            row("2026-12-05", "c@x.com", "valid", "admin"), // the last day before the period
            row("2026-11-29", "c@x.com", "valid", "admin"), // the first day before it
            row("2026-11-28", "d@x.com", "valid", "admin"), // older than both
            row("2026-12-13", "e@x.com", "valid", "admin"), // after it
        ];
        let s = summarize(&rows, "2026-12-12", 7);
        assert_eq!(s["from"], "2026-12-06");
        assert_eq!(s["total"], 3);
        assert_eq!(s["unique"], 2, "one address was checked twice");
        assert_eq!(
            s["verdicts"],
            json!({ "valid": 1, "risky": 1, "invalid": 1 })
        );
        assert_eq!(
            s["previous"],
            json!({ "total": 2, "unique": 1, "verdicts": { "valid": 2, "risky": 0, "invalid": 0 } })
        );
        assert_eq!(s["days"].as_array().unwrap().len(), 7);
        assert_eq!(s["trend"]["valid"][6], 1);
        assert_eq!(s["trend"]["risky"][4], 1);
        // A check with no portal is the CRM's, which so is the busiest.
        assert_eq!(s["portals"][0]["portal"], "crm");
        assert_eq!(s["portals"][0]["total"], 2);
        let count = |key: &str| {
            let all = s["failing"].as_array().unwrap();
            all.iter().find(|f| f["key"] == key).unwrap()["count"].clone()
        };
        assert_eq!(count("syntax"), 1);
        assert_eq!(count("mailbox-exists"), 1, "the risky one's");
    }

    #[test]
    fn refuses_days_and_sizes_it_cannot_read() {
        let bad = |q: LogQuery| q.check().is_err();
        let text = str::to_owned;
        assert!(bad(LogQuery {
            from: text("yesterday"),
            ..LogQuery::default()
        }));
        assert!(bad(LogQuery {
            from: text("2026-12-02"),
            to: text("2026-12-01"),
            ..LogQuery::default()
        }));
        assert!(bad(LogQuery {
            page_size: 7,
            ..LogQuery::default()
        }));
        assert!(!bad(LogQuery::default()));
    }

    #[test]
    fn keeps_one_or_more_of_each_choice() {
        let row = |verdict: &str| {
            RecordView::from_doc(
                &mongodb::bson::doc! { "_id": "1", "values": { "email": "a@x.com", "verdict": verdict } },
            )
        };
        let query = |verdict: &str| LogQuery {
            verdict: verdict.to_owned(),
            ..LogQuery::default()
        };
        for (asked, valid, risky) in [
            ("", true, true),
            ("valid", true, false),
            ("valid,risky", true, true),
            ("invalid", false, false),
        ] {
            assert_eq!(query(asked).keeps(&row("valid")), valid, "{asked}");
            assert_eq!(query(asked).keeps(&row("risky")), risky, "{asked}");
        }
    }
}
