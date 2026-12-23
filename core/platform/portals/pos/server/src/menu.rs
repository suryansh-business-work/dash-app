//! The menu: items with a photo, sizes or kinds (one is picked), extras (any are picked), the station that makes them and
//! the hours they are served. Choices are written one a line as `name | price added`; the shop's clock is the UTC
//! offset in Settings, so "served from 07:30" means 07:30 where the shop is.

use crate::desk::{Desk, Values, bad, flag, major, minor, num, text};
use crate::rules::Rules;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use serde_json::{Value, json};

/// Choices of an item as `(name, minor units added)`: `Large | 40`. An empty text has none; a bad line is an error.
pub fn choices(raw: &str) -> Result<Vec<(String, i64)>, String> {
    let mut out: Vec<(String, i64)> = Vec::new();
    for line in raw.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (name, price) = line.split_once('|').unwrap_or((line, "0"));
        let name = name.trim();
        let price: f64 = price
            .trim()
            .parse()
            .map_err(|_| format!("“{line}”: write name | price added, like Large | 40."))?;
        if name.is_empty() || name.chars().count() > 60 {
            return Err(format!(
                "“{line}”: give it a name of at most 60 characters."
            ));
        }
        if out.iter().any(|c| c.0.eq_ignore_ascii_case(name)) {
            return Err(format!("“{name}” is there twice."));
        }
        out.push((name.to_owned(), minor(price)));
    }
    Ok(out)
}

/// Minutes from midnight of `HH:MM`, or `None` for an empty text; an error for anything else.
pub fn clock(raw: &str) -> Result<Option<i64>, ()> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let (h, m) = raw.split_once(':').ok_or(())?;
    let digits = |s: &str, most: usize| {
        (1..=most).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_digit())
    };
    if !digits(h, 2) || !digits(m, 2) || m.len() != 2 {
        return Err(());
    }
    match (h.parse::<i64>(), m.parse::<i64>()) {
        (Ok(h), Ok(m)) if h < 24 && m < 60 => Ok(Some(h * 60 + m)),
        _ => Err(()),
    }
}

/// Minutes of an offset like `+05:30` or `-04:00`; 0 when it is empty or not one.
pub fn offset(raw: &str) -> i64 {
    let raw = raw.trim();
    let (sign, rest) = match raw.chars().next() {
        Some('-') => (-1, &raw[1..]),
        Some('+') => (1, &raw[1..]),
        _ => (1, raw),
    };
    clock(rest).ok().flatten().map_or(0, |m| sign * m)
}

/// The shop's minute of the day now.
pub fn minute_now(rules: &Rules) -> i64 {
    let utc = crate::desk::now_ms() / 60_000;
    (utc + offset(&rules.utc_offset)).rem_euclid(24 * 60)
}

/// Whether an item with these hours is served at `minute`; hours may run past midnight (18:00 to 02:00).
pub fn served_at(from: Option<i64>, to: Option<i64>, minute: i64) -> bool {
    match (from, to) {
        (Some(f), Some(t)) if f <= t => (f..t).contains(&minute),
        (Some(f), Some(t)) => minute >= f || minute < t,
        (Some(f), None) => minute >= f,
        (None, Some(t)) => minute < t,
        (None, None) => true,
    }
}

/// Checks what is typed into an item: its choices and hours.
pub fn check_item(v: &Values) -> ApiResult<()> {
    for key in ["variants", "modifiers"] {
        choices(text(v, key)).map_err(|e| bad(key, e))?;
    }
    for key in ["availableFrom", "availableTo"] {
        clock(text(v, key)).map_err(|()| bad(key, "Use a time like 07:30."))?;
    }
    Ok(())
}

fn listed(raw: &str) -> Value {
    json!(
        choices(raw)
            .unwrap_or_default()
            .into_iter()
            .map(|(name, price)| json!({ "name": name, "price": major(price) }))
            .collect::<Vec<_>>()
    )
}

/// One item as the menu shows it.
pub fn shown(id: &str, v: &Values, minute: i64) -> Value {
    let (from, to) = (
        clock(text(v, "availableFrom")).ok().flatten(),
        clock(text(v, "availableTo")).ok().flatten(),
    );
    let photo = v
        .get("photo")
        .and_then(|p| p.get("id"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    json!({
        "id": id, "name": text(v, "name"), "description": text(v, "description"), "price": num(v, "price"),
        "category": text(v, "category"), "station": text(v, "station"), "onMenu": flag(v, "onMenu"),
        "photo": photo, "variants": listed(text(v, "variants")), "modifiers": listed(text(v, "modifiers")),
        "from": text(v, "availableFrom"), "to": text(v, "availableTo"), "now": served_at(from, to, minute),
    })
}

/// The menu: items on sale by category, in the organization's order of categories. `guests` keeps only what is on the
/// table menu and served now.
pub async fn menu(d: &Desk<'_>, guests: bool) -> ApiResult<Value> {
    let rules = Rules::load(d).await?;
    let minute = minute_now(&rules);
    let mut found = d.find("items", doc! { "values.active": true }).await?;
    found.sort_by(|a, b| text(&a.values, "name").cmp(text(&b.values, "name")));
    let items: Vec<Value> = found
        .iter()
        .map(|i| shown(&i.id, &i.values, minute))
        .filter(|i| !guests || (i["onMenu"] == true && i["now"] == true))
        .collect();
    let categories: Vec<Value> =
        d.r.offered(d.org, "items", "category")
            .into_iter()
            .map(|(value, label)| json!({ "value": value, "label": label }))
            .collect();
    Ok(json!({ "categories": categories, "items": items, "currency": d.currency() }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::values;

    #[test]
    fn reads_choices_and_hours() {
        assert_eq!(
            choices("Small\nLarge | 40.5\n\n").unwrap(),
            vec![("Small".to_owned(), 0), ("Large".to_owned(), 4050)]
        );
        assert!(choices("Large | lots").is_err());
        assert!(choices(" | 4").is_err());
        assert!(choices("A | 1\na | 2").unwrap_err().contains("twice"));
        assert_eq!(clock("07:30"), Ok(Some(450)));
        assert_eq!(clock(""), Ok(None));
        for bad in ["7", "24:00", "07:60", "aa:bb", "07:005"] {
            assert_eq!(clock(bad), Err(()), "{bad}");
        }
        assert_eq!(
            (
                offset("+05:30"),
                offset("-04:00"),
                offset("05:00"),
                offset("x")
            ),
            (330, -240, 300, 0)
        );
        assert!(served_at(Some(420), Some(690), 600) && !served_at(Some(420), Some(690), 700));
        assert!(served_at(Some(1080), Some(120), 60) && served_at(Some(1080), Some(120), 1100));
        assert!(!served_at(Some(1080), Some(120), 600));
        assert!(
            served_at(Some(10), None, 20)
                && !served_at(None, Some(10), 20)
                && served_at(None, None, 0)
        );
        let minute = minute_now(&Rules::default());
        assert!((0..1440).contains(&minute));
    }

    #[test]
    fn checks_and_shows_an_item() {
        let good = values(
            json!({ "name": "Pizza", "price": 200, "variants": "Large | 40", "availableFrom": "11:00", "photo": { "id": "f1" }, "onMenu": true }),
        );
        assert!(check_item(&good).is_ok());
        for (key, value) in [("modifiers", "x | y"), ("availableTo", "25:00")] {
            let mut bad = good.clone();
            bad.insert(key.into(), json!(value));
            assert!(check_item(&bad).is_err(), "{key}");
        }
        let shown = shown("i1", &good, 700);
        assert_eq!(
            (shown["photo"].as_str(), shown["now"].as_bool()),
            (Some("f1"), Some(true))
        );
        assert_eq!(shown["variants"][0]["price"], 40.0);
        assert_eq!(super::shown("i1", &good, 600)["now"], false);
    }
}
