//! Support's dashboard: what waits right now, and how a period of days went next to the same number of days before it.
//! Every number that is a list of records is counted with the very filters its tile opens the list with, so a number and
//! the list behind it cannot differ.

use crate::routes::{person, settings};
use crate::rules::{self, now_ms, percent};
use crate::table::{self, Filter};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::calendar::{add_days, month_length, parse_month, shift_month};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// A number over a list: its id and label, the module it counts, the page with that list, and the filters as the
/// page's address has them (`$period` is the chosen days, `$untilToday` everything up to today).
struct Tile {
    id: &'static str,
    label: &'static str,
    hint: &'static str,
    module: &'static str,
    section: &'static str,
    filters: &'static [(&'static str, &'static str)],
}

const fn tile(
    id: &'static str,
    label: &'static str,
    hint: &'static str,
    module: &'static str,
    section: &'static str,
    filters: &'static [(&'static str, &'static str)],
) -> Tile {
    Tile {
        id,
        label,
        hint,
        module,
        section,
        filters,
    }
}

const NOW: [Tile; 9] = [
    tile(
        "alerts",
        "Urgent alerts",
        "Calls for help that are not resolved",
        "sos-alerts",
        "sos",
        &[("status", "open,acknowledged")],
    ),
    tile(
        "open",
        "Open tickets",
        "Open, or waiting for the customer",
        "tickets",
        "tickets",
        &[("status", "open,waiting-on-customer")],
    ),
    tile(
        "urgent",
        "Urgent open",
        "High and urgent tickets still open",
        "tickets",
        "tickets",
        &[("status", "open"), ("priority", "high,urgent")],
    ),
    tile(
        "overdue",
        "Past response time",
        "Open tickets due a reply today or earlier",
        "tickets",
        "tickets",
        &[("status", "open"), ("dueBy", "$untilToday")],
    ),
    tile(
        "unresolved",
        "Past time to resolve",
        "Tickets not finished when promised",
        "tickets",
        "tickets",
        &[
            ("status", "open,waiting-on-customer"),
            ("resolution", "overdue"),
        ],
    ),
    tile(
        "callbacks",
        "Callbacks to make",
        "Customers waiting for a call",
        "callbacks",
        "callbacks",
        &[("status", "pending")],
    ),
    tile(
        "chats",
        "Chats waiting",
        "Live chats nobody has picked up",
        "chats",
        "live-chat",
        &[("status", "waiting")],
    ),
    tile(
        "problems",
        "Problems to review",
        "Reported problems not yet resolved",
        "problems",
        "problems",
        &[("status", "open,in-review")],
    ),
    tile(
        "questions",
        "New questions",
        "Questions waiting to become an FAQ",
        "faq-submissions",
        "faq-submissions",
        &[("status", "new")],
    ),
];

const PERIOD: [Tile; 8] = [
    tile(
        "opened",
        "Tickets opened",
        "",
        "tickets",
        "tickets",
        &[("createdAt", "$period")],
    ),
    tile(
        "resolved",
        "Tickets resolved",
        "",
        "tickets",
        "tickets",
        &[("status", "resolved,closed"), ("resolvedAt", "$period")],
    ),
    tile(
        "late",
        "Tickets finished late",
        "",
        "tickets",
        "tickets",
        &[
            ("status", "resolved,closed"),
            ("resolvedAt", "$period"),
            ("resolution", "late"),
        ],
    ),
    tile(
        "called",
        "Callbacks made",
        "",
        "callbacks",
        "callbacks",
        &[("contactedAt", "$period")],
    ),
    // The chat page lists chats by status only, so this number opens nothing.
    tile(
        "chatted",
        "Chats started",
        "",
        "chats",
        "",
        &[("createdAt", "$period")],
    ),
    tile(
        "reported",
        "Problems reported",
        "",
        "problems",
        "problems",
        &[("createdAt", "$period")],
    ),
    tile(
        "asked",
        "Questions asked",
        "",
        "faq-submissions",
        "faq-submissions",
        &[("createdAt", "$period")],
    ),
    tile(
        "alarmed",
        "Urgent alerts raised",
        "",
        "sos-alerts",
        "sos",
        &[("createdAt", "$period")],
    ),
];

/// One filter out of an address, the way the pages read it: several values with commas, two ends with `..`.
fn filter_of(field: &str, text: &str) -> Filter {
    let many = |sep: &str| Some(text.split(sep).map(str::to_owned).collect());
    let (op, value, values) = if text.contains("..") {
        ("between", None, many(".."))
    } else if text.contains(',') {
        ("in", None, many(","))
    } else {
        ("eq", Some(text.to_owned()), None)
    };
    Filter {
        field: field.into(),
        op: op.into(),
        value,
        values,
    }
}

impl Tile {
    fn filled(&self, from: &str, to: &str, today: &str) -> Vec<(&'static str, String)> {
        let fill = |text: &str| match text {
            "$period" => format!("{from}..{to}"),
            "$untilToday" => format!("..{today}"),
            other => other.to_owned(),
        };
        self.filters.iter().map(|(f, t)| (*f, fill(t))).collect()
    }

    async fn count(
        &self,
        records: &Records,
        org: &str,
        filters: &[(&str, String)],
        offset: i64,
    ) -> ApiResult<u64> {
        let asked = filters.iter().map(|(f, t)| filter_of(f, t)).collect();
        table::count(records, org, self.module, asked, offset).await
    }

    fn json(&self, filters: &[(&str, String)], value: u64) -> Value {
        let all: Map<String, Value> = filters
            .iter()
            .map(|(f, t)| ((*f).to_owned(), json!(t)))
            .collect();
        let section = Some(self.section).filter(|s| !s.is_empty());
        json!({ "id": self.id, "label": self.label, "hint": self.hint, "value": value, "section": section, "filters": all })
    }
}

/// `[from, to]` as instants in the organization's zone, the end left out.
fn bounds(from: &str, to: &str, offset: i64) -> (i64, i64) {
    let start = |day: &str| {
        rules::parse_ms(&format!("{day}T00:00:00Z")).unwrap_or_default() - offset * 60_000
    };
    (start(from), start(&add_days(to, 1)))
}

async fn rows(
    records: &Records,
    module: &str,
    pipeline: Vec<Document>,
) -> ApiResult<Vec<Document>> {
    let mut cursor = records.coll(module).aggregate(pipeline).await?;
    let mut all = Vec::new();
    while cursor.advance().await? {
        all.push(cursor.deserialize_current()?);
    }
    Ok(all)
}

fn whole(d: &Document, key: &str) -> u64 {
    let n = match d.get(key) {
        Some(Bson::Int32(n)) => i64::from(*n),
        Some(Bson::Int64(n)) => *n,
        _ => 0,
    };
    u64::try_from(n).unwrap_or(0)
}

/// An average to one decimal, or null without anything to average.
fn average(d: &Document, key: &str) -> Option<f64> {
    d.get_f64(key).ok().map(|n| (n * 10.0).round() / 10.0)
}

/// A time the portal wrote as text, as a date; null when there is none.
fn moment(field: &str) -> Document {
    doc! { "$dateFromString": { "dateString": format!("$values.{field}"), "onError": Bson::Null, "onNull": Bson::Null } }
}

fn minutes_to(field: &str) -> Document {
    doc! { "$avg": { "$divide": [{ "$subtract": [moment(field), "$createdAt"] }, 60_000] } }
}

fn when(test: Document) -> Document {
    doc! { "$sum": { "$cond": [test, 1, 0] } }
}

fn is_set(field: &str) -> Document {
    doc! { "$ne": [{ "$ifNull": [format!("$values.{field}"), Bson::Null] }, Bson::Null] }
}

/// Reply times, satisfaction and what the tickets opened in `[start, end)` were about.
async fn quality(records: &Records, org: &str, start: i64, end: i64) -> ApiResult<Value> {
    let mine = doc! { "$match": {
        "orgId": org, "deletedAt": Bson::Null,
        "createdAt": { "$gte": DateTime::from_millis(start), "$lt": DateTime::from_millis(end) },
    } };
    let on_time = doc! { "$and": [
        is_set("firstResponseAt"),
        { "$lte": [moment("firstResponseAt"), moment("firstResponseDue")] },
    ] };
    let sums = doc! { "$group": {
        "_id": Bson::Null,
        "tickets": { "$sum": 1 },
        "due": when(is_set("firstResponseDue")),
        "replied": when(is_set("firstResponseAt")),
        "onTime": when(doc! { "$and": [is_set("firstResponseDue"), on_time] }),
        "firstReply": minutes_to("firstResponseAt"),
        "solving": minutes_to("resolvedAt"),
        "rated": when(doc! { "$gte": ["$values.rating", 1] }),
        "happy": when(doc! { "$gte": ["$values.rating", 4] }),
        "stars": { "$avg": { "$cond": [{ "$gte": ["$values.rating", 1] }, "$values.rating", Bson::Null] } },
    } };
    let found = rows(records, "tickets", vec![mine.clone(), sums]).await?;
    let all = found.into_iter().next().unwrap_or_default();
    let mut parts = Map::new();
    for field in ["status", "priority", "category", "channel"] {
        let pipeline = vec![
            mine.clone(),
            doc! { "$group": { "_id": format!("$values.{field}"), "n": { "$sum": 1 } } },
            doc! { "$sort": { "n": -1, "_id": 1 } },
        ];
        let list: Vec<Value> = rows(records, "tickets", pipeline)
            .await?
            .iter()
            .map(|r| json!({ "key": r.get_str("_id").unwrap_or_default(), "count": whole(r, "n") }))
            .collect();
        parts.insert(field.into(), Value::Array(list));
    }
    let of = |key| whole(&all, key);
    Ok(json!({
        "onTime": percent(of("onTime"), of("due")),
        "due": of("due"),
        "replied": of("replied"),
        "firstReplyMinutes": average(&all, "firstReply"),
        "solvingMinutes": average(&all, "solving"),
        "rated": of("rated"),
        "satisfied": percent(of("happy"), of("rated")),
        "ratingAverage": average(&all, "stars"),
        "parts": parts,
    }))
}

/// How many records of `module` came to `stamp` (a BSON date expression) on each day.
async fn per_day(
    records: &Records,
    module: &str,
    filter: Document,
    stamp: Bson,
    offset: i64,
) -> ApiResult<HashMap<String, u64>> {
    let day = doc! { "$dateToString": { "format": "%Y-%m-%d", "date": { "$add": [stamp, offset * 60_000] } } };
    let found = rows(
        records,
        module,
        vec![
            doc! { "$match": filter },
            doc! { "$group": { "_id": day, "n": { "$sum": 1 } } },
        ],
    )
    .await?;
    Ok(found
        .iter()
        .filter_map(|r| Some((r.get_str("_id").ok()?.to_owned(), whole(r, "n"))))
        .collect())
}

/// The average minutes to a first reply and to a resolution of the tickets opened on each day.
async fn times_per_day(
    records: &Records,
    filter: Document,
    offset: i64,
) -> ApiResult<HashMap<String, [Option<f64>; 2]>> {
    let day = doc! { "$dateToString": { "format": "%Y-%m-%d", "date": { "$add": ["$createdAt", offset * 60_000] } } };
    let found = rows(
        records,
        "tickets",
        vec![
            doc! { "$match": filter },
            doc! { "$group": {
                "_id": day,
                "first": minutes_to("firstResponseAt"),
                "solving": minutes_to("resolvedAt"),
            } },
        ],
    )
    .await?;
    Ok(found
        .iter()
        .filter_map(|r| {
            Some((
                r.get_str("_id").ok()?.to_owned(),
                [average(r, "first"), average(r, "solving")],
            ))
        })
        .collect())
}

/// What a number reads in a bson value: whole stars as "5", anything else as it is.
fn star(value: Option<&Bson>) -> String {
    match value {
        Some(Bson::Int32(n)) => n.to_string(),
        Some(Bson::Int64(n)) => n.to_string(),
        #[allow(clippy::cast_possible_truncation)]
        Some(Bson::Double(n)) => (n.round() as i64).to_string(),
        Some(Bson::String(s)) => s.clone(),
        _ => String::new(),
    }
}

/// Counts of one value of `field` over the `module` records `found` by `mine`, the largest first (`stars`: 5 down to 1).
async fn counted(
    records: &Records,
    module: &str,
    mine: Document,
    field: &str,
    stars: bool,
) -> ApiResult<Value> {
    let order = if stars {
        doc! { "_id": -1 }
    } else {
        doc! { "n": -1, "_id": 1 }
    };
    let pipeline = vec![
        mine,
        doc! { "$group": { "_id": format!("$values.{field}"), "n": { "$sum": 1 } } },
        doc! { "$sort": order },
    ];
    let list: Vec<Value> = rows(records, module, pipeline)
        .await?
        .iter()
        .map(|r| json!({ "key": star(r.get("_id")), "count": whole(r, "n") }))
        .collect();
    Ok(Value::Array(list))
}

/// `date` a year earlier: the same day, or the last day of a shorter month.
pub fn year_before(date: &str) -> String {
    let Some((_, _)) = date.get(..7).and_then(parse_month) else {
        return date.to_owned();
    };
    let month = shift_month(&date[..7], -12);
    let day: u32 = date[8..].parse().unwrap_or(1);
    format!("{month}-{:02}", day.min(month_length(&month)))
}

/// Who resolved the most in the period, with the ratings of those tickets.
async fn agents(records: &Records, resolved: Document) -> ApiResult<Vec<Value>> {
    let pipeline = vec![
        doc! { "$match": resolved },
        doc! { "$match": { "values.assignee": { "$nin": [Bson::Null, Bson::String(String::new())] } } },
        doc! { "$group": {
            "_id": "$values.assignee",
            "resolved": { "$sum": 1 },
            "rated": when(doc! { "$gte": ["$values.rating", 1] }),
            "rating": { "$avg": "$values.rating" },
            "solving": minutes_to("resolvedAt"),
        } },
        doc! { "$sort": { "resolved": -1, "_id": 1 } },
        doc! { "$limit": 10 },
    ];
    Ok(rows(records, "tickets", pipeline)
        .await?
        .iter()
        .map(|r| {
            json!({
                "agent": r.get_str("_id").unwrap_or_default(), "resolved": whole(r, "resolved"),
                "rated": whole(r, "rated"), "rating": average(r, "rating"), "solvingMinutes": average(r, "solving"),
            })
        })
        .collect())
}

/// The whole dashboard for `from` to `to`; without them the last 30 days. `compare` is what the period is put next to:
/// the same number of days just before it (empty or `before`), or the same dates a year earlier (`year`).
pub async fn report(
    records: &Records,
    org: &str,
    from: &str,
    to: &str,
    compare: &str,
) -> ApiResult<Value> {
    let by_year = match compare {
        "" | "before" => false,
        "year" => true,
        _ => {
            return Err(ApiError::bad_request(
                "Compare with the days before or a year ago.",
            ));
        }
    };
    let offset = settings(records, org).await?.utc_offset_minutes;
    let today = rules::day_at(now_ms(), offset);
    let to = if to.is_empty() { &today } else { to };
    let last_month = add_days(to, -29);
    let from = if from.is_empty() { &last_month } else { from };
    let days = rules::window(from, to).map_err(ApiError::bad_request)?;
    let length = i64::try_from(days.len()).unwrap_or(1);
    let (before_from, before_to) = if by_year {
        (year_before(from), year_before(to))
    } else {
        (add_days(from, -length), add_days(from, -1))
    };

    let mut now = Vec::new();
    for t in &NOW {
        let filters = t.filled(from, to, &today);
        let value = t.count(records, org, &filters, offset).await?;
        now.push(t.json(&filters, value));
    }
    let mut period = Vec::new();
    for t in &PERIOD {
        let filters = t.filled(from, to, &today);
        let mut row = t.json(&filters, t.count(records, org, &filters, offset).await?);
        let before = t.filled(&before_from, &before_to, &today);
        row["before"] = json!(t.count(records, org, &before, offset).await?);
        period.push(row);
    }

    let (start, end) = bounds(from, to, offset);
    let live = doc! { "orgId": org, "deletedAt": Bson::Null };
    let mut made = live.clone();
    made.insert(
        "createdAt",
        doc! { "$gte": DateTime::from_millis(start), "$lt": DateTime::from_millis(end) },
    );
    let mut solved = live;
    solved.insert("values.status", doc! { "$in": ["resolved", "closed"] });
    solved.insert(
        "values.resolvedAt",
        doc! { "$gte": rules::iso(start), "$lt": rules::iso(end) },
    );
    let opened = per_day(
        records,
        "tickets",
        made.clone(),
        "$createdAt".into(),
        offset,
    )
    .await?;
    let resolved = per_day(
        records,
        "tickets",
        solved.clone(),
        moment("resolvedAt").into(),
        offset,
    )
    .await?;
    let times = times_per_day(records, made.clone(), offset).await?;
    let mut desk = Vec::new();
    for module in ["chats", "callbacks", "sos-alerts"] {
        desk.push(per_day(records, module, made.clone(), "$createdAt".into(), offset).await?);
    }
    let on = |all: &HashMap<String, u64>, day: &String| all.get(day).copied().unwrap_or(0);
    let daily: Vec<Value> = days
        .iter()
        .map(|d| {
            let [first, solving] = times.get(d).copied().unwrap_or([None, None]);
            json!({
                "date": d, "opened": on(&opened, d), "resolved": on(&resolved, d),
                "chats": on(&desk[0], d), "callbacks": on(&desk[1], d), "alerts": on(&desk[2], d),
                "firstReplyMinutes": first, "solvingMinutes": solving,
            })
        })
        .collect();
    let (b_start, b_end) = bounds(&before_from, &before_to, offset);
    let mut before = quality(records, org, b_start, b_end).await?;
    before.as_object_mut().map(|b| b.remove("parts"));
    let mut now_quality = quality(records, org, start, end).await?;
    let in_period = doc! { "$match": {
        "orgId": org, "deletedAt": Bson::Null,
        "createdAt": { "$gte": DateTime::from_millis(start), "$lt": DateTime::from_millis(end) },
    } };
    let mut rated = in_period.clone();
    if let Ok(m) = rated.get_document_mut("$match") {
        m.insert("values.rating", doc! { "$gte": 1 });
    }
    if let Some(parts) = now_quality["parts"].as_object_mut() {
        parts.insert(
            "rating".into(),
            counted(records, "tickets", rated, "rating", true).await?,
        );
        parts.insert(
            "problem".into(),
            counted(records, "problems", in_period, "category", false).await?,
        );
    }
    Ok(json!({
        "from": from, "to": to, "days": length, "now": now, "period": period, "daily": daily,
        "compare": if by_year { "year" } else { "before" }, "beforeFrom": before_from, "beforeTo": before_to,
        "quality": now_quality,
        "before": before,
        "agents": agents(records, solved).await?,
    }))
}

async fn route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    person(&state, &headers, &org).await?;
    let day = |key| q.get(key).map_or("", |d| d.trim());
    Ok(Json(
        report(&state.records, &org, day("from"), day("to"), day("compare")).await?,
    ))
}

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/support/dashboard", get(route))
}
