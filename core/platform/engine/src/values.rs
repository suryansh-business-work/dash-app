//! Checks and normalizes the values of one record against its module's fields (README "Field"). Every value the
//! service stores passes through `normalize`, whether it comes from a person, MCP or a reaction.

use crate::def::{Field, FieldType, Module};
use mongodb::bson;
use serde_json::{Map, Number, Value, json};
use std::collections::BTreeMap;

pub type FieldErrors = BTreeMap<String, String>;

const MAX_ABS: f64 = 1e12;
const MAX_ITEMS: usize = 30;
const MAX_TAG: usize = 40;

fn max_len(field: &Field) -> usize {
    match field.kind {
        FieldType::Longtext => field.max_length.unwrap_or(10_000),
        FieldType::Url => 2_000,
        _ => 500,
    }
}

/// Builds a full set of values for `module` from `input`: unknown keys are refused, empty values become null,
/// missing values take the field's default. Returns every problem at once.
pub fn normalize(
    module: &Module,
    input: &Map<String, Value>,
) -> Result<Map<String, Value>, FieldErrors> {
    let mut errors = FieldErrors::new();
    for key in input.keys() {
        if module.field(key).is_none() {
            errors.insert(key.clone(), "Unknown field.".into());
        }
    }
    let mut out = Map::new();
    for field in &module.fields {
        let raw = match input.get(&field.key) {
            Some(v) => v.clone(),
            None => field.default_value.clone().unwrap_or(Value::Null),
        };
        match normalize_value(field, raw) {
            Ok(Value::Null) if field.required => {
                errors.insert(field.key.clone(), format!("{} is required.", field.label));
            }
            Ok(v) => {
                out.insert(field.key.clone(), v);
            }
            Err(msg) => {
                errors.insert(field.key.clone(), msg);
            }
        }
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    }
}

/// One value. `Ok(Null)` means "no value".
pub fn normalize_value(field: &Field, raw: Value) -> Result<Value, String> {
    if is_empty(&raw) {
        return Ok(Value::Null);
    }
    match field.kind {
        FieldType::Boolean => match raw {
            Value::Bool(b) => Ok(Value::Bool(b)),
            Value::String(s) if s == "true" || s == "false" => Ok(Value::Bool(s == "true")),
            _ => Err("Choose yes or no.".into()),
        },
        FieldType::Number | FieldType::Currency => number(field, &raw),
        FieldType::Select => {
            let s = text(&raw)?;
            if field.has_option(&s) {
                Ok(Value::String(s))
            } else {
                Err("Choose one of the options.".into())
            }
        }
        FieldType::Multiselect | FieldType::Tags => list(field, raw),
        FieldType::Date => {
            let s = text(&raw)?;
            if is_date(&s) {
                Ok(Value::String(s))
            } else {
                Err("Use a date like 2026-12-31.".into())
            }
        }
        FieldType::Datetime => {
            let s = text(&raw)?;
            mongodb::bson::DateTime::parse_rfc3339_str(&s)
                .ok()
                .and_then(|d| d.try_to_rfc3339_string().ok())
                .map(Value::String)
                .ok_or_else(|| "Use a date and time like 2026-12-31T09:30:00Z.".into())
        }
        FieldType::Text
        | FieldType::Longtext
        | FieldType::Email
        | FieldType::Phone
        | FieldType::Url => {
            let s = text(&raw)?;
            check_text(field, &s)?;
            Ok(Value::String(s))
        }
        FieldType::Ref => match raw {
            Value::String(s) if is_id(s.trim()) => Ok(Value::String(s.trim().to_owned())),
            _ => Err("Choose a record.".into()),
        },
        FieldType::File => files(field, raw),
    }
}

/// A record or file id: 1–64 letters, digits, `-` or `_`.
pub fn is_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

/// File values: an uploaded file's id, or `{ id, … }` (the rest is ignored: `Records` fills in the stored name,
/// type and size). One `{ id }` per file, a list of them for `multiple` fields.
fn files(field: &Field, raw: Value) -> Result<Value, String> {
    let items = match raw {
        Value::Array(a) if field.multiple => a,
        Value::Array(_) => return Err("Attach one file.".into()),
        one => vec![one],
    };
    let mut ids: Vec<String> = Vec::new();
    for item in items {
        let id = match &item {
            Value::String(s) => Some(s.as_str()),
            Value::Object(o) => o.get("id").and_then(Value::as_str),
            _ => None,
        }
        .filter(|id| is_id(id))
        .ok_or("Upload the file again.")?;
        if !ids.iter().any(|x| x == id) {
            ids.push(id.to_owned());
        }
    }
    if ids.len() > crate::files::MAX_FILES {
        return Err(format!("Attach at most {} files.", crate::files::MAX_FILES));
    }
    let mut out: Vec<Value> = ids.into_iter().map(|id| json!({ "id": id })).collect();
    Ok(match (field.multiple, out.len()) {
        (_, 0) => Value::Null,
        (true, _) => Value::Array(out),
        (false, _) => out.remove(0),
    })
}

fn text(raw: &Value) -> Result<String, String> {
    match raw {
        Value::String(s) => Ok(s.trim().to_owned()),
        Value::Number(n) => Ok(n.to_string()),
        _ => Err("Enter text.".into()),
    }
}

fn check_text(field: &Field, s: &str) -> Result<(), String> {
    let max = max_len(field);
    if s.chars().count() > max {
        return Err(format!("Use at most {max} characters."));
    }
    if field.kind != FieldType::Longtext && s.contains(['\n', '\r']) {
        return Err("Use one line.".into());
    }
    let ok = match field.kind {
        FieldType::Email => is_email(s),
        FieldType::Phone => is_phone(s),
        FieldType::Url => s.starts_with("https://") || s.starts_with("http://"),
        _ => true,
    };
    if !ok {
        return Err(match field.kind {
            FieldType::Email => "Enter an email address like name@example.com.",
            FieldType::Phone => "Enter a phone number like +91 98765 43210.",
            _ => "Enter a link starting with https://.",
        }
        .into());
    }
    if let Some(re) = &field.compiled
        && !re.is_match(s)
    {
        return Err(field
            .pattern_message
            .clone()
            .unwrap_or_else(|| "Check the format.".into()));
    }
    Ok(())
}

fn number(field: &Field, raw: &Value) -> Result<Value, String> {
    let n = match raw {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().replace(',', "").parse::<f64>().ok(),
        _ => None,
    }
    .filter(|n| n.is_finite())
    .ok_or("Enter a number.")?;
    if n.abs() > MAX_ABS {
        return Err("That number is too large.".into());
    }
    if field.kind == FieldType::Currency {
        if n < 0.0 {
            return Err("Enter an amount of 0 or more.".into());
        }
        let rounded = (n * 100.0).round() / 100.0;
        return Ok(Number::from_f64(rounded).map_or(Value::Null, Value::Number));
    }
    if n.fract() == 0.0 {
        // Whole numbers stay integers so they read naturally in the API.
        #[allow(clippy::cast_possible_truncation)]
        return Ok(Value::Number(Number::from(n as i64)));
    }
    Ok(Number::from_f64(n).map_or(Value::Null, Value::Number))
}

fn list(field: &Field, raw: Value) -> Result<Value, String> {
    let items = match raw {
        Value::Array(a) => a,
        Value::String(s) => s.split(',').map(|p| Value::String(p.to_owned())).collect(),
        _ => return Err("Enter a list.".into()),
    };
    let mut out: Vec<String> = Vec::new();
    for item in items {
        let Value::String(s) = item else {
            return Err("Enter text items.".into());
        };
        let s = s.trim().to_owned();
        if s.is_empty() || out.contains(&s) {
            continue;
        }
        if field.kind == FieldType::Multiselect && !field.has_option(&s) {
            return Err(format!("\"{s}\" is not one of the options."));
        }
        if field.kind == FieldType::Tags && s.chars().count() > MAX_TAG {
            return Err(format!("Keep each tag to {MAX_TAG} characters."));
        }
        out.push(s);
    }
    if out.len() > MAX_ITEMS {
        return Err(format!("Use at most {MAX_ITEMS} items."));
    }
    Ok(if out.is_empty() {
        Value::Null
    } else {
        Value::Array(out.into_iter().map(Value::String).collect())
    })
}

pub fn is_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && s.len() <= 254
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !s.chars().any(|c| c.is_whitespace() || c == '<' || c == '>')
        && !domain.contains('@')
}

fn is_phone(s: &str) -> bool {
    let rest = s.strip_prefix('+').unwrap_or(s);
    let mut chars = rest.chars();
    chars.next().is_some_and(|c| c.is_ascii_digit())
        && (7..=20).contains(&rest.len())
        && rest
            .chars()
            .all(|c| c.is_ascii_digit() || " ()-".contains(c))
}

/// `YYYY-MM-DD` with a real day of that month.
pub fn is_date(s: &str) -> bool {
    parse_date(s).is_some()
}

pub fn parse_date(s: &str) -> Option<(i64, u32, u32)> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let y: i64 = s[0..4].parse().ok()?;
    let m: u32 = s[5..7].parse().ok()?;
    let d: u32 = s[8..10].parse().ok()?;
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (1..=days).contains(&d).then_some((y, m, d))
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A moment as text, always with three decimals: `2026-12-19T03:05:09.120Z`. Such texts sort by time. The BSON one
/// drops zeros at the end, and "09.12Z" sorts after "09.121Z".
pub fn stamp(at: bson::DateTime) -> String {
    const DAY_MS: i64 = 86_400_000;
    let ms = at.timestamp_millis();
    let (day, rest) = (
        civil_from_days(ms.div_euclid(DAY_MS)),
        ms.rem_euclid(DAY_MS),
    );
    let (hours, minutes) = (rest / 3_600_000, rest / 60_000 % 60);
    let (seconds, millis) = (rest / 1000 % 60, rest % 1000);
    format!("{day}T{hours:02}:{minutes:02}:{seconds:02}.{millis:03}Z")
}

/// The civil date `days` after 1970-01-01, as `YYYY-MM-DD`.
pub fn civil_from_days(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Text of a value, trimmed; None when absent, not text or blank.
pub fn field_text(values: &Map<String, Value>, key: &str) -> Option<String> {
    values
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// A number of a value; None when absent, not a number or not finite.
pub fn field_number(values: &Map<String, Value>, key: &str) -> Option<f64> {
    values
        .get(key)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
}

/// A yes or no of a value; None when absent or not a boolean.
pub fn field_flag(values: &Map<String, Value>, key: &str) -> Option<bool> {
    values.get(key).and_then(Value::as_bool)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::def::PortalDef;
    use serde_json::json;

    #[test]
    fn reads_text_numbers_and_flags_of_a_set_of_values() {
        let Value::Object(v) =
            json!({ "a": "  hi ", "blank": "  ", "n": 2.5, "yes": true, "no": false, "word": "x" })
        else {
            unreachable!()
        };
        assert_eq!(field_text(&v, "a").as_deref(), Some("hi"));
        assert_eq!(field_text(&v, "blank"), None);
        assert_eq!(field_text(&v, "n"), None);
        assert_eq!(field_text(&v, "missing"), None);
        assert_eq!(field_number(&v, "n"), Some(2.5));
        assert_eq!(field_number(&v, "word"), None);
        assert_eq!(field_number(&v, "missing"), None);
        assert_eq!(field_flag(&v, "yes"), Some(true));
        assert_eq!(field_flag(&v, "no"), Some(false));
        assert_eq!(field_flag(&v, "word"), None);
    }

    #[test]
    fn stamps_sort_by_time() {
        let at = |ms: i64| stamp(bson::DateTime::from_millis(ms));
        assert_eq!(at(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(at(-1), "1969-12-31T23:59:59.999Z");
        assert_eq!(at(1_797_649_509_120), "2026-12-19T03:05:09.120Z");
        let around = [119, 120, 121, 200, 201, 1000, 1001].map(|ms| at(1_797_649_509_000 + ms));
        assert!(around.is_sorted(), "{around:?}");
    }

    fn module() -> Module {
        PortalDef::parse(crate::testdata::SAMPLE)
            .unwrap()
            .modules
            .remove(0)
    }

    fn field(kind: &str, extra: Value) -> Field {
        let mut v = json!({ "key": "f", "label": "F", "type": kind });
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let mut f: Field = serde_json::from_value(v).unwrap();
        f.compiled = f.pattern.as_deref().map(|p| regex::Regex::new(p).unwrap());
        f
    }

    #[test]
    fn fills_defaults_and_requires_fields() {
        let m = module();
        let out = normalize(&m, json!({ "name": "  Acme  " }).as_object().unwrap()).unwrap();
        assert_eq!(out["name"], "Acme");
        assert_eq!(out["stage"], "new");
        assert_eq!(out["value"], Value::Null);
        let err = normalize(
            &m,
            json!({ "stage": "zzz", "other": 1 }).as_object().unwrap(),
        )
        .unwrap_err();
        assert_eq!(err.len(), 3, "{err:?}");
        assert!(err["name"].contains("required"));
    }

    #[test]
    fn a_long_text_takes_as_much_as_its_field_says() {
        let long = json!("a".repeat(10_001));
        assert_eq!(
            normalize_value(&field("longtext", json!({})), long.clone()).unwrap_err(),
            "Use at most 10000 characters."
        );
        let article = field("longtext", json!({ "maxLength": 20_000 }));
        assert_eq!(normalize_value(&article, long.clone()).unwrap(), long);
    }

    #[test]
    fn checks_each_type() {
        let cur = field("currency", json!({ "currency": "INR" }));
        assert_eq!(
            normalize_value(&cur, json!("1,234.567")).unwrap(),
            json!(1234.57)
        );
        assert!(normalize_value(&cur, json!(-1)).is_err());
        let num = field("number", json!({}));
        assert_eq!(normalize_value(&num, json!(12.0)).unwrap(), json!(12));
        assert_eq!(normalize_value(&num, json!(-2.5)).unwrap(), json!(-2.5));
        assert!(normalize_value(&num, json!(2e12)).is_err());
        assert!(normalize_value(&num, json!("x")).is_err());
        let b = field("boolean", json!({}));
        assert_eq!(normalize_value(&b, json!("true")).unwrap(), json!(true));
        assert!(normalize_value(&b, json!(1)).is_err());
        let d = field("date", json!({}));
        assert!(normalize_value(&d, json!("2026-02-29")).is_err());
        assert_eq!(
            normalize_value(&d, json!("2028-02-29")).unwrap(),
            json!("2028-02-29")
        );
        let dt = field("datetime", json!({}));
        assert_eq!(
            normalize_value(&dt, json!("2026-12-12T10:00:00+05:30")).unwrap(),
            json!("2026-12-12T04:30:00Z")
        );
        assert!(normalize_value(&dt, json!("tomorrow")).is_err());
        let e = field("email", json!({}));
        assert!(normalize_value(&e, json!("a@b.co")).is_ok());
        assert!(normalize_value(&e, json!("a@b")).is_err());
        let p = field("phone", json!({}));
        assert!(normalize_value(&p, json!("+91 98765 43210")).is_ok());
        assert!(normalize_value(&p, json!("call me")).is_err());
        let u = field("url", json!({}));
        assert!(normalize_value(&u, json!("ftp://x")).is_err());
        let t = field(
            "text",
            json!({ "pattern": "^[A-Z]{3}$", "patternMessage": "Three capitals" }),
        );
        assert_eq!(
            normalize_value(&t, json!("abc")).unwrap_err(),
            "Three capitals"
        );
        assert!(normalize_value(&t, json!("A\nB")).is_err());
        assert!(normalize_value(&t, json!("x".repeat(501))).is_err());
        assert_eq!(normalize_value(&t, json!("   ")).unwrap(), Value::Null);
    }

    #[test]
    fn checks_lists() {
        let tags = field("tags", json!({}));
        assert_eq!(
            normalize_value(&tags, json!("a, b, a, ")).unwrap(),
            json!(["a", "b"])
        );
        assert!(normalize_value(&tags, json!(["x".repeat(41)])).is_err());
        assert!(
            normalize_value(
                &tags,
                json!((0..31).map(|i| i.to_string()).collect::<Vec<_>>())
            )
            .is_err()
        );
        assert!(normalize_value(&tags, json!([1])).is_err());
        let ms = field(
            "multiselect",
            json!({ "options": [{ "value": "a", "label": "A" }] }),
        );
        assert_eq!(normalize_value(&ms, json!(["a"])).unwrap(), json!(["a"]));
        assert!(normalize_value(&ms, json!(["b"])).is_err());
        assert_eq!(normalize_value(&ms, json!([])).unwrap(), Value::Null);
    }

    #[test]
    fn checks_ref_values() {
        let r = field("ref", json!({ "module": "teams" }));
        assert_eq!(
            normalize_value(&r, json!(" a1b2_c-3 ")).unwrap(),
            json!("a1b2_c-3")
        );
        assert_eq!(normalize_value(&r, json!("")).unwrap(), Value::Null);
        for bad in [
            json!("a b"),
            json!("x".repeat(65)),
            json!(5),
            json!({ "id": "a" }),
            json!(["a"]),
            json!("$ne"),
        ] {
            assert_eq!(
                normalize_value(&r, bad.clone()).unwrap_err(),
                "Choose a record.",
                "{bad}"
            );
        }
        assert!(is_id("0123abcdef") && !is_id("") && !is_id("a.b"));
    }

    #[test]
    fn checks_file_values() {
        let one = field("file", json!({}));
        assert_eq!(
            normalize_value(&one, json!("f1")).unwrap(),
            json!({ "id": "f1" })
        );
        // Only the id counts: the stored name, type and size replace what the client sent.
        assert_eq!(
            normalize_value(
                &one,
                json!({ "id": "f1", "name": "evil.exe", "mime": "image/png", "size": 1 })
            )
            .unwrap(),
            json!({ "id": "f1" })
        );
        assert!(normalize_value(&one, json!(["f1"])).is_err());
        assert!(normalize_value(&one, json!({ "name": "x" })).is_err());
        assert!(normalize_value(&one, json!({ "id": "../x" })).is_err());
        assert!(normalize_value(&one, json!(true)).is_err());
        let many = field("file", json!({ "multiple": true }));
        assert_eq!(
            normalize_value(&many, json!(["a", { "id": "b" }, "a"])).unwrap(),
            json!([{ "id": "a" }, { "id": "b" }])
        );
        assert_eq!(
            normalize_value(&many, json!("a")).unwrap(),
            json!([{ "id": "a" }])
        );
        assert_eq!(normalize_value(&many, json!([])).unwrap(), Value::Null);
        let eleven: Vec<String> = (0..11).map(|i| format!("f{i}")).collect();
        assert!(
            normalize_value(&many, json!(eleven))
                .unwrap_err()
                .contains("10")
        );
    }

    #[test]
    fn converts_civil_dates() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(
            civil_from_days(days_from_civil(2026, 12, 12) - 30),
            "2026-11-12"
        );
        assert_eq!(
            civil_from_days(days_from_civil(2024, 3, 1) - 1),
            "2024-02-29"
        );
        assert!(parse_date("2026-13-01").is_none() && parse_date("2026/01/01").is_none());
    }
}
