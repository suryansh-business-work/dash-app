//! The list pages' server side for the CRM's data catalogues (call prompts, services offered, option lists): the
//! `DataTable` query (search, typed column filters, sort, page) over rows already shaped for the page.
//! Each list says what it allows: a filter or sort on a field the list does not allow is dropped.

use serde::Deserialize;
use serde_json::{Value, json};
use std::cmp::Ordering;

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Sort {
    pub field: String,
    pub dir: String,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Filter {
    pub field: String,
    pub op: String,
    pub value: Option<String>,
    pub values: Option<Vec<String>>,
}

#[derive(Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct TableQuery {
    pub search: String,
    pub page: usize,
    pub page_size: usize,
    pub sort: Option<Sort>,
    pub filters: Vec<Filter>,
}

impl Default for TableQuery {
    fn default() -> Self {
        Self {
            search: String::new(),
            page: 1,
            page_size: 25,
            sort: None,
            filters: Vec::new(),
        }
    }
}

/// What a list allows: the fields search reads, the fields a column may sort and filter on, and the default order
/// (field, descending), applied in turn.
pub struct Allow<'a> {
    pub search: &'a [&'a str],
    pub sort: &'a [&'a str],
    pub filter: &'a [&'a str],
    pub default_sort: &'a [(&'a str, bool)],
}

/// A row's field as lowercase text, for search and filters.
pub fn text(row: &Value, field: &str) -> String {
    match &row[field] {
        Value::String(s) => s.to_lowercase(),
        Value::Bool(b) => b.to_string(),
        Value::Null => String::new(),
        Value::Array(a) => a
            .iter()
            .map(|v| v.as_str().unwrap_or_default().to_lowercase())
            .collect::<Vec<_>>()
            .join(","),
        other => other.to_string(),
    }
}

fn number(row: &Value, field: &str) -> Option<f64> {
    match &row[field] {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// A filter's value and values in lowercase.
pub fn lowered(f: &Filter) -> (String, Vec<String>) {
    let want = f.value.clone().unwrap_or_default().to_lowercase();
    let list = f
        .values
        .clone()
        .unwrap_or_default()
        .iter()
        .map(|v| v.to_lowercase())
        .collect();
    (want, list)
}

/// Does `row` pass one column filter? (Dates compare as `YYYY-MM-DD`; numbers as numbers.)
pub fn matches(row: &Value, f: &Filter) -> bool {
    let have = text(row, &f.field);
    let (want, list) = lowered(f);
    let day = |s: &str| s.chars().take(10).collect::<String>();
    let num = |s: &str| s.trim().parse::<f64>().ok();
    let cmp = |w: &str| match (number(row, &f.field), num(w)) {
        (Some(a), Some(b)) => a.partial_cmp(&b),
        _ => Some(day(&have).cmp(&w.to_owned())),
    };
    match f.op.as_str() {
        "contains" => have.contains(&want),
        "eq" => match (number(row, &f.field), num(&want)) {
            (Some(a), Some(b)) => (a - b).abs() < f64::EPSILON,
            _ => have == want,
        },
        "ne" => have != want,
        "in" => {
            let parts: Vec<&str> = have.split(',').collect();
            list.is_empty() || list.iter().any(|v| parts.contains(&v.as_str()))
        }
        "is_true" => row[&f.field] == json!(true),
        "is_false" => row[&f.field] != json!(true),
        "gte" => cmp(&want).is_some_and(|o| o != Ordering::Less),
        "lte" => cmp(&want).is_some_and(|o| o != Ordering::Greater),
        "between" => {
            let from = list.first().cloned().unwrap_or_default();
            let to = list.get(1).cloned().unwrap_or_default();
            (from.is_empty() || cmp(&from).is_some_and(|o| o != Ordering::Less))
                && (to.is_empty() || cmp(&to).is_some_and(|o| o != Ordering::Greater))
        }
        _ => true,
    }
}

fn compare(a: &Value, b: &Value, field: &str) -> Ordering {
    match (number(a, field), number(b, field)) {
        (Some(x), Some(y)) if !a[field].is_string() => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
        _ => match (&a[field], &b[field]) {
            (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
            _ => text(a, field).cmp(&text(b, field)),
        },
    }
}

/// Searches, filters and sorts `rows` (no paging).
pub fn select(rows: Vec<Value>, q: &TableQuery, allow: &Allow) -> Vec<Value> {
    let search = q.search.trim().to_lowercase();
    let mut rows: Vec<Value> = rows
        .into_iter()
        .filter(|r| search.is_empty() || allow.search.iter().any(|k| text(r, k).contains(&search)))
        .filter(|r| {
            q.filters
                .iter()
                .filter(|f| allow.filter.contains(&f.field.as_str()))
                .all(|f| matches(r, f))
        })
        .collect();
    let mut order: Vec<(String, bool)> = Vec::new();
    if let Some(s) = q
        .sort
        .as_ref()
        .filter(|s| allow.sort.contains(&s.field.as_str()))
    {
        order.push((s.field.clone(), s.dir == "desc"));
    }
    order.extend(
        allow
            .default_sort
            .iter()
            .map(|(f, d)| ((*f).to_owned(), *d)),
    );
    rows.sort_by(|a, b| {
        order.iter().fold(Ordering::Equal, |o, (field, desc)| {
            o.then_with(|| {
                let c = compare(a, b, field);
                if *desc { c.reverse() } else { c }
            })
        })
    });
    rows
}

/// Searches, filters, sorts and pages `rows`: `{ rows, total, page, pageSize }`.
pub fn run(rows: Vec<Value>, q: &TableQuery, allow: &Allow) -> Value {
    let rows = select(rows, q, allow);
    let total = rows.len();
    let size = q.page_size.clamp(1, 100);
    let page = q.page.max(1);
    let rows: Vec<Value> = rows
        .into_iter()
        .skip((page - 1) * size)
        .take(size)
        .collect();
    json!({ "rows": rows, "total": total, "page": page, "pageSize": size })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALLOW: Allow = Allow {
        search: &["name", "note"],
        sort: &["name", "order"],
        filter: &["name", "active", "order", "createdAt", "kinds"],
        default_sort: &[("active", true), ("name", false)],
    };

    fn rows() -> Vec<Value> {
        vec![
            json!({ "name": "Beta", "note": "x", "active": false, "order": 2, "createdAt": "2026-10-02T10:00:00Z", "kinds": ["a"] }),
            json!({ "name": "alpha", "note": "find me", "active": true, "order": 10, "createdAt": "2026-10-01T10:00:00Z", "kinds": ["a", "b"] }),
            json!({ "name": "Gamma", "note": "", "active": true, "order": 1, "createdAt": "2026-10-03T10:00:00Z", "kinds": [] }),
        ]
    }

    fn names(v: &Value) -> Vec<String> {
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn default_order_puts_active_first_then_name() {
        let out = run(rows(), &TableQuery::default(), &ALLOW);
        assert_eq!(names(&out), ["alpha", "Gamma", "Beta"]);
        assert_eq!(out["total"], 3);
    }

    #[test]
    fn search_filters_sort_and_pages() {
        let q = |v: Value| serde_json::from_value::<TableQuery>(v).unwrap();
        assert_eq!(
            names(&run(rows(), &q(json!({ "search": "FIND" })), &ALLOW)),
            ["alpha"]
        );
        let numeric = q(json!({ "sort": { "field": "order", "dir": "asc" } }));
        assert_eq!(
            names(&run(rows(), &numeric, &ALLOW)),
            ["Gamma", "Beta", "alpha"]
        );
        let f = q(json!({ "filters": [{ "field": "active", "op": "is_false" }] }));
        assert_eq!(names(&run(rows(), &f, &ALLOW)), ["Beta"]);
        let f = q(json!({ "filters": [{ "field": "order", "op": "gte", "value": "2" }] }));
        assert_eq!(names(&run(rows(), &f, &ALLOW)), ["alpha", "Beta"]);
        let f = q(
            json!({ "filters": [{ "field": "createdAt", "op": "between", "values": ["2026-10-02", "2026-10-03"] }] }),
        );
        assert_eq!(names(&run(rows(), &f, &ALLOW)), ["Gamma", "Beta"]);
        let f = q(json!({ "filters": [{ "field": "kinds", "op": "in", "values": ["b"] }] }));
        assert_eq!(names(&run(rows(), &f, &ALLOW)), ["alpha"]);
        let f = q(
            json!({ "filters": [{ "field": "name", "op": "eq", "value": "beta" }, { "field": "note", "op": "eq", "value": "nope" }] }),
        );
        assert_eq!(
            names(&run(rows(), &f, &ALLOW)),
            ["Beta"],
            "a filter on a field the list does not allow is dropped"
        );
        let paged = run(rows(), &q(json!({ "page": 2, "pageSize": 2 })), &ALLOW);
        assert_eq!(names(&paged), ["Beta"]);
        assert_eq!(paged["total"], 3);
    }
}
