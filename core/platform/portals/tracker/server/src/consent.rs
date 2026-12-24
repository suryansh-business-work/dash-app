//! Consent. Nothing is stored without the person's yes to the text that was in force at that moment. The text is the
//! organization's own words plus facts this file writes from the settings, so nobody can leave out what is recorded;
//! whatever changes a fact makes a new text, and a new text asks again.

use crate::breaks;
use crate::policies::{self, Policy};
use crate::settings::{self, Settings};
use crate::store::{CONSENTS, TEXTS, all, coll, int, key, now, opt_int, text};
use crate::sync::line;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::OUTBOX;
use portal_engine::links::token_hash;
use portal_engine::records::Records;
use portal_engine::tenancy;
use portal_engine::values::FieldErrors;
use serde_json::{Value, json};

/// How long the app may not know of a new text yet: a heartbeat and some slack.
const GRACE: i64 = 90_000;

/// The text people accept.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub version: String,
    pub title: String,
    /// The organization's words, then those of its policy: everything the app has to show.
    pub text: String,
    /// The organization's words alone, as they wrote them: rich text or plain.
    pub own: String,
    pub policy: Option<Policy>,
    /// `(key, sentence)`, in the order they are shown.
    pub facts: Vec<(&'static str, String)>,
}

impl Text {
    pub fn json(&self) -> Value {
        let facts: Vec<Value> = self
            .facts
            .iter()
            .map(|(key, text)| json!({ "key": key, "text": text }))
            .collect();
        json!({
            "version": self.version, "title": self.title, "text": self.text, "facts": facts,
            "own": self.own, "policy": self.policy.as_ref().map(Policy::json),
        })
    }
}

fn kept(days: i64) -> String {
    match days {
        0 => "are kept until somebody deletes them".into(),
        1 => "are deleted after 1 day".into(),
        n => format!("are deleted after {n} days"),
    }
}

fn screenshots(s: &Settings) -> String {
    let shots = &s.screenshots;
    if shots.per_interval == 0 {
        return "No screenshots are taken.".into();
    }
    let what = if shots.per_interval == 1 {
        "One screenshot is".into()
    } else {
        format!("{} screenshots are", shots.per_interval)
    };
    let when = if shots.random {
        " at random moments"
    } else {
        ""
    };
    let blur = if shots.blur {
        " They are blurred before they leave your computer."
    } else {
        ""
    };
    format!(
        "{what} taken of every screen{when} in each {} minutes you track, and you are told each time.{blur}",
        s.interval_minutes
    )
}

/// What is recorded, in plain sentences. An administrator cannot change or remove these.
pub fn facts(s: &Settings) -> Vec<(&'static str, String)> {
    let pick = |on: bool, yes: &str, no: &str| if on { yes.to_owned() } else { no.to_owned() };
    let mut out = vec![
        ("activity", "While you track, your active and idle time and the app in front are recorded. Nothing is recorded while you pause or stop.".to_owned()),
        ("counts", "Keys and clicks are counted. What you type is never recorded.".to_owned()),
        ("titles", pick(
            s.window_titles,
            "The titles of your windows are recorded. A title can hold the name of a document, a mail or a website.",
            "The titles of your windows are not recorded.",
        )),
        ("screenshots", screenshots(s)),
        ("webcam", pick(
            s.webcam.enabled && s.screenshots.per_interval > 0,
            "A small photo from your webcam is put into a corner of the screenshots.",
            "Your webcam is never used.",
        )),
        ("location", if s.location.enabled {
            format!("Where you are is recorded while you track, at most every {} minutes.", s.location.every_minutes)
        } else {
            "Where you are is not recorded.".into()
        }),
        ("who", "You and the people who manage your time can see this. You can see who looked at your screenshots.".to_owned()),
        ("keep", format!("Screenshots {}. The details of your activity {}.", kept(s.keep.screenshot_days), kept(s.keep.activity_days))),
    ];
    if s.asks_attendance() {
        let place = if s.location.enabled {
            ", and the place if you add it"
        } else {
            ""
        };
        out.push((
            "attendance",
            format!("You mark your attendance each day before you track. Your mark and your note are kept{place}."),
        ));
    }
    if s.breaks {
        out.push((
            "breaks",
            "When you say that you are at lunch, on a break, in a meeting or away, how long it took is kept. It does not count as work.".to_owned(),
        ));
    }
    if s.delete_screenshots.allowed && s.screenshots.per_interval > 0 {
        let m = s.delete_screenshots.within_minutes;
        out.push((
            "delete",
            format!("You can delete a screenshot for {m} minutes after it was taken."),
        ));
    }
    out.push((
        "withdraw",
        "You can take back your consent at any time. Tracking stops then.".to_owned(),
    ));
    out
}

/// The text these settings ask for.
pub fn write(org_name: &str, s: &Settings, policy: Option<Policy>) -> Text {
    let facts = facts(s);
    let mut text = policies::words(&s.consent_text);
    // The editor leaves an empty paragraph when everything was deleted.
    let own = if text.is_empty() {
        String::new()
    } else {
        s.consent_text.clone()
    };
    let mut wording = String::new();
    if let Some(p) = &policy {
        let after = if text.is_empty() { "" } else { "\n\n" };
        text = format!("{text}{after}{}\n\n{}", p.title, p.words());
        wording = format!("{}|{}\n", p.id, p.hash);
    }
    let all = format!(
        "{wording}{text}\n{}",
        facts
            .iter()
            .map(|(_, f)| f.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    );
    Text {
        version: format!("c_{}", &token_hash(&all)[..20]),
        title: format!("Before you track time with {org_name}"),
        text,
        own,
        policy,
        facts,
    }
}

/// The text in force now. A text that was not seen before begins now, the organization's first one always did.
pub async fn current(records: &Records, org: &str) -> ApiResult<Text> {
    let (s, _) = settings::read(records, org).await?;
    let policy = policies::one(records, org, &s.consent_policy).await?;
    let t = write(&tenancy::org_name(&records.db, org).await?, &s, policy);
    let last = coll(&records.db, TEXTS)
        .find_one(doc! { "org": org })
        .sort(doc! { "from": -1 })
        .await?;
    if last
        .as_ref()
        .is_none_or(|l| text(l, "version") != t.version)
    {
        let from = if last.is_some() { now() } else { 0 };
        let begin = doc! { "org": org, "version": &t.version, "from": from };
        let id = format!("{org}|{from}|{}", t.version);
        coll(&records.db, TEXTS)
            .update_one(doc! { "_id": id }, doc! { "$set": begin })
            .upsert(true)
            .await?;
    }
    Ok(t)
}

/// One person's consents, and the texts they were asked about.
pub struct Consents {
    /// `(from, version)`, oldest first.
    texts: Vec<(i64, String)>,
    given: Vec<Document>,
}

impl Consents {
    pub async fn load(records: &Records, org: &str, email: &str) -> ApiResult<Self> {
        let db = &records.db;
        let texts = all(db, TEXTS, doc! { "org": org }, doc! { "from": 1 }, 1000).await?;
        Ok(Self {
            texts: texts
                .iter()
                .map(|t| (int(t, "from"), text(t, "version")))
                .collect(),
            given: all(
                db,
                CONSENTS,
                doc! { "org": org, "email": email },
                doc! { "acceptedAt": 1 },
                1000,
            )
            .await?,
        })
    }

    /// Their yes to `version`, if that still stands.
    fn standing(&self, version: &str) -> Option<&Document> {
        let stands =
            |d: &&Document| text(d, "version") == version && opt_int(d, "withdrawnAt").is_none();
        self.given.iter().rev().find(stands)
    }

    /// When they accepted `version`, if that still stands.
    pub fn accepted(&self, version: &str) -> Option<i64> {
        self.standing(version).map(|d| int(d, "acceptedAt"))
    }

    /// The name they typed with it; empty when they were not asked.
    pub fn signed(&self, version: &str) -> String {
        self.standing(version)
            .map(|d| text(d, "name"))
            .unwrap_or_default()
    }

    /// Had they accepted the text in force at `at`?
    pub fn covers(&self, at: i64) -> bool {
        let in_force = |at: i64| {
            self.texts
                .iter()
                .rev()
                .find(|(from, _)| *from <= at)
                .map(|(_, v)| v.as_str())
        };
        let yes = |version: &str| {
            self.given.iter().any(|d| {
                text(d, "version") == version
                    && int(d, "acceptedAt") <= at + GRACE
                    && opt_int(d, "withdrawnAt").is_none_or(|w| w > at)
            })
        };
        in_force(at).is_some_and(yes) || in_force(at - GRACE).is_some_and(yes)
    }

    /// Every yes of this person, newest first, for their own page.
    pub fn history(&self) -> Vec<Value> {
        let row = |d: &Document| json!({ "version": text(d, "version"), "acceptedAt": int(d, "acceptedAt"), "withdrawnAt": opt_int(d, "withdrawnAt"), "device": text(d, "device"), "name": text(d, "name") });
        self.given.iter().rev().map(row).collect()
    }
}

/// The name typed with a yes, or what is wrong with it.
pub fn name(s: &Settings, typed: &str) -> ApiResult<String> {
    let name = line(typed, 120);
    if s.asks_name() && name.chars().count() < 2 {
        let mut wrong = FieldErrors::new();
        wrong.insert("name".into(), "Type your full name.".into());
        return Err(ApiError::invalid(wrong));
    }
    Ok(name)
}

/// Their yes to the text in force; when it was given.
pub async fn accept(
    records: &Records,
    org: &str,
    email: &str,
    t: &Text,
    device: &str,
    name: &str,
) -> ApiResult<i64> {
    let consents = Consents::load(records, org, email).await?;
    if let Some(at) = consents.accepted(&t.version) {
        return Ok(at);
    }
    let at = now();
    let facts: Vec<&str> = t.facts.iter().map(|(_, f)| f.as_str()).collect();
    let mut row = doc! {
        "_id": key(org, email, &format!("{at}")), "org": org, "email": email, "version": &t.version,
        "text": &t.text, "facts": facts, "device": device, "name": name, "acceptedAt": at,
    };
    let Some(p) = &t.policy else {
        crate::store::insert_once(&records.db, CONSENTS, row).await?;
        return Ok(at);
    };
    row.extend(doc! { "policy": &p.id, "policyHash": &p.hash });
    let ev = p.accepted(org, email, name, at);
    // Both or neither: Legal has to hear of every yes that is kept here.
    let mut tx = records.client.start_session().await?;
    tx.start_transaction().await?;
    let given = coll(&records.db, CONSENTS);
    given.insert_one(row).session(&mut tx).await?;
    let outbox = coll(&records.db, OUTBOX);
    outbox.insert_one(ev.outbox_doc()).session(&mut tx).await?;
    tx.commit_transaction().await?;
    records.outbox_ready.notify_one();
    Ok(at)
}

/// Takes back every consent that stands.
pub async fn withdraw(records: &Records, org: &str, email: &str) -> ApiResult<()> {
    let standing = doc! { "org": org, "email": email, "withdrawnAt": { "$exists": false } };
    coll(&records.db, CONSENTS)
        .update_many(standing, doc! { "$set": { "withdrawnAt": now() } })
        .await?;
    breaks::end(records, doc! { "org": org, "email": email }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(s: &Settings, key: &str) -> String {
        facts(s)
            .into_iter()
            .find(|(k, _)| *k == key)
            .map(|(_, t)| t)
            .unwrap_or_default()
    }

    #[test]
    fn the_facts_say_what_the_settings_do() {
        let mut s = Settings::default();
        assert!(fact(&s, "counts").contains("never recorded"));
        assert!(
            fact(&s, "screenshots").starts_with(
                "One screenshot is taken of every screen at random moments in each 10"
            )
        );
        assert_eq!(fact(&s, "webcam"), "Your webcam is never used.");
        assert!(
            fact(&s, "keep").contains("after 90 days") && fact(&s, "delete").contains("60 minutes")
        );
        s.webcam.enabled = true;
        s.location.enabled = true;
        s.window_titles = false;
        s.screenshots.per_interval = 3;
        s.screenshots.blur = true;
        s.keep.screenshot_days = 1;
        s.keep.activity_days = 0;
        assert!(
            fact(&s, "webcam").contains("small photo")
                && fact(&s, "location").contains("15 minutes")
        );
        assert!(
            fact(&s, "titles").contains("not recorded")
                && fact(&s, "screenshots").contains("blurred")
        );
        assert!(
            fact(&s, "keep").contains("after 1 day.")
                && fact(&s, "keep").contains("until somebody")
        );
        s.screenshots.per_interval = 0;
        assert_eq!(fact(&s, "screenshots"), "No screenshots are taken.");
        assert!(fact(&s, "delete").is_empty() && fact(&s, "webcam").contains("never"));
    }

    #[test]
    fn a_changed_fact_or_word_is_a_new_text() {
        let s = Settings::default();
        let first = write("Acme", &s, None);
        assert_eq!(first, write("Acme", &s, None));
        let own = Settings {
            consent_text: "For billing.".into(),
            ..s.clone()
        };
        assert_ne!(write("Acme", &own, None).version, first.version);
        let more = Settings {
            interval_minutes: 5,
            ..s.clone()
        };
        assert_ne!(write("Acme", &more, None).version, first.version);
        let same = Settings {
            sync_minutes: 9,
            ..s
        };
        assert_eq!(
            write("Acme", &same, None).version,
            first.version,
            "no fact says when the app sends"
        );
        let policy = |hash: &str| Policy {
            id: "p".into(),
            title: "Monitoring".into(),
            revision: "1".into(),
            content: "Read this.".into(),
            hash: hash.into(),
        };
        let chosen = write("Acme", &own, Some(policy("a")));
        assert_eq!(
            (chosen.text.as_str(), chosen.own.as_str()),
            ("For billing.\n\nMonitoring\n\nRead this.", "For billing.")
        );
        let newer = write("Acme", &own, Some(policy("b")));
        assert_ne!(chosen.version, newer.version);
    }

    #[test]
    fn covers_only_the_time_of_the_accepted_text() {
        let given = |v: &str, at: i64| doc! { "version": v, "acceptedAt": at };
        let mut c = Consents {
            texts: vec![(0, "a".into()), (10_000_000, "b".into())],
            given: vec![given("a", 1_000_000)],
        };
        assert!(!c.covers(500_000), "before the yes");
        assert!(c.covers(1_000_000) && c.covers(9_999_999));
        assert!(
            c.covers(10_060_000),
            "the app hears of a new text with its next heartbeat"
        );
        assert!(!c.covers(10_200_000), "a new text asks again");
        c.given.push(given("b", 11_000_000));
        assert!(c.covers(12_000_000) && !c.covers(10_500_000));
        c.given[1].insert("withdrawnAt", 13_000_000_i64);
        assert!(c.covers(12_000_000) && !c.covers(13_000_001));
        assert_eq!((c.accepted("b"), c.accepted("a")), (None, Some(1_000_000)));
        assert_eq!(c.history().len(), 2);
    }
}
