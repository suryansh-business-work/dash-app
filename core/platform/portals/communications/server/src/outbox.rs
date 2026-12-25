//! What happens to a message as its status changes, whoever changes it (a person, a campaign of another portal, a
//! retry, the provider's answer): who still gets it (mail preferences, the weekly limit per person), whether it may
//! go now (the channel is paused or its daily limit is reached: it waits on hold), the unsubscribe link, when each
//! step happened and what it cost. The organization sets the limits and rates per channel in `sending-rules`.

use crate::rules::{self, flag, number, text};
use crate::{envelope, preferences, routes, secrets};
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::extension::{Draft, Via};
use portal_engine::links::hide_links;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const RULES: &str = "sending-rules";
pub const CHANNELS: [&str; 3] = ["email", "sms", "whatsapp"];
/// The statuses of a message the provider took.
pub const OUT: [&str; 3] = ["sent", "delivered", "read"];
/// The statuses of a message that can still be stopped.
pub const STOPPABLE: [&str; 5] = ["draft", "scheduled", "held", "queued", secrets::SENDING];
/// How many waiting messages one release lets go.
const RELEASE_MAX: i64 = 200;
/// The moments the provider reports.
const REPORTED: [&str; 3] = ["sentAt", "deliveredAt", "readAt"];

pub fn channel_name(channel: &str) -> &'static str {
    match channel {
        "email" => "Email",
        "sms" => "SMS",
        _ => "WhatsApp",
    }
}

/// One channel's rules as the organization set them (nothing set: no pause, no limit, no rate).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rules {
    pub paused: bool,
    pub pause_reason: String,
    pub daily_cap: i64,
    pub weekly_cap: i64,
    pub monthly_target: i64,
    marketing: Option<f64>,
    utility: Option<f64>,
    authentication: Option<f64>,
    service: Option<f64>,
}

impl Rules {
    #[allow(clippy::cast_possible_truncation)]
    pub fn from_values(v: &Map<String, Value>) -> Self {
        let whole = |k: &str| number(v, k).unwrap_or(0.0) as i64;
        Self {
            paused: flag(v, "paused"),
            pause_reason: text(v, "pauseReason"),
            daily_cap: whole("dailyCap"),
            weekly_cap: whole("personWeeklyCap"),
            monthly_target: whole("monthlyTarget"),
            marketing: number(v, "rateMarketing"),
            utility: number(v, "rateUtility"),
            authentication: number(v, "rateAuthentication"),
            service: number(v, "rateService"),
        }
    }

    /// What one message of a category costs, or None when the organization gave no rate. Providers bill four kinds;
    /// everything that is not marketing, a code or a service reply is utility.
    pub fn rate(&self, category: &str) -> Option<f64> {
        match category {
            "marketing" => self.marketing,
            "authentication" => self.authentication,
            "service" | "support" => self.service,
            _ => self.utility,
        }
    }
}

async fn rule_record(records: &Records, org: &str, channel: &str) -> ApiResult<Option<RecordView>> {
    let matching = json!({ "channel": channel });
    Ok(records
        .all(org, RULES, matching.as_object().expect("object"))
        .await?
        .into_iter()
        .next())
}

pub async fn rules_of(records: &Records, org: &str, channel: &str) -> ApiResult<Rules> {
    Ok(rule_record(records, org, channel)
        .await?
        .map(|r| Rules::from_values(&r.values))
        .unwrap_or_default())
}

/// The people a message is addressed to.
pub fn people(to: &str) -> Vec<String> {
    to.split([',', ';', '\n'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Messages of `channel` handed over since `since_ms`, as a MongoDB filter.
fn handed_over(org: &str, channel: &str, since_ms: i64) -> Document {
    doc! {
        "orgId": org, "deletedAt": Bson::Null, "values.channel": channel,
        "values.status": { "$in": ["queued", secrets::SENDING, "sent", "delivered", "read"] },
        "values.queuedAt": { "$gte": rules::iso(since_ms) },
    }
}

/// How many messages of a channel were handed over in the last 24 hours.
pub async fn sent_today(records: &Records, org: &str, channel: &str) -> ApiResult<u64> {
    let filter = handed_over(org, channel, routes::now_ms() - rules::DAY_MS);
    Ok(records.coll("messages").count_documents(filter).await?)
}

/// A pattern that finds one person in a message's recipients, however the address or number is written.
pub fn person_pattern(channel: &str, to: &str) -> String {
    let digits = rules::phone_digits(to);
    if channel == "email" || digits.is_empty() {
        return format!(r"(^|[\s,;<]){}($|[\s,;>])", regex::escape(to));
    }
    let last = &digits[digits.len().saturating_sub(10)..];
    let spaced: Vec<String> = last.chars().map(String::from).collect();
    format!(r"{}($|\D)", spaced.join(r"\D*"))
}

/// How many messages of the kinds people may switch off this person got on the channel in the last seven days.
async fn got_this_week(records: &Records, org: &str, channel: &str, to: &str) -> ApiResult<u64> {
    let mut filter = handed_over(org, channel, routes::now_ms() - 7 * rules::DAY_MS);
    filter.insert(
        "values.category",
        doc! { "$in": rules::optional_categories() },
    );
    filter.insert("values.origin", doc! { "$ne": "test" });
    filter.insert(
        "values.recipient",
        doc! { "$regex": person_pattern(channel, to), "$options": "i" },
    );
    Ok(records.coll("messages").count_documents(filter).await?)
}

fn put(values: &mut Map<String, Value>, key: &str, v: impl Into<Value>) {
    values.insert(key.to_owned(), v.into());
}

fn stop(values: &mut Map<String, Value>, status: &str, why: String) {
    put(values, "status", status);
    put(values, "error", why);
}

/// Runs on every write of a message: `was` is the message as it is now (None when it is created). The text of a
/// secret one is there for the rules only: it never stays in the record ([`secrets`]).
pub async fn prepare(
    records: &Records,
    org: &str,
    was: Option<&Map<String, Value>>,
    values: &mut Map<String, Value>,
) -> ApiResult<()> {
    let opened = secrets::open(records, org, was, values).await?;
    steps(records, org, was, values).await?;
    secrets::close(records, org, was, values, &opened).await
}

async fn steps(
    records: &Records,
    org: &str,
    was: Option<&Map<String, Value>>,
    values: &mut Map<String, Value>,
) -> ApiResult<()> {
    envelope::validate(records, org, was, values).await?;
    let before = was.map(|w| text(w, "status")).unwrap_or_default();
    let mut status = text(values, "status");
    let step = |s: &str| OUT.iter().position(|o| *o == s);
    if let Some(was) = was {
        // A report without a moment does not take away the one that is known.
        if step(&status).is_some() {
            for key in REPORTED {
                if text(values, key).is_empty() && !text(was, key).is_empty() {
                    put(values, key, text(was, key));
                }
            }
        }
        // The one-click address belongs to one person.
        if text(was, "recipient") != text(values, "recipient")
            && text(values, "unsubscribeUrl").starts_with(&preferences::one_click_base())
        {
            put(values, "unsubscribeUrl", Value::Null);
        }
    }
    if status == "scheduled" {
        match rules::millis(&text(values, "sendAt")) {
            None => {
                return Err(ApiError::invalid(FieldErrors::from([(
                    "sendAt".to_owned(),
                    "Choose when it is sent".to_owned(),
                )])));
            }
            Some(at) if at <= routes::now_ms() => "queued".clone_into(&mut status),
            Some(_) => {
                put(values, "error", "");
                return Ok(());
            }
        }
        put(values, "status", "queued");
    }
    if !secrets::on_its_way(&status) && !text(values, "nextTryAt").is_empty() {
        put(values, "nextTryAt", Value::Null);
    }
    // A provider's reports can arrive out of order: read never goes back to delivered or sent.
    if let (Some(new), Some(old)) = (step(&status), step(&before))
        && new < old
    {
        put(values, "status", before);
        return Ok(());
    }
    if status == "queued" {
        return queue(records, org, was.filter(|_| before == "queued"), values).await;
    }
    if status == before {
        return Ok(());
    }
    if status == "cancelled" {
        if was.is_some() && !STOPPABLE.contains(&before.as_str()) {
            return Err(routes::refuse(NOT_STOPPABLE));
        }
        put(values, "error", "");
        return Ok(());
    }
    let now = rules::iso(routes::now_ms());
    let first = |values: &mut Map<String, Value>, key: &str| {
        if text(values, key).is_empty() {
            put(values, key, now.clone());
        }
    };
    if step(&status).is_some() {
        // It is out: what is kept to read later opens nobody's page.
        for v in values.values_mut() {
            hide_links(v);
        }
        first(values, "sentAt");
        if status != "sent" {
            first(values, "deliveredAt");
        }
        if status == "read" {
            first(values, "readAt");
        }
        if number(values, "cost").is_none() {
            let rate = rules_of(records, org, &text(values, "channel"))
                .await?
                .rate(&text(values, "category"));
            if let Some(rate) = rate {
                #[allow(clippy::cast_precision_loss)]
                let heads = people(&text(values, "recipient")).len().max(1) as f64;
                put(values, "cost", (rate * heads * 100.0).round() / 100.0);
            }
        }
    } else if status == "failed" {
        put(values, "failedAt", now);
    }
    Ok(())
}

/// A message on its way out. `was`: it was queued already (someone edited it, or the provider is tried again), so
/// only who gets it and what is attached is checked.
async fn queue(
    records: &Records,
    org: &str,
    was: Option<&Map<String, Value>>,
    values: &mut Map<String, Value>,
) -> ApiResult<()> {
    let channel = text(values, "channel");
    let category = text(values, "category");
    let optional = rules::is_optional_category(&category);
    if optional && rules::PREFERENCE_CHANNELS.contains(&channel.as_str()) {
        let changes = routes::changes(records, org).await?;
        match rules::still_wanted(&changes, &channel, &text(values, "recipient"), &category) {
            None => {}
            Some(kept) if kept.is_empty() => {
                stop(
                    values,
                    "skipped",
                    rules::opted_out_reason(&channel, &category),
                );
                return Ok(());
            }
            Some(kept) => put(values, "recipient", kept.join(", ")),
        }
        for key in ["cc", "bcc"] {
            if let Some(kept) =
                rules::still_wanted(&changes, &channel, &text(values, key), &category)
            {
                put(values, key, kept.join(", "));
            }
        }
    }
    if let Some(was) = was {
        if was.get("files") != values.get("files") {
            envelope::link_files(records, org, values).await?;
        }
        return Ok(());
    }
    let set = rules_of(records, org, &channel).await?;
    let name = channel_name(&channel);
    let test = text(values, "origin") == "test";
    if set.paused {
        let mut why = format!("{name} sending is paused");
        if !set.pause_reason.is_empty() {
            why = format!("{why}: {}", set.pause_reason);
        }
        if category == "authentication" {
            // A code that arrives an hour later is no use to anyone.
            stop(values, "skipped", why);
        } else {
            stop(values, "held", why);
        }
        return Ok(());
    }
    if set.weekly_cap > 0 && optional && !test {
        let all = people(&text(values, "recipient"));
        let mut kept = Vec::new();
        for p in &all {
            if got_this_week(records, org, &channel, p).await? < set.weekly_cap.unsigned_abs() {
                kept.push(p.clone());
            }
        }
        if kept.is_empty() && !all.is_empty() {
            stop(
                values,
                "skipped",
                format!(
                    "Weekly limit: already got {} optional {name} messages in 7 days",
                    set.weekly_cap
                ),
            );
            return Ok(());
        }
        if kept.len() < all.len() {
            put(values, "recipient", kept.join(", "));
        }
    }
    if set.daily_cap > 0
        && !test
        && category != "authentication"
        && sent_today(records, org, &channel).await? >= set.daily_cap.unsigned_abs()
    {
        stop(
            values,
            "held",
            format!(
                "Daily limit: {} {name} messages went out in 24 hours; this one waits for room",
                set.daily_cap
            ),
        );
        return Ok(());
    }
    if channel == "email" {
        preferences::add_unsubscribe(records, org, values).await?;
        envelope::link_files(records, org, values).await?;
    }
    put(values, "queuedAt", rules::iso(routes::now_ms()));
    let tries = number(values, "attempts").unwrap_or(0.0);
    put(values, "attempts", tries + 1.0);
    put(values, "error", "");
    for key in ["sentAt", "deliveredAt", "readAt", "failedAt", "nextTryAt"] {
        put(values, key, Value::Null);
    }
    Ok(())
}

/// A message another portal asks for may carry the parts of a WhatsApp template while it goes out as email or text
/// (a broadcast of one shape for every channel): those parts are left out, they are no mistake of the sender.
pub fn leave_out_foreign_parts(draft: &mut Draft) {
    if draft.via == Via::Reaction && text(&draft.values, "channel") != "whatsapp" {
        for key in ["templateLanguage", "mediaUrl"] {
            draft.values.remove(key);
        }
    }
}

/// Is this the event that asked for the message, once more? Events can arrive twice, and nothing else puts a message
/// back to `queued` from outside, so one that went further stays as it is and is not sent again.
pub fn comes_again(draft: &Draft) -> bool {
    let was = draft.current.as_ref().map(|c| text(&c.values, "status"));
    draft.via == Via::Reaction
        && text(&draft.values, "status") == "queued"
        && was.is_some_and(|s| s != "queued")
}

/// Saves a new message the way every message is saved.
pub async fn create(
    records: &Records,
    org: &str,
    mut values: Map<String, Value>,
    actor: &Actor,
) -> ApiResult<RecordView> {
    prepare(records, org, None, &mut values).await?;
    records.create(org, "messages", &values, None, actor).await
}

/// Puts a stored message back in the queue; its status afterwards says whether it went (queued), waits (held) or
/// stays (skipped). None when someone changed it meanwhile.
pub async fn requeue(
    records: &Records,
    org: &str,
    message: &RecordView,
    actor: &Actor,
) -> ApiResult<Option<RecordView>> {
    let mut values = message.values.clone();
    put(&mut values, "status", "queued");
    prepare(records, org, Some(&message.values), &mut values).await?;
    if values == message.values {
        return Ok(Some(message.clone()));
    }
    match records
        .update(
            org,
            "messages",
            &message.id,
            &values,
            message.version,
            actor,
        )
        .await?
    {
        Outcome::Done(r) => Ok(Some(r)),
        _ => Ok(None),
    }
}

pub const NOT_STOPPABLE: &str = "Only a message that has not gone out yet can be cancelled.";

/// Stops a message that is scheduled, on hold or queued. Integrations hears it and gives up a try that waits.
pub async fn cancel(
    records: &Records,
    org: &str,
    message: &RecordView,
    actor: &Actor,
) -> ApiResult<Option<RecordView>> {
    let mut values = message.values.clone();
    put(&mut values, "status", "cancelled");
    prepare(records, org, Some(&message.values), &mut values).await?;
    let saved = records
        .update(
            org,
            "messages",
            &message.id,
            &values,
            message.version,
            actor,
        )
        .await?;
    Ok(match saved {
        Outcome::Done(r) => Some(r),
        _ => None,
    })
}

/// Sends the scheduled messages whose moment has come, the earliest first. Answers how many left the schedule.
pub async fn release_due(records: &Records, org: &str) -> ApiResult<usize> {
    let actor = Actor::person("schedule@communications");
    let mut due = records
        .coll("messages")
        .find(doc! {
            "orgId": org, "deletedAt": Bson::Null, "values.status": "scheduled",
            "values.sendAt": { "$lte": rules::iso(routes::now_ms()) },
        })
        .sort(doc! { "values.sendAt": 1, "_id": 1 })
        .limit(RELEASE_MAX)
        .await?;
    let mut rows = Vec::new();
    while due.advance().await? {
        rows.push(RecordView::from_doc(&due.deserialize_current()?));
    }
    let mut gone = 0;
    for m in rows {
        gone += usize::from(requeue(records, org, &m, &actor).await?.is_some());
    }
    Ok(gone)
}

/// Lets messages on hold go when their channel is running and has room. Answers how many were queued.
pub async fn release(records: &Records, org: &str) -> ApiResult<usize> {
    let actor = Actor::person("sending-rules@communications");
    let mut gone = 0;
    for channel in CHANNELS {
        let set = rules_of(records, org, channel).await?;
        if set.paused {
            continue;
        }
        let mut room = RELEASE_MAX;
        if set.daily_cap > 0 {
            let used = i64::try_from(sent_today(records, org, channel).await?).unwrap_or(i64::MAX);
            room = room.min(set.daily_cap - used);
        }
        if room < 1 {
            continue;
        }
        let mut waiting = records
            .coll("messages")
            .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.channel": channel, "values.status": "held" })
            .sort(doc! { "createdAt": 1, "_id": 1 })
            .limit(room)
            .await?;
        let mut rows = Vec::new();
        while waiting.advance().await? {
            rows.push(RecordView::from_doc(&waiting.deserialize_current()?));
        }
        for m in rows {
            let after = requeue(records, org, &m, &actor).await?;
            gone +=
                usize::from(after.is_some_and(|r| secrets::on_its_way(&text(&r.values, "status"))));
        }
    }
    Ok(gone)
}

// ---- The rules themselves ----

/// One channel as the Sending rules page shows it.
pub async fn overview(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let mut out = Vec::new();
    for channel in CHANNELS {
        let record = rule_record(records, org, channel).await?;
        let held = records
            .coll("messages")
            .count_documents(doc! { "orgId": org, "deletedAt": Bson::Null, "values.channel": channel, "values.status": "held" })
            .await?;
        out.push(json!({
            "channel": channel,
            "name": channel_name(channel),
            "version": record.as_ref().map_or(0, |r| r.version),
            "updatedBy": record.as_ref().map(|r| r.updated_by.clone()),
            "updatedAt": record.as_ref().map(|r| r.updated_at.clone()),
            "rules": record.map_or_else(Map::new, |r| r.values),
            "held": held,
            "sentToday": sent_today(records, org, channel).await?,
        }));
    }
    Ok(out)
}

/// The fields of a channel's rules that a save may change; what is left out stays as it is.
#[derive(
    Debug, Clone, Default, Deserialize, Serialize, portal_engine::mcp::schemars::JsonSchema,
)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct RuleChange {
    /// true holds every message of the channel; false lets them go.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
    /// Why it is paused (shown on the messages that wait).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause_reason: Option<String>,
    /// Most messages in 24 hours, 0 for no limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daily_cap: Option<i64>,
    /// Most optional messages one person gets in 7 days, 0 for no limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub person_weekly_cap: Option<i64>,
    /// Messages to send a month, 0 for no target.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monthly_target: Option<i64>,
    /// What one marketing message costs, in the organization's currency.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_marketing: Option<f64>,
    /// What one utility message costs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_utility: Option<f64>,
    /// What one sign-in code costs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_authentication: Option<f64>,
    /// What one service reply costs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_service: Option<f64>,
}

impl RuleChange {
    fn check(&self) -> FieldErrors {
        let mut errors = FieldErrors::new();
        for (key, value, most) in [
            ("dailyCap", self.daily_cap, 1_000_000),
            ("personWeeklyCap", self.person_weekly_cap, 50),
            ("monthlyTarget", self.monthly_target, 100_000_000),
        ] {
            if value.is_some_and(|v| !(0..=most).contains(&v)) {
                errors.insert(key.into(), format!("A whole number from 0 to {most}"));
            }
        }
        for (key, value) in [
            ("rateMarketing", self.rate_marketing),
            ("rateUtility", self.rate_utility),
            ("rateAuthentication", self.rate_authentication),
            ("rateService", self.rate_service),
        ] {
            if value.is_some_and(|v| !(0.0..=10_000.0).contains(&v)) {
                errors.insert(key.into(), "Zero or more".into());
            }
        }
        if self
            .pause_reason
            .as_ref()
            .is_some_and(|r| r.trim().chars().count() > 200)
        {
            errors.insert("pauseReason".into(), "At most 200 characters".into());
        }
        errors
    }
}

/// Keeps a set of rules in `(org, module)`: the first one, or over `current` when nobody changed it since `version`.
pub async fn put_rules(
    records: &Records,
    (org, module): (&str, &str),
    current: Option<RecordView>,
    values: &Map<String, Value>,
    version: Option<i64>,
    actor: &Actor,
) -> ApiResult<()> {
    let Some(r) = current else {
        records.create(org, module, values, None, actor).await?;
        return Ok(());
    };
    let version = version.unwrap_or(r.version);
    let done = records.update(org, module, &r.id, values, version, actor);
    match done.await? {
        Outcome::Conflict(now) => Err(ApiError::conflict(now.json())),
        _ => Ok(()),
    }
}

/// Saves a channel's rules and lets waiting messages go when there is room now. `version` is the one that was read
/// (0: none saved yet); None takes the current one.
pub async fn save(
    records: &Records,
    org: &str,
    channel: &str,
    change: &RuleChange,
    version: Option<i64>,
    actor: &Actor,
) -> ApiResult<Value> {
    if !CHANNELS.contains(&channel) {
        return Err(ApiError::not_found("No such channel."));
    }
    let errors = change.check();
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    let current = rule_record(records, org, channel).await?;
    let changes = serde_json::to_value(change).map_err(|e| ApiError::internal(&e))?;
    let mut values = current
        .as_ref()
        .map(|r| r.values.clone())
        .unwrap_or_default();
    values.extend(changes.as_object().cloned().unwrap_or_default());
    put(&mut values, "name", channel_name(channel));
    put(&mut values, "channel", channel);
    if !flag(&values, "paused") {
        put(&mut values, "pauseReason", "");
    }
    put_rules(records, (org, RULES), current, &values, version, actor).await?;
    let released = release(records, org).await?;
    Ok(json!({ "items": overview(records, org).await?, "released": released }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_one_person_however_they_are_written() {
        let find = |channel: &str, to: &str, list: &str| {
            regex::RegexBuilder::new(&person_pattern(channel, to))
                .case_insensitive(true)
                .build()
                .unwrap()
                .is_match(list)
        };
        assert!(find("email", "a@x.com", "b@x.com, A@x.com"));
        assert!(!find("email", "a@x.com", "aa@x.com"));
        assert!(!find("email", "a@x.com", "a@x.com.au"));
        assert!(find("whatsapp", "9876543210", "+91 98765-43210"));
        assert!(find("whatsapp", "+919876543210", "9876543210"));
        assert!(!find("whatsapp", "9876543210", "98765432109"));
        assert!(find("sms", "DESK", "desk"));
    }

    #[test]
    fn rates_by_what_providers_bill() {
        let v =
            json!({ "rateMarketing": 0.8, "rateUtility": 0.1, "rateService": 0, "dailyCap": 5 });
        let r = Rules::from_values(v.as_object().unwrap());
        assert_eq!(r.rate("marketing"), Some(0.8));
        assert_eq!(r.rate("billing"), Some(0.1));
        assert_eq!(r.rate("support"), Some(0.0));
        assert_eq!(r.rate("authentication"), None);
        assert_eq!((r.daily_cap, r.weekly_cap, r.paused), (5, 0, false));
    }

    #[test]
    fn checks_the_limits() {
        let bad = RuleChange {
            daily_cap: Some(-1),
            person_weekly_cap: Some(51),
            rate_marketing: Some(-0.5),
            rate_service: Some(f64::NAN),
            pause_reason: Some("x".repeat(201)),
            ..RuleChange::default()
        };
        let errors = bad.check();
        assert_eq!(errors.len(), 5, "{errors:?}");
        assert!(RuleChange::default().check().is_empty());
    }
}
