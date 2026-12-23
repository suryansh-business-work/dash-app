//! The plan every mailbox of the pool follows: how many mails a day, how fast that grows, the sending window and the
//! rest. One per organization, made with its defaults when it is first read. The time zone is checked by the
//! database, which knows them all (`$dateToParts`), so no table of zones is kept here.

use super::chance;
use super::plan::{Clock, FAILURE_RATE_MAX, PER_DAY_MAX, RAMP_MAX, RATE_MAX, Rules, minutes_of};
use crate::routes;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars;
use portal_engine::records::{Actor, Records};
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// One document per organization: `_id` is the organization.
pub const PLAN: &str = "_warmup_plan";
/// The module of the pool, whose `languages` field holds the list of languages.
pub const MODULE: &str = "warmup-mailboxes";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub start_per_day: i64,
    pub ramp_per_day: i64,
    pub max_per_day: i64,
    pub reply_rate: i64,
    pub weekdays_only: bool,
    pub window_start: String,
    pub window_end: String,
    pub timezone: String,
    /// The label the receiving Gmail mailbox files the pool's mail under.
    pub label: String,
    /// Codes of the warm-up languages.
    pub languages: Vec<String>,
    pub pause_failure_rate: i64,
    /// What the pool searches its mailboxes for; new mail gets a new one when it is renewed.
    pub tag: String,
    pub updated_at: String,
}

/// The whole plan, as a person or an MCP tool saves it.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct PlanInput {
    /// Mails a mailbox sends on its first day (1 to 100).
    pub start_per_day: i64,
    /// How many more it sends each day (0 to 10).
    pub ramp_per_day: i64,
    /// The most mails a mailbox sends a day (from the start number to 100).
    pub max_per_day: i64,
    /// How many percent of the mails received are answered (0 to 100).
    pub reply_rate: i64,
    /// Send nothing on Saturday and Sunday.
    pub weekdays_only: bool,
    /// The first minute of the sending window, like 09:00.
    pub window_start: String,
    /// The end of the sending window, like 19:00. It must be after the start.
    pub window_end: String,
    /// The time zone of the window, like Europe/London or Asia/Kolkata.
    pub timezone: String,
    /// The Gmail label received mail is filed under (2 to 40 characters).
    pub label: String,
    /// Codes of the languages mails are written in; at least one, from the warm-up languages list.
    pub languages: Vec<String>,
    /// A mailbox is paused when more than this many percent of its sends fail (1 to 50).
    pub pause_failure_rate: i64,
}

impl Plan {
    pub fn rules(&self) -> Rules {
        Rules {
            start_per_day: self.start_per_day,
            ramp_per_day: self.ramp_per_day,
            max_per_day: self.max_per_day,
            weekdays_only: self.weekdays_only,
            window_start: self.window_start.clone(),
            window_end: self.window_end.clone(),
        }
    }

    pub fn json(&self) -> Value {
        json!(self)
    }

    fn from_doc(d: &Document) -> Plan {
        let n = |k: &str, or: i64| number(d.get(k)).unwrap_or(or);
        let s = |k: &str, or: &str| d.get_str(k).unwrap_or(or).to_owned();
        Plan {
            start_per_day: n("startPerDay", 2),
            ramp_per_day: n("rampPerDay", 1),
            max_per_day: n("maxPerDay", 40),
            reply_rate: n("replyRate", 30),
            weekdays_only: d.get_bool("weekdaysOnly").unwrap_or(false),
            window_start: s("windowStart", "09:00"),
            window_end: s("windowEnd", "19:00"),
            timezone: s("timezone", "UTC"),
            label: s("label", "Warm-up"),
            languages: d
                .get_array("languages")
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            pause_failure_rate: n("pauseFailureRate", 3),
            tag: s("tag", ""),
            updated_at: match d.get("updatedAt") {
                Some(Bson::DateTime(t)) => crate::rules::iso(t.timestamp_millis()),
                _ => String::new(),
            },
        }
    }
}

/// A whole number of a document, however the database stored it.
pub fn number(b: Option<&Bson>) -> Option<i64> {
    match b? {
        Bson::Int32(n) => Some(i64::from(*n)),
        Bson::Int64(n) => Some(*n),
        #[allow(clippy::cast_possible_truncation)]
        Bson::Double(d) => Some(*d as i64),
        _ => None,
    }
}

/// The time zone Admin's app settings give the organization, UTC while there is none.
async fn org_zone(records: &Records, org: &str) -> String {
    let found = records
        .db
        .collection::<Document>(portal_engine::i18n::FORMATS)
        .find_one(doc! { "_id": org })
        .await;
    found
        .ok()
        .flatten()
        .and_then(|d| d.get_str("timeZone").ok().map(str::to_owned))
        .filter(|z| !z.trim().is_empty())
        .unwrap_or_else(|| "UTC".to_owned())
}

/// The organization's plan; its defaults are saved the first time, with a tag of its own.
pub async fn get(records: &Records, org: &str) -> ApiResult<Plan> {
    let zone = org_zone(records, org).await;
    let defaults = doc! {
        "orgId": org, "startPerDay": 2_i64, "rampPerDay": 1_i64, "maxPerDay": 40_i64, "replyRate": 30_i64,
        "weekdaysOnly": false, "windowStart": "09:00", "windowEnd": "19:00", "timezone": zone, "label": "Warm-up",
        "languages": ["english"], "pauseFailureRate": 3_i64, "tag": chance::tag(), "updatedAt": DateTime::now(),
    };
    let found = records
        .db
        .collection::<Document>(PLAN)
        .find_one_and_update(doc! { "_id": org }, doc! { "$setOnInsert": defaults })
        .upsert(true)
        .return_document(ReturnDocument::After)
        .await?;
    Ok(Plan::from_doc(&found.unwrap_or_default()))
}

/// The weekday and minute it is in `zone` at `at_ms`, and when that day began. The database works the zone out; one it
/// does not know is an error.
pub async fn clock(
    records: &Records,
    org: &str,
    zone: &str,
    at_ms: i64,
) -> ApiResult<(Clock, i64)> {
    get(records, org).await?;
    let parts = doc! { "$dateToParts": { "date": DateTime::from_millis(at_ms), "timezone": zone, "iso8601": true } };
    let pipeline = vec![
        doc! { "$match": { "_id": org } },
        doc! { "$project": { "_id": 0, "p": parts } },
    ];
    let mut rows = records
        .db
        .collection::<Document>(PLAN)
        .aggregate(pipeline)
        .await
        .map_err(|_| unknown_zone())?;
    if !rows.advance().await.map_err(|_| unknown_zone())? {
        return Err(unknown_zone());
    }
    let row: Document = rows.deserialize_current().map_err(|_| unknown_zone())?;
    let p = row.get_document("p").map_err(|_| unknown_zone())?;
    let part = |k: &str| number(p.get(k)).unwrap_or(0);
    let minutes = part("hour") * 60 + part("minute");
    let into_day = minutes * 60_000 + part("second") * 1000 + part("millisecond");
    let weekday = u32::try_from(part("isoDayOfWeek") % 7).unwrap_or(0);
    Ok((Clock { weekday, minutes }, at_ms - into_day))
}

fn unknown_zone() -> ApiError {
    routes::invalid(&[("timezone", "Pick a time zone from the list.".to_owned())])
}

/// Every rule of a plan, checked; the errors by field.
pub fn check(input: &PlanInput, languages: &[String]) -> FieldErrors {
    let mut errors = FieldErrors::new();
    let mut wrong = |key: &str, why: String| {
        errors.entry(key.to_owned()).or_insert(why);
    };
    if !(1..=PER_DAY_MAX).contains(&input.start_per_day) {
        wrong(
            "startPerDay",
            format!("Start with 1 to {PER_DAY_MAX} emails a day."),
        );
    }
    if !(0..=RAMP_MAX).contains(&input.ramp_per_day) {
        wrong("rampPerDay", format!("Add 0 to {RAMP_MAX} emails a day."));
    }
    if !(input.start_per_day..=PER_DAY_MAX).contains(&input.max_per_day) {
        wrong(
            "maxPerDay",
            format!("The daily most must be between the starting number and {PER_DAY_MAX}."),
        );
    }
    if !(0..=RATE_MAX).contains(&input.reply_rate) {
        wrong(
            "replyRate",
            "The reply rate is a percentage, 0 to 100.".into(),
        );
    }
    if !(1..=FAILURE_RATE_MAX).contains(&input.pause_failure_rate) {
        wrong(
            "pauseFailureRate",
            format!("Pause between 1% and {FAILURE_RATE_MAX}% failed sends."),
        );
    }
    let start = minutes_of(&input.window_start);
    let end = minutes_of(&input.window_end);
    if start.is_none() {
        wrong("windowStart", "Use a time like 09:00.".into());
    }
    if end.is_none() {
        wrong("windowEnd", "Use a time like 19:00.".into());
    }
    if let (Some(s), Some(e)) = (start, end)
        && e <= s
    {
        wrong("windowEnd", "The window must end after it starts.".into());
    }
    if !(2..=40).contains(&input.label.trim().chars().count()) {
        wrong("label", "The Gmail label needs 2 to 40 characters.".into());
    }
    if input.languages.is_empty()
        || input
            .languages
            .iter()
            .any(|l| !languages.iter().any(|known| known == l))
    {
        wrong(
            "languages",
            "Pick at least one language from the list.".into(),
        );
    }
    errors
}

/// Saves the plan. The window's time zone must be one the database knows.
pub async fn save(
    records: &Records,
    org: &str,
    input: &PlanInput,
    actor: &Actor,
) -> ApiResult<Plan> {
    let languages: Vec<String> = records
        .choices(org, MODULE, "languages")
        .into_iter()
        .map(|(value, _)| value)
        .collect();
    let mut errors = check(input, &languages);
    let zone = input.timezone.trim();
    if zone.is_empty() || clock(records, org, zone, 0).await.is_err() {
        errors.insert("timezone".into(), "Pick a time zone from the list.".into());
    }
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    let mut languages = input.languages.clone();
    languages.dedup();
    let set = doc! {
        "startPerDay": input.start_per_day, "rampPerDay": input.ramp_per_day, "maxPerDay": input.max_per_day,
        "replyRate": input.reply_rate, "weekdaysOnly": input.weekdays_only, "windowStart": &input.window_start,
        "windowEnd": &input.window_end, "timezone": zone, "label": input.label.trim(), "languages": languages,
        "pauseFailureRate": input.pause_failure_rate, "updatedAt": DateTime::now(), "updatedBy": &actor.email,
    };
    get(records, org).await?;
    records
        .db
        .collection::<Document>(PLAN)
        .update_one(doc! { "_id": org }, doc! { "$set": set })
        .await?;
    get(records, org).await
}

/// A new tag for new mail. Mail already sent keeps its own tag and is still looked for.
pub async fn renew_tag(records: &Records, org: &str, actor: &Actor) -> ApiResult<Plan> {
    get(records, org).await?;
    let set =
        doc! { "tag": chance::tag(), "updatedAt": DateTime::now(), "updatedBy": &actor.email };
    records
        .db
        .collection::<Document>(PLAN)
        .update_one(doc! { "_id": org }, doc! { "$set": set })
        .await?;
    get(records, org).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> PlanInput {
        PlanInput {
            start_per_day: 2,
            ramp_per_day: 1,
            max_per_day: 40,
            reply_rate: 30,
            weekdays_only: false,
            window_start: "09:00".into(),
            window_end: "19:00".into(),
            timezone: "UTC".into(),
            label: "Warm-up".into(),
            languages: vec!["english".into()],
            pause_failure_rate: 3,
        }
    }

    fn known() -> Vec<String> {
        vec!["english".into(), "hindi".into()]
    }

    #[test]
    fn a_good_plan_has_no_errors() {
        assert!(check(&input(), &known()).is_empty());
    }

    #[test]
    fn every_number_has_its_limit() {
        let wrong = |change: &dyn Fn(&mut PlanInput)| {
            let mut p = input();
            change(&mut p);
            check(&p, &known()).into_keys().collect::<Vec<_>>()
        };
        assert_eq!(wrong(&|p| p.start_per_day = 0), ["startPerDay"]);
        assert_eq!(
            wrong(&|p| p.start_per_day = 101),
            ["maxPerDay", "startPerDay"]
        );
        assert_eq!(wrong(&|p| p.ramp_per_day = 11), ["rampPerDay"]);
        assert_eq!(wrong(&|p| p.ramp_per_day = -1), ["rampPerDay"]);
        assert_eq!(wrong(&|p| p.max_per_day = 1), ["maxPerDay"]);
        assert_eq!(wrong(&|p| p.max_per_day = 101), ["maxPerDay"]);
        assert_eq!(wrong(&|p| p.reply_rate = 101), ["replyRate"]);
        assert_eq!(wrong(&|p| p.pause_failure_rate = 0), ["pauseFailureRate"]);
        assert_eq!(wrong(&|p| p.pause_failure_rate = 51), ["pauseFailureRate"]);
    }

    #[test]
    fn the_window_the_label_and_the_languages_are_checked() {
        let wrong = |change: &dyn Fn(&mut PlanInput)| {
            let mut p = input();
            change(&mut p);
            check(&p, &known()).into_keys().collect::<Vec<_>>()
        };
        assert_eq!(wrong(&|p| p.window_start = "9am".into()), ["windowStart"]);
        assert_eq!(wrong(&|p| p.window_end = "25:00".into()), ["windowEnd"]);
        assert_eq!(wrong(&|p| p.window_end = "09:00".into()), ["windowEnd"]);
        assert_eq!(wrong(&|p| p.window_end = "08:00".into()), ["windowEnd"]);
        assert_eq!(wrong(&|p| p.label = " a ".into()), ["label"]);
        assert_eq!(wrong(&|p| p.label = "x".repeat(41)), ["label"]);
        assert_eq!(wrong(&|p| p.languages = vec![]), ["languages"]);
        assert_eq!(
            wrong(&|p| p.languages = vec!["klingon".into()]),
            ["languages"]
        );
        assert!(wrong(&|p| p.languages = vec!["hindi".into(), "english".into()]).is_empty());
    }

    #[test]
    fn numbers_are_read_however_they_were_stored() {
        assert_eq!(number(Some(&Bson::Int32(3))), Some(3));
        assert_eq!(number(Some(&Bson::Int64(4))), Some(4));
        assert_eq!(number(Some(&Bson::Double(5.0))), Some(5));
        assert_eq!(number(Some(&Bson::String("x".into()))), None);
        assert_eq!(number(None), None);
    }

    #[test]
    fn a_plan_document_is_read_with_defaults_for_what_is_missing() {
        let p = Plan::from_doc(&doc! { "startPerDay": 5_i32, "label": "Mine" });
        assert_eq!((p.start_per_day, p.ramp_per_day, p.max_per_day), (5, 1, 40));
        assert_eq!((p.label.as_str(), p.timezone.as_str()), ("Mine", "UTC"));
        assert!(p.languages.is_empty());
        assert_eq!(p.rules().window_end, "19:00");
    }
}
