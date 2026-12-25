//! Any list from a CSV or Excel file (README "Importing a list"). The page reads the file with
//! `POST /api/o/{org}/sheets/inspect`, the person matches its columns to the fields, and the file comes here with
//! that. A background job makes or changes a record per row under the same rules as the form; what a row got wrong is
//! kept, downloads as a CSV to put right, and only those rows are tried when the job runs again.

use crate::def::{Field, FieldOption, FieldType, Module};
use crate::error::{ApiError, ApiResult};
use crate::extension::{Draft, Via, WriteKind};
use crate::http::{AppState, generic_write, stamp_owner};
use crate::jobs::{Job, JobCtx, JobKind, NewJob, Step};
use crate::records::{Outcome, RecordView, Records, module_of};
use crate::sheets::{self, Sheet, file_error};
use axum::extract::{Multipart, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, Regex, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

pub const IMPORT: &str = "import-list";
/// Rows of one file at most.
pub const MOST: usize = 50_000;
/// The rows of the files being imported, some to a document; they go after two days.
const ROWS: &str = "_imports";
const AT_ONCE: usize = 25;

/// What becomes of a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    /// Rows of records that are here already are left out.
    Create,
    /// Only records that are here change.
    Update,
    Both,
}

/// What the person chose for the file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct How {
    mode: Mode,
    /// The field whose value says which record a row is; "" makes a new record of every row.
    #[serde(default)]
    by: String,
    /// Column (from 0) to field.
    columns: BTreeMap<usize, String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Params {
    batch: String,
    module: String,
    how: How,
    /// Set when the person may only touch their own records.
    owner: Option<String>,
}

enum Did {
    Wrote,
    /// It is here already, or says nothing new.
    Nothing,
}

pub(crate) fn kinds() -> Vec<JobKind> {
    let step = |ctx: JobCtx| async move { work(ctx).await.map_err(|e| e.message) };
    vec![JobKind::new(IMPORT, step).max_running_per_person(2)]
}

pub(crate) async fn ensure_indexes(db: &mongodb::Database) -> mongodb::error::Result<()> {
    let days = IndexOptions::builder()
        .expire_after(Duration::from_secs(2 * 86_400))
        .build();
    let old = IndexModel::builder()
        .keys(doc! { "at": 1 })
        .options(days)
        .build();
    let all = db.collection::<Document>(ROWS);
    all.create_index(old).await.map(|_| ())
}

fn kept(records: &Records) -> Collection<Document> {
    records.db.collection(ROWS)
}

/// The fields a file can fill: everything but attachments.
fn fillable(m: &Module) -> impl Iterator<Item = &Field> {
    m.fields.iter().filter(|f| f.kind != FieldType::File)
}

/// The fields that can say which record a row is.
fn tells_apart(f: &Field) -> bool {
    use FieldType::{Email, Number, Phone, Text, Url};
    matches!(f.kind, Text | Email | Phone | Url | Number)
}

/// Is what was chosen something this file and this list can do?
fn check(m: &Module, sheet: &Sheet, how: &How) -> ApiResult<()> {
    let wrong = |why: String| Err(ApiError::bad_request(why));
    let mut taken: Vec<&str> = Vec::new();
    for (column, key) in &how.columns {
        let Some(f) = fillable(m).find(|f| f.key == *key) else {
            return wrong(format!("A file cannot fill {key}."));
        };
        if *column >= sheet.headers.len() || taken.contains(&key.as_str()) {
            return wrong(format!("Match one column of the file to {}.", f.label));
        }
        taken.push(key);
    }
    if how.by.is_empty() {
        if how.mode != Mode::Create {
            return wrong("Choose the field that tells which record a row is.".into());
        }
    } else if !taken.contains(&how.by.as_str()) || !m.field(&how.by).is_some_and(tells_apart) {
        return wrong("The field that tells which record a row is needs a column.".into());
    }
    let needed =
        |f: &&Field| f.required && f.default_value.is_none() && m.owner.as_ref() != Some(&f.key);
    let mut missing = fillable(m)
        .filter(needed)
        .filter(|f| !taken.contains(&f.key.as_str()));
    match missing.next() {
        Some(f) if how.mode != Mode::Update => wrong(format!("Match a column to {}.", f.label)),
        _ if taken.is_empty() => wrong("Match at least one column.".into()),
        _ => Ok(()),
    }
}

/// Keeps the rows and starts the job.
async fn start(
    records: &Records,
    org: &str,
    module: &str,
    owner: Option<String>,
    (sheet, how): (Sheet, How),
    by: &str,
) -> ApiResult<Job> {
    generic_write(records, module)?;
    let def = records.def_for(org);
    let m = module_of(&def, module)?;
    let n = sheet.rows.len();
    if n == 0 {
        return Err(file_error("The file has no rows to import."));
    }
    if sheet.truncated {
        return Err(file_error(format!(
            "Import at most {MOST} rows at once. Split the file."
        )));
    }
    check(m, &sheet, &how)?;
    let batch = uuid::Uuid::new_v4().simple().to_string();
    let at = DateTime::now();
    let mut docs = Vec::new();
    for (i, rows) in sheet.rows.chunks(AT_ONCE).enumerate() {
        let left: Vec<i64> = (0i64..).zip(rows).map(|(r, _)| r).collect();
        docs.push(doc! {
            "_id": id(&batch, i), "orgId": org, "at": at, "headers": &sheet.headers,
            "rows": rows.to_vec(), "left": left, "why": {},
        });
    }
    for some in docs.chunks(100) {
        kept(records).insert_many(some).await?;
    }
    let what = if n == 1 { &m.singular } else { &m.name };
    let params = Params {
        batch,
        module: m.id.clone(),
        how,
        owner,
    };
    let label = format!("Import {n} {}", what.to_lowercase());
    let job = NewJob::new(IMPORT, &label, by)
        .params(json!(params))
        .total(n as u64);
    records.jobs().start(org, job).await
}

/// Documents of one file, in the order of its rows.
fn id(batch: &str, n: usize) -> String {
    format!("{batch}:{n:05}")
}

fn cells(d: &Document, key: &str) -> Vec<Vec<String>> {
    let text = |c: &Bson| c.as_str().unwrap_or_default().to_owned();
    let row = |r: &Bson| r.as_array().into_iter().flatten().map(text).collect();
    d.get_array(key).into_iter().flatten().map(row).collect()
}

/// One slice of a job: the rows of one document that are not in yet.
async fn work(ctx: JobCtx) -> ApiResult<Step> {
    let gone = || ApiError::bad_request("This is too long ago to run again.");
    let p: Params = serde_json::from_value(ctx.params.clone()).map_err(|_| gone())?;
    let at = ctx.cursor.as_ref().and_then(Value::as_u64).unwrap_or(0);
    let at = usize::try_from(at).unwrap_or(0);
    let all = kept(&ctx.records);
    let found = |n: usize| all.find_one(doc! { "_id": id(&p.batch, n), "orgId": &ctx.org });
    let part = found(at).await?.ok_or_else(gone)?;
    let def = ctx.records.def_for(&ctx.org);
    let m = module_of(&def, &p.module)?;
    let rows = cells(&part, "rows");
    let left: Vec<usize> = part
        .get_array("left")
        .into_iter()
        .flatten()
        .filter_map(|n| usize::try_from(n.as_i64()?).ok())
        .collect();
    let mut step = Step::progress();
    if left.len() < rows.len() {
        let before = i64::try_from(rows.len() - left.len()).unwrap_or(0);
        step = step.stat("done before", before);
    }
    for r in left {
        let row = rows.get(r).map(Vec::as_slice).unwrap_or_default();
        let mark = match one(&ctx, m, &p, row).await {
            Ok(did) => {
                step = match did {
                    Did::Wrote => step.succeeded(1),
                    Did::Nothing => step.stat("skipped", 1),
                };
                let why = format!("why.{r}");
                doc! { "$pull": { "left": i64::try_from(r).unwrap_or(0) }, "$unset": { why: "" } }
            }
            Err(e) => {
                let why = said(m, &e);
                // The header is the first line of the file.
                step = step.failure(format!("Row {}", at * AT_ONCE + r + 2), &why);
                doc! { "$set": { format!("why.{r}"): why } }
            }
        };
        // At once: a slice that is cut off and runs again must not make the same record twice.
        all.update_one(doc! { "_id": id(&p.batch, at) }, mark)
            .await?;
    }
    Ok(if found(at + 1).await?.is_some() {
        step.go_on(json!(at + 1))
    } else {
        step.finished()
    })
}

/// What is wrong with a row, with the names of the fields.
fn said(m: &Module, e: &ApiError) -> String {
    let field = |(key, why): (&String, &Value)| {
        let why = why.as_str().unwrap_or_default();
        let label = m.field(key).map_or(key.as_str(), |f| f.label.as_str());
        if why.starts_with(label) {
            why.to_owned()
        } else {
            format!("{label}: {why}")
        }
    };
    let all: Vec<String> = match &e.extra {
        Some(("fields", Value::Object(fields))) => fields.iter().map(field).collect(),
        _ => Vec::new(),
    };
    if all.is_empty() {
        e.message.clone()
    } else {
        all.join(" ")
    }
}

/// Makes or changes the record of one row.
async fn one(ctx: &JobCtx, m: &Module, p: &Params, row: &[String]) -> ApiResult<Did> {
    let records = &ctx.records;
    let mut values = Map::new();
    for (column, key) in &p.how.columns {
        let (Some(f), Some(raw)) = (m.field(key), row.get(*column)) else {
            continue;
        };
        // Exports put a ' before text a spreadsheet would take for a formula.
        let raw = match raw.strip_prefix('\'') {
            Some(rest) if rest.starts_with(['=', '+', '-', '@']) => rest,
            _ => raw,
        };
        if raw.trim().is_empty() {
            continue;
        }
        let v = match f.kind {
            FieldType::Ref => linked(records, &ctx.org, f, raw.trim()).await?,
            _ => value(f, raw.trim()),
        };
        values.insert(key.clone(), v);
    }
    if values.is_empty() {
        return Ok(Did::Nothing);
    }
    let current = here(ctx, m, p, &values).await?;
    match (&current, p.how.mode) {
        (Some(_), Mode::Create) => return Ok(Did::Nothing),
        (None, Mode::Update) => {
            let by = m.field(&p.how.by).map_or("", |f| f.label.as_str());
            let what = m.singular.to_lowercase();
            return Err(ApiError::bad_request(format!(
                "There is no {what} with this {by}."
            )));
        }
        _ => {}
    }
    if let Some(now) = &current {
        // An empty cell changes nothing.
        let mut all = now.values.clone();
        all.extend(values);
        values = all;
    }
    stamp_owner(records, &m.id, p.owner.as_deref(), &mut values)?;
    let actor = ctx.actor();
    let kind = if current.is_some() {
        WriteKind::Update
    } else {
        WriteKind::Create
    };
    let values = records
        .prepare(Draft {
            org: ctx.org.clone(),
            module: m.id.clone(),
            via: Via::Api,
            kind,
            actor: actor.email.clone(),
            values,
            current: current.clone(),
        })
        .await?;
    let Some(now) = current else {
        let made = records.create(&ctx.org, &m.id, &values, None, &actor);
        return made.await.map(|_| Did::Wrote);
    };
    if crate::values::normalize(m, &values).is_ok_and(|v| v == now.values) {
        return Ok(Did::Nothing);
    }
    let done = records.update(&ctx.org, &m.id, &now.id, &values, now.version, &actor);
    match done.await? {
        Outcome::Done(_) => Ok(Did::Wrote),
        _ => Err(ApiError::bad_request("It changed meanwhile.")),
    }
}

/// The text `s` whole, in any case.
fn same(s: &str) -> Bson {
    Bson::RegularExpression(Regex {
        pattern: format!("^{}$", regex::escape(s)),
        options: "i".into(),
    })
}

/// The record a row is about, when it is here.
async fn here(
    ctx: &JobCtx,
    m: &Module,
    p: &Params,
    values: &Map<String, Value>,
) -> ApiResult<Option<RecordView>> {
    let Some(f) = m.field(&p.how.by) else {
        return Ok(None);
    };
    let wanted = match values.get(&f.key) {
        Some(Value::String(s)) => same(s),
        Some(Value::Number(n)) => Bson::Double(n.as_f64().unwrap_or_default()),
        _ => return Ok(None),
    };
    let mut filter =
        doc! { "orgId": &ctx.org, "deletedAt": Bson::Null, format!("values.{}", f.key): wanted };
    if let (Some(field), Some(email)) = (&m.owner, &p.owner) {
        filter.insert(format!("values.{field}"), email);
    }
    let found = ctx.records.coll(&m.id).find(filter).limit(2).await?;
    let found: Vec<Document> = found.try_collect().await?;
    match &found[..] {
        [] => Ok(None),
        [d] => Ok(Some(RecordView::from_doc(d))),
        _ => Err(ApiError::bad_request(format!(
            "More than one {} has this {}.",
            m.singular.to_lowercase(),
            f.label
        ))),
    }
}

/// The record of another list a cell names by its title.
async fn linked(records: &Records, org: &str, f: &Field, title: &str) -> ApiResult<Value> {
    let def = records.def_for(org);
    let to = module_of(&def, f.module.as_deref().unwrap_or_default())?;
    let key = format!("values.{}", to.title_field);
    let filter = doc! { "orgId": org, "deletedAt": Bson::Null, key: same(title) };
    let found = records.coll(&to.id).find(filter).limit(2).await?;
    let found: Vec<Document> = found.try_collect().await?;
    let what = to.singular.to_lowercase();
    let wrong = |why: String| ApiError::invalid([(f.key.clone(), why)].into_iter().collect());
    match &found[..] {
        [d] => Ok(json!(d.get_str("_id").unwrap_or_default())),
        [] => Err(wrong(format!("There is no {what} “{title}”."))),
        _ => Err(wrong(format!("There is more than one {what} “{title}”."))),
    }
}

/// `31/12/2026`, `31-12-2026` and `2026-12-31T…` as `2026-12-31`; anything else as it is.
fn day(raw: &str) -> String {
    let parts: Vec<&str> = raw.split(['/', '-', '.']).collect();
    if let [d, m, y] = parts[..]
        && y.len() == 4
        && d.len() <= 2
        && m.len() <= 2
    {
        return format!("{y}-{m:0>2}-{d:0>2}");
    }
    raw.split('T').next().unwrap_or(raw).to_owned()
}

/// A cell as the form would send it; what cannot be read goes as it is, and the field says what is wrong with it.
fn value(f: &Field, raw: &str) -> Value {
    let option = |s: &str| {
        let s = s.trim();
        let low = s.to_lowercase();
        let is = |o: &&FieldOption| o.value == s || o.label.to_lowercase() == low;
        json!(f.options.iter().find(is).map_or(s, |o| o.value.as_str()))
    };
    match f.kind {
        FieldType::Number | FieldType::Currency => {
            let n = raw.trim_start_matches(['₹', '$', '€', '£', ' ']);
            let n = n.trim_start_matches("Rs.").trim_start_matches("INR");
            let n: String = n
                .chars()
                .filter(|c| *c != ',' && !c.is_whitespace())
                .collect();
            n.parse::<f64>().map_or(json!(raw), |n| json!(n))
        }
        FieldType::Date => json!(day(raw)),
        FieldType::Select => option(raw),
        FieldType::Tags | FieldType::Multiselect => {
            let each = raw.split([',', ';', '|']).filter(|t| !t.trim().is_empty());
            Value::Array(each.map(option).collect())
        }
        FieldType::Boolean => match raw.to_lowercase().as_str() {
            "yes" | "y" | "true" | "1" => json!(true),
            "no" | "n" | "false" | "0" => json!(false),
            _ => json!(raw),
        },
        _ => json!(raw),
    }
}

/// A cell of the sample file.
fn example(f: &Field) -> Value {
    if let Some(o) = f.options.first() {
        return json!(o.label);
    }
    match f.kind {
        FieldType::Number | FieldType::Currency => json!(100),
        FieldType::Date => json!("2026-12-31"),
        FieldType::Datetime => json!("2026-12-31T09:30:00Z"),
        FieldType::Boolean => json!("Yes"),
        FieldType::Email => json!("name@example.com"),
        FieldType::Phone => json!("+91 98765 43210"),
        FieldType::Url => json!("https://example.com"),
        FieldType::Tags | FieldType::Multiselect => json!("One; Two"),
        _ => json!(format!("{} of the first row", f.label)),
    }
}

fn attachment(bytes: Vec<u8>, mime: &str, name: &str) -> Response {
    let as_file = format!("attachment; filename=\"{name}\"");
    let head = [
        (header::CONTENT_TYPE, mime.to_owned()),
        (header::CONTENT_DISPOSITION, as_file),
    ];
    (head, bytes).into_response()
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/m/{module}/import-sample", get(sample))
        .route("/o/{org}/jobs/{id}/failed-rows", get(failed_rows))
}

pub(crate) fn upload_routes() -> Router<AppState> {
    Router::new().route("/o/{org}/m/{module}/import", post(import))
}

/// `POST /api/o/:org/m/:module/import` (multipart `file` and `how`).
async fn import(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, module)): Path<(String, String)>,
    mut multipart: Multipart,
) -> ApiResult<(StatusCode, Json<Job>)> {
    let (user, _, owner) = s.scoped(&headers, &org, &module).await?;
    let (sheet, how) = sheets::uploaded(&mut multipart, MOST).await?;
    let how = serde_json::from_str(&how)
        .map_err(|_| ApiError::bad_request("Say in the part how what each column fills."))?;
    let job = start(&s.records, &org, &module, owner, (sheet, how), &user.email).await?;
    let job = job.for_viewer(&user.email, user.admin);
    Ok((StatusCode::CREATED, Json(job)))
}

/// An Excel file with the columns a list takes and one row that shows how to write them.
async fn sample(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, module)): Path<(String, String)>,
) -> ApiResult<Response> {
    s.scoped(&headers, &org, &module).await?;
    let def = s.records.def_for(&org);
    let m = module_of(&def, &module)?;
    let heads: Vec<&str> = fillable(m).map(|f| f.label.as_str()).collect();
    let row: Vec<Value> = fillable(m).map(example).collect();
    let bytes = sheets::write_xlsx(&m.name, &heads, &[row]).map_err(|e| ApiError::internal(&e))?;
    let name = format!("{}-sample.xlsx", m.id);
    Ok(attachment(bytes, sheets::XLSX_MIME, &name))
}

/// The rows an import could not take, as they were in the file, each with what is wrong with it.
async fn failed_rows(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let (user, _) = s.org(&headers, &org).await?;
    let job = s.records.jobs().get(&org, &id).await?;
    let job = job.filter(|j| j.kind == IMPORT && (j.started_by == user.email || user.admin));
    let p = job.and_then(|j| serde_json::from_value::<Params>(j.params).ok());
    let gone = || ApiError::not_found("This import does not exist.");
    let p = p.ok_or_else(gone)?;
    let of = doc! { "$gte": format!("{}:", p.batch), "$lt": format!("{};", p.batch) };
    let parts: Vec<Document> = kept(&s.records)
        .find(doc! { "_id": of, "orgId": &org })
        .sort(doc! { "_id": 1 })
        .await?
        .try_collect()
        .await?;
    let first = parts.first().ok_or_else(gone)?;
    let text = |c: &Bson| c.as_str().unwrap_or_default().to_owned();
    let mut heads: Vec<String> = first
        .get_array("headers")
        .into_iter()
        .flatten()
        .map(text)
        .collect();
    let width = heads.len();
    heads.push("Problem".into());
    let mut rows = Vec::new();
    for part in &parts {
        let why = part.get_document("why").cloned().unwrap_or_default();
        for (r, row) in cells(part, "rows").into_iter().enumerate() {
            if let Ok(why) = why.get_str(r.to_string()) {
                let mut row: Vec<Value> = row.into_iter().map(Value::String).collect();
                row.resize(width, Value::Null);
                row.push(json!(why));
                rows.push(row);
            }
        }
    }
    let heads: Vec<&str> = heads.iter().map(String::as_str).collect();
    let bytes = sheets::write_csv(&heads, &rows).map_err(|e| ApiError::internal(&e))?;
    let name = format!("{}-to-fix.csv", p.module);
    Ok(attachment(bytes, "text/csv; charset=utf-8", &name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(kind: &str) -> Field {
        serde_json::from_value(json!({
            "key": "x", "label": "X", "type": kind,
            "options": [{ "value": "won", "label": "Deal won" }, { "value": "lost", "label": "Lost" }],
        }))
        .unwrap()
    }

    #[test]
    fn cells_are_read_as_people_write_them() {
        for (kind, raw, wanted) in [
            ("number", "1,250.5", json!(1250.5)),
            ("currency", "₹ 1,00,000", json!(100_000.0)),
            ("currency", "Rs. 40", json!(40.0)),
            ("number", "12 apples", json!("12 apples")),
            ("date", "31/12/2026", json!("2026-12-31")),
            ("date", "1-2-2027", json!("2027-02-01")),
            ("date", "2026-12-31T10:00:00", json!("2026-12-31")),
            ("date", "soon", json!("soon")),
            ("select", "deal WON", json!("won")),
            ("select", "maybe", json!("maybe")),
            ("multiselect", "Lost; deal won;", json!(["lost", "won"])),
            ("boolean", "Yes", json!(true)),
            ("boolean", "0", json!(false)),
            ("boolean", "perhaps", json!("perhaps")),
            ("text", "Mia", json!("Mia")),
        ] {
            assert_eq!(value(&field(kind), raw), wanted, "{kind}: {raw}");
        }
    }
}
