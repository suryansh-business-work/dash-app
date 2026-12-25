//! The leads list: search, column filters, sort and paging over the
//! organization's leads, with the duplicate flag, the assignee's name, the quality summary and, during a nearby
//! search, the distance. Pure: the route gathers the rows.

use crate::leads::model::{contacts_of, profile_of};
use crate::rules::text;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::cmp::Ordering;

/// Page sizes the table offers.
pub const PAGE_SIZES: [usize; 4] = [10, 25, 50, 100];
/// Rows tinted red below this score.
pub const LOW_QUALITY: f64 = 50.0;

/// One column filter, as the table sends it (`ui` `ColumnFilter`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Filter {
    pub field: String,
    /// contains, eq, ne, in, gte, lte, between, is_true, is_false, empty
    pub op: String,
    pub value: Option<String>,
    pub values: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Query {
    pub q: String,
    pub page: usize,
    pub page_size: usize,
    pub sort: Option<String>,
    pub dir: Option<String>,
    pub filters: Vec<Filter>,
}

/// One row as the list answers it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub version: i64,
    pub created_at: String,
    pub updated_at: String,
    pub values: Map<String, Value>,
    /// Shares a phone, email or website with another lead.
    pub is_duplicate: bool,
    /// The assignee's name from the staff directory; None when unassigned.
    pub assignee_name: Option<String>,
    /// The stored quality result's summary, None until first scored.
    pub quality: Option<Value>,
    pub distance_km: Option<f64>,
    pub geo_precision: Option<String>,
    /// The profile's followers and members, read on the server so the browser never parses the profile.
    pub followers: Option<f64>,
    pub members: Option<f64>,
    /// The team member, member or customer the lead is also (the first one and how many), None when it is nobody known.
    pub known_person: Option<Value>,
}

/// The quality summary of a stored score result (`quality::Score` as JSON): score, band, qualification,
/// verification, failed gates and the per-criterion breakdown for the quick view.
pub fn quality_summary(result: &Value) -> Option<Value> {
    let score = result.get("score")?.as_f64()?;
    let factors: Vec<Value> = result
        .get("criteria")
        .and_then(Value::as_array)
        .map(|c| {
            c.iter()
                .map(|x| json!({ "label": x["name"], "points": x["earned"], "max": x["max"] }))
                .collect()
        })
        .unwrap_or_default();
    let failed_gates: Vec<Value> = result
        .get("gates")
        .and_then(Value::as_array)
        .map(|g| {
            g.iter()
                .filter(|x| x["state"] == "failed")
                .map(|x| x["name"].clone())
                .collect()
        })
        .unwrap_or_default();
    Some(json!({
        "score": score,
        "maxScore": result.get("maxScore").cloned().unwrap_or(json!(100)),
        "classification": result.get("classification").cloned().unwrap_or(Value::Null),
        "classificationLabel": result.get("classificationLabel").cloned().unwrap_or(Value::Null),
        "qualification": result.get("qualification").cloned().unwrap_or(Value::Null),
        "verification": result.get("verification").cloned().unwrap_or(Value::Null),
        "failedGates": failed_gates,
        "factors": factors,
    }))
}

/// The value a column sorts and filters by.
pub fn field_value(row: &Row, field: &str) -> Value {
    let v = &row.values;
    let q = |k: &str| {
        row.quality
            .as_ref()
            .and_then(|x| x.get(k))
            .cloned()
            .unwrap_or(Value::Null)
    };
    match field {
        "createdAt" => json!(row.created_at),
        "updatedAt" => json!(row.updated_at),
        "distanceKm" => row.distance_km.map_or(Value::Null, |d| json!(d)),
        "isDuplicate" => json!(row.is_duplicate),
        "known" => row
            .known_person
            .as_ref()
            .map_or(json!("none"), |k| k["kind"].clone()),
        "devices" => {
            let known = row.known_person.as_ref();
            let some =
                known.is_some_and(|k| k["devices"].as_array().is_some_and(|d| !d.is_empty()));
            json!(if some { "app" } else { "none" })
        }
        "lastSeen" => row
            .known_person
            .as_ref()
            .and_then(|k| k["lastSeen"].as_str())
            .filter(|s| !s.is_empty())
            .map_or(Value::Null, |s| json!(s)),
        "assignee" => v.get("assignee").cloned().unwrap_or(Value::Null),
        "assigneeName" => row
            .assignee_name
            .clone()
            .or_else(|| text(v, "owner"))
            .map_or(Value::Null, Value::String),
        "score" => match q("score") {
            Value::Null => v.get("score").cloned().unwrap_or(Value::Null),
            s => s,
        },
        "qualification" => match q("qualification") {
            Value::Null => v.get("qualification").cloned().unwrap_or(Value::Null),
            s => s,
        },
        "classification" => match q("classificationLabel") {
            Value::Null => v.get("classification").cloned().unwrap_or(Value::Null),
            s => s,
        },
        "verification" => q("verification"),
        "failedGates" => json!(q("failedGates").as_array().is_some_and(|a| !a.is_empty())),
        "handle" | "followers" | "engagementRate" | "communityType" | "members"
        | "meetupFrequency" => {
            let p = serde_json::to_value(profile_of(v)).unwrap_or(Value::Null);
            match p.get(field) {
                Some(Value::String(s)) if s.is_empty() => Value::Null,
                Some(x) => x.clone(),
                None => Value::Null,
            }
        }
        _ => v.get(field).cloned().unwrap_or(Value::Null),
    }
}

fn as_text(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) if s.trim().is_empty() => None,
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => Some(
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        other => Some(other.to_string()),
    }
}

fn as_num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Dates (and times) compare by their day; numbers as numbers; the rest as text without case.
fn compare(a: &Value, b: &str) -> Option<Ordering> {
    if let (Some(x), Ok(y)) = (as_num(a), b.trim().parse::<f64>())
        && !matches!(a, Value::String(_))
    {
        return x.partial_cmp(&y);
    }
    let x = as_text(a)?;
    let day = |s: &str| s.get(..10).unwrap_or(s).to_owned();
    if b.len() == 10 && portal_engine::values::is_date(b) {
        return Some(day(&x).cmp(&b.to_owned()));
    }
    Some(x.to_lowercase().cmp(&b.to_lowercase()))
}

fn equals(a: &Value, b: &str) -> bool {
    match a {
        Value::Array(items) => items.iter().any(|i| i.as_str() == Some(b)),
        Value::Bool(x) => (b == "true") == *x,
        other => compare(other, b) == Some(Ordering::Equal),
    }
}

/// Does `row` pass one filter? An incomplete filter passes everything.
pub fn passes(row: &Row, f: &Filter) -> bool {
    let v = field_value(row, &f.field);
    let one = f.value.as_deref().unwrap_or("");
    let many = f.values.clone().unwrap_or_default();
    match f.op.as_str() {
        "contains" => {
            one.trim().is_empty()
                || as_text(&v)
                    .is_some_and(|t| t.to_lowercase().contains(&one.trim().to_lowercase()))
        }
        "eq" => one.is_empty() || equals(&v, one),
        "ne" => one.is_empty() || !equals(&v, one),
        "in" => many.is_empty() || many.iter().any(|m| equals(&v, m)),
        "gte" => one.is_empty() || compare(&v, one).is_some_and(|o| o != Ordering::Less),
        "lte" => one.is_empty() || compare(&v, one).is_some_and(|o| o != Ordering::Greater),
        "between" => {
            let lo = many.first().map(String::as_str).unwrap_or("");
            let hi = many.get(1).map(String::as_str).unwrap_or("");
            (lo.is_empty() || compare(&v, lo).is_some_and(|o| o != Ordering::Less))
                && (hi.is_empty() || compare(&v, hi).is_some_and(|o| o != Ordering::Greater))
        }
        "is_true" => v == Value::Bool(true),
        "is_false" => v != Value::Bool(true),
        "empty" => as_text(&v).is_none(),
        _ => true,
    }
}

/// Does `row` match the search box: name, company, category, city, area, every contact's name, phone and email, the
/// handle, platform and community type, and tags.
pub fn matches_search(row: &Row, q: &str) -> bool {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let digits: String = q.chars().filter(char::is_ascii_digit).collect();
    let v = &row.values;
    let mut hay: Vec<String> = [
        "name", "company", "category", "city", "area", "email", "phone", "whatsapp", "platform",
        "owner", "website",
    ]
    .iter()
    .filter_map(|k| text(v, k))
    .collect();
    for c in contacts_of(v) {
        hay.extend([c.name, c.phone, c.whatsapp, c.email]);
    }
    let p = profile_of(v);
    hay.extend([p.handle, p.community_type]);
    if let Some(Value::Array(tags)) = v.get("tags") {
        hay.extend(tags.iter().filter_map(|t| t.as_str().map(str::to_owned)));
    }
    hay.iter().any(|h| {
        let h = h.to_lowercase();
        h.contains(&q)
            || (digits.len() >= 4 && {
                let hd: String = h.chars().filter(char::is_ascii_digit).collect();
                hd.contains(&digits)
            })
    })
}

/// Orders two values with blanks last whatever the direction.
fn order(a: &Value, b: &Value, desc: bool) -> Ordering {
    let blank = |v: &Value| as_text(v).is_none();
    match (blank(a), blank(b)) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        _ => {}
    }
    let o = match (as_num(a), as_num(b)) {
        (Some(x), Some(y)) if !matches!(a, Value::String(_)) => {
            x.partial_cmp(&y).unwrap_or(Ordering::Equal)
        }
        _ => as_text(a)
            .unwrap_or_default()
            .to_lowercase()
            .cmp(&as_text(b).unwrap_or_default().to_lowercase()),
    };
    if desc { o.reverse() } else { o }
}

/// Filters, sorts and pages the rows: `(page rows, total)`. The default sort is the next follow-up, soonest first;
/// during a nearby search, the nearest first. The assignee column sorts by name.
pub fn run(rows: Vec<Row>, q: &Query, nearby: bool) -> (Vec<Row>, usize) {
    let mut kept: Vec<Row> = rows
        .into_iter()
        .filter(|r| matches_search(r, &q.q) && q.filters.iter().all(|f| passes(r, f)))
        .collect();
    let (field, desc) = match q.sort.as_deref().filter(|s| !s.is_empty()) {
        Some(f) => (
            if f == "assignee" { "assigneeName" } else { f }.to_owned(),
            q.dir.as_deref() == Some("desc"),
        ),
        None if nearby => ("distanceKm".to_owned(), false),
        None => ("nextFollowUp".to_owned(), false),
    };
    kept.sort_by(|a, b| {
        order(&field_value(a, &field), &field_value(b, &field), desc)
            .then_with(|| b.created_at.cmp(&a.created_at))
    });
    let total = kept.len();
    let size = if PAGE_SIZES.contains(&q.page_size) {
        q.page_size
    } else {
        25
    };
    let page = q.page.max(1);
    let rows = kept
        .into_iter()
        .skip((page - 1) * size)
        .take(size)
        .collect();
    (rows, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, values: Value) -> Row {
        Row {
            id: id.into(),
            version: 1,
            created_at: format!("2026-12-0{}T10:00:00Z", id.len()),
            updated_at: String::new(),
            values: values.as_object().unwrap().clone(),
            is_duplicate: false,
            assignee_name: None,
            quality: None,
            distance_km: None,
            geo_precision: None,
            followers: None,
            members: None,
            known_person: None,
        }
    }

    fn f(field: &str, op: &str, value: Option<&str>, values: Option<Vec<&str>>) -> Filter {
        Filter {
            field: field.into(),
            op: op.into(),
            value: value.map(str::to_owned),
            values: values.map(|v| v.into_iter().map(str::to_owned).collect()),
        }
    }

    fn rows() -> Vec<Row> {
        let mut a = row(
            "a",
            json!({ "name": "Asha Studio", "city": "Pune", "pipelineStage": "new", "priority": "high", "nextFollowUp": "2026-12-20",
                "contacts": "[{\"name\":\"Asha\",\"phone\":\"+91 98765 43210\",\"email\":\"asha@x.com\"}]", "tags": ["yoga"],
                "profile": "{\"followers\":1200,\"handle\":\"@asha\"}" }),
        );
        a.quality = quality_summary(
            &json!({ "score": 42.0, "maxScore": 100, "classificationLabel": "Warm", "qualification": "not-qualified",
            "verification": "partial", "gates": [{ "name": "Unique", "state": "failed" }], "criteria": [{ "name": "Contact", "earned": 10, "max": 30 }] }),
        );
        a.assignee_name = Some("Zed".into());
        let mut b = row(
            "bb",
            json!({ "name": "Blue Cafe", "city": "Mumbai", "pipelineStage": "contacted", "priority": "low", "nextFollowUp": "2026-12-10" }),
        );
        b.is_duplicate = true;
        b.assignee_name = Some("Amy".into());
        let c = row(
            "ccc",
            json!({ "name": "Cold Lead", "city": "Pune", "pipelineStage": "new", "priority": "medium", "score": 80 }),
        );
        vec![a, b, c]
    }

    fn ids(r: &[Row]) -> Vec<&str> {
        r.iter().map(|x| x.id.as_str()).collect()
    }

    #[test]
    fn default_sort_is_the_next_follow_up_with_blanks_last() {
        let (out, total) = run(rows(), &Query::default(), false);
        assert_eq!(total, 3);
        assert_eq!(ids(&out), ["bb", "a", "ccc"]);
    }

    #[test]
    fn search_reaches_contacts_handles_and_digits() {
        for (q, want) in [
            ("asha@x", vec!["a"]),
            ("98765", vec!["a"]),
            ("@asha", vec!["a"]),
            ("pune", vec!["a", "ccc"]),
            ("yoga", vec!["a"]),
        ] {
            let query = Query {
                q: q.into(),
                ..Query::default()
            };
            assert_eq!(ids(&run(rows(), &query, false).0), want, "{q}");
        }
    }

    #[test]
    fn filters_by_type() {
        let cases = vec![
            (
                f("pipelineStage", "in", None, Some(vec!["new"])),
                vec!["a", "ccc"],
            ),
            (f("priority", "eq", Some("low"), None), vec!["bb"]),
            (f("priority", "ne", Some("low"), None), vec!["a", "ccc"]),
            (f("score", "gte", Some("50"), None), vec!["ccc"]),
            (f("score", "lte", Some("50"), None), vec!["a"]),
            (
                f("followers", "between", None, Some(vec!["1000", "2000"])),
                vec!["a"],
            ),
            (
                f("nextFollowUp", "lte", Some("2026-12-15"), None),
                vec!["bb"],
            ),
            (
                f("createdAt", "gte", Some("2026-12-02"), None),
                vec!["bb", "ccc"],
            ),
            (f("isDuplicate", "is_true", None, None), vec!["bb"]),
            (f("failedGates", "is_true", None, None), vec!["a"]),
            (
                f("qualification", "eq", Some("not-qualified"), None),
                vec!["a"],
            ),
            (
                f("classification", "contains", Some("war"), None),
                vec!["a"],
            ),
            (f("name", "contains", Some("cafe"), None), vec!["bb"]),
            (f("tags", "eq", Some("yoga"), None), vec!["a"]),
            (
                f("name", "unknown-op", Some("x"), None),
                vec!["bb", "a", "ccc"],
            ),
        ];
        for (filter, want) in cases {
            let q = Query {
                filters: vec![filter.clone()],
                ..Query::default()
            };
            assert_eq!(ids(&run(rows(), &q, false).0), want, "{filter:?}");
        }
    }

    #[test]
    fn sorts_assignee_by_name_and_distance_when_nearby() {
        let q = Query {
            sort: Some("assignee".into()),
            dir: Some("asc".into()),
            ..Query::default()
        };
        assert_eq!(ids(&run(rows(), &q, false).0), ["bb", "a", "ccc"]);
        let q = Query {
            sort: Some("score".into()),
            dir: Some("desc".into()),
            ..Query::default()
        };
        assert_eq!(ids(&run(rows(), &q, false).0), ["ccc", "a", "bb"]);
        let mut near = rows();
        near[0].distance_km = Some(4.2);
        near[1].distance_km = Some(1.0);
        near[2].distance_km = Some(9.9);
        assert_eq!(
            ids(&run(near, &Query::default(), true).0),
            ["bb", "a", "ccc"]
        );
    }

    #[test]
    fn pages() {
        let q = Query {
            page: 2,
            page_size: 10,
            ..Query::default()
        };
        let many: Vec<Row> = (0..23)
            .map(|i| row(&format!("r{i}"), json!({ "name": format!("L{i}") })))
            .collect();
        let (out, total) = run(many.clone(), &q, false);
        assert_eq!((out.len(), total), (10, 23));
        let q = Query {
            page: 1,
            page_size: 7,
            ..Query::default()
        };
        assert_eq!(run(many, &q, false).0.len(), 23);
    }

    #[test]
    fn summaries() {
        assert!(quality_summary(&json!({})).is_none());
        let s = quality_summary(
            &json!({ "score": 70.0, "criteria": [{ "name": "A", "earned": 5, "max": 10 }] }),
        )
        .unwrap();
        assert_eq!(
            s["factors"][0],
            json!({ "label": "A", "points": 5, "max": 10 })
        );
        assert_eq!(s["failedGates"], json!([]));
    }
}
