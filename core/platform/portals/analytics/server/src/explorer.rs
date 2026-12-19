//! The events themselves: a page of them at a time, narrowed by name, screen, element, person or visit; one of them
//! with everything it carried; and files of what the pages show. The database pages and counts, so a busy organization
//! reads one page, not its events.

use crate::access::{self, Right, holder};
use crate::audit;
use crate::boards;
use crate::ingest::{ELEMENT_CLICK, ERROR_EVENTS, FRUSTRATION_EVENTS, SCREEN_VIEW};
use crate::metrics::Viewer;
use crate::period::{PeriodQuery, iso};
use crate::product::{self, Ev};
use crate::readers;
use crate::routes::{self, PEOPLE, person_filter, scope, window_json};
use crate::store::{self, EVENTS, SESSIONS, ms, s};
use crate::{jobs, technical};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::sheets;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

/// What the right to files lets somebody do, for a refusal.
pub const EXPORT: &str = "downloading analytics data";
/// The count stops here: a list this long is narrowed, not read to its end.
const COUNT_CAP: u64 = 100_000;
/// The most events or visits one file holds.
const MAX_EXPORT: i64 = 50_000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics/event-list", get(list))
        .route("/o/{org}/analytics/event-list/{id}", get(one))
        .route("/o/{org}/analytics/export/{what}", get(export))
}

/// Which events the list shows.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EventQuery {
    pub name: Option<String>,
    /// screens, clicks, errors or frustration: events of that kind, whatever their name.
    pub kind: Option<String>,
    pub screen: Option<String>,
    /// An element's id or label.
    pub element: Option<String>,
    /// A person's id, or a visitor (`d:<device>`).
    pub person: Option<String>,
    pub session: Option<String>,
    pub source: Option<String>,
    /// errors, frustration or any: an export of visits holds only those with that problem.
    pub problem: Option<String>,
    pub page: Option<u64>,
    pub page_size: Option<i64>,
}

impl EventQuery {
    fn filter(&self) -> ApiResult<Document> {
        let told = |v: &Option<String>| v.clone().filter(|v| !v.trim().is_empty());
        let mut f = Document::new();
        let kind = told(&self.kind);
        match (told(&self.name), kind.as_deref()) {
            (_, Some(k)) if !["screens", "clicks", "errors", "frustration"].contains(&k) => {
                return Err(ApiError::bad_request(
                    "Choose a kind: screens, clicks, errors or frustration.",
                ));
            }
            (Some(name), _) => {
                f.insert("eventName", name);
            }
            (None, Some("screens")) => {
                f.insert("eventName", SCREEN_VIEW);
            }
            (None, Some("clicks")) => {
                f.insert("eventName", ELEMENT_CLICK);
            }
            (None, Some("errors")) => {
                f.insert("eventName", doc! { "$in": ERROR_EVENTS.to_vec() });
            }
            (None, Some(_)) => {
                f.insert("eventName", doc! { "$in": FRUSTRATION_EVENTS.to_vec() });
            }
            (None, None) => {}
        }
        for (field, value) in [
            ("screenName", &self.screen),
            ("sessionId", &self.session),
            ("sourceId", &self.source),
        ] {
            if let Some(v) = told(value) {
                f.insert(field, v);
            }
        }
        if let Some(e) = told(&self.element) {
            f.insert(
                "$or",
                vec![doc! { "elementId": &e }, doc! { "elementName": &e }],
            );
        }
        if let Some(who) = told(&self.person) {
            f.extend(person_filter(&who));
        }
        Ok(f)
    }
}

/// One event as the list shows it; its properties are in the single answer.
fn row_json(d: &Document, owners: &HashMap<String, String>) -> Value {
    let mut v = routes::ev_json(&store::ev_of(d), owners);
    v["id"] = json!(s(d, "_id"));
    for k in [
        "path",
        "title",
        "elementText",
        "targetHref",
        "osVersion",
        "deviceType",
        "sourceId",
    ] {
        v[k] = json!(s(d, k));
    }
    v
}

async fn owners_of(
    db: &Database,
    org: &str,
    rows: &[Document],
) -> Result<HashMap<String, String>, mongodb::error::Error> {
    let evs: Vec<Ev> = rows.iter().map(store::ev_of).collect();
    store::owners_for(db, org, &evs).await
}

async fn find(
    db: &Database,
    org: &str,
    q: &PeriodQuery,
    e: &EventQuery,
) -> ApiResult<(Value, Document)> {
    let (w, narrow) = scope(db, org, q).await?;
    let mut f = doc! { "orgId": org, "occurredAt": { "$gte": DateTime::from_millis(w.from), "$lt": DateTime::from_millis(w.to) } };
    narrow.apply(&mut f);
    f.extend(e.filter()?);
    Ok((window_json(&w), f))
}

pub async fn list_of(
    db: &Database,
    org: &str,
    q: &PeriodQuery,
    e: &EventQuery,
) -> ApiResult<Value> {
    let (window, f) = find(db, org, q, e).await?;
    let page = e.page.unwrap_or(1).clamp(1, 10_000);
    let size = e.page_size.unwrap_or(25).clamp(1, 100);
    let c = store::coll(db, EVENTS);
    let total = c.count_documents(f.clone()).limit(COUNT_CAP).await?;
    let rows: Vec<Document> = c
        .find(f)
        .projection(doc! { "properties": 0 })
        .sort(doc! { "occurredAt": -1, "_id": -1 })
        .skip((page - 1) * size.unsigned_abs())
        .limit(size)
        .await?
        .try_collect()
        .await?;
    let owners = owners_of(db, org, &rows).await?;
    Ok(json!({
        "window": window,
        "total": total,
        // True when there are more than the count says.
        "more": total >= COUNT_CAP,
        "events": rows.iter().map(|d| row_json(d, &owners)).collect::<Vec<_>>(),
    }))
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Query(e): Query<EventQuery>,
    Query(why): Query<access::Why>,
) -> ApiResult<Json<Value>> {
    holder(&state, &headers, &org, Right::People, PEOPLE).await?;
    if e.person.as_ref().is_some_and(|p| !p.is_empty()) {
        access::asked_why(&state.records.db, &org, &why).await?;
    }
    Ok(Json(list_of(&state.records.db, &org, &q, &e).await?))
}

pub async fn one_of(db: &Database, org: &str, id: &str) -> ApiResult<Value> {
    let c = store::coll(db, EVENTS);
    let found = c
        .find_one(doc! { "_id": id, "orgId": org })
        .await?
        .ok_or_else(|| ApiError::not_found("No such event."))?;
    let rows = [found];
    let found = &rows[0];
    let owners = owners_of(db, org, &rows).await?;
    let mut v = row_json(found, &owners);
    v["receivedAt"] = json!(iso(ms(found, "receivedAt")));
    v["properties"] = match found.get("properties") {
        Some(Bson::Document(p)) => Bson::Document(p.clone()).into_relaxed_extjson(),
        _ => json!({}),
    };
    let source = db
        .collection::<Document>("sources")
        .find_one(doc! { "_id": s(found, "sourceId"), "orgId": org })
        .await?;
    v["sourceName"] = json!(
        source
            .as_ref()
            .and_then(|d| d.get_document("values").ok())
            .map(|d| s(d, "name"))
    );
    Ok(v)
}

async fn one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    holder(&state, &headers, &org, Right::People, PEOPLE).await?;
    Ok(Json(one_of(&state.records.db, &org, &id).await?))
}

// ---- Files ----

/// A table on its way to a file.
pub struct Sheet {
    headers: Vec<&'static str>,
    rows: Vec<Vec<Value>>,
    /// The file holds only the first part of what there is.
    cut: bool,
}

impl Sheet {
    pub fn whole(headers: &[&'static str], rows: Vec<Vec<Value>>) -> Self {
        Self {
            headers: headers.to_vec(),
            rows,
            cut: false,
        }
    }
}

/// The columns of `headers` from a list of JSON objects.
fn table(headers: &[(&'static str, &str)], rows: &Value, cut: bool) -> Sheet {
    let none = Vec::new();
    let rows = rows.as_array().unwrap_or(&none);
    Sheet {
        headers: headers.iter().map(|(h, _)| *h).collect(),
        rows: rows
            .iter()
            .map(|r| headers.iter().map(|(_, k)| r[*k].clone()).collect())
            .collect(),
        cut,
    }
}

async fn events_sheet(
    db: &Database,
    org: &str,
    q: &PeriodQuery,
    e: &EventQuery,
) -> ApiResult<Sheet> {
    let (_, f) = find(db, org, q, e).await?;
    let rows: Vec<Document> = store::coll(db, EVENTS)
        .find(f)
        .sort(doc! { "occurredAt": -1, "_id": -1 })
        .limit(MAX_EXPORT + 1)
        .await?
        .try_collect()
        .await?;
    let cut = rows.len() as i64 > MAX_EXPORT;
    let rows = &rows[..rows.len().min(MAX_EXPORT as usize)];
    let owners = owners_of(db, org, rows).await?;
    let list: Vec<Value> = rows
        .iter()
        .map(|d| {
            let mut v = row_json(d, &owners);
            v["properties"] = match d.get("properties") {
                Some(Bson::Document(p)) if !p.is_empty() => {
                    Bson::Document(p.clone()).into_relaxed_extjson()
                }
                _ => Value::Null,
            };
            v
        })
        .collect();
    let headers = [
        ("Time", "at"),
        ("Event", "name"),
        ("Person", "actor"),
        ("Session", "sessionId"),
        ("Device", "deviceId"),
        ("Platform", "platform"),
        ("App version", "appVersion"),
        ("System", "osVersion"),
        ("Screen", "screenName"),
        ("Previous screen", "previousScreen"),
        ("Path", "path"),
        ("Element", "elementName"),
        ("Element id", "elementId"),
        ("Duration (ms)", "durationMs"),
        ("Properties", "properties"),
    ];
    Ok(table(&headers, &json!(list), cut))
}

async fn sessions_sheet(
    db: &Database,
    org: &str,
    q: &PeriodQuery,
    e: &EventQuery,
) -> ApiResult<Sheet> {
    let (_, f) =
        routes::sessions_filter(db, org, q, e.person.as_deref(), e.problem.as_deref()).await?;
    let rows: Vec<Document> = store::coll(db, SESSIONS)
        .find(f)
        .sort(doc! { "startedAt": -1, "_id": -1 })
        .limit(MAX_EXPORT + 1)
        .await?
        .try_collect()
        .await?;
    let cut = rows.len() as i64 > MAX_EXPORT;
    let list: Vec<product::Sess> = rows
        .iter()
        .take(MAX_EXPORT as usize)
        .map(store::sess_of)
        .collect();
    let owners = store::session_owners(db, org, &list).await?;
    let rows: Vec<Value> = list.iter().map(|s| routes::sess_json(s, &owners)).collect();
    let headers = [
        ("Started", "startedAt"),
        ("Ended", "endedAt"),
        ("Person", "actor"),
        ("Session", "sessionId"),
        ("Platform", "platform"),
        ("App version", "appVersion"),
        ("Device", "deviceType"),
        ("System", "os"),
        ("Country", "country"),
        ("Channel", "channel"),
        ("Source", "source"),
        ("Campaign", "campaign"),
        ("First screen", "entryScreen"),
        ("Last screen", "exitScreen"),
        ("Screen views", "screenViews"),
        ("Clicks", "clicks"),
        ("Errors", "errors"),
        ("Frustration signals", "frustrations"),
        ("Time (ms)", "timeMs"),
    ];
    Ok(table(&headers, &json!(rows), cut))
}

async fn sheet_of(
    db: &Database,
    org: &str,
    what: &str,
    q: &PeriodQuery,
    e: &EventQuery,
) -> ApiResult<Sheet> {
    let cut = |v: &Value| v["truncated"].as_bool().unwrap_or(false);
    Ok(match what {
        "events" => events_sheet(db, org, q, e).await?,
        "sessions" => sessions_sheet(db, org, q, e).await?,
        "screens" => {
            let v = routes::screens_of(db, org, q, None).await?;
            let headers = [
                ("Screen", "screenName"),
                ("Views", "views"),
                ("People", "uniqueUsers"),
                ("Average time (ms)", "avgTimeMs"),
                ("Total time (ms)", "totalTimeMs"),
                ("Entries", "entries"),
                ("Exits", "exits"),
                ("Exit rate (%)", "exitRate"),
                ("Bounce rate (%)", "bounceRate"),
                ("Experience score", "score"),
            ];
            table(&headers, &v["screens"], cut(&v))
        }
        "clicks" => {
            let v = routes::elements_of(db, org, q, None).await?;
            let headers = [
                ("Element", "elementName"),
                ("Element id", "elementId"),
                ("Screen", "screenName"),
                ("Clicks", "clicks"),
                ("People", "uniqueUsers"),
                ("Repeated clicks", "repeatClicks"),
                ("Screen views", "screenViews"),
                ("Click rate (%)", "ctr"),
            ];
            table(&headers, &v["elements"], cut(&v))
        }
        area if technical::is_technical(area)
            || (area != "testing" && boards::AREAS.iter().any(|(k, _)| *k == area)) =>
        {
            let v = if technical::is_technical(area) {
                technical::board_of(db, org, area, q).await?
            } else {
                routes::board_of(db, org, area, q, None).await?
            };
            let headers = [
                ("Figure", "label"),
                ("Value", "value"),
                ("Compared period", "previous"),
                ("Unit", "format"),
                ("What it is", "hint"),
            ];
            table(&headers, &v["board"]["tiles"], false)
        }
        _ => return Err(ApiError::not_found("There is no file of that.")),
    })
}

#[derive(Deserialize, Default)]
struct FileQuery {
    #[serde(default)]
    format: String,
}

/// Says in a header that the file is only the first part.
pub const CUT_HEADER: &str = "x-export-truncated";

async fn export(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, what)): Path<(String, String)>,
    Query(q): Query<PeriodQuery>,
    Query(e): Query<EventQuery>,
    Query(f): Query<FileQuery>,
) -> ApiResult<Response> {
    let user = if what == boards::WORK {
        routes::manager(&state, &headers, &org, "download everybody’s working time").await?
    } else if technical::is_technical(&what) {
        jobs::team(&state, &headers, &org, technical::REFUSAL).await?
    } else {
        holder(&state, &headers, &org, Right::Export, EXPORT).await?
    };
    if boards::AREAS.iter().any(|(a, _)| *a == what) {
        let (user, access) = state.org(&headers, &org).await?;
        let viewer = Viewer::of(&user, &access);
        readers::allow(&state.records.db, &org, &viewer, &what).await?;
    }
    let sheet = sheet_of(&state.records.db, &org, &what, &q, &e).await?;
    let about = (what.as_str(), format!("Export of {what}"));
    let by = (org.as_str(), user.email.as_str());
    file(&state.records, by, (about.0, &about.1), &f.format, &sheet).await
}

/// The table as a download, told to the rest of the platform: `what` names the file.
pub async fn file(
    records: &Records,
    (org, by): (&str, &str),
    (what, title): (&str, &str),
    format: &str,
    sheet: &Sheet,
) -> ApiResult<Response> {
    let format = match format {
        "" | "csv" => "csv",
        "xlsx" => "xlsx",
        "json" => "json",
        _ => return Err(ApiError::bad_request("Choose csv, xlsx or json.")),
    };
    let (mime, bytes) = match format {
        "json" => {
            let rows: Vec<Value> = sheet
                .rows
                .iter()
                .map(|r| {
                    let pairs = sheet.headers.iter().zip(r);
                    Value::Object(pairs.map(|(h, v)| ((*h).to_owned(), v.clone())).collect())
                })
                .collect();
            let bytes = serde_json::to_vec(&rows).map_err(|e| ApiError::internal(&e))?;
            ("application/json", bytes)
        }
        "xlsx" => (
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            sheets::write_xlsx(what, &sheet.headers, &sheet.rows)
                .map_err(|e| ApiError::internal(&e))?,
        ),
        _ => (
            "text/csv; charset=utf-8",
            sheets::write_csv(&sheet.headers, &sheet.rows).map_err(|e| ApiError::internal(&e))?,
        ),
    };
    let told = json!({ "what": what, "format": format, "rows": sheet.rows.len() });
    let about = (what, title);
    audit::publish(records, org, by, "tracking-data.exported", about, told).await;
    let mut res = ([(header::CONTENT_TYPE, mime)], bytes).into_response();
    let name = format!("attachment; filename=\"analytics-{what}.{format}\"");
    if let Ok(v) = HeaderValue::from_str(&name) {
        res.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    if sheet.cut {
        res.headers_mut()
            .insert(CUT_HEADER, HeaderValue::from_static("1"));
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrows_the_list() {
        let q = EventQuery {
            kind: Some("errors".into()),
            screen: Some("Home".into()),
            element: Some("cta".into()),
            person: Some("d:dev-1".into()),
            session: Some(" ".into()),
            ..EventQuery::default()
        };
        let f = q.filter().unwrap();
        assert!(f.get_document("eventName").unwrap().contains_key("$in"));
        assert_eq!(f.get_str("screenName"), Ok("Home"));
        assert_eq!(f.get_array("$or").unwrap().len(), 2);
        assert_eq!(f.get_str("deviceId"), Ok("dev-1"));
        assert!(!f.contains_key("sessionId"));
        // A name is more exact than a kind.
        let both = EventQuery {
            name: Some("app_crash".into()),
            ..q
        };
        assert_eq!(both.filter().unwrap().get_str("eventName"), Ok("app_crash"));
        let bad = EventQuery {
            kind: Some("all".into()),
            ..EventQuery::default()
        };
        assert!(bad.filter().is_err());
    }
}
