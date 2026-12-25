//! How an organization's Note Taker works: whether it may join, the name it joins under, what it says in the chat,
//! how long recordings and transcripts are kept and who may read every meeting. One record of `notetaker-settings`;
//! without one the defaults below apply.

use super::platform::Rules;
use crate::desk::{Desk, checked};
use crate::util::{flag, num, text, text_or};
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde_json::{Map, Value, json};

pub const MODULE: &str = "notetaker-settings";
pub const BOT: &str = "Note Taker";
pub const LANGUAGES: [&str; 4] = ["auto", "mixed", "hi", "en"];
pub const MAX_VIEWERS: usize = 50;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    pub bot_name: String,
    pub default_language: String,
    /// What the bot writes in the meeting chat once it is let in; empty means the standard words.
    pub consent_message: String,
    pub max_minutes: i64,
    pub segment_seconds: i64,
    pub alone_minutes: i64,
    pub max_queue: i64,
    pub audio_hours: i64,
    pub transcript_days: i64,
    pub viewers: Vec<String>,
    /// A person may let other members read a meeting of theirs.
    pub allow_sharing: bool,
    /// The meetings of the connected calendars are joined on their own (`calendar.rs`).
    pub calendar_join: bool,
}

/// A whole number of a value, inside the range, else the default.
fn whole(v: &Map<String, Value>, key: &str, default: i64, range: (i64, i64)) -> i64 {
    #[allow(clippy::cast_possible_truncation)]
    num(v, key)
        .map(|n| n.round() as i64)
        .filter(|n| (range.0..=range.1).contains(n))
        .unwrap_or(default)
}

/// The people named in a list or in lines of text.
pub fn emails(value: Option<&Value>) -> Vec<String> {
    let parts: Vec<String> = match value {
        Some(Value::Array(all)) => all
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        Some(Value::String(s)) => s
            .split(|c: char| c.is_whitespace() || c == ',')
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    };
    let mut seen: Vec<String> = Vec::new();
    for p in parts
        .iter()
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
    {
        if !seen.contains(&p) {
            seen.push(p);
        }
    }
    seen
}

pub fn is_email(email: &str) -> bool {
    email.split_once('@').is_some_and(|(a, b)| {
        !a.is_empty()
            && b.contains('.')
            && !b.ends_with('.')
            && !email.contains(char::is_whitespace)
            && email.len() <= 200
    })
}

impl Settings {
    pub fn from_values(values: Option<&Map<String, Value>>) -> Self {
        let empty = Map::new();
        let v = values.unwrap_or(&empty);
        let language = text_or(v, "defaultLanguage");
        Self {
            enabled: flag(v, "enabled", true),
            bot_name: text(v, "botName").unwrap_or_else(|| BOT.into()),
            default_language: if LANGUAGES.contains(&language.as_str()) {
                language
            } else {
                "mixed".into()
            },
            consent_message: text_or(v, "consentMessage"),
            max_minutes: whole(v, "maxMinutes", 120, (5, 240)),
            segment_seconds: whole(v, "segmentSeconds", 300, (60, 900)),
            alone_minutes: whole(v, "aloneMinutes", 5, (1, 60)),
            max_queue: whole(v, "maxQueue", 20, (1, 200)),
            audio_hours: whole(v, "audioRetentionHours", 0, (0, 720)),
            transcript_days: whole(v, "transcriptRetentionDays", 180, (0, 3650)),
            viewers: emails(v.get("viewerEmails")),
            allow_sharing: flag(v, "allowSharing", true),
            calendar_join: flag(v, "calendarJoin", false),
        }
    }

    /// What the bot says when it is let in.
    pub fn consent_words(&self) -> String {
        if self.consent_message.is_empty() {
            format!(
                "Hi everyone, this is the {} note taker. This meeting is being recorded and transcribed so notes can be kept. Please tell the host if you do not agree.",
                self.bot_name
            )
        } else {
            self.consent_message.clone()
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "enabled": self.enabled, "botName": self.bot_name, "defaultLanguage": self.default_language,
            "consentMessage": self.consent_message, "consentWords": self.consent_words(),
            "maxMinutes": self.max_minutes, "segmentSeconds": self.segment_seconds, "aloneMinutes": self.alone_minutes,
            "maxQueue": self.max_queue, "audioRetentionHours": self.audio_hours, "transcriptRetentionDays": self.transcript_days,
            "viewerEmails": self.viewers, "allowSharing": self.allow_sharing, "calendarJoin": self.calendar_join, "workerConfigured": super::worker::configured(),
        })
    }
}

/// The settings record of the organization: the one named "default", else the first.
pub async fn record(records: &Records, org: &str) -> ApiResult<Option<RecordView>> {
    let all = records.all(org, MODULE, &Map::new()).await?;
    let at = all
        .iter()
        .position(|r| text(&r.values, "name").as_deref() == Some("default"))
        .unwrap_or(0);
    Ok(all.into_iter().nth(at))
}

/// The settings that count: what the organization chose, held to what dashapp allows everyone.
pub async fn load(records: &Records, org: &str) -> ApiResult<Settings> {
    let found = record(records, org).await?;
    let own = found.as_ref().map(|r| &r.values);
    let mut s = Settings::from_values(own);
    Rules::load(records).await?.hold(&mut s, own);
    Ok(s)
}

/// The field errors of what a person wants to save.
pub fn check(input: &Map<String, Value>) -> Map<String, Value> {
    let mut errors = Map::new();
    let mut bad = |key: &str, why: String| {
        errors.insert(key.into(), Value::String(why));
    };
    let ranges = [
        ("maxMinutes", 5, 240, "minutes"),
        ("segmentSeconds", 60, 900, "seconds"),
        ("aloneMinutes", 1, 60, "minutes"),
        ("maxQueue", 1, 200, "meetings"),
        ("audioRetentionHours", 0, 720, "hours"),
        ("transcriptRetentionDays", 0, 3650, "days"),
    ];
    for (key, low, high, unit) in ranges {
        if let Some(v) = input.get(key).filter(|v| !v.is_null()) {
            let n = v.as_f64().filter(|n| n.is_finite() && n.fract() == 0.0);
            if !n.is_some_and(|n| (low as f64..=high as f64).contains(&n)) {
                bad(
                    key,
                    format!("Use a whole number from {low} to {high} {unit}."),
                );
            }
        }
    }
    if let Some(name) = input.get("botName").and_then(Value::as_str) {
        let n = name.trim().chars().count();
        if n == 0 || n > 60 {
            bad("botName", "Use 1 to 60 characters.".into());
        }
    }
    if let Some(words) = input.get("consentMessage").and_then(Value::as_str)
        && words.trim().chars().count() > 500
    {
        bad("consentMessage", "Use 500 characters at most.".into());
    }
    if let Some(l) = input.get("defaultLanguage").and_then(Value::as_str)
        && !LANGUAGES.contains(&l)
    {
        bad(
            "defaultLanguage",
            "Choose one of the languages in the list.".into(),
        );
    }
    if let Some(v) = input.get("viewerEmails") {
        let all = emails(Some(v));
        if all.len() > MAX_VIEWERS {
            bad(
                "viewerEmails",
                format!("Name {MAX_VIEWERS} people at most."),
            );
        } else if let Some(wrong) = all.iter().find(|e| !is_email(e)) {
            bad(
                "viewerEmails",
                format!("\"{wrong}\" is not an email address."),
            );
        }
    }
    errors
}

const SAVED: [&str; 13] = [
    "enabled",
    "botName",
    "defaultLanguage",
    "consentMessage",
    "maxMinutes",
    "segmentSeconds",
    "aloneMinutes",
    "maxQueue",
    "audioRetentionHours",
    "transcriptRetentionDays",
    "viewerEmails",
    "allowSharing",
    "calendarJoin",
];

impl Desk {
    /// The kinds of meeting this organization offers (its own list), the languages, and what the bot can do now.
    pub async fn notetaker_options(&self) -> ApiResult<Value> {
        let s = load(&self.records, &self.org).await?;
        let def = self.records.def_for(&self.org);
        let uses: Vec<Value> = def
            .modules
            .iter()
            .find(|m| m.id == "meetings")
            .and_then(|m| m.fields.iter().find(|f| f.key == "use"))
            .map(|f| {
                f.options
                    .iter()
                    .filter(|o| !o.hidden)
                    .map(|o| json!({ "value": o.value, "label": o.label }))
                    .collect()
            })
            .unwrap_or_default();
        Ok(json!({
            "uses": uses,
            "languages": [
                { "value": "auto", "label": "Detect it" }, { "value": "mixed", "label": "Mixed languages" },
                { "value": "hi", "label": "Hindi" }, { "value": "en", "label": "English" },
            ],
            "defaultLanguage": s.default_language, "enabled": s.enabled, "botName": s.bot_name,
            "allowSharing": s.allow_sharing, "workerConfigured": super::worker::configured(),
        }))
    }

    pub async fn notetaker_settings(&self) -> ApiResult<Value> {
        let own = record(&self.records, &self.org).await?;
        Ok(Settings::from_values(own.as_ref().map(|r| &r.values)).json())
    }

    /// Saves what is given; what is left out stays as it was.
    pub async fn save_notetaker_settings(&self, input: &Map<String, Value>) -> ApiResult<Value> {
        self.managers_only()?;
        checked(check(input))?;
        let mut values: Map<String, Value> = SAVED
            .iter()
            .filter_map(|k| Some(((*k).to_owned(), input.get(*k)?.clone())))
            .collect();
        if let Some(v) = values.get("viewerEmails") {
            values.insert("viewerEmails".into(), emails(Some(v)).join("\n").into());
        }
        match record(&self.records, &self.org).await? {
            Some(r) => self.patch(MODULE, &r, values).await?,
            None => {
                let mut all = Map::new();
                all.insert("name".into(), "default".into());
                all.extend(values);
                self.create(MODULE, &all).await?
            }
        };
        self.notetaker_settings().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn starts_from_sensible_defaults_and_keeps_values_in_range() {
        let d = Settings::from_values(None);
        assert_eq!(
            (d.enabled, d.bot_name.as_str(), d.default_language.as_str()),
            (true, "Note Taker", "mixed")
        );
        assert_eq!(
            (
                d.max_minutes,
                d.segment_seconds,
                d.alone_minutes,
                d.max_queue
            ),
            (120, 300, 5, 20)
        );
        assert_eq!((d.audio_hours, d.transcript_days), (0, 180));
        assert!(
            d.consent_words().contains("Note Taker note taker")
                && d.consent_words().contains("recorded")
        );
        let v = map(
            json!({ "enabled": false, "botName": " Helper ", "defaultLanguage": "klingon", "maxMinutes": 9999, "audioRetentionHours": 24,
            "transcriptRetentionDays": 0, "consentMessage": "We record.", "viewerEmails": "A@x.com, b@x.com\na@x.com" }),
        );
        let s = Settings::from_values(Some(&v));
        assert_eq!(
            (
                s.enabled,
                s.bot_name.as_str(),
                s.default_language.as_str(),
                s.max_minutes
            ),
            (false, "Helper", "mixed", 120)
        );
        assert_eq!(
            (s.audio_hours, s.transcript_days, s.consent_words().as_str()),
            (24, 0, "We record.")
        );
        assert_eq!(s.viewers, vec!["a@x.com", "b@x.com"]);
        assert_eq!(s.json()["viewerEmails"], json!(["a@x.com", "b@x.com"]));
    }

    #[test]
    fn checks_what_is_saved() {
        assert!(
            check(&map(
                json!({ "maxMinutes": 60, "viewerEmails": ["hr@x.com"], "botName": "Bot" })
            ))
            .is_empty()
        );
        let e = check(&map(
            json!({ "maxMinutes": 4, "segmentSeconds": 90.5, "maxQueue": "x", "botName": " ", "consentMessage": "x".repeat(501),
            "defaultLanguage": "fr", "viewerEmails": ["nobody"] }),
        ));
        for key in [
            "maxMinutes",
            "segmentSeconds",
            "maxQueue",
            "botName",
            "consentMessage",
            "defaultLanguage",
            "viewerEmails",
        ] {
            assert!(e.contains_key(key), "{key}");
        }
        assert_eq!(e["viewerEmails"], "\"nobody\" is not an email address.");
        let many: Vec<String> = (0..=MAX_VIEWERS).map(|i| format!("p{i}@x.com")).collect();
        assert_eq!(
            check(&map(json!({ "viewerEmails": many })))["viewerEmails"],
            "Name 50 people at most."
        );
        assert!(check(&map(json!({ "audioRetentionHours": null }))).is_empty());
    }
}
