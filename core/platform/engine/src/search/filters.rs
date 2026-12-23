//! AI search of a table (README "Global search"): `POST /o/{org}/search/filters { table, text, columns }` turns one
//! sentence ("unpaid invoices over 500 from last month") into the table's own filters and the words left to search.
//! Only the columns given may be filtered, each with the operations its type has; an option list takes only its own
//! values. What the AI says is read as data: anything else is dropped, never trusted.

use super::{PROMPT_FILTERS, PROMPT_FILTERS_SYSTEM, clean};
use crate::aggregate::utc_today;
use crate::ai::AiAsk;
use crate::error::{ApiError, ApiResult};
use crate::http::AppState;
use axum::Json;
use axum::extract::{Path, State};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

/// The longest sentence, the most columns and options described, and the most filters kept.
const TEXT: usize = 500;
const COLUMNS: usize = 60;
const OPTIONS: usize = 100;
const KEPT: usize = 10;
const VALUE: usize = 200;

#[derive(Deserialize)]
pub(super) struct Body {
    #[serde(default)]
    table: String,
    text: String,
    columns: Vec<Column>,
}

/// A column the person may filter: its key, heading, type and, for a list, its options.
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct Column {
    field: String,
    label: String,
    #[serde(rename = "type")]
    kind: String,
    options: Vec<Choice>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct Choice {
    value: String,
    label: String,
}

/// What the AI read in the sentence.
#[derive(Deserialize, JsonSchema, Default)]
#[serde(default)]
pub(super) struct Reading {
    /// Words still to search for in the rows, or "" when the filters say it all.
    search: String,
    /// One filter per column at most.
    filters: Vec<Said>,
    /// One short sentence saying what is shown, in the language of the request.
    summary: String,
}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(default)]
pub(super) struct Said {
    /// The `field` of a column given.
    field: String,
    /// contains, eq, ne, in, gte, lte, between, is_true or is_false.
    op: String,
    /// The value of contains, eq, ne, gte and lte (dates as YYYY-MM-DD).
    value: Option<String>,
    /// The values of in, or [from, to] of between.
    values: Option<Vec<String>>,
}

/// The operations a column type has, as the table filters them.
fn ops(kind: &str) -> &'static [&'static str] {
    match kind {
        "number" => &["eq", "gte", "lte", "between"],
        "date" | "datetime" => &["eq", "gte", "lte", "between"],
        "boolean" => &["is_true", "is_false"],
        "enum" => &["eq", "ne", "in"],
        "text" => &["contains", "eq", "ne"],
        _ => &[],
    }
}

/// A value the column takes: a number, a date, or one of its options (its label also names it).
fn value_of(column: &Column, raw: &str) -> Option<String> {
    let raw = clean(raw, VALUE);
    match column.kind.as_str() {
        "number" => raw
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|_| raw),
        "date" | "datetime" => crate::values::parse_date(&raw).map(|_| raw),
        "enum" => column
            .options
            .iter()
            .find(|o| o.value == raw || o.label.eq_ignore_ascii_case(&raw))
            .map(|o| o.value.clone()),
        _ => (!raw.is_empty()).then_some(raw),
    }
}

/// The filters of a reading that fit the columns, one per column (the last wins), at most [`KEPT`].
pub(super) fn checked(columns: &[Column], said: Vec<Said>) -> Vec<Value> {
    let mut out: Vec<(String, Value)> = Vec::new();
    for s in said {
        let Some(column) = columns.iter().find(|c| c.field == s.field) else {
            continue;
        };
        if !ops(&column.kind).contains(&s.op.as_str()) {
            continue;
        }
        let filter = match s.op.as_str() {
            "is_true" | "is_false" => Some(json!({ "field": s.field, "op": s.op })),
            "in" => {
                let values: Vec<String> = s
                    .values
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|v| value_of(column, v))
                    .collect();
                (!values.is_empty())
                    .then(|| json!({ "field": s.field, "op": "in", "values": values }))
            }
            "between" => {
                let given = s.values.unwrap_or_default();
                let side = |i: usize| {
                    given
                        .get(i)
                        .filter(|v| !v.trim().is_empty())
                        .map(|v| value_of(column, v))
                };
                match (side(0), side(1)) {
                    (Some(None), _) | (_, Some(None)) | (None, None) => None,
                    (from, to) => Some(json!({ "field": s.field, "op": "between",
                        "values": [from.flatten().unwrap_or_default(), to.flatten().unwrap_or_default()] })),
                }
            }
            _ => s
                .value
                .as_deref()
                .and_then(|v| value_of(column, v))
                .map(|v| json!({ "field": s.field, "op": s.op, "value": v })),
        };
        if let Some(filter) = filter {
            out.retain(|(field, _)| *field != s.field);
            out.push((s.field, filter));
        }
    }
    out.into_iter().take(KEPT).map(|(_, f)| f).collect()
}

/// How the columns are described to the AI: one line each.
fn described(columns: &[Column]) -> String {
    columns
        .iter()
        .map(|c| {
            let options: Vec<String> = c
                .options
                .iter()
                .take(OPTIONS)
                .map(|o| format!("{} = {}", clean(&o.value, 80), clean(&o.label, 80)))
                .collect();
            let list = if options.is_empty() {
                String::new()
            } else {
                format!("; options: {}", options.join(", "))
            };
            format!(
                "- {} ({}): {}{list}",
                clean(&c.field, 80),
                c.kind,
                clean(&c.label, 80)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) async fn read(
    State(s): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Body>,
) -> ApiResult<Json<Value>> {
    let (user, _) = s.org(&headers, &org).await?;
    let text = clean(&body.text, TEXT);
    if text.chars().count() < 3 {
        return Err(ApiError::bad_request("Write at least three letters."));
    }
    let columns: Vec<Column> = body
        .columns
        .into_iter()
        .filter(|c| !c.field.is_empty() && !ops(&c.kind).is_empty())
        .take(COLUMNS)
        .collect();
    if columns.is_empty() {
        return Err(ApiError::bad_request("This table has no column to filter."));
    }
    let marker = format!("REQUEST-{}", uuid::Uuid::new_v4().simple());
    let reading: Reading = s
        .records
        .ai()
        .ask_json(
            &org,
            AiAsk::new(PROMPT_FILTERS)
                .system(PROMPT_FILTERS_SYSTEM)
                .var("table", clean(&body.table, 80))
                .var("columns", described(&columns))
                .var("today", utc_today())
                .var("text", text)
                .var("marker", marker)
                .by(&user.email)
                .max_tokens(500),
        )
        .await?;
    Ok(Json(json!({
        "search": clean(&reading.search, VALUE),
        "filters": checked(&columns, reading.filters),
        "summary": clean(&reading.summary, 300),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns() -> Vec<Column> {
        let column = |field: &str, kind: &str| Column {
            field: field.into(),
            label: field.to_uppercase(),
            kind: kind.into(),
            options: vec![],
        };
        let mut status = column("status", "enum");
        status.options = vec![
            Choice {
                value: "paid".into(),
                label: "Paid".into(),
            },
            Choice {
                value: "due".into(),
                label: "Not paid".into(),
            },
        ];
        vec![
            column("name", "text"),
            column("total", "number"),
            column("issued", "date"),
            column("sent", "boolean"),
            status,
        ]
    }

    fn said(field: &str, op: &str, value: Option<&str>, values: Option<&[&str]>) -> Said {
        Said {
            field: field.into(),
            op: op.into(),
            value: value.map(Into::into),
            values: values.map(|v| v.iter().map(|s| (*s).to_owned()).collect()),
        }
    }

    #[test]
    fn only_columns_given_with_their_own_operations_and_values_are_kept() {
        let kept = checked(
            &columns(),
            vec![
                said("name", "contains", Some(" Acme "), None),
                said("total", "gte", Some("500"), None),
                said("total", "lte", Some("900"), None),
                said("issued", "between", None, Some(&["2026-11-01", ""])),
                said("sent", "is_false", None, None),
                said("status", "in", None, Some(&["not paid", "lost", "paid"])),
                said("owner", "eq", Some("ana"), None),
                said("name", "gte", Some("a"), None),
                said("total", "eq", Some("many"), None),
                said("issued", "eq", Some("last month"), None),
                said("issued", "between", None, Some(&["", ""])),
                said("issued", "between", None, Some(&["soon", "2026-12-01"])),
                said("status", "in", None, Some(&["lost"])),
                said("status", "eq", None, None),
            ],
        );
        assert_eq!(
            Value::Array(kept),
            json!([
                { "field": "name", "op": "contains", "value": "Acme" },
                { "field": "total", "op": "lte", "value": "900" },
                { "field": "issued", "op": "between", "values": ["2026-11-01", ""] },
                { "field": "sent", "op": "is_false" },
                { "field": "status", "op": "in", "values": ["due", "paid"] },
            ])
        );
        let many: Vec<Said> = (0..12)
            .map(|i| said(&format!("f{i}"), "contains", Some("x"), None))
            .collect();
        let wide: Vec<Column> = (0..12)
            .map(|i| Column {
                field: format!("f{i}"),
                kind: "text".into(),
                ..Column::default()
            })
            .collect();
        assert_eq!(checked(&wide, many).len(), KEPT);
    }

    #[test]
    fn columns_are_described_one_line_each() {
        let text = described(&columns());
        assert!(text.contains("- total (number): TOTAL"), "{text}");
        assert!(
            text.contains("- status (enum): STATUS; options: paid = Paid, due = Not paid"),
            "{text}"
        );
        assert_eq!(ops("actions"), &[] as &[&str]);
    }
}
