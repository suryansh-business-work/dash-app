//! Product events from an organization's own website, app or server (`POST /api/ingest`): what a batch must look
//! like, what an event may carry once it reaches the database, and what one batch adds to each session.
//!
//! Every event carries an id its client made (`clientEventId`), and a batch is stored with one upsert per (device,
//! client id): a batch resent after a dropped answer stores nothing twice, and only the events that were actually new
//! reach the session rollup. Clients should redact before sending; this is the second line, so an old build or a
//! hand-made request cannot store an email, a phone number, an OTP or a password.

use crate::period::parse_instant;
use crate::visit::{Context, clean_path};
use portal_engine::values::FieldErrors;
use serde_json::{Map, Value};

/// One batch is what a device collects in a few seconds; more than this is not an app talking.
pub const MAX_EVENTS_PER_BATCH: usize = 50;
const MINUTE_MS: i64 = 60_000;
/// A device clock a few minutes ahead is normal; further ahead, the event is stamped now.
const MAX_CLOCK_AHEAD_MS: i64 = 5 * MINUTE_MS;
/// A queue held offline is flushed when the app comes back; past a week it is a replay, not a backlog.
const MAX_EVENT_AGE_MS: i64 = 7 * 24 * 60 * MINUTE_MS;
/// Foreground time past six hours on one screen is a clock jump, not a reading.
const MAX_DURATION_MS: i64 = 6 * 60 * MINUTE_MS;
/// One stretch on one screen counts at most this long, the session timeout: a screen left open longer is idle.
pub const FOREGROUND_CAP_MS: i64 = 30 * MINUTE_MS;

pub const PLATFORMS: [&str; 6] = ["web", "mweb", "ios", "android", "desktop", "server"];
pub const SCREEN_VIEW: &str = "screen_view";
pub const ELEMENT_CLICK: &str = "element_click";
pub const APP_BACKGROUND: &str = "app_background";
/// Errors and frustration signals: counted per session for the session list's filters.
pub const ERROR_EVENTS: [&str; 3] = ["app_crash", "render_error", "network_failure"];
pub const FRUSTRATION_EVENTS: [&str; 3] = ["rage_click", "dead_click", "excessive_back"];

/// One validated event, before redaction.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventIn {
    pub event_name: String,
    pub client_event_id: String,
    pub session_id: String,
    pub occurred_at: String,
    pub user_id: Option<String>,
    pub device_id: Option<String>,
    pub platform: String,
    pub app_version: String,
    pub os_version: String,
    pub device_type: String,
    pub screen_name: String,
    pub previous_screen: String,
    pub path: String,
    pub title: String,
    pub element_id: String,
    pub element_type: String,
    pub element_name: String,
    pub element_text: String,
    pub target_href: String,
    pub duration_ms: Option<i64>,
    pub properties: Map<String, Value>,
}

/// Who the person of a batch is, as the app that signed them in says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub email: String,
    pub phone: String,
}

/// A batch: the events, and the person and device they are about unless an event names its own.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Batch {
    pub user_id: Option<String>,
    pub device_id: Option<String>,
    /// Who `user_id` is; kept only when the organization keeps names (known.rs).
    pub person: Option<Identity>,
    /// Where the visit came from, as the website tracker sends it.
    pub context: Option<Context>,
    pub events: Vec<EventIn>,
}

/// snake_case, starting with a letter: `screen_view`, `element_click`, `search_performed`.
pub fn is_event_name(s: &str) -> bool {
    let b = s.as_bytes();
    (2..=64).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

fn is_link_or_empty(v: &str) -> bool {
    if v.is_empty() {
        return true;
    }
    url_scheme(v).is_some_and(|s| ["http", "https", "mailto", "tel"].contains(&s.as_str()))
        && v.len() > url_scheme(v).map_or(0, |s| s.len() + 1)
}

fn url_scheme(v: &str) -> Option<String> {
    let (scheme, _) = v.split_once(':')?;
    (!scheme.is_empty()
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)))
    .then(|| scheme.to_ascii_lowercase())
}

struct Reader<'a> {
    obj: &'a Map<String, Value>,
    at: String,
    errors: &'a mut FieldErrors,
}

impl Reader<'_> {
    fn fail(&mut self, key: &str, message: &str) {
        self.errors
            .entry(format!("{}{key}", self.at))
            .or_insert_with(|| message.to_owned());
    }

    /// Trimmed text up to `max` characters; "" when absent or null.
    fn text(&mut self, key: &str, max: usize) -> String {
        match self.obj.get(key) {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => {
                let t = s.trim();
                if t.chars().count() > max {
                    self.fail(key, &format!("Use at most {max} characters"));
                }
                t.to_owned()
            }
            Some(_) => {
                self.fail(key, "Must be text");
                String::new()
            }
        }
    }

    fn required(&mut self, key: &str, max: usize) -> String {
        let v = self.text(key, max);
        if v.is_empty() {
            self.fail(key, "Required");
        }
        v
    }

    fn optional_id(&mut self, key: &str) -> Option<String> {
        Some(self.text(key, 120)).filter(|s| !s.is_empty())
    }
}

fn properties_of(r: &mut Reader<'_>) -> Map<String, Value> {
    match r.obj.get("properties") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(m)) => {
            if Value::Object(m.clone()).to_string().len() > 2000 {
                r.fail("properties", "Keep properties under 2000 characters");
            }
            m.clone()
        }
        // A JSON object sent as text, as older clients do.
        Some(Value::String(s)) => {
            if s.len() > 2000 {
                r.fail("properties", "Keep properties under 2000 characters");
            }
            serde_json::from_str::<Value>(s)
                .ok()
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default()
        }
        Some(_) => {
            r.fail("properties", "Must be an object");
            Map::new()
        }
    }
}

fn event_of(obj: &Map<String, Value>, at: String, errors: &mut FieldErrors) -> EventIn {
    let mut r = Reader { obj, at, errors };
    let event_name = r.required("eventName", 64);
    if !event_name.is_empty() && !is_event_name(&event_name) {
        r.fail("eventName", "Event names are snake_case");
    }
    let platform = r.text("platform", 20).to_ascii_lowercase();
    if !platform.is_empty() && !PLATFORMS.contains(&platform.as_str()) {
        r.fail("platform", "Use web, mweb, ios, android, desktop or server");
    }
    let target_href = r.text("targetHref", 2048);
    if !is_link_or_empty(&target_href) {
        r.fail("targetHref", "Use a valid URL");
    }
    let duration_ms = match obj.get("durationMs") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_f64() {
            Some(n) if n >= 0.0 && n.fract() == 0.0 && n.is_finite() => Some(n as i64),
            _ => {
                r.fail(
                    "durationMs",
                    "Must be a whole number of milliseconds, 0 or more",
                );
                None
            }
        },
    };
    EventIn {
        client_event_id: r.required("clientEventId", 120),
        session_id: r.required("sessionId", 120),
        occurred_at: r.required("occurredAt", 40),
        user_id: r.optional_id("userId"),
        device_id: r.optional_id("deviceId"),
        app_version: r.text("appVersion", 40),
        os_version: r.text("osVersion", 40),
        device_type: r.text("deviceType", 20),
        screen_name: r.text("screenName", 120),
        previous_screen: r.text("previousScreen", 120),
        path: r.text("path", 600),
        title: r.text("title", 180),
        element_id: r.text("elementId", 120),
        element_type: r.text("elementType", 40),
        element_name: r.text("elementName", 180),
        element_text: r.text("elementText", 240),
        properties: properties_of(&mut r),
        event_name,
        platform,
        target_href,
        duration_ms,
    }
}

fn context_of(body: &Map<String, Value>, errors: &mut FieldErrors) -> Option<Context> {
    let obj = match body.get("context") {
        None | Some(Value::Null) => return None,
        Some(Value::Object(o)) => o,
        Some(_) => {
            errors.insert("context".into(), "Must be an object".into());
            return None;
        }
    };
    let mut r = Reader {
        obj,
        at: "context.".into(),
        errors,
    };
    Some(Context {
        referrer: r.text("referrer", 2048),
        source: r.text("utmSource", 120),
        medium: r.text("utmMedium", 120),
        campaign: r.text("utmCampaign", 180),
        term: r.text("utmTerm", 180),
        content: r.text("utmContent", 180),
        landing: r.text("landingPath", 600),
        language: r.text("language", 35),
        time_zone: r.text("timeZone", 64),
    })
}

/// Who the person is. What is no email address or phone number is left out; the events are worth more than it.
fn person_of(body: &Map<String, Value>, errors: &mut FieldErrors) -> Option<Identity> {
    let obj = match body.get("person") {
        None | Some(Value::Null) => return None,
        Some(Value::Object(o)) => o,
        Some(_) => {
            errors.insert("person".into(), "Must be an object".into());
            return None;
        }
    };
    let mut r = Reader {
        obj,
        at: "person.".into(),
        errors,
    };
    let mut who = Identity {
        name: r.text("name", 120),
        email: r.text("email", 254).to_lowercase(),
        phone: r.text("phone", 40),
    };
    if !who.email.contains('@') || who.email.contains(char::is_whitespace) {
        who.email.clear();
    }
    if who.phone.chars().filter(char::is_ascii_digit).count() < MIN_SECRET_DIGITS {
        who.phone.clear();
    }
    (who != Identity::default()).then_some(who)
}

/// A batch body, checked: `{ userId?, deviceId?, person?, context?, events: [1..50] }`. Errors are keyed like `events.2.eventName`.
pub fn parse_batch(body: &Value) -> Result<Batch, FieldErrors> {
    let mut errors = FieldErrors::new();
    let Some(obj) = body.as_object() else {
        errors.insert("events".into(), "Send { events: [...] }".into());
        return Err(errors);
    };
    let mut top = Reader {
        obj,
        at: String::new(),
        errors: &mut errors,
    };
    let user_id = top.optional_id("userId");
    let device_id = top.optional_id("deviceId");
    let person = person_of(obj, &mut errors);
    let context = context_of(obj, &mut errors);
    let list = obj.get("events").and_then(Value::as_array);
    let events = match list {
        None => {
            errors.insert("events".into(), "Required".into());
            Vec::new()
        }
        Some(l) if l.is_empty() || l.len() > MAX_EVENTS_PER_BATCH => {
            errors.insert(
                "events".into(),
                format!("Send 1 to {MAX_EVENTS_PER_BATCH} events at a time"),
            );
            Vec::new()
        }
        Some(l) => l
            .iter()
            .enumerate()
            .map(|(i, e)| match e.as_object() {
                Some(o) => event_of(o, format!("events.{i}."), &mut errors),
                None => {
                    errors.insert(format!("events.{i}"), "Must be an object".into());
                    EventIn::default()
                }
            })
            .collect(),
    };
    if errors.is_empty() {
        Ok(Batch {
            user_id,
            device_id,
            person,
            context,
            events,
        })
    } else {
        Err(errors)
    }
}

// ---- Privacy ----

/// A property whose name has one of these words (`card_number`, `otp`) is never stored, whatever it holds.
const SECRET_WORDS: [&str; 20] = [
    "password", "pass", "pwd", "token", "secret", "otp", "pin", "cvv", "card", "upi", "iban",
    "ifsc", "aadhaar", "pan", "email", "phone", "mobile", "address", "auth", "cookie",
];
/// Content a person wrote: a property named exactly this is never stored; `message_length` is fine.
const CONTENT_KEYS: [&str; 7] = [
    "message",
    "body",
    "content",
    "text",
    "comment",
    "note",
    "query_text",
];
const MAX_PROPERTIES: usize = 20;
const MAX_PROPERTY_TEXT: usize = 200;
/// A run of this many digits is an account, phone or OTP rather than a label.
const MIN_SECRET_DIGITS: usize = 4;
pub const REDACTED_EMAIL: &str = "[email]";
pub const REDACTED_NUMBER: &str = "#";

fn is_property_key(k: &str) -> bool {
    let b = k.as_bytes();
    (1..=40).contains(&b.len())
        && b[0].is_ascii_alphabetic()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

fn is_sensitive_key(k: &str) -> bool {
    let lower = k.to_ascii_lowercase();
    CONTENT_KEYS.contains(&lower.as_str()) || lower.split('_').any(|w| SECRET_WORDS.contains(&w))
}

fn mask_digits(token: &str) -> String {
    let mut out = String::new();
    let mut run = String::new();
    let flush = |out: &mut String, run: &mut String| {
        if run.len() >= MIN_SECRET_DIGITS {
            out.push_str(REDACTED_NUMBER);
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in token.chars() {
        if c.is_ascii_digit() {
            run.push(c);
            continue;
        }
        flush(&mut out, &mut run);
        out.push(c);
    }
    flush(&mut out, &mut run);
    out
}

/// Free text with every email and every run of 4+ digits masked, whitespace collapsed, capped at `max` characters.
pub fn redact_text(value: &str, max: usize) -> String {
    let joined = value
        .split_whitespace()
        .map(|t| {
            if t.contains('@') {
                REDACTED_EMAIL.to_owned()
            } else {
                mask_digits(t)
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    joined.chars().take(max).collect()
}

/// The event's extra properties as a flat object of plain values: nested values and sensitive names dropped, text
/// redacted, at most 20 keys.
pub fn safe_properties(props: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for (k, v) in props {
        if out.len() >= MAX_PROPERTIES {
            break;
        }
        if !is_property_key(k) || is_sensitive_key(k) {
            continue;
        }
        let safe = match v {
            Value::Null | Value::Bool(_) => Some(v.clone()),
            Value::Number(n) => n.as_f64().filter(|f| f.is_finite()).map(|_| v.clone()),
            Value::String(s) => Some(Value::String(redact_text(s, MAX_PROPERTY_TEXT))),
            _ => None,
        };
        if let Some(s) = safe {
            out.insert(k.clone(), s);
        }
    }
    out
}

/// When the event happened, by the device's clock within reason; None when it is too old to store.
pub fn event_time(sent: &str, now: i64) -> Option<i64> {
    match parse_instant(sent) {
        None => Some(now),
        Some(at) if at > now + MAX_CLOCK_AHEAD_MS => Some(now),
        Some(at) if now - at > MAX_EVENT_AGE_MS => None,
        Some(at) => Some(at),
    }
}

/// A believable foreground time: 0 to 6 hours, else nothing.
pub fn duration_of(ms: Option<i64>) -> Option<i64> {
    ms.filter(|m| (0..=MAX_DURATION_MS).contains(m))
}

/// A link as it is kept: a web address without its query, where links carry tokens and what a person searched.
fn clean_href(href: &str) -> String {
    if href.starts_with("http") {
        href.split(['?', '#']).next().unwrap_or_default().to_owned()
    } else {
        href.to_owned()
    }
}

/// One event as stored: redacted, clamped and stamped with its person and device.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredEvent {
    pub user_id: Option<String>,
    pub device_id: String,
    pub client_event_id: String,
    pub session_id: String,
    pub event_name: String,
    pub platform: String,
    pub app_version: String,
    pub os_version: String,
    pub device_type: String,
    pub screen_name: String,
    pub previous_screen: String,
    pub path: String,
    pub title: String,
    pub element_id: String,
    pub element_type: String,
    pub element_name: String,
    pub element_text: String,
    pub target_href: String,
    pub duration_ms: Option<i64>,
    pub properties: Map<String, Value>,
    pub occurred_at: i64,
}

/// The documents worth storing from a batch, each with its time checked (stale ones dropped). An event with neither a
/// device nor a person is dropped: nothing could tell its people apart. A person without a device id stands in as
/// their own device (`user:<id>`).
pub fn documents(batch: &Batch, now: i64) -> Vec<StoredEvent> {
    batch
        .events
        .iter()
        .filter_map(|e| {
            let user = e.user_id.clone().or_else(|| batch.user_id.clone());
            let device = e
                .device_id
                .clone()
                .or_else(|| batch.device_id.clone())
                .or_else(|| user.as_ref().map(|u| format!("user:{u}")))?;
            let at = event_time(&e.occurred_at, now)?;
            Some(StoredEvent {
                user_id: user,
                device_id: device.chars().take(120).collect(),
                client_event_id: e.client_event_id.clone(),
                session_id: e.session_id.clone(),
                event_name: e.event_name.clone(),
                platform: e.platform.clone(),
                app_version: e.app_version.clone(),
                os_version: e.os_version.clone(),
                device_type: e.device_type.clone(),
                screen_name: e.screen_name.clone(),
                previous_screen: e.previous_screen.clone(),
                path: clean_path(&e.path),
                title: redact_text(&e.title, 180),
                element_id: e.element_id.clone(),
                element_type: e.element_type.clone(),
                element_name: redact_text(&e.element_name, 180),
                element_text: redact_text(&e.element_text, 240),
                target_href: clean_href(&e.target_href),
                duration_ms: duration_of(e.duration_ms),
                properties: safe_properties(&e.properties),
                occurred_at: at,
            })
        })
        .collect()
}

// ---- Sessions ----

/// A screen and when it was seen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenAt {
    pub screen: String,
    pub at: i64,
}

/// What one batch adds to one session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionDelta {
    pub session_id: String,
    pub device_id: String,
    pub user_id: Option<String>,
    pub platform: String,
    pub app_version: String,
    pub os_version: String,
    pub device_type: String,
    pub first: i64,
    pub last: i64,
    pub events: i64,
    pub screen_views: i64,
    pub clicks: i64,
    pub errors: i64,
    pub frustrations: i64,
    /// Foreground time the batch reported (screen views and backgrounds), each stretch capped.
    pub foreground: i64,
    pub entry: Option<ScreenAt>,
    pub exit: Option<ScreenAt>,
}

/// The foreground time an event closes, capped; 0 for every other event and for a missing or bad value.
pub fn foreground_of(event_name: &str, duration: Option<i64>) -> i64 {
    if event_name != SCREEN_VIEW && event_name != APP_BACKGROUND {
        return 0;
    }
    duration
        .filter(|d| *d > 0)
        .map_or(0, |d| d.min(FOREGROUND_CAP_MS))
}

fn keep(new: &str, old: &str) -> String {
    if new.is_empty() {
        old.to_owned()
    } else {
        new.to_owned()
    }
}

/// Groups a batch's newly stored events by session, in order of first appearance. Events with no session id belong
/// to none.
pub fn session_deltas(events: &[StoredEvent]) -> Vec<SessionDelta> {
    let mut out: Vec<SessionDelta> = Vec::new();
    for e in events.iter().filter(|e| !e.session_id.is_empty()) {
        let i = if let Some(i) = out.iter().position(|d| d.session_id == e.session_id) {
            i
        } else {
            out.push(SessionDelta {
                session_id: e.session_id.clone(),
                device_id: e.device_id.clone(),
                user_id: None,
                platform: String::new(),
                app_version: String::new(),
                os_version: String::new(),
                device_type: String::new(),
                first: e.occurred_at,
                last: e.occurred_at,
                events: 0,
                screen_views: 0,
                clicks: 0,
                errors: 0,
                frustrations: 0,
                foreground: 0,
                entry: None,
                exit: None,
            });
            out.len() - 1
        };
        let d = &mut out[i];
        d.events += 1;
        d.first = d.first.min(e.occurred_at);
        d.last = d.last.max(e.occurred_at);
        // The latest non-empty value wins: a person who signs in mid-session owns it from then on.
        if e.user_id.is_some() {
            d.user_id.clone_from(&e.user_id);
        }
        d.platform = keep(&e.platform, &d.platform);
        d.app_version = keep(&e.app_version, &d.app_version);
        d.os_version = keep(&e.os_version, &d.os_version);
        d.device_type = keep(&e.device_type, &d.device_type);
        if e.event_name == SCREEN_VIEW && !e.screen_name.is_empty() {
            d.screen_views += 1;
            let at = ScreenAt {
                screen: e.screen_name.clone(),
                at: e.occurred_at,
            };
            if d.entry.as_ref().is_none_or(|x| e.occurred_at < x.at) {
                d.entry = Some(at.clone());
            }
            if d.exit.as_ref().is_none_or(|x| e.occurred_at >= x.at) {
                d.exit = Some(at);
            }
        }
        if e.event_name == ELEMENT_CLICK {
            d.clicks += 1;
        }
        if ERROR_EVENTS.contains(&e.event_name.as_str()) {
            d.errors += 1;
        }
        if FRUSTRATION_EVENTS.contains(&e.event_name.as_str()) {
            d.frustrations += 1;
        }
        d.foreground += foreground_of(&e.event_name, e.duration_ms);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_793_448_000_000; // 2026-10-31T12:00:00Z
    const MINUTE: i64 = 60_000;

    fn ev(over: Value) -> Value {
        let mut base = json!({
            "eventName": "screen_view", "clientEventId": "c1", "sessionId": "s1",
            "occurredAt": "2026-10-31T12:00:00Z", "platform": "android", "screenName": "Home"
        });
        for (k, v) in over.as_object().unwrap() {
            base[k] = v.clone();
        }
        base
    }

    fn stored(over: impl FnOnce(&mut StoredEvent)) -> StoredEvent {
        let mut e = StoredEvent {
            user_id: None,
            device_id: "d1".into(),
            client_event_id: "c".into(),
            session_id: "s1".into(),
            event_name: ELEMENT_CLICK.into(),
            platform: "android".into(),
            app_version: "1.0.0".into(),
            os_version: "15".into(),
            device_type: "phone".into(),
            screen_name: String::new(),
            previous_screen: String::new(),
            path: String::new(),
            title: String::new(),
            element_id: String::new(),
            element_type: String::new(),
            element_name: String::new(),
            element_text: String::new(),
            target_href: String::new(),
            duration_ms: None,
            properties: Map::new(),
            occurred_at: crate::period::parse_instant("2026-10-31T10:00:00Z").unwrap(),
        };
        over(&mut e);
        e
    }

    fn at(s: &str) -> i64 {
        crate::period::parse_instant(s).unwrap()
    }

    #[test]
    fn checks_a_batch_and_names_each_bad_field() {
        let ok = parse_batch(&json!({ "deviceId": "d1", "events": [ev(json!({}))] })).unwrap();
        assert_eq!(ok.device_id.as_deref(), Some("d1"));
        assert_eq!(ok.events[0].event_name, "screen_view");
        let bad = parse_batch(&json!({ "events": [ev(json!({ "eventName": "Screen View", "platform": "tv", "durationMs": -1, "targetHref": "javascript:alert(1)" })), ev(json!({ "clientEventId": "" }))] })).unwrap_err();
        assert_eq!(bad["events.0.eventName"], "Event names are snake_case");
        assert_eq!(
            bad["events.0.platform"],
            "Use web, mweb, ios, android, desktop or server"
        );
        assert_eq!(
            bad["events.0.durationMs"],
            "Must be a whole number of milliseconds, 0 or more"
        );
        assert_eq!(bad["events.0.targetHref"], "Use a valid URL");
        assert_eq!(bad["events.1.clientEventId"], "Required");
        assert!(
            parse_batch(&json!({ "events": [] }))
                .unwrap_err()
                .contains_key("events")
        );
        let many: Vec<Value> = (0..51).map(|_| ev(json!({}))).collect();
        assert_eq!(
            parse_batch(&json!({ "events": many })).unwrap_err()["events"],
            "Send 1 to 50 events at a time"
        );
        assert!(parse_batch(&json!([1])).is_err());
        assert!(
            is_event_name("search_performed") && !is_event_name("x") && !is_event_name("9lives")
        );
        assert!(
            is_link_or_empty("https://a.b/c")
                && is_link_or_empty("tel:+1")
                && !is_link_or_empty("https:")
        );
    }

    #[test]
    fn reads_the_context_of_a_visit() {
        let b = parse_batch(&json!({ "context": { "referrer": "https://google.com/", "utmCampaign": " sale ", "timeZone": "Asia/Kolkata" }, "events": [ev(json!({}))] })).unwrap();
        let c = b.context.unwrap();
        assert_eq!(
            (c.referrer.as_str(), c.campaign.as_str(), c.source.as_str()),
            ("https://google.com/", "sale", "")
        );
        let none = parse_batch(&json!({ "context": null, "events": [ev(json!({}))] })).unwrap();
        assert_eq!(none.context, None);
        let bad = |context: Value| {
            parse_batch(&json!({ "context": context, "events": [ev(json!({}))] })).unwrap_err()
        };
        assert_eq!(bad(json!("x"))["context"], "Must be an object");
        assert_eq!(
            bad(json!({ "utmSource": 4 }))["context.utmSource"],
            "Must be text"
        );
        assert_eq!(
            bad(json!({ "language": "x".repeat(36) }))["context.language"],
            "Use at most 35 characters"
        );
    }

    #[test]
    fn masks_emails_and_long_digit_runs() {
        assert_eq!(
            redact_text("reach me at a@b.co or 9876543210, OTP 4821, 3 pods", 240),
            "reach me at [email] or #, OTP #, 3 pods"
        );
        assert_eq!(redact_text("", 10), "");
        assert_eq!(redact_text("abcdef", 3), "abc");
    }

    #[test]
    fn keeps_plain_properties_only() {
        let p = |v: Value| safe_properties(v.as_object().unwrap());
        assert_eq!(
            p(
                json!({ "results": 4, "exact": true, "page": null, "filters": { "a": 1 }, "list": [1] })
            ),
            json!({ "results": 4, "exact": true, "page": null })
                .as_object()
                .unwrap()
                .clone()
        );
        assert_eq!(
            p(
                json!({ "card_number": "4111", "otp": "1234", "message": "hi", "message_length": 2, "user_email": "x" })
            ),
            json!({ "message_length": 2 }).as_object().unwrap().clone()
        );
        let many: Map<String, Value> = (0..30).map(|i| (format!("k{i}"), json!(i))).collect();
        assert_eq!(safe_properties(&many).len(), 20);
        assert_eq!(
            p(json!({ "query": "yoga 98765 43210" })),
            json!({ "query": "yoga # #" }).as_object().unwrap().clone()
        );
        assert!(p(json!({ "bad key": 1, "9lives": 2 })).is_empty());
        // Properties sent as JSON text, as older clients do.
        let b = parse_batch(&json!({ "deviceId": "d", "events": [ev(json!({ "properties": "{\"plan\":\"pro\"}" }))] })).unwrap();
        assert_eq!(b.events[0].properties["plan"], "pro");
    }

    #[test]
    fn trusts_the_device_clock_within_reason() {
        assert_eq!(
            event_time("2026-10-31T11:57:00Z", NOW),
            Some(NOW - 3 * MINUTE)
        );
        assert_eq!(
            event_time("2026-10-31T12:04:00Z", NOW),
            Some(NOW + 4 * MINUTE)
        );
        assert_eq!(event_time("2026-10-31T13:00:00Z", NOW), Some(NOW));
        assert_eq!(event_time("yesterday-ish", NOW), Some(NOW));
        assert_eq!(event_time("2026-10-23T12:00:00Z", NOW), None);
        assert_eq!(duration_of(Some(4_000)), Some(4_000));
        assert_eq!(duration_of(Some(7 * 60 * MINUTE)), None);
    }

    #[test]
    fn stamps_people_and_devices_and_redacts() {
        let b = parse_batch(&json!({ "userId": "u1", "events": [
            ev(json!({ "elementText": "Pay 1499", "elementName": "Pay", "durationMs": 4000, "path": "/reset?token=1", "targetHref": "https://a.example/b?c=1" })),
            ev(json!({ "clientEventId": "c2", "deviceId": "phone-9", "userId": null })),
            ev(json!({ "clientEventId": "c3", "occurredAt": "2026-10-01T00:00:00Z" })),
        ] }))
        .unwrap();
        let docs = documents(&b, NOW);
        assert_eq!(docs.len(), 2, "the week-old event is dropped");
        assert_eq!(
            (docs[0].device_id.as_str(), docs[0].user_id.as_deref()),
            ("user:u1", Some("u1"))
        );
        assert_eq!(
            (
                docs[0].element_text.as_str(),
                docs[0].element_name.as_str(),
                docs[0].duration_ms
            ),
            ("Pay #", "Pay", Some(4000))
        );
        assert_eq!(
            (docs[0].path.as_str(), docs[0].target_href.as_str()),
            ("/reset", "https://a.example/b")
        );
        assert_eq!(docs[1].device_id, "phone-9");
        let anonymous = Batch {
            events: b.events.clone(),
            ..Batch::default()
        };
        let mut no_one = anonymous.clone();
        for e in &mut no_one.events {
            e.device_id = None;
            e.user_id = None;
        }
        assert!(
            documents(&no_one, NOW).is_empty(),
            "nothing tells such events apart"
        );
    }

    #[test]
    fn folds_a_batch_into_each_session() {
        let d = session_deltas(&[
            stored(|e| {
                e.event_name = SCREEN_VIEW.into();
                e.screen_name = "Explore".into();
                e.occurred_at = at("2026-10-31T10:05:00Z");
            }),
            stored(|e| {
                e.event_name = "app_open".into();
            }),
            stored(|e| {
                e.event_name = SCREEN_VIEW.into();
                e.screen_name = "Home".into();
                e.occurred_at = at("2026-10-31T10:01:00Z");
            }),
            stored(|e| {
                e.occurred_at = at("2026-10-31T10:06:00Z");
            }),
        ]);
        let d = &d[0];
        assert_eq!(
            (d.first, d.last),
            (at("2026-10-31T10:00:00Z"), at("2026-10-31T10:06:00Z"))
        );
        assert_eq!((d.events, d.screen_views, d.clicks), (4, 2, 1));
        assert_eq!(
            d.entry,
            Some(ScreenAt {
                screen: "Home".into(),
                at: at("2026-10-31T10:01:00Z")
            })
        );
        assert_eq!(
            d.exit,
            Some(ScreenAt {
                screen: "Explore".into(),
                at: at("2026-10-31T10:05:00Z")
            })
        );
    }

    #[test]
    fn gives_the_session_to_who_signed_in_and_keeps_known_values() {
        let d = session_deltas(&[
            stored(|e| e.app_version = "1.0.0".into()),
            stored(|e| {
                e.user_id = Some("m1".into());
                e.app_version = String::new();
            }),
            stored(|e| e.platform = String::new()),
        ]);
        assert_eq!(d[0].user_id.as_deref(), Some("m1"));
        assert_eq!(
            (d[0].app_version.as_str(), d[0].platform.as_str()),
            ("1.0.0", "android")
        );
        let apart = session_deltas(&[
            stored(|_| {}),
            stored(|e| e.session_id = "s2".into()),
            stored(|e| e.session_id = String::new()),
        ]);
        assert_eq!(
            apart
                .iter()
                .map(|d| d.session_id.as_str())
                .collect::<Vec<_>>(),
            ["s1", "s2"]
        );
    }

    #[test]
    fn counts_errors_frustrations_and_capped_foreground_time() {
        let names = [
            "app_crash",
            "render_error",
            "network_failure",
            "rage_click",
            "dead_click",
            "excessive_back",
            "screen_load",
            ELEMENT_CLICK,
        ];
        let events: Vec<StoredEvent> = names
            .iter()
            .map(|n| stored(|e| e.event_name = (*n).into()))
            .collect();
        let d = &session_deltas(&events)[0];
        assert_eq!((d.events, d.errors, d.frustrations, d.clicks), (8, 3, 3, 1));
        let d = &session_deltas(&[
            stored(|e| {
                e.event_name = SCREEN_VIEW.into();
                e.screen_name = "Home".into();
            }),
            stored(|e| {
                e.event_name = SCREEN_VIEW.into();
                e.screen_name = "Explore".into();
                e.duration_ms = Some(40_000);
            }),
            stored(|e| {
                e.event_name = APP_BACKGROUND.into();
                e.duration_ms = Some(20_000);
            }),
            stored(|e| {
                e.event_name = SCREEN_VIEW.into();
                e.screen_name = "Pay".into();
                e.duration_ms = Some(FOREGROUND_CAP_MS + 60_000);
            }),
            // A press carries no foreground time even when it reports a duration.
            stored(|e| e.duration_ms = Some(99_000)),
        ])[0];
        assert_eq!(d.foreground, 40_000 + 20_000 + FOREGROUND_CAP_MS);
        assert_eq!(foreground_of(APP_BACKGROUND, None), 0);
        assert_eq!(foreground_of(SCREEN_VIEW, Some(-5)), 0);
        assert_eq!(foreground_of(APP_BACKGROUND, Some(1234)), 1234);
        let none = &session_deltas(&[stored(|e| e.event_name = "app_open".into())])[0];
        assert_eq!((none.entry.as_ref(), none.exit.as_ref()), (None, None));
    }
}
