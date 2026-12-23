//! A learning in more than one language: the same recording, spoken in another language, beside the video
//! (`audioVersions` of the learning, kept as JSON). A version is a video (a link, or a video sent from a device like the
//! main one) or a sound track (a link); it follows the main video's timeline, so its length may differ by at most
//! [`MAX_DRIFT_SEC`] seconds, and the public player changes the language at the playhead. One version per language,
//! never the video's own language, at most [`MOST`].

use crate::rules::{LearningInput, LearningRules, extension_of};
use mongodb::bson::Document;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

/// How far the length of a version may be from the video's, in seconds.
pub const MAX_DRIFT_SEC: f64 = 2.0;
/// The most other languages one learning holds.
pub const MOST: usize = 5;
/// Sound tracks a version may be, by the extension of its link.
pub const AUDIO_FORMATS: [&str; 5] = ["mp3", "m4a", "aac", "ogg", "wav"];

/// One other language as the form sends it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase", default)]
pub struct AudioVersion {
    /// A language of the learnings' language list, not the video's own.
    pub language: String,
    /// An https link to the video or sound file.
    pub url: String,
    /// A video sent from a device (as for the main video); it takes the place of the link.
    pub file: Option<String>,
    /// Its length in seconds; read from the file when one was sent.
    pub duration_sec: Option<f64>,
}

impl AudioVersion {
    fn sent(&self) -> Option<&str> {
        self.file
            .as_deref()
            .map(str::trim)
            .filter(|f| !f.is_empty())
    }
}

fn is_https(link: &str) -> bool {
    url::Url::parse(link).is_ok_and(|u| u.scheme() == "https")
}

/// `video` or `audio`, by the extension of the link (a sent file is always a video).
pub fn kind_of(v: &AudioVersion) -> &'static str {
    if v.sent().is_none() && AUDIO_FORMATS.contains(&extension_of(v.url.trim()).as_str()) {
        "audio"
    } else {
        "video"
    }
}

/// The checks of the other languages, keyed `audioVersions.<n>.<field>`. `languages` is the language list.
pub fn check(input: &LearningInput, rules: &LearningRules, languages: &[String]) -> FieldErrors {
    let mut e = FieldErrors::new();
    let list = &input.audio_versions;
    if list.len() > MOST {
        e.insert(
            "audioVersions".into(),
            format!("Add at most {MOST} other languages"),
        );
        return e;
    }
    let main = input.language.clone().unwrap_or_else(|| "en".into());
    let main_length = input.duration_sec.unwrap_or(0.0);
    let mut seen = HashSet::new();
    for (i, v) in list.iter().enumerate() {
        let at = |field: &str| format!("audioVersions.{i}.{field}");
        let language = v.language.trim();
        if !languages.iter().any(|l| l == language) {
            e.insert(at("language"), "Pick a language".into());
        } else if language == main {
            e.insert(
                at("language"),
                "Pick a language other than the video's".into(),
            );
        } else if !seen.insert(language.to_owned()) {
            e.insert(at("language"), "This language is there already".into());
        }
        let link = v.url.trim();
        if v.sent().is_none() {
            let ext = extension_of(link);
            if link.is_empty() {
                e.insert(at("url"), "Add the link or send a video".into());
            } else if !is_https(link) {
                e.insert(at("url"), "The link must be an https link".into());
            } else if !ext.is_empty()
                && !rules.formats.contains(&ext)
                && !AUDIO_FORMATS.contains(&ext.as_str())
            {
                let mut allowed = rules.formats.clone();
                allowed.extend(AUDIO_FORMATS.map(str::to_owned));
                e.insert(
                    at("url"),
                    format!("Format not allowed (allowed: {})", allowed.join(", ")),
                );
            }
        }
        let length = v.duration_sec.unwrap_or(0.0);
        if main_length > 0.0 && length > 0.0 && (main_length - length).abs() > MAX_DRIFT_SEC {
            e.insert(
                at("durationSec"),
                format!("Use the same recording: at most {MAX_DRIFT_SEC} seconds longer or shorter than the video"),
            );
        }
    }
    e
}

/// What the learning keeps: one entry per language, with what was read from a sent video. `metas` are the sent
/// videos by key.
pub fn stored(list: &[AudioVersion], metas: &HashMap<String, Document>) -> Value {
    if list.is_empty() {
        return Value::Null;
    }
    let rows: Vec<Value> = list
        .iter()
        .map(|v| {
            let meta = v.sent().and_then(|k| metas.get(k));
            #[allow(clippy::cast_precision_loss)]
            let length = meta
                .and_then(|m| m.get_i64("seconds").ok())
                .map(|s| s as f64)
                .or(v.duration_sec)
                .unwrap_or(0.0);
            json!({
                "language": v.language.trim(), "url": if meta.is_some() { "" } else { v.url.trim() },
                "file": meta.and_then(|m| m.get_str("_id").ok()), "mime": meta.and_then(|m| m.get_str("mime").ok()),
                "durationSec": length, "kind": kind_of(v),
            })
        })
        .collect();
    json!(serde_json::to_string(&rows).unwrap_or_default())
}

/// The versions a learning holds, as stored.
pub fn of(values: &Map<String, Value>) -> Vec<Value> {
    values
        .get("audioVersions")
        .and_then(Value::as_str)
        .and_then(|s| serde_json::from_str::<Vec<Value>>(s).ok())
        .unwrap_or_default()
}

/// The sent video of the version in `language`.
pub fn file_of(values: &Map<String, Value>, language: &str) -> Option<String> {
    of(values)
        .into_iter()
        .find(|v| v["language"] == language)
        .and_then(|v| v["file"].as_str().map(str::to_owned))
}

/// The keys of every sent video the versions hold.
pub fn files(values: &Map<String, Value>) -> Vec<String> {
    of(values)
        .iter()
        .filter_map(|v| v["file"].as_str().map(str::to_owned))
        .collect()
}

/// The other languages as the public player reads them: `{ language, label, url, kind }`. `at` is where the
/// learning's media is served; `labels` the names of the languages.
pub fn public(
    values: &Map<String, Value>,
    at: &str,
    labels: &HashMap<String, String>,
) -> Vec<Value> {
    of(values)
        .into_iter()
        .filter_map(|v| {
            let language = v["language"].as_str()?.to_owned();
            let url = match v["file"].as_str() {
                Some(_) => format!("{at}/video/{language}"),
                None => v["url"].as_str().filter(|u| !u.is_empty())?.to_owned(),
            };
            let label = labels
                .get(&language)
                .cloned()
                .unwrap_or_else(|| language.clone());
            Some(json!({ "language": language, "label": label, "url": url, "kind": v["kind"] }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mongodb::bson::doc;

    fn rules() -> LearningRules {
        crate::rules::Settings::from_values(None).learning
    }

    fn input(versions: Vec<AudioVersion>) -> LearningInput {
        LearningInput {
            language: Some("en".into()),
            duration_sec: Some(60.0),
            audio_versions: versions,
            ..LearningInput::default()
        }
    }

    fn version(language: &str, url: &str, seconds: Option<f64>) -> AudioVersion {
        AudioVersion {
            language: language.into(),
            url: url.into(),
            file: None,
            duration_sec: seconds,
        }
    }

    #[test]
    fn checks_every_other_language() {
        let langs = ["en".to_owned(), "hi".to_owned(), "fr".to_owned()];
        let r = rules();
        let good = input(vec![
            version("hi", "https://cdn.example.com/a.mp3", Some(61.0)),
            version("fr", "https://cdn.example.com/a.mp4", None),
        ]);
        assert!(check(&good, &r, &langs).is_empty());
        let bad = input(vec![
            version("xx", "", None),
            version("en", "http://x.example.com/a.mp4", Some(70.0)),
            version("hi", "https://cdn.example.com/a.avi", None),
            version("hi", "https://cdn.example.com/a", None),
        ]);
        let e = check(&bad, &r, &langs);
        assert_eq!(e["audioVersions.0.language"], "Pick a language");
        assert_eq!(e["audioVersions.0.url"], "Add the link or send a video");
        assert_eq!(
            e["audioVersions.1.language"],
            "Pick a language other than the video's"
        );
        assert_eq!(e["audioVersions.1.url"], "The link must be an https link");
        assert!(e["audioVersions.1.durationSec"].starts_with("Use the same recording"));
        assert!(e["audioVersions.2.url"].starts_with("Format not allowed"));
        assert_eq!(
            e["audioVersions.3.language"],
            "This language is there already"
        );
        assert!(!e.contains_key("audioVersions.3.url"));
        let many = input(vec![version("hi", "https://a.example.com/a.mp4", None); 6]);
        assert!(check(&many, &r, &langs)["audioVersions"].starts_with("Add at most"));
        let mut sent = version("hi", "", None);
        sent.file = Some("k1".into());
        assert!(check(&input(vec![sent.clone()]), &r, &langs).is_empty());
        assert_eq!(kind_of(&sent), "video");
    }

    #[test]
    fn keeps_and_tells_the_versions() {
        assert!(stored(&[], &HashMap::new()).is_null());
        let mut sent = version("hi", "https://ignored.example.com/a.mp4", None);
        sent.file = Some("k1".into());
        let metas = HashMap::from([(
            "k1".to_owned(),
            doc! { "_id": "k1", "mime": "video/mp4", "seconds": 59_i64 },
        )]);
        let kept = stored(
            &[
                sent,
                version("fr", " https://cdn.example.com/a.mp3 ", Some(60.0)),
            ],
            &metas,
        );
        let mut values = Map::new();
        values.insert("audioVersions".into(), kept);
        let rows = of(&values);
        assert_eq!(rows[0]["url"], "");
        assert_eq!(rows[0]["durationSec"], 59.0);
        assert_eq!(rows[1]["kind"], "audio");
        assert_eq!(file_of(&values, "hi").as_deref(), Some("k1"));
        assert_eq!(file_of(&values, "fr"), None);
        assert_eq!(files(&values), ["k1"]);
        let labels = HashMap::from([("hi".to_owned(), "Hindi".to_owned())]);
        let told = public(&values, "/at", &labels);
        assert_eq!(
            told[0],
            json!({ "language": "hi", "label": "Hindi", "url": "/at/video/hi", "kind": "video" })
        );
        assert_eq!(told[1]["label"], "fr");
        assert_eq!(told[1]["url"], "https://cdn.example.com/a.mp3");
        values.insert(
            "audioVersions".into(),
            json!("[{\"language\":\"de\",\"url\":\"\"}]"),
        );
        assert!(public(&values, "/at", &labels).is_empty());
        assert!(of(&Map::new()).is_empty());
    }
}
