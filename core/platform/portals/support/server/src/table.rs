//! The lists of Support's pages (tickets, callbacks, problems, chats, urgent alerts…), as a table asks for them: search, a filter per
//! column, any column's sort, pages, and "most urgent first". The plain record list answers one value per column and
//! only for fields marked as filters; this one also answers dates, text, several values and whose a ticket is.
//! With it, one change for many tickets at once.

use crate::promises;
use crate::routes::{
    TriageInput, field_error, ignore, live, obj, person, refuse, remove, save, set_status,
    settings, triage,
};
use crate::rules::{self, iso, now_ms, parse_ms};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use mongodb::bson::{Bson, DateTime, Document, Regex, doc};
use portal_engine::calendar::add_days;
use portal_engine::def::{Dir, Field, FieldType, Module};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars;
use portal_engine::records::{ListQuery, RecordView, Records};
use portal_engine::values::is_date;
use serde::Deserialize;
use serde_json::{Value, json};

/// The modules whose pages use it.
pub const TABLES: [&str; 9] = [
    "tickets",
    "callbacks",
    "problems",
    "chats",
    "faq-submissions",
    "learnings",
    "sos-alerts",
    "mailboxes",
    "alert-rules",
];
const PAGE_SIZES: [i64; 4] = [10, 25, 50, 100];
/// Tickets one bulk change may cover.
pub const BULK_MAX: usize = 500;

/// One column's filter, as the table sends it.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    /// The field's key, or createdAt or updatedAt.
    pub field: String,
    /// contains, eq, ne, in, gte, lte, between, is_true or is_false. Dates are YYYY-MM-DD.
    pub op: String,
    pub value: Option<String>,
    /// The values of `in`, or the two ends of `between`.
    pub values: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Query {
    pub q: String,
    pub page: u64,
    pub page_size: i64,
    pub sort: Option<String>,
    pub dir: Option<Dir>,
    pub filters: Vec<Filter>,
    /// Open tickets before done ones, then those past the time to reply or to resolve, then by priority; the sort works
    /// inside each group.
    pub urgent_first: bool,
}

/// A choice that has an order of its own sorts by it, not by its letters.
const PRIORITY_ORDER: [&str; 4] = ["low", "medium", "high", "urgent"];

fn day_ms(day: &str, offset: i64) -> ApiResult<i64> {
    if !is_date(day) {
        return Err(ApiError::bad_request("Dates are written YYYY-MM-DD."));
    }
    let start = parse_ms(&format!("{day}T00:00:00Z")).unwrap_or_default();
    Ok(start - offset * 60_000)
}

/// What an instant is compared with: BSON dates for the record's own times, text for a datetime field.
fn instant(ms: i64, own: bool) -> Bson {
    if own {
        Bson::DateTime(DateTime::from_millis(ms))
    } else {
        Bson::String(iso(ms))
    }
}

/// `[from, to)` of whole days in the organization's zone, either end open.
fn days(
    path: &str,
    from: Option<&str>,
    to: Option<&str>,
    offset: i64,
    own: bool,
) -> ApiResult<Document> {
    let mut range = doc! { "$ne": Bson::Null };
    if let Some(d) = from {
        range.insert("$gte", instant(day_ms(d, offset)?, own));
    }
    if let Some(d) = to {
        day_ms(d, offset)?;
        range.insert("$lt", instant(day_ms(&add_days(d, 1), offset)?, own));
    }
    Ok(doc! { path: range })
}

fn num(s: &str) -> ApiResult<f64> {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .ok_or_else(|| ApiError::bad_request("Enter a number."))
}

/// One filter as a MongoDB condition; None for one that is not filled in yet.
fn clause(module: &Module, f: &Filter, offset: i64) -> ApiResult<Option<Document>> {
    if module.id == "tickets" && f.field == promises::COLUMN {
        let mut states: Vec<&str> = f.values.iter().flatten().map(|v| v.trim()).collect();
        states.extend(f.value.as_deref().map(str::trim));
        states.retain(|s| !s.is_empty());
        return match f.op.as_str() {
            _ if states.is_empty() => Ok(None),
            "eq" | "in" => Ok(Some(promises::is_one_of(&states, now_ms()))),
            op => Err(ApiError::bad_request(format!(
                "resolution cannot be filtered with {op}."
            ))),
        };
    }
    let own = matches!(f.field.as_str(), "createdAt" | "updatedAt");
    let field: Option<&Field> = module.field(&f.field);
    let kind = match (own, field) {
        (true, _) => FieldType::Datetime,
        (false, Some(x)) if x.kind != FieldType::File => x.kind,
        _ => {
            return Err(ApiError::bad_request(format!(
                "Cannot filter by {}.",
                f.field
            )));
        }
    };
    let path = if own {
        f.field.clone()
    } else {
        format!("values.{}", f.field)
    };
    let one = f.value.as_deref().map(str::trim).unwrap_or_default();
    let many: Vec<String> = f
        .values
        .iter()
        .flatten()
        .map(|v| v.trim().to_owned())
        .collect();
    let end = |i: usize| many.get(i).map(String::as_str).filter(|v| !v.is_empty());
    let unknown =
        || ApiError::bad_request(format!("{} cannot be filtered with {}.", f.field, f.op));
    Ok(Some(match f.op.as_str() {
        "is_true" => doc! { path: true },
        "is_false" => doc! { path: { "$ne": true } },
        "in" => {
            let list: Vec<&String> = many.iter().filter(|v| !v.is_empty()).collect();
            if list.is_empty() {
                return Ok(None);
            }
            doc! { path: { "$in": list } }
        }
        "between" if kind.is_numeric() => {
            let mut range = Document::new();
            if let Some(a) = end(0) {
                range.insert("$gte", num(a)?);
            }
            if let Some(b) = end(1) {
                range.insert("$lte", num(b)?);
            }
            if range.is_empty() {
                return Ok(None);
            }
            doc! { path: range }
        }
        "between" if matches!(kind, FieldType::Date | FieldType::Datetime) => {
            if end(0).is_none() && end(1).is_none() {
                return Ok(None);
            }
            if kind == FieldType::Date {
                let mut range = doc! { "$ne": Bson::Null };
                for (op, v) in [("$gte", end(0)), ("$lte", end(1))] {
                    if let Some(v) = v {
                        day_ms(v, 0)?;
                        range.insert(op, v);
                    }
                }
                doc! { path: range }
            } else {
                days(&path, end(0), end(1), offset, own)?
            }
        }
        _ if one.is_empty() => return Ok(None),
        op @ ("eq" | "gte" | "lte") if kind.is_numeric() => {
            doc! { path: { format!("${op}"): num(one)? } }
        }
        op @ ("eq" | "gte" | "lte") if kind == FieldType::Date => {
            day_ms(one, 0)?;
            doc! { path: { format!("${op}"): one, "$ne": Bson::Null } }
        }
        "eq" if kind == FieldType::Datetime => days(&path, Some(one), Some(one), offset, own)?,
        "gte" if kind == FieldType::Datetime => days(&path, Some(one), None, offset, own)?,
        "lte" if kind == FieldType::Datetime => days(&path, None, Some(one), offset, own)?,
        "contains" => doc! { path: Regex { pattern: regex::escape(one), options: "i".into() } },
        // Text is compared without case, whole.
        op @ ("eq" | "ne") if !kind.is_choice() && kind != FieldType::Ref => {
            let same = Regex {
                pattern: format!("^{}$", regex::escape(one)),
                options: "i".into(),
            };
            if op == "eq" {
                doc! { path: same }
            } else {
                doc! { path: { "$not": same } }
            }
        }
        "eq" => doc! { path: one },
        "ne" => doc! { path: { "$ne": one } },
        _ => return Err(unknown()),
    }))
}

/// The whole condition of a table query.
fn matching(module: &Module, org: &str, q: &Query, offset: i64) -> ApiResult<Document> {
    let mut and = vec![Records::list_filter(
        module,
        org,
        &ListQuery {
            q: Some(q.q.clone()),
            ..ListQuery::default()
        },
    )?];
    for f in &q.filters {
        and.extend(clause(module, f, offset)?);
    }
    Ok(doc! { "$and": and })
}

fn order_of(path: &str, values: &[&str]) -> Document {
    doc! { "$indexOfArray": [values.to_vec(), format!("${path}")] }
}

/// The stages that order the rows.
fn ordering(module: &Module, q: &Query, now: i64) -> ApiResult<Vec<Document>> {
    let sort = q
        .sort
        .clone()
        .unwrap_or_else(|| module.default_sort.field.clone());
    let dir = q.dir.unwrap_or(if q.sort.is_some() {
        Dir::Asc
    } else {
        module.default_sort.dir
    });
    let n = if dir == Dir::Asc { 1 } else { -1 };
    let mut add = Document::new();
    let mut by = Document::new();
    if q.urgent_first && module.id == "tickets" {
        add.insert(
            "_done",
            doc! { "$cond": [{ "$in": ["$values.status", ["resolved", "closed"]] }, 1, 0] },
        );
        add.insert(
            "_late",
            doc! { "$cond": [{ "$and": [
                { "$in": ["$values.status", ["open", "waiting-on-customer"]] },
                { "$or": [
                    { "$and": [
                        { "$eq": [{ "$ifNull": ["$values.firstResponseAt", Bson::Null] }, Bson::Null] },
                        { "$ne": [{ "$ifNull": ["$values.firstResponseDue", Bson::Null] }, Bson::Null] },
                        { "$lt": ["$values.firstResponseDue", iso(now)] },
                    ] },
                    { "$and": [
                        { "$ne": [{ "$ifNull": ["$values.resolveDue", Bson::Null] }, Bson::Null] },
                        { "$lt": ["$values.resolveDue", iso(now)] },
                    ] },
                ] },
            ] }, 1, 0] },
        );
        add.insert("_rank", order_of("values.priority", &PRIORITY_ORDER));
        by.insert("_done", 1);
        by.insert("_late", -1);
        by.insert("_rank", -1);
    }
    match sort.as_str() {
        "createdAt" | "updatedAt" => {
            by.insert(sort, n);
        }
        "priority" => {
            add.insert("_sort", order_of("values.priority", &PRIORITY_ORDER));
            by.insert("_sort", n);
        }
        key => {
            let field = module.field(key).filter(|f| {
                !f.kind.is_list()
                    && !matches!(
                        f.kind,
                        FieldType::Longtext | FieldType::Ref | FieldType::File
                    )
            });
            if field.is_none() {
                return Err(ApiError::bad_request(format!("Cannot sort by {key}.")));
            }
            by.insert(format!("values.{key}"), n);
        }
    }
    by.insert("_id", n);
    let mut stages = Vec::new();
    if !add.is_empty() {
        stages.push(doc! { "$addFields": add });
    }
    stages.push(doc! { "$sort": by });
    Ok(stages)
}

async fn run(
    records: &Records,
    module: &Module,
    mut pipeline: Vec<Document>,
    skip: i64,
    limit: i64,
) -> ApiResult<Vec<RecordView>> {
    pipeline.push(doc! { "$skip": skip });
    pipeline.push(doc! { "$limit": limit });
    let mut cursor = records
        .coll(&module.id)
        .aggregate(pipeline)
        .allow_disk_use(true)
        .await?;
    let mut rows = Vec::new();
    while cursor.advance().await? {
        rows.push(RecordView::from_doc(&cursor.deserialize_current()?));
    }
    Ok(rows)
}

/// How many records of `module` the filters leave.
pub async fn count(
    records: &Records,
    org: &str,
    module: &str,
    filters: Vec<Filter>,
    offset: i64,
) -> ApiResult<u64> {
    let def = records.def_for(org);
    let module = portal_engine::records::module_of(&def, module)?;
    let q = Query {
        filters,
        ..Query::default()
    };
    let filter = matching(module, org, &q, offset)?;
    Ok(records.coll(&module.id).count_documents(filter).await?)
}

/// One page of `module`: the rows (with their links' titles) and how many match.
#[allow(clippy::cast_possible_wrap)]
pub async fn page(
    records: &Records,
    org: &str,
    module: &str,
    q: &Query,
) -> ApiResult<(Vec<RecordView>, u64)> {
    if !TABLES.contains(&module) {
        return Err(ApiError::not_found("No such table."));
    }
    let size = if q.page_size == 0 { 25 } else { q.page_size };
    if !PAGE_SIZES.contains(&size) {
        return Err(ApiError::bad_request("pageSize must be 10, 25, 50 or 100."));
    }
    let def = records.def_for(org);
    let module = portal_engine::records::module_of(&def, module)?;
    let offset = settings(records, org).await?.utc_offset_minutes;
    let filter = matching(module, org, q, offset)?;
    let total = records
        .coll(&module.id)
        .count_documents(filter.clone())
        .await?;
    let mut pipeline = vec![doc! { "$match": filter }];
    pipeline.extend(ordering(module, q, now_ms())?);
    let skip = (q.page.clamp(1, 10_000) as i64 - 1) * size;
    let mut rows = run(records, module, pipeline, skip, size).await?;
    records.with_refs(org, module, &mut rows).await?;
    Ok((rows, total))
}

async fn table_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module)): Path<(String, String)>,
    Json(q): Json<Query>,
) -> ApiResult<Json<Value>> {
    person(&state, &headers, &org).await?;
    let (rows, total) = page(&state.records, &org, &module, &q).await?;
    let now = now_ms();
    let shown = |r: &RecordView| {
        let mut row = r.json();
        if module == "tickets" {
            row["values"][promises::COLUMN] = json!(promises::resolution(r, now));
        }
        row
    };
    let items: Vec<Value> = rows.iter().map(shown).collect();
    Ok(Json(json!({ "items": items, "total": total })))
}

/// Which records a bulk change is for: the ticked ones, or rows `from` to `to` (counted from 1) of a query; without
/// them every row of it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Selection {
    pub ids: Vec<String>,
    pub query: Option<Query>,
    pub from: Option<i64>,
    pub to: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Change {
    pub status: Option<String>,
    pub priority: Option<String>,
    pub assignee: Option<String>,
}

#[allow(clippy::cast_possible_wrap)]
async fn chosen(
    records: &Records,
    org: &str,
    module: &str,
    s: &Selection,
) -> ApiResult<Vec<String>> {
    let things = if module == "tickets" { "ticket" } else { "row" };
    let too_many = || refuse(format!("Change at most {BULK_MAX} {things}s at a time."));
    let ids = match &s.query {
        None => s.ids.clone(),
        Some(q) => {
            let def = records.def_for(org);
            let module = portal_engine::records::module_of(&def, module)?;
            let offset = settings(records, org).await?.utc_offset_minutes;
            let mut pipeline = vec![doc! { "$match": matching(module, org, q, offset)? }];
            pipeline.extend(ordering(module, q, now_ms())?);
            let from = s.from.unwrap_or(1).max(1);
            let max = BULK_MAX as i64 + 1;
            let wanted = s.to.map_or(max, |to| (to - from + 1).clamp(1, max));
            run(records, module, pipeline, from - 1, wanted)
                .await?
                .into_iter()
                .map(|r| r.id)
                .collect()
        }
    };
    if ids.len() > BULK_MAX {
        return Err(too_many());
    }
    if ids.is_empty() {
        return Err(refuse(format!("Pick at least one {things}.")));
    }
    Ok(ids)
}

/// Makes one change to many tickets, each as its own page would (system line, customer update, the new assignee's
/// email). One that fails does not stop the rest: the answer says which and why.
pub async fn bulk(
    records: &Records,
    org: &str,
    selection: &Selection,
    change: &Change,
    email: &str,
) -> ApiResult<Value> {
    if change.status.is_none() && change.priority.is_none() && change.assignee.is_none() {
        return Err(refuse("Say what to change."));
    }
    for (key, value, options) in [
        ("status", &change.status, &rules::TICKET_STATUSES),
        ("priority", &change.priority, &rules::PRIORITIES),
    ] {
        if value
            .as_ref()
            .is_some_and(|v| !options.contains(&v.as_str()))
        {
            return Err(field_error(key, "Choose one of the options."));
        }
    }
    let ids = chosen(records, org, "tickets", selection).await?;
    let sorting = TriageInput {
        priority: change.priority.clone(),
        category: None,
        assignee: change.assignee.clone(),
    };
    let mut changed = 0;
    let mut failed = Vec::new();
    for id in &ids {
        let one = async {
            if sorting.priority.is_some() || sorting.assignee.is_some() {
                triage(records, org, id, &sorting, email).await?;
            }
            if let Some(status) = &change.status {
                set_status(records, org, id, status, email).await?;
            }
            ApiResult::Ok(())
        };
        match one.await {
            Ok(()) => changed += 1,
            Err(e) => failed.push(json!({ "id": id, "error": why(e) })),
        }
    }
    Ok(json!({ "changed": changed, "failed": failed }))
}

/// What went wrong in one line: the first field's message, when it is about a field.
fn why(e: ApiError) -> String {
    e.extra
        .as_ref()
        .and_then(|(_, v)| v.as_object())
        .and_then(|o| o.values().next())
        .and_then(Value::as_str)
        .map_or(e.message, str::to_owned)
}

/// Does one thing to many rows of another table: `ignore` questions, switch alert rules `on` or `off`, or `delete`
/// them. Each goes the way its own button does; one that fails does not stop the rest.
pub async fn act(
    records: &Records,
    org: &str,
    module: &str,
    selection: &Selection,
    action: &str,
    email: &str,
) -> ApiResult<Value> {
    let known = match module {
        "faq-submissions" => action == "ignore",
        "alert-rules" => ["on", "off", "delete"].contains(&action),
        _ => false,
    };
    if !known {
        return Err(ApiError::not_found("This cannot be done here."));
    }
    let ids = chosen(records, org, module, selection).await?;
    let mut changed = 0;
    let mut failed = Vec::new();
    for id in &ids {
        let one = async {
            match action {
                "ignore" => ignore(records, org, id, email).await.map(|_| ()),
                "delete" => remove(records, org, module, id, email).await,
                _ => {
                    let current = live(records, org, module, id).await?;
                    let set = obj(json!({ "active": action == "on" }));
                    save(records, org, module, &current, set, email)
                        .await
                        .map(|_| ())
                }
            }
        };
        match one.await {
            Ok(()) => changed += 1,
            Err(e) => failed.push(json!({ "id": id, "error": why(e) })),
        }
    }
    Ok(json!({ "changed": changed, "failed": failed }))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ActInput {
    selection: Selection,
    action: String,
}

async fn act_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module)): Path<(String, String)>,
    Json(input): Json<ActInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let records = &state.records;
    let done = act(
        records,
        &org,
        &module,
        &input.selection,
        &input.action,
        &email,
    )
    .await?;
    Ok(Json(done))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct BulkInput {
    selection: Selection,
    change: Change,
}

async fn bulk_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<BulkInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    Ok(Json(
        bulk(
            &state.records,
            &org,
            &input.selection,
            &input.change,
            &email,
        )
        .await?,
    ))
}

pub fn router() -> Router<AppState> {
    Router::new()
        // A query reads, but travels as a body: filters do not fit a URL well.
        .route("/o/{org}/support/table/{module}", post(table_route))
        .route("/o/{org}/support/tickets/bulk", post(bulk_route))
        .route("/o/{org}/support/table/{module}/bulk", post(act_route))
}
