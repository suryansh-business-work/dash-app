//! The organization's settings records: branding and app settings. Each is one record of its module; these rules check
//! what the settings pages send before it is written. (Upload limits and crops belong to the Uploads portal.)

use portal_engine::brand::{READABLE, contrast, is_hex_color};
use portal_engine::values::FieldErrors;
use serde_json::{Map, Value};

// ---- Shared ----

pub fn text<'a>(values: &'a Map<String, Value>, key: &str) -> &'a str {
    values.get(key).and_then(Value::as_str).unwrap_or("").trim()
}

pub fn is_http_url(s: &str) -> bool {
    url::Url::parse(s).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
}

// ---- Branding ----

/// The brand's colours: field, what it is called, and what it is read against (white text on it in the light theme,
/// the dark page behind it in the dark one).
const COLORS: [(&str, &str, &str); 4] = [
    ("primaryColor", "the main colour", "#ffffff"),
    ("accentColor", "the accent colour", "#ffffff"),
    ("primaryColorDark", "the main colour", "#121212"),
    ("accentColorDark", "the accent colour", "#121212"),
];
/// The other colours of a theme: the key, what it is called, and what it is in the light and the dark theme when the
/// organization leaves it out (the same as on the Branding page).
const TOKENS: [(&str, &str, [&str; 2]); 9] = [
    ("background", "the page", ["#f8fafc", "#0b0f14"]),
    ("surface", "a card", ["#ffffff", "#121212"]),
    ("text", "text", ["#111827", "#f3f4f6"]),
    ("mutedText", "quiet text", ["#4b5563", "#a1a1aa"]),
    ("border", "a border", ["#e5e7eb", "#2e2e33"]),
    ("success", "the success colour", ["#15803d", "#4ade80"]),
    ("warning", "the warning colour", ["#b45309", "#fbbf24"]),
    ("danger", "the danger colour", ["#b91c1c", "#f87171"]),
    ("info", "the info colour", ["#1d4ed8", "#60a5fa"]),
];
/// What is read on what.
const READ_ON: [(&str, &str); 7] = [
    ("text", "background"),
    ("text", "surface"),
    ("mutedText", "surface"),
    ("success", "surface"),
    ("warning", "surface"),
    ("danger", "surface"),
    ("info", "surface"),
];
const MODES: [&str; 2] = ["light", "dark"];

/// The theme colours as they are kept: JSON of `{ light: { surface: "#ffffff" }, dark: {} }`, only with keys of
/// [`TOKENS`] and hex colours. Text and an object are taken; nothing set is null.
pub fn clean_tokens(raw: &Value) -> Result<Value, String> {
    let wrong = || "Send the colours as {\"light\": {...}, \"dark\": {...}}.".to_owned();
    let parsed = match raw {
        Value::Null => return Ok(Value::Null),
        Value::String(s) if s.trim().is_empty() => return Ok(Value::Null),
        Value::String(s) => serde_json::from_str(s).map_err(|_| wrong())?,
        other => other.clone(),
    };
    let sets = parsed.as_object().ok_or_else(wrong)?;
    if let Some(key) = sets.keys().find(|k| !MODES.contains(&k.as_str())) {
        return Err(format!("\"{key}\" is not a theme: use light and dark."));
    }
    let mut out = Map::new();
    for mode in MODES {
        let none = Value::Object(Map::new());
        let set = sets.get(mode).unwrap_or(&none);
        let mut kept = Map::new();
        for (key, value) in set.as_object().ok_or_else(wrong)? {
            let colour = value.as_str().unwrap_or("").trim();
            if !TOKENS.iter().any(|(name, ..)| name == key) {
                return Err(format!("\"{key}\" is not a colour of a theme."));
            }
            if value.is_null() || value.as_str().is_some_and(|s| s.trim().is_empty()) {
                continue;
            }
            if !is_hex_color(colour) {
                return Err(format!("Use a hex colour like #5B3DF5 for {key} ({mode})."));
            }
            kept.insert(key.clone(), Value::String(colour.to_owned()));
        }
        out.insert(mode.into(), Value::Object(kept));
    }
    let empty = out
        .values()
        .all(|v| v.as_object().is_some_and(Map::is_empty));
    Ok(if empty {
        Value::Null
    } else {
        Value::String(Value::Object(out).to_string())
    })
}

/// Pairs of theme colours that are hard to read. Two colours nobody changed are never among them.
fn hard_pairs(values: &Map<String, Value>) -> Vec<String> {
    let sets: Value = serde_json::from_str(text(values, "tokens")).unwrap_or_default();
    let mut out = Vec::new();
    for (i, mode) in MODES.into_iter().enumerate() {
        let of = |key: &str| {
            let (_, name, own) = TOKENS.iter().find(|(k, ..)| *k == key)?;
            let set = sets[mode][key].as_str().filter(|c| is_hex_color(c));
            Some((*name, set.unwrap_or(own[i]).to_owned(), set.is_some()))
        };
        for (what, on) in READ_ON {
            let Some(((name, colour, a), (under, page, b))) = of(what).zip(of(on)) else {
                continue;
            };
            let ratio = contrast(&colour, &page);
            if (a || b) && ratio < READABLE {
                out.push(format!(
                    "In {mode} mode {name} on {under} is hard to read: {ratio:.1} to 1, where {READABLE} is needed."
                ));
            }
        }
    }
    out
}

/// The colours of a saved brand that text is hard to read on (or in), in words.
pub fn hard_to_read(values: &Map<String, Value>) -> Vec<String> {
    let brand = COLORS
        .iter()
        .filter(|(key, ..)| is_hex_color(text(values, key)))
        .filter_map(|(key, name, against)| {
            let ratio = contrast(text(values, key), against);
            let how = if *against == "#ffffff" {
                format!("White text on {name}")
            } else {
                format!("In dark mode {name}")
            };
            (ratio < READABLE).then(|| {
                format!("{how} is hard to read: {ratio:.1} to 1, where {READABLE} is needed.")
            })
        });
    brand.chain(hard_pairs(values)).collect()
}

pub const APP_NAME_MAX: usize = 80;
pub const TAGLINE_MAX: usize = 120;

/// Branding values as the page sends them: colours are hex, legal links are web addresses.
pub fn check_branding(values: &Map<String, Value>) -> FieldErrors {
    let mut e = FieldErrors::new();
    let name = text(values, "appName");
    if name.is_empty() {
        e.insert("appName".into(), "App name is required".into());
    } else if name.chars().count() > APP_NAME_MAX {
        e.insert(
            "appName".into(),
            format!("App name must be {APP_NAME_MAX} characters or fewer"),
        );
    }
    if text(values, "tagline").chars().count() > TAGLINE_MAX {
        e.insert(
            "tagline".into(),
            format!("Tagline must be {TAGLINE_MAX} characters or fewer"),
        );
    }
    for key in COLORS.map(|(key, ..)| key) {
        let c = text(values, key);
        if !c.is_empty() && !is_hex_color(c) {
            e.insert(key.into(), "Use a hex colour like #5B3DF5".into());
        }
    }
    for key in ["website", "termsUrl", "privacyUrl"] {
        let u = text(values, key);
        if !u.is_empty() && !is_http_url(u) {
            e.insert(
                key.into(),
                "Use a web address that starts with https://".into(),
            );
        }
    }
    e
}

// ---- App settings ----

pub const MIN_AGE: i64 = 1;
pub const MAX_AGE: i64 = 120;
pub const DEFAULT_AGE: i64 = 18;
pub const FORMAT_MAX: usize = 40;
pub const DATE_PRESETS: [&str; 5] = [
    "dd MMM yyyy",
    "dd/MM/yyyy",
    "MM/dd/yyyy",
    "yyyy-MM-dd",
    "EEE, dd MMM yyyy",
];
pub const TIME_PRESETS: [&str; 4] = ["hh:mm a", "HH:mm", "h:mm a", "HH:mm:ss"];

/// A date or time pattern: letters of the pattern alphabet and separators, nothing that could be markup.
pub fn format_ok(pattern: &str) -> bool {
    !pattern.trim().is_empty()
        && pattern.chars().count() <= FORMAT_MAX
        && pattern
            .chars()
            .all(|c| c.is_ascii_alphabetic() || " /.,:-'".contains(c))
}

/// `UTC`, or an IANA name such as `Asia/Kolkata` or `America/Argentina/Buenos_Aires`.
pub fn time_zone_ok(tz: &str) -> bool {
    if tz == "UTC" {
        return true;
    }
    let parts: Vec<&str> = tz.split('/').collect();
    parts.len() >= 2
        && parts.iter().all(|p| {
            p.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_+-".contains(c))
        })
}

/// The most members an organization may aim for.
const TARGET_MAX: f64 = 1_000_000.0;

/// The app settings as the page sends them. `portals` are the ids of every portal there is.
pub fn check_app(values: &Map<String, Value>, portals: &[String]) -> FieldErrors {
    let mut e = FieldErrors::new();
    for key in ["chatPortals", "appsPortals"] {
        let chosen = values.get(key).and_then(Value::as_array);
        let known = |p: &Value| p.as_str().is_some_and(|id| portals.iter().any(|x| x == id));
        if chosen.is_some_and(|c| !c.iter().all(known)) {
            e.insert(key.into(), "Choose portals from the list".into());
        }
    }
    for (key, max, unit) in [
        ("targetMembers", TARGET_MAX, ""),
        ("targetActive", 100.0, " percent"),
    ] {
        let n = values.get(key).filter(|v| !v.is_null());
        let fits = |n: f64| n.fract() == 0.0 && (1.0..=max).contains(&n);
        if n.is_some_and(|n| !n.as_f64().is_some_and(fits)) {
            e.insert(
                key.into(),
                format!("Enter a whole number from 1 to {max:.0}{unit}"),
            );
        }
    }
    for (key, label) in [("dateFormat", "date"), ("timeFormat", "time")] {
        let p = text(values, key);
        if !p.is_empty() && !format_ok(p) {
            e.insert(
                key.into(),
                format!(
                    "Use a {label} pattern of letters and separators, up to {FORMAT_MAX} characters"
                ),
            );
        }
    }
    let tz = text(values, "timeZone");
    if !tz.is_empty() && !time_zone_ok(tz) {
        e.insert(
            "timeZone".into(),
            "Use a time zone such as Asia/Kolkata or UTC".into(),
        );
    }
    if let Some(age) = values.get("minSignupAge").filter(|v| !v.is_null()) {
        let ok = age
            .as_f64()
            .is_some_and(|a| a.fract() == 0.0 && (1.0..=120.0).contains(&a));
        if !ok {
            e.insert(
                "minSignupAge".into(),
                format!("Enter a whole number between {MIN_AGE} and {MAX_AGE}"),
            );
        }
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn says_which_colours_are_hard_to_read() {
        assert!((contrast("#000", "#ffffff") - 21.0).abs() < 0.01);
        assert!((contrast("#777777", "#777") - 1.0).abs() < 0.01);
        let brand = map(json!({ "primaryColor": "#F59E0B", "accentColor": "#1d4ed8",
            "primaryColorDark": "#1e293b", "accentColorDark": "" }));
        assert_eq!(
            hard_to_read(&brand),
            [
                "White text on the main colour is hard to read: 2.1 to 1, where 4.5 is needed.",
                "In dark mode the main colour is hard to read: 1.3 to 1, where 4.5 is needed.",
            ]
        );
        assert!(hard_to_read(&Map::new()).is_empty());
    }

    #[test]
    fn theme_colours_are_hex_and_known() {
        let set =
            json!({ "light": { "surface": " #FFF ", "text": "" }, "dark": { "border": null } });
        let kept = clean_tokens(&set).unwrap();
        assert_eq!(kept, r##"{"light":{"surface":"#FFF"},"dark":{}}"##);
        assert_eq!(clean_tokens(&kept).unwrap(), kept, "text is taken too");
        for nothing in [json!(null), json!(" "), json!({}), json!({ "dark": {} })] {
            assert_eq!(clean_tokens(&nothing), Ok(Value::Null));
        }
        for bad in [
            json!("red"),
            json!([]),
            json!({ "light": "#fff" }),
            json!({ "sepia": {} }),
            json!({ "light": { "shadow": "#fff" } }),
            json!({ "light": { "text": "url(https://evil.example)" } }),
            json!({ "dark": { "text": 5 } }),
        ] {
            assert!(clean_tokens(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn says_which_theme_colours_are_hard_to_read() {
        let tokens = |v: Value| map(json!({ "tokens": v.to_string() }));
        assert!(hard_to_read(&tokens(json!({ "light": { "border": "#eeeeee" } }))).is_empty());
        assert_eq!(
            hard_to_read(&tokens(
                json!({ "light": { "mutedText": "#cccccc" }, "dark": { "text": "#222222" } })
            )),
            [
                "In light mode quiet text on a card is hard to read: 1.6 to 1, where 4.5 is needed.",
                "In dark mode text on the page is hard to read: 1.2 to 1, where 4.5 is needed.",
                "In dark mode text on a card is hard to read: 1.2 to 1, where 4.5 is needed.",
            ]
        );
    }

    #[test]
    fn what_each_mode_is_without_changes_reads_well() {
        let all: Vec<Value> = [0, 1]
            .map(|i| {
                TOKENS
                    .iter()
                    .map(|(k, _, own)| ((*k).to_owned(), json!(own[i])))
                    .collect::<Map<_, _>>()
            })
            .map(Value::Object)
            .into();
        let set = json!({ "light": all[0], "dark": all[1] });
        assert!(hard_to_read(&map(json!({ "tokens": set.to_string() }))).is_empty());
    }

    #[test]
    fn branding_checks() {
        assert!(
            check_branding(&map(json!({
                "appName": "Acme", "primaryColor": "#5B3DF5", "accentColor": "#abc",
                "termsUrl": "https://acme.com/terms", "privacyUrl": "", "website": "http://acme.com"
            })))
            .is_empty()
        );
        let e = check_branding(&map(json!({
            "appName": " ", "primaryColor": "blue", "accentColor": "#12345", "termsUrl": "javascript:alert(1)",
            "privacyUrl": "ftp://acme.com/p", "tagline": "t".repeat(121)
        })));
        assert_eq!(e["appName"], "App name is required");
        assert_eq!(e["primaryColor"], "Use a hex colour like #5B3DF5");
        assert!(e.contains_key("accentColor"));
        assert!(e.contains_key("termsUrl"));
        assert!(e.contains_key("privacyUrl"));
        assert!(e.contains_key("tagline"));
        assert!(check_branding(&map(json!({ "appName": "a".repeat(81) }))).contains_key("appName"));
    }

    #[test]
    fn app_settings_checks() {
        let portals = ["crm".to_owned()];
        let check_app = |v: &Map<String, Value>| check_app(v, &portals);
        assert!(
            check_app(&map(json!({
                "dateFormat": "dd MMM yyyy", "timeFormat": "HH:mm", "timeZone": "Asia/Kolkata", "minSignupAge": 18
            })))
            .is_empty()
        );
        for p in DATE_PRESETS.iter().chain(TIME_PRESETS.iter()) {
            assert!(format_ok(p), "{p}");
        }
        assert!(time_zone_ok("UTC"));
        assert!(time_zone_ok("America/Argentina/Buenos_Aires"));
        assert!(time_zone_ok("Etc/GMT+5"));
        assert!(!time_zone_ok("Kolkata"));
        assert!(!time_zone_ok("asia/kolkata"));
        let e = check_app(&map(json!({
            "dateFormat": "<b>", "timeFormat": "h".repeat(41), "timeZone": "nowhere", "minSignupAge": 0
        })));
        assert!(e.contains_key("dateFormat"));
        assert!(e.contains_key("timeFormat"));
        assert_eq!(e["timeZone"], "Use a time zone such as Asia/Kolkata or UTC");
        assert_eq!(e["minSignupAge"], "Enter a whole number between 1 and 120");
        assert!(check_app(&map(json!({ "minSignupAge": 121 }))).contains_key("minSignupAge"));
        assert!(check_app(&map(json!({ "minSignupAge": 17.5 }))).contains_key("minSignupAge"));
        assert!(check_app(&map(json!({ "minSignupAge": 120 }))).is_empty());
        let good = json!({ "chatPortals": ["crm"], "targetMembers": 50, "targetActive": null });
        assert!(check_app(&map(good)).is_empty());
        let e = check_app(&map(
            json!({ "appsPortals": ["tv"], "targetMembers": 0, "targetActive": 101 }),
        ));
        assert_eq!(e.len(), 3);
        assert_eq!(
            e["targetActive"],
            "Enter a whole number from 1 to 100 percent"
        );
    }

    #[test]
    fn colours_and_links() {
        assert!(is_hex_color("#fff"));
        assert!(is_hex_color("#B4532A"));
        assert!(!is_hex_color("B4532A"));
        assert!(!is_hex_color("#B4532"));
        assert!(!is_hex_color("#GGGGGG"));
        assert!(is_http_url("https://acme.com/x"));
        assert!(!is_http_url("mailto:a@acme.com"));
        assert!(!is_http_url("acme.com"));
    }
}
