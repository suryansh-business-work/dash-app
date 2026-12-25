//! Spreadsheets (README "Spreadsheets"): read CSV, Excel (xlsx, xls) and OpenDocument sheets into text rows, and
//! write xlsx or CSV. Imports read the first sheet; exports write one sheet with a bold, frozen header row.
//!
//! ```ignore
//! let sheet = sheets::read(&bytes, "leads.xlsx")?;
//! let email = sheets::email_column(&sheet);
//! let xlsx = sheets::write_xlsx("Leads", &["Name", "Email"], &[vec![json!("Cafe Blue"), json!("a@x.io")]])?;
//! ```

use crate::def::FieldType;
use crate::error::{ApiError, ApiResult};
use crate::http::{AppState, list_query};
use crate::records::{RecordView, Records};
use crate::values::{FieldErrors, civil_from_days, days_from_civil, is_email};
use axum::body::Body;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use calamine::{Data, Reader};
use futures::TryStreamExt;
use mongodb::bson::Document;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Cursor;

/// The most data rows read from a sheet, and written to an export.
pub const MAX_ROWS: usize = 10_000;
/// The most columns read.
pub const MAX_COLS: usize = 200;
/// The longest cell text kept.
const CELL_MAX: usize = 10_000;
pub const XLSX_MIME: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

/// A sheet read as text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Sheet {
    /// The sheet's name (`Sheet1`; `CSV` for a CSV file).
    pub sheet: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Data rows in the file, counted up to [`MAX_ROWS`].
    pub total: usize,
    /// The file had more than [`MAX_ROWS`] data rows; only those were read.
    pub truncated: bool,
}

fn clip(s: &str) -> String {
    s.trim().chars().take(CELL_MAX).collect()
}

/// A cell as text: whole numbers without `.0`, dates as `YYYY-MM-DD` (with `THH:MM:SS` when they have a time).
fn cell_text(d: &Data) -> String {
    match d {
        Data::Empty | Data::Error(_) => String::new(),
        Data::String(s) | Data::DateTimeIso(s) | Data::DurationIso(s) => clip(s),
        Data::Bool(b) => b.to_string(),
        Data::Int(i) => i.to_string(),
        #[allow(clippy::cast_possible_truncation)]
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                f.to_string()
            }
        }
        Data::DateTime(dt) => {
            let (y, m, day, h, min, s, _) = dt.to_ymd_hms_milli();
            if dt.is_duration() {
                return dt.as_f64().to_string();
            }
            let date = civil_from_days(days_from_civil(i64::from(y), u32::from(m), u32::from(day)));
            if h == 0 && min == 0 && s == 0 {
                date
            } else {
                format!("{date}T{h:02}:{min:02}:{s:02}")
            }
        }
    }
}

/// Reads the first sheet of a CSV, xlsx, xls or ods file. The first non-empty row is the header row; rows that
/// are wholly empty are skipped. An error (for people) when it is not a sheet or cannot be read.
pub fn read(bytes: &[u8], name: &str) -> Result<Sheet, String> {
    read_up_to(bytes, name, MAX_ROWS)
}

/// [`read`] with a limit of its own.
pub fn read_up_to(bytes: &[u8], name: &str, most: usize) -> Result<Sheet, String> {
    let zip = bytes.starts_with(b"PK\x03\x04");
    let ole = bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut truncated = false;
    let sheet_name;
    if zip || ole {
        let mut book =
            calamine::open_workbook_auto_from_rs(Cursor::new(bytes.to_vec())).map_err(|_| {
                "This spreadsheet cannot be read. Save it again as .xlsx or .csv.".to_owned()
            })?;
        sheet_name = book.sheet_names().first().cloned().unwrap_or_default();
        let range = book
            .worksheet_range_at(0)
            .ok_or("This spreadsheet has no sheets.")?
            .map_err(|_| {
                "This spreadsheet cannot be read. Save it again as .xlsx or .csv.".to_owned()
            })?;
        for row in range.rows() {
            let cells: Vec<String> = row.iter().take(MAX_COLS).map(cell_text).collect();
            if cells.iter().all(String::is_empty) {
                continue;
            }
            if rows.len() > most {
                truncated = true;
                break;
            }
            rows.push(cells);
        }
    } else {
        let ext = name.rsplit_once(".").map(|(_, e)| e.to_ascii_lowercase());
        if matches!(ext.as_deref(), Some("xlsx" | "xls" | "xlsm" | "ods")) {
            return Err(
                "This file is not a valid spreadsheet. Save it again as .xlsx or .csv.".into(),
            );
        }
        let text = std::str::from_utf8(bytes)
            .map_err(|_| "Use a CSV saved as UTF-8, or an Excel file.".to_owned())?;
        if text.contains('\0') {
            return Err("This file is not a spreadsheet.".into());
        }
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        sheet_name = "CSV".to_owned();
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .delimiter(delimiter(text))
            .from_reader(text.as_bytes());
        for record in reader.records() {
            let record = record.map_err(|e| format!("This CSV cannot be read: {e}."))?;
            let cells: Vec<String> = record.iter().take(MAX_COLS).map(clip).collect();
            if cells.iter().all(String::is_empty) {
                continue;
            }
            if rows.len() > most {
                truncated = true;
                break;
            }
            rows.push(cells);
        }
    }
    let mut it = rows.into_iter();
    let headers = it.next().unwrap_or_default();
    let width = headers.len();
    let rows: Vec<Vec<String>> = it
        .map(|mut r| {
            r.resize(width.max(r.len()), String::new());
            r
        })
        .collect();
    Ok(Sheet {
        sheet: sheet_name,
        headers,
        total: rows.len(),
        rows,
        truncated,
    })
}

/// The delimiter of a CSV: the one of `, ; tab |` that splits the first line most.
fn delimiter(text: &str) -> u8 {
    let first = text.lines().next().unwrap_or_default();
    let count = |d: u8| first.bytes().filter(|b| *b == d).count();
    // Ties go to the first of the list (reversed, since max_by_key keeps the last maximum).
    b",;\t|"
        .iter()
        .rev()
        .copied()
        .filter(|d| count(*d) > 0)
        .max_by_key(|d| count(*d))
        .unwrap_or(b',')
}

pub(crate) fn normalize(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase()
}

/// The first column whose header matches one of `names` (ignoring case, spaces and punctuation).
pub fn find_column(headers: &[String], names: &[&str]) -> Option<usize> {
    let wanted: Vec<String> = names.iter().map(|n| normalize(n)).collect();
    headers.iter().position(|h| wanted.contains(&normalize(h)))
}

/// The column that holds email addresses: by its header (`Email`, `E-mail`, `Email address`, `Mail`), else the
/// column where most of the first 50 rows are emails.
pub fn email_column(sheet: &Sheet) -> Option<usize> {
    if let Some(i) = find_column(
        &sheet.headers,
        &[
            "email",
            "e-mail",
            "email address",
            "email id",
            "mail",
            "emails",
        ],
    ) {
        return Some(i);
    }
    let sample: Vec<&Vec<String>> = sheet.rows.iter().take(50).collect();
    (0..sheet.headers.len())
        .map(|c| {
            let n = sample
                .iter()
                .filter(|r| r.get(c).is_some_and(|v| is_email(v.trim())))
                .count();
            (c, n)
        })
        .filter(|(_, n)| *n * 2 > sample.len() && *n > 0)
        .max_by_key(|(_, n)| *n)
        .map(|(c, _)| c)
}

/// Text that a spreadsheet program would run as a formula gets a leading `'` (CSV only: xlsx cells are text).
fn safe_csv(s: &str) -> String {
    if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_owned()
    }
}

fn value_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "Yes" } else { "No" }.to_owned(),
        Value::Number(n) => n.to_string(),
        Value::Array(a) => a.iter().map(value_text).collect::<Vec<_>>().join("; "),
        Value::Object(_) => v.to_string(),
    }
}

/// A CSV file (UTF-8 with a BOM, so Excel opens it right) of a header row and rows of JSON values.
pub fn write_csv(headers: &[&str], rows: &[Vec<Value>]) -> Result<Vec<u8>, String> {
    let mut w = csv::Writer::from_writer(b"\xEF\xBB\xBF".to_vec());
    w.write_record(headers.iter().map(|h| safe_csv(h)))
        .map_err(|e| e.to_string())?;
    for r in rows {
        w.write_record(r.iter().map(|v| safe_csv(&value_text(v))))
            .map_err(|e| e.to_string())?;
    }
    w.into_inner().map_err(|e| e.to_string())
}

/// An xlsx workbook of one sheet: a bold, frozen header row, then rows of JSON values (numbers as numbers, booleans
/// as Yes/No, lists joined with `; `).
pub fn write_xlsx(sheet: &str, headers: &[&str], rows: &[Vec<Value>]) -> Result<Vec<u8>, String> {
    use rust_xlsxwriter::{Format, Workbook};
    let mut book = Workbook::new();
    let ws = book.add_worksheet();
    let name: String = sheet
        .chars()
        .filter(|c| !"[]:*?/\\".contains(*c))
        .take(31)
        .collect();
    ws.set_name(if name.trim().is_empty() {
        "Sheet1"
    } else {
        name.trim()
    })
    .map_err(|e| e.to_string())?;
    let bold = Format::new().set_bold();
    for (c, h) in headers.iter().enumerate() {
        let col = u16::try_from(c).map_err(|e| e.to_string())?;
        ws.write_string_with_format(0, col, *h, &bold)
            .map_err(|e| e.to_string())?;
    }
    for (r, row) in rows.iter().enumerate() {
        let line = u32::try_from(r + 1).map_err(|e| e.to_string())?;
        for (c, v) in row.iter().enumerate() {
            let col = u16::try_from(c).map_err(|e| e.to_string())?;
            match v {
                Value::Null => continue,
                Value::Number(n) => match n.as_f64() {
                    Some(f) => ws.write_number(line, col, f),
                    None => ws.write_string(line, col, n.to_string()),
                },
                other => ws.write_string(line, col, value_text(other)),
            }
            .map_err(|e| e.to_string())?;
        }
    }
    ws.set_freeze_panes(1, 0).map_err(|e| e.to_string())?;
    ws.autofit();
    book.save_to_buffer().map_err(|e| e.to_string())
}

// HTTP routes

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/o/{org}/m/{module}/export", get(export))
}

/// Routes that take a large body (mounted with the upload limit).
pub(crate) fn upload_routes() -> Router<AppState> {
    Router::new().route("/o/{org}/sheets/inspect", axum::routing::post(inspect))
}

pub(crate) fn file_error(message: impl Into<String>) -> ApiError {
    let mut fields = FieldErrors::new();
    fields.insert("file".into(), message.into());
    ApiError::invalid(fields)
}

/// `POST /api/o/:org/sheets/inspect?rows=20` (multipart `file`).
async fn inspect(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    mut multipart: Multipart,
) -> ApiResult<Json<Value>> {
    s.org(&headers, &org).await?;
    let rows = q.get("rows").and_then(|r| r.parse::<usize>().ok());
    // A first look counts as many rows as an import takes.
    let most = rows.map_or(MAX_ROWS, |_| crate::imports::MOST);
    let (mut sheet, _) = uploaded(&mut multipart, most).await?;
    let email = email_column(&sheet);
    if let Some(n) = rows {
        sheet.rows.truncate(n);
    }
    Ok(Json(json!({
        "sheet": sheet.sheet, "headers": sheet.headers, "rows": sheet.rows, "total": sheet.total,
        "truncated": sheet.truncated, "emailColumn": email,
    })))
}

/// The sheet sent in the part `file`, and the text of the part `how` that came with it ("" when there is none).
pub(crate) async fn uploaded(multipart: &mut Multipart, most: usize) -> ApiResult<(Sheet, String)> {
    let bad = |e: axum::extract::multipart::MultipartError| ApiError::bad_request(e.body_text());
    let (mut sheet, mut how) = (None, String::new());
    while let Some(mut part) = multipart.next_field().await.map_err(bad)? {
        if part.name() == Some("how") {
            how = part.text().await.map_err(bad)?;
            continue;
        }
        if part.name() != Some("file") {
            continue;
        }
        let name = crate::files::clean_name(part.file_name().unwrap_or("sheet"));
        let max = u64::from(crate::files::MAX_SIZE_MB) * 1024 * 1024;
        let mut bytes: Vec<u8> = Vec::new();
        while let Some(chunk) = part.chunk().await.map_err(bad)? {
            if (bytes.len() + chunk.len()) as u64 > max {
                return Err(file_error(format!(
                    "Use a file of at most {} MB.",
                    crate::files::MAX_SIZE_MB
                )));
            }
            bytes.extend_from_slice(&chunk);
        }
        if bytes.is_empty() {
            return Err(file_error("This file is empty."));
        }
        sheet = Some(read_up_to(&bytes, &name, most).map_err(file_error)?);
    }
    let sheet =
        sheet.ok_or_else(|| ApiError::bad_request("Send the file in a part named file."))?;
    Ok((sheet, how))
}

/// A record's value of one field as an export cell.
fn export_cell(field: &crate::def::Field, view: &RecordView) -> Value {
    let v = view.values.get(&field.key).cloned().unwrap_or(Value::Null);
    match field.kind {
        FieldType::Ref => view
            .refs
            .get(&field.key)
            .and_then(|r| r.get("title"))
            .cloned()
            .unwrap_or(Value::Null),
        FieldType::File => match v {
            Value::Array(a) => Value::String(
                a.iter()
                    .filter_map(|f| f.get("name").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("; "),
            ),
            Value::Object(o) => o.get("name").cloned().unwrap_or(Value::Null),
            other => other,
        },
        _ if !field.options.is_empty() => {
            let label = |x: &Value| {
                x.as_str()
                    .and_then(|s| field.options.iter().find(|o| o.value == s))
                    .map_or_else(|| x.clone(), |o| Value::String(o.label.clone()))
            };
            match &v {
                Value::Array(a) => Value::Array(a.iter().map(label).collect()),
                other => label(other),
            }
        }
        _ => v,
    }
}

/// `GET /api/o/:org/m/:module/export?format=xlsx|csv&…list query`.
async fn export(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, module_id)): Path<(String, String)>,
    Query(mut q): Query<HashMap<String, String>>,
) -> ApiResult<Response> {
    let (_, _, owner) = s.scoped(&headers, &org, &module_id).await?;
    let format = q.remove("format").unwrap_or_else(|| "xlsx".into());
    if format != "xlsx" && format != "csv" {
        return Err(ApiError::bad_request("format must be xlsx or csv."));
    }
    q.remove("page");
    q.remove("pageSize");
    let mut lq = list_query(&q)?;
    lq.owner = owner;
    let def = s.records.def_for(&org);
    let module = crate::records::module_of(&def, &module_id)?;
    let filter = Records::list_filter(module, &org, &lq)?;
    #[allow(clippy::cast_possible_wrap)]
    let docs: Vec<Document> = s
        .records
        .coll(&module_id)
        .find(filter)
        .sort(Records::sort_doc(module, &lq)?)
        .limit(MAX_ROWS as i64 + 1)
        .await?
        .try_collect()
        .await?;
    let truncated = docs.len() > MAX_ROWS;
    let mut views: Vec<RecordView> = docs
        .iter()
        .take(MAX_ROWS)
        .map(RecordView::from_doc)
        .collect();
    s.records.with_refs(&org, module, &mut views).await?;
    let mut head: Vec<&str> = module.fields.iter().map(|f| f.label.as_str()).collect();
    head.extend(["Created", "Updated"]);
    let rows: Vec<Vec<Value>> = views
        .iter()
        .map(|v| {
            let mut row: Vec<Value> = module.fields.iter().map(|f| export_cell(f, v)).collect();
            row.push(Value::String(v.created_at.clone()));
            row.push(Value::String(v.updated_at.clone()));
            row
        })
        .collect();
    let (bytes, mime, ext) = if format == "csv" {
        (
            write_csv(&head, &rows).map_err(|e| ApiError::internal(&e))?,
            "text/csv; charset=utf-8",
            "csv",
        )
    } else {
        (
            write_xlsx(&module.name, &head, &rows).map_err(|e| ApiError::internal(&e))?,
            XLSX_MIME,
            "xlsx",
        )
    };
    let file = format!("{}-{}.{ext}", module.id, crate::aggregate::utc_today());
    let mut res = (StatusCode::OK, Body::from(bytes)).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{file}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    if truncated {
        h.insert("x-export-truncated", HeaderValue::from_static("1"));
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_csv_with_any_delimiter() {
        let s = read(
            "\u{feff}Name;Email\nCafe Blue;a@x.io\n;\nTea;b@x.io;extra\n".as_bytes(),
            "x.csv",
        )
        .unwrap();
        assert_eq!(s.headers, vec!["Name", "Email"]);
        assert_eq!(
            s.rows,
            vec![vec!["Cafe Blue", "a@x.io"], vec!["Tea", "b@x.io", "extra"]]
        );
        assert_eq!((s.total, s.truncated, s.sheet.as_str()), (2, false, "CSV"));
        assert_eq!(email_column(&s), Some(1));
        let t = read(b"a\tb\n1\t2\n", "t.csv").unwrap();
        assert_eq!(t.rows, vec![vec!["1", "2"]]);
        assert!(read(b"\xff\xfe", "x.csv").is_err());
    }

    #[test]
    fn round_trips_xlsx() {
        let rows = vec![
            vec![
                json!("Cafe Blue"),
                json!(4.5),
                json!(true),
                json!(["a", "b"]),
            ],
            vec![json!("=1+1"), json!(7), Value::Null, json!("c@x.io")],
        ];
        let bytes = write_xlsx("Leads: all", &["Name", "Score", "Open", "Tags"], &rows).unwrap();
        let s = read(&bytes, "leads.xlsx").unwrap();
        assert_eq!(s.sheet, "Leads all");
        assert_eq!(s.headers, vec!["Name", "Score", "Open", "Tags"]);
        assert_eq!(s.rows[0], vec!["Cafe Blue", "4.5", "Yes", "a; b"]);
        assert_eq!(s.rows[1], vec!["=1+1", "7", "", "c@x.io"]);
    }

    #[test]
    fn writes_safe_csv() {
        let bytes = write_csv(
            &["Name", "Note"],
            &[vec![json!("=HYPERLINK(1)"), json!("ok")]],
        )
        .unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.starts_with('\u{feff}'));
        assert!(text.contains("'=HYPERLINK(1),ok"), "{text}");
    }

    #[test]
    fn finds_columns() {
        let h: Vec<String> = ["Business Name", "E-mail", "Phone"]
            .map(String::from)
            .to_vec();
        assert_eq!(find_column(&h, &["business name"]), Some(0));
        assert_eq!(find_column(&h, &["email"]), Some(1));
        let s = Sheet {
            headers: vec!["A".into(), "B".into()],
            rows: vec![
                vec!["x".into(), "a@x.io".into()],
                vec!["y".into(), "b@x.io".into()],
            ],
            ..Sheet::default()
        };
        assert_eq!(email_column(&s), Some(1));
    }

    #[test]
    fn formats_excel_dates() {
        use calamine::{ExcelDateTime, ExcelDateTimeType};
        let d = Data::DateTime(ExcelDateTime::new(
            45943.0,
            ExcelDateTimeType::DateTime,
            false,
        ));
        assert_eq!(cell_text(&d), "2025-10-13");
        let t = Data::DateTime(ExcelDateTime::new(
            45943.5,
            ExcelDateTimeType::DateTime,
            false,
        ));
        assert_eq!(cell_text(&t), "2025-10-13T12:00:00");
        assert_eq!(cell_text(&Data::Float(3.0)), "3");
    }
}
