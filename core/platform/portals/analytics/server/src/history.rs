//! The tracking settings and rules as one plan, and every plan there was: what changed, who changed it and why, with
//! the way back to any of them, a file to carry a plan to another organization, and a reset. Every change goes
//! through [`commit`], so nothing is missing from the history.

use crate::audit;
use crate::health::Left;
use crate::ingest::StoredEvent;
use crate::rules::{self, Rule, Scope, Subject};
use crate::settings::{SETTINGS, Settings, in_sample};
use crate::store::{self, int, s};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Value, json};

pub const VERSIONS: &str = "_tracking_versions";
/// The newest versions kept, and shown.
const KEPT: i64 = 200;
const MIN_REASON: usize = 3;
const MAX_REASON: usize = 300;
/// What a settings file says it is.
const FILE_KIND: &str = "tracking-settings";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    pub settings: Settings,
    pub rules: Vec<Rule>,
    /// 0 before anything was ever saved.
    pub version: i64,
}

impl Plan {
    /// Why an event is not stored: a setting or a rule leaves it out, or its visitor is not in the sample. None
    /// stores it.
    pub fn leaves(&self, org: &str, ev: &StoredEvent, now: i64) -> Option<Left> {
        let v = rules::decide(&self.settings, &self.rules, &Subject::of(ev), now);
        if !v.tracked {
            return Some(Left::Excluded);
        }
        (!in_sample(org, &ev.device_id, v.percent)).then_some(Left::Sampled)
    }
}

fn read<T: serde::de::DeserializeOwned + Default>(d: &Document, key: &str) -> T {
    d.get(key)
        .and_then(|v| mongodb::bson::from_bson(v.clone()).ok())
        .unwrap_or_default()
}

fn bson_of<T: serde::Serialize>(v: &T) -> ApiResult<Bson> {
    mongodb::bson::to_bson(v).map_err(|e| ApiError::internal(&e))
}

pub async fn load(db: &Database, org: &str) -> Result<Plan, mongodb::error::Error> {
    let d = store::coll(db, SETTINGS)
        .find_one(doc! { "_id": org })
        .await?
        .unwrap_or_default();
    Ok(Plan {
        settings: read(&d, "values"),
        rules: read(&d, "rules"),
        version: int(&d, "version"),
    })
}

fn said(v: &Value) -> String {
    match v {
        Value::Null => "not set".into(),
        Value::Bool(b) => if *b { "on" } else { "off" }.into(),
        Value::String(t) => t.clone(),
        Value::Array(list) if list.is_empty() => "none".into(),
        Value::Array(list) => list
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        other => other.to_string(),
    }
}

const LABELS: [(&str, &str); 11] = [
    ("collecting", "Tracking"),
    ("samplePercent", "Visitors tracked (%)"),
    ("excludedEvents", "Events left out"),
    ("excludedPaths", "Pages left out"),
    ("goalEvents", "Goal events"),
    ("utcOffsetMinutes", "Time zone (minutes from UTC)"),
    ("retentionDays", "Days events are kept"),
    ("visitRetentionDays", "Days visits are kept"),
    ("membersSeePeople", "Members see single people"),
    ("reasonToOpenPeople", "Reason asked before a person opens"),
    ("keepNames", "Names, emails and phones kept"),
];

/// What is different, in words: "Days events are kept: 365 to 90".
pub fn changes(before: &Plan, after: &Plan) -> Vec<String> {
    let of = |p: &Plan| serde_json::to_value(&p.settings).unwrap_or_default();
    let (old, new) = (of(before), of(after));
    let mut out: Vec<String> = LABELS
        .iter()
        .filter(|(key, _)| old[key] != new[key])
        .map(|(key, label)| format!("{label}: {} to {}", said(&old[key]), said(&new[key])))
        .collect();
    for r in &after.rules {
        match before.rules.iter().find(|b| b.id == r.id) {
            None => out.push(format!("New rule. {}", r.line())),
            Some(b) if b != r => out.push(match (b.enabled, r.enabled) {
                (true, false) => format!("Rule switched off. {}", r.line()),
                (false, true) => format!("Rule switched on. {}", r.line()),
                _ => format!("Rule changed. {}", r.line()),
            }),
            Some(_) => {}
        }
    }
    let gone = |b: &&Rule| !after.rules.iter().any(|r| r.id == b.id);
    out.extend(
        before
            .rules
            .iter()
            .filter(gone)
            .map(|b| format!("Rule deleted. {}", b.line())),
    );
    out
}

fn version_doc(org: &str, p: &Plan, what: &What<'_>, changed: &[String]) -> ApiResult<Document> {
    Ok(doc! {
        "orgId": org, "version": p.version, "at": DateTime::now(), "by": what.by,
        "action": what.action, "reason": what.reason, "changes": changed,
        "settings": bson_of(&p.settings)?, "rules": bson_of(&p.rules)?,
    })
}

/// Who changes the plan, how, and why.
pub struct What<'a> {
    pub by: &'a str,
    /// settings, rules, restored, imported or reset.
    pub action: &'a str,
    pub reason: &'a str,
}

fn changed_meanwhile() -> ApiError {
    ApiError::new(
        axum::http::StatusCode::CONFLICT,
        "Somebody else changed the tracking settings just now. Reload the page and try again.",
    )
}

/// Saves `next`, made from `before`, and writes it into the history. Nothing happens when nothing changed; two
/// changes at once do not overwrite each other.
pub async fn commit(
    records: &Records,
    org: &str,
    before: &Plan,
    mut next: Plan,
    what: &What<'_>,
) -> ApiResult<Plan> {
    let changed = changes(before, &next);
    next.version = before.version;
    if changed.is_empty() {
        return Ok(next);
    }
    let db = &records.db;
    let history = store::coll(db, VERSIONS);
    if before.version == 0 {
        // What held before there was a history is its first version, to go back to.
        let mut first = before.clone();
        first.version = 1;
        let start = What {
            by: "",
            action: "started",
            reason: "",
        };
        let d = version_doc(org, &first, &start, &[])?;
        history
            .update_one(
                doc! { "orgId": org, "version": 1 },
                doc! { "$setOnInsert": d },
            )
            .upsert(true)
            .await?;
    }
    next.version = before.version.max(1) + 1;
    let same = if before.version == 0 {
        doc! { "_id": org, "version": Bson::Null }
    } else {
        doc! { "_id": org, "version": before.version }
    };
    let values = doc! {
        "values": bson_of(&next.settings)?, "rules": bson_of(&next.rules)?, "version": next.version,
        "updatedBy": what.by, "updatedAt": DateTime::now(),
    };
    // Another version in place makes the upsert a second document of the same id, which is refused.
    store::coll(db, SETTINGS)
        .update_one(same, doc! { "$set": values })
        .upsert(true)
        .await
        .map_err(|e| {
            if store::is_duplicate(&e) {
                changed_meanwhile()
            } else {
                e.into()
            }
        })?;
    history
        .insert_one(version_doc(org, &next, what, &changed)?)
        .await?;
    history
        .delete_many(doc! { "orgId": org, "version": { "$lte": next.version - KEPT } })
        .await?;
    let mut told = serde_json::to_value(&next.settings).unwrap_or_default();
    for (key, value) in [
        ("version", json!(next.version)),
        ("action", json!(what.action)),
        ("reason", json!(what.reason)),
        ("changes", json!(changed)),
    ] {
        told[key] = value;
    }
    let about = ("tracking", "Tracking settings");
    audit::publish(
        records,
        org,
        what.by,
        "tracking-settings.updated",
        about,
        told,
    )
    .await;
    Ok(next)
}

/// Why something hard to undo is done.
pub fn reason_of(typed: &str) -> ApiResult<&str> {
    let reason = typed.trim();
    if (MIN_REASON..=MAX_REASON).contains(&reason.chars().count()) {
        return Ok(reason);
    }
    let mut e = FieldErrors::new();
    e.insert(
        "reason".into(),
        format!("Say why, in {MIN_REASON} to {MAX_REASON} characters."),
    );
    Err(ApiError::invalid(e))
}

/// The newest versions, newest first. `current` is the one that holds.
pub async fn versions(db: &Database, org: &str) -> ApiResult<Value> {
    let rows: Vec<Document> = store::coll(db, VERSIONS)
        .find(doc! { "orgId": org })
        .sort(doc! { "version": -1 })
        .limit(KEPT)
        .await?
        .try_collect()
        .await?;
    let list: Vec<Value> = rows
        .iter()
        .map(|d| {
            let rules: Vec<Rule> = read(d, "rules");
            json!({
                "version": int(d, "version"), "at": crate::period::iso(store::ms(d, "at")),
                "by": s(d, "by"), "action": s(d, "action"), "reason": s(d, "reason"),
                "changes": read::<Vec<String>>(d, "changes"),
                "settings": read::<Settings>(d, "settings"),
                "rules": rules.iter().map(Rule::line).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({ "current": load(db, org).await?.version, "versions": list }))
}

/// Puts an earlier version back, as a new one.
pub async fn restore(
    records: &Records,
    org: &str,
    by: &str,
    version: i64,
    reason: &str,
) -> ApiResult<Plan> {
    let reason = reason_of(reason)?;
    let db = &records.db;
    let d = store::coll(db, VERSIONS)
        .find_one(doc! { "orgId": org, "version": version })
        .await?
        .ok_or_else(|| ApiError::not_found("This version is no longer kept."))?;
    let before = load(db, org).await?;
    let next = Plan {
        settings: read(&d, "settings"),
        rules: read(&d, "rules"),
        version: 0,
    };
    let action = format!("restored {version}");
    let what = What {
        by,
        action: &action,
        reason,
    };
    commit(records, org, &before, next, &what).await
}

/// Back to how an organization starts: everything tracked and kept, and no rules.
pub async fn reset(records: &Records, org: &str, by: &str, reason: &str) -> ApiResult<Plan> {
    let reason = reason_of(reason)?;
    let before = load(&records.db, org).await?;
    let what = What {
        by,
        action: "reset",
        reason,
    };
    commit(records, org, &before, Plan::default(), &what).await
}

/// A rule without the name of who wrote it.
fn bare(r: &Rule) -> Rule {
    Rule {
        updated_by: String::new(),
        updated_at: String::new(),
        ..r.clone()
    }
}

/// The plan as a file. Rules about single people stay here: their ids mean nothing, and say too much, elsewhere.
pub async fn export(db: &Database, org: &str) -> ApiResult<Value> {
    let p = load(db, org).await?;
    let rules: Vec<Rule> = p
        .rules
        .iter()
        .filter(|r| r.scope != Scope::Person)
        .map(bare)
        .collect();
    Ok(json!({
        "kind": FILE_KIND, "settings": p.settings, "rules": rules,
        "peopleLeftOut": p.rules.len() - rules.len(),
    }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlanFile {
    kind: String,
    settings: Settings,
    rules: Vec<Rule>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ImportBody {
    pub file: Value,
    pub reason: String,
    /// Only say what would change.
    pub preview: bool,
}

fn bad_file(why: &str) -> ApiError {
    let mut e = FieldErrors::new();
    e.insert("file".into(), why.into());
    ApiError::invalid(e)
}

/// What a file would make of the plan. The rules about single people that are here stay.
fn of_file(file: Value, before: &Plan, by: &str, now: i64) -> ApiResult<Plan> {
    let read: PlanFile = serde_json::from_value(file)
        .map_err(|_| bad_file("This is not a file of tracking settings."))?;
    if read.kind != FILE_KIND {
        return Err(bad_file("This is not a file of tracking settings."));
    }
    let settings = read.settings.checked().map_err(|e| {
        let first = e.into_values().next().unwrap_or_default();
        bad_file(&format!("The settings in this file do not fit: {first}"))
    })?;
    let mut kept: Vec<Rule> = before
        .rules
        .iter()
        .filter(|r| r.scope == Scope::Person)
        .cloned()
        .collect();
    for mut r in read.rules {
        // One that ended while the file lay around, and one about a person, are not brought in.
        if r.scope == Scope::Person || r.state(now) == rules::State::Ended {
            continue;
        }
        let line = r.line();
        // The rule this file was made of, unchanged, stays as it is.
        if let Some(same) = before.rules.iter().find(|b| bare(b) == bare(&r)) {
            kept.push(same.clone());
            continue;
        }
        r.id = String::new();
        rules::put(&mut kept, r, by, now)
            .map_err(|_| bad_file(&format!("A rule in this file does not fit: {line}.")))?;
    }
    Ok(Plan {
        settings,
        rules: kept,
        version: 0,
    })
}

pub async fn import(records: &Records, org: &str, by: &str, b: ImportBody) -> ApiResult<Value> {
    let before = load(&records.db, org).await?;
    let next = of_file(b.file, &before, by, store::now())?;
    let changed = changes(&before, &next);
    // Keeping events or visits for less long deletes the older ones: the page warns before that.
    let shorter = before.settings.shorter_in(&next.settings);
    if b.preview {
        return Ok(json!({ "changes": changed, "deletesOlder": shorter }));
    }
    let what = What {
        by,
        action: "imported",
        reason: reason_of(&b.reason)?,
    };
    let saved = commit(records, org, &before, next, &what).await?;
    Ok(json!({ "changes": changed, "version": saved.version }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Action;

    const NOW: i64 = 1_797_076_800_000;

    fn rule(id: &str, scope: Scope, about: &str) -> Rule {
        Rule {
            id: id.into(),
            scope,
            about: about.into(),
            action: Action::LeaveOut,
            enabled: true,
            reason: "noise".into(),
            ..Rule::default()
        }
    }

    #[test]
    fn says_in_words_what_changed() {
        let a = Plan {
            rules: vec![
                rule("1", Scope::Event, "scroll"),
                rule("2", Scope::Event, "hover"),
                rule("3", Scope::Event, "zoom"),
            ],
            ..Plan::default()
        };
        let mut b = a.clone();
        assert!(changes(&a, &b).is_empty());
        b.settings.collecting = false;
        b.settings.retention_days = Some(90);
        b.settings.excluded_paths = vec!["/admin".into(), "/test".into()];
        b.settings.goal_events = vec![];
        b.rules[0].enabled = false;
        b.rules[1].platform = "web".into();
        b.rules.remove(2);
        b.rules.push(rule("4", Scope::Everyone, ""));
        assert_eq!(
            changes(&a, &b),
            [
                "Tracking: on to off",
                "Pages left out: none to /admin, /test",
                "Goal events: sign_up, purchase to none",
                "Days events are kept: not set to 90",
                "Rule switched off. Event scroll: left out",
                "Rule changed. Event hover on web: left out",
                "New rule. Everyone: left out",
                "Rule deleted. Event zoom: left out",
            ]
        );
        assert!(changes(&b, &a).contains(&"Rule switched on. Event scroll: left out".to_owned()));
    }

    #[test]
    fn a_file_brings_settings_and_rules_but_nobody_s_name() {
        let here = Plan {
            rules: vec![
                rule("p", Scope::Person, "u-1"),
                rule("e", Scope::Event, "scroll"),
            ],
            ..Plan::default()
        };
        let mut ended = rule("x", Scope::Event, "zoom");
        ended.ends_at = Some(crate::period::iso(NOW - 1));
        let file = json!({
            "kind": FILE_KIND, "settings": { "samplePercent": 50 },
            "rules": [here.rules[1], ended, rule("q", Scope::Person, "u-9"), rule("n", Scope::Page, "/admin")],
        });
        let p = of_file(file, &here, "olga@acme.com", NOW).unwrap();
        assert_eq!(p.settings.sample_percent, 50);
        let about: Vec<&str> = p.rules.iter().map(|r| r.about.as_str()).collect();
        assert_eq!(about, ["u-1", "scroll", "/admin"]);
        assert_eq!((p.rules[1].id.as_str(), p.rules[2].id.len()), ("e", 32));
        for bad in [
            json!("hello"),
            json!({ "kind": "recipe" }),
            json!({ "kind": FILE_KIND, "settings": { "samplePercent": 0 } }),
            json!({ "kind": FILE_KIND, "rules": [{ "scope": "page", "match": "admin" }] }),
            json!({ "kind": FILE_KIND, "rules": [{ "scope": "planet" }] }),
        ] {
            assert!(of_file(bad.clone(), &here, "", NOW).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_reason_is_asked_for() {
        assert_eq!(reason_of("  went wrong ").unwrap(), "went wrong");
        assert!(reason_of("x").is_err());
    }
}
