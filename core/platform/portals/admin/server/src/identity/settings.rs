//! Which documents an organization takes, what it wants to know of each, and how often somebody may send one a day.

use super::{SETTINGS, coll};
use crate::onboarding::keyed;
use crate::people::Caller;
use crate::routes::{invalid, one};
use mongodb::bson::{DateTime, doc, from_bson, to_bson};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars;
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const KINDS_MAX: usize = 30;

/// One kind of document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct Kind {
    /// Keep it as read; leave it out for a new one.
    pub key: String,
    pub label: String,
    /// Whether it can be asked for and sent now.
    pub on: bool,
    /// What the person reads next to it.
    pub hint: String,
    /// none, last (only its last four characters are kept) or full (kept sealed, opening it is logged).
    pub number: String,
    /// How the number looks: A is a letter, 9 a digit, * either. Empty takes 3 to 40 letters and digits.
    pub format: String,
    /// A picture or PDF is needed.
    pub file: bool,
    /// The day it ends is asked for.
    pub expires: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Why the organization asks, and what it does with it. People read it above their documents.
    pub intro: String,
    pub kinds: Vec<Kind>,
    /// How many documents one person may send in a day (1 to 50).
    pub per_day: u32,
    /// As read: saving fails when somebody else saved meanwhile.
    pub version: i64,
}

impl Default for Settings {
    fn default() -> Self {
        let kind = |key: &str, label: &str, on, number: &str, expires| Kind {
            key: key.into(),
            label: label.into(),
            on,
            number: number.into(),
            file: true,
            expires,
            ..Kind::default()
        };
        Self {
            intro: String::new(),
            kinds: vec![
                kind("passport", "Passport", true, "full", true),
                kind("national-id", "National ID card", true, "last", false),
                kind("driving-licence", "Driving licence", false, "full", true),
                kind("voter-id", "Voter ID", false, "full", false),
                kind("tax-number", "Tax number", true, "full", false),
                kind("address", "Proof of address", true, "none", false),
                kind("utility-bill", "Utility bill", false, "full", false),
                kind("bank", "Proof of bank account", false, "last", false),
            ],
            per_day: 10,
            version: 0,
        }
    }
}

impl Settings {
    pub fn kind(&self, key: &str) -> ApiResult<&Kind> {
        let found = self.kinds.iter().find(|k| k.on && k.key == key);
        found.ok_or_else(|| one("kind", "Choose a document that is asked for here."))
    }
}

/// A number as it is compared and kept: capitals, without spaces, dashes and slashes.
fn plain(number: &str) -> String {
    let keep = |c: &char| !c.is_whitespace() && !['-', '/', '.'].contains(c);
    number.trim().to_uppercase().chars().filter(keep).collect()
}

impl Kind {
    /// The number of this document without spaces, or what is wrong with it.
    pub fn clean(&self, number: &str) -> Result<String, String> {
        let number = plain(number);
        let format = plain(&self.format);
        let is = |c: char, f: char| match f {
            'A' => c.is_ascii_alphabetic(),
            '9' => c.is_ascii_digit(),
            '*' => c.is_ascii_alphanumeric(),
            other => c == other,
        };
        if format.is_empty() {
            let size = (3..=40).contains(&number.len());
            return if size && number.chars().all(|c| c.is_ascii_alphanumeric()) {
                Ok(number)
            } else {
                Err("Enter the number as it is printed: 3 to 40 letters and digits.".into())
            };
        }
        let fits = number.chars().count() == format.chars().count()
            && number.chars().zip(format.chars()).all(|(c, f)| is(c, f));
        if fits {
            return Ok(number);
        }
        let like = self.format.trim();
        Err(format!(
            "Enter the number like {like} (A is a letter, 9 a digit)."
        ))
    }
}

pub async fn of(records: &Records, org: &str) -> ApiResult<Settings> {
    let row = coll(records, SETTINGS)
        .find_one(doc! { "_id": org })
        .await?;
    row.and_then(|r| r.get("settings").cloned()).map_or_else(
        || Ok(Settings::default()),
        |b| from_bson(b).map_err(|e| ApiError::internal(&e)),
    )
}

pub async fn read(records: &Records, org: &str, who: &Caller) -> ApiResult<Value> {
    who.must_manage()?;
    Ok(json!(of(records, org).await?))
}

fn check(s: &Settings) -> FieldErrors {
    let mut wrong = FieldErrors::new();
    let long = |text: &str, max: usize| text.chars().count() > max;
    if long(&s.intro, 2000) {
        wrong.insert("intro".into(), "Use at most 2000 characters.".into());
    }
    if !(1..=50).contains(&s.per_day) {
        let m = "Enter a whole number from 1 to 50.";
        wrong.insert("perDay".into(), m.into());
    }
    if s.kinds.len() > KINDS_MAX {
        wrong.insert("kinds".into(), format!("Use at most {KINDS_MAX}."));
    }
    for (i, k) in s.kinds.iter().enumerate() {
        let mut say = |field: &str, m: &str| {
            wrong.insert(format!("kinds.{i}.{field}"), m.into());
        };
        if k.label.is_empty() || long(&k.label, 80) {
            say("label", "Use from 1 to 80 characters.");
        }
        if long(&k.hint, 300) {
            say("hint", "Use at most 300 characters.");
        }
        if !["none", "last", "full"].contains(&k.number.as_str()) {
            say("number", "Choose what is kept of the number.");
        }
        if long(&k.format, 40) {
            say("format", "Use at most 40 characters.");
        }
        if k.on && k.number == "none" && !k.file {
            say("file", "Ask for a number, a file or both.");
        }
    }
    wrong
}

pub async fn save(
    records: &Records,
    org: &str,
    who: &Caller,
    mut next: Settings,
) -> ApiResult<Value> {
    who.must_manage()?;
    next.intro = next.intro.trim().to_owned();
    for k in &mut next.kinds {
        for text in [&mut k.label, &mut k.hint, &mut k.format] {
            *text = text.trim().to_owned();
        }
        if k.number == "none" {
            k.format.clear();
        }
    }
    keyed(
        next.kinds
            .iter_mut()
            .map(|k| (&mut k.key, k.label.as_str())),
    );
    let wrong = check(&next);
    if !wrong.is_empty() {
        return Err(invalid(wrong));
    }
    let read = next.version;
    next.version += 1;
    let kept = to_bson(&next).map_err(|e| ApiError::internal(&e))?;
    let set = doc! { "settings": kept, "by": &who.email, "at": DateTime::now() };
    if !crate::onboarding::keep_settings(records, SETTINGS, org, read, set).await? {
        let now = of(records, org).await?;
        return Err(ApiError::conflict(json!({ "version": now.version })));
    }
    Ok(json!(next))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_has_to_look_like_the_document() {
        let tax = Kind {
            format: "AAAAA-9999-A".into(),
            ..Kind::default()
        };
        assert_eq!(tax.clean(" abcde 1234 f").unwrap(), "ABCDE1234F");
        let why = tax.clean("ABCDE12345").unwrap_err();
        assert!(why.contains("AAAAA-9999-A"), "{why}");
        let any = Kind::default();
        assert_eq!(any.clean("k-1234 567").unwrap(), "K1234567");
        for bad in ["", "12", "a b", "12*4", &"1".repeat(41)] {
            assert!(any.clean(bad).is_err(), "{bad}");
        }
        let fixed = Kind {
            format: "IN*9".into(),
            ..Kind::default()
        };
        assert!(fixed.clean("INx7").is_ok() && fixed.clean("DEx7").is_err());
    }
}
