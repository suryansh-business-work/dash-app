//! One-time codes: a person proves that a phone number or an email address is theirs. A person here, or another portal
//! with `<portal>.otp-requests.created`, asks for one; that becomes a row of the OTP log, which Integrations sends. It
//! makes and checks the code too, on a page of its own, so no code ever passes through here. What comes back is how it
//! stands (`integrations.otp-results.created`), and the portal that asked hears it from the log's own events.

use crate::outbox::{self, person_pattern, put_rules};
use crate::routes;
use crate::rules::{self, number, text};
use mongodb::bson::{Bson, DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, MAX_HOPS};
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::reactions::source_ref;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const MODULE: &str = "otp-logs";
const RULES: &str = "code-rules";
/// An organization has one row of rules.
const RULES_NAME: &str = "Codes";
const ASKED: &str = ".otp-requests.created";
/// What this portal listens to: any portal's request, and how it went.
pub const EVENTS: [&str; 2] = ["*.otp-requests.created", RESULT];
const RESULT: &str = "integrations.otp-results.created";

/// The channels a code goes by, with the field that counts them.
const CHANNELS: [(&str, &str); 4] = [
    ("sms", "smsCount"),
    ("whatsapp", "whatsappCount"),
    ("email", "emailCount"),
    ("voice", "voiceCount"),
];
/// The rules that are numbers: what they are, from where to where.
const LIMITS: [(&str, i64, i64, i64); 6] = [
    ("length", 6, 4, 8),
    ("minutes", 10, 2, 30),
    ("wait", 30, 15, 600),
    ("tries", 5, 3, 10),
    ("resends", 3, 0, 5),
    ("perHour", 5, 1, 10),
];

/* --------------------------------- the rules --------------------------------- */

/// What an organization decides about its codes; what is left out stays as it is.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct RuleChange {
    /// Digits of a code, 4 to 8.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length: Option<i64>,
    /// Minutes a code works, 2 to 30.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes: Option<i64>,
    /// Seconds before another one may be sent, 15 to 600.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait: Option<i64>,
    /// Wrong codes taken before it ends, 3 to 10.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tries: Option<i64>,
    /// How often it may be sent again, 0 to 5.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resends: Option<i64>,
    /// How many codes one person may ask for in an hour, 1 to 10.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_hour: Option<i64>,
    /// The approved WhatsApp template that carries the code; empty for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// Its language, for example en or en_US.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template_language: Option<String>,
}

async fn rule_record(records: &Records, org: &str) -> ApiResult<Option<RecordView>> {
    Ok(records
        .all(org, RULES, &Map::new())
        .await?
        .into_iter()
        .next())
}

#[allow(clippy::cast_possible_truncation)]
fn limit(values: &Map<String, Value>, key: &str) -> i64 {
    let (_, usual, least, most) = LIMITS
        .into_iter()
        .find(|l| l.0 == key)
        .unwrap_or(("", 0, 0, 0));
    number(values, key).map_or(usual, |n| (n as i64).clamp(least, most))
}

/// The organization's rules, the usual ones where it decided nothing.
pub async fn rules_of(records: &Records, org: &str) -> ApiResult<Value> {
    let saved = rule_record(records, org).await?;
    let empty = Map::new();
    let values = saved.as_ref().map_or(&empty, |r| &r.values);
    let mut rules: Map<String, Value> = LIMITS
        .iter()
        .map(|(key, ..)| ((*key).to_owned(), json!(limit(values, key))))
        .collect();
    rules.insert("template".into(), json!(text(values, "template")));
    rules.insert(
        "templateLanguage".into(),
        json!(text(values, "templateLanguage")),
    );
    Ok(json!({
        "rules": rules, "version": saved.as_ref().map_or(0, |r| r.version),
        "updatedBy": saved.as_ref().map(|r| r.updated_by.clone()), "updatedAt": saved.as_ref().map(|r| r.updated_at.clone()),
    }))
}

/// Saves the rules. `version` is the one that was read (0: none saved yet); None takes the current one.
pub async fn save_rules(
    records: &Records,
    org: &str,
    change: &RuleChange,
    version: Option<i64>,
    actor: &Actor,
) -> ApiResult<Value> {
    let changes = serde_json::to_value(change).map_err(|e| ApiError::internal(&e))?;
    let changes = changes.as_object().cloned().unwrap_or_default();
    let mut errors = FieldErrors::new();
    for (key, _, least, most) in LIMITS {
        if let Some(n) = changes.get(key).and_then(Value::as_i64)
            && !(least..=most).contains(&n)
        {
            errors.insert(key.into(), format!("A whole number from {least} to {most}"));
        }
    }
    if text(&changes, "template").chars().count() > 120 {
        errors.insert("template".into(), "At most 120 characters".into());
    }
    let language = text(&changes, "templateLanguage");
    if language.len() > 10
        || !language
            .chars()
            .all(|c| c.is_ascii_alphabetic() || matches!(c, '_' | '-'))
    {
        errors.insert(
            "templateLanguage".into(),
            "A language code, for example en or en_US".into(),
        );
    }
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    let current = rule_record(records, org).await?;
    let mut values = current
        .as_ref()
        .map(|r| r.values.clone())
        .unwrap_or_default();
    values.extend(changes);
    values.insert("name".into(), json!(RULES_NAME));
    put_rules(records, (org, RULES), current, &values, version, actor).await?;
    rules_of(records, org).await
}

/* ------------------------------- asking for one ------------------------------ */

/// Who gets a code, and what for.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Ask {
    /// The phone number with its country code, or the email address.
    pub identifier: String,
    /// sms, whatsapp, email or voice (read out on the phone, MSG91 only).
    pub channel: String,
    /// What it is for, as the person reads it: "Confirm your booking".
    pub purpose: String,
    /// The page of this platform they go on to; empty for none.
    pub return_url: String,
}

/// Why a code is not sent, and which field is to blame.
type No = (&'static str, String);

fn no(field: &'static str, why: &str) -> No {
    (field, why.to_owned())
}

/// The address as codes are sent to it, the same however it was written.
fn address(channel: &str, raw: &str) -> Result<String, No> {
    if channel == "email" {
        return rules::single_email(raw)
            .filter(|e| e.len() <= 254)
            .map(|e| e.to_lowercase())
            .ok_or_else(|| no("identifier", "Enter one valid email address"));
    }
    let odd = |c: char| !(c.is_ascii_digit() || c.is_whitespace() || "+-().".contains(c));
    let digits = rules::phone_digits(raw);
    if digits.is_empty() || raw.contains(odd) {
        return Err(no(
            "identifier",
            "Enter one phone number with its country code",
        ));
    }
    let plus = if raw.trim().starts_with('+') { "+" } else { "" };
    Ok(format!("{plus}{digits}"))
}

/// How many codes this person was sent, or is about to be, in the last hour. Those refused do not count.
async fn this_hour(records: &Records, org: &str, channel: &str, to: &str) -> ApiResult<i64> {
    let since = DateTime::from_millis(routes::now_ms() - 3_600_000);
    let count = records
        .coll(MODULE)
        .count_documents(doc! {
            "orgId": org, "createdAt": { "$gte": since },
            "values.identifier": { "$regex": person_pattern(channel, to), "$options": "i" }, "values.ownCode": { "$ne": true },
            "$or": [{ "values.status": "queued" }, { "values.sentAt": { "$nin": [Bson::Null, ""] } }],
        })
        .await?;
    Ok(i64::try_from(count).unwrap_or(i64::MAX))
}

/// The row a request becomes, or why not.
async fn row(records: &Records, org: &str, ask: &Ask) -> ApiResult<Result<Map<String, Value>, No>> {
    let channel = ask.channel.trim();
    if !CHANNELS.iter().any(|(c, _)| *c == channel) {
        return Ok(Err(no("channel", "Choose how the code goes out")));
    }
    let to = match address(channel, &ask.identifier) {
        Ok(to) => to,
        Err(e) => return Ok(Err(e)),
    };
    let purpose = ask.purpose.trim();
    if purpose.chars().count() > 120 {
        return Ok(Err(no("purpose", "At most 120 characters")));
    }
    let back = ask.return_url.trim();
    if !back.is_empty() && !back.starts_with("https://") && !back.starts_with("http://") {
        return Ok(Err(no("returnUrl", "Enter a full web address")));
    }
    // A code that waits is no use, so a stopped channel refuses instead of holding it.
    let sending = outbox::rules_of(records, org, channel).await?;
    if sending.paused {
        let name = outbox::channel_name(channel);
        return Ok(Err(no(
            "channel",
            &format!("Sending {name} is stopped in Sending rules"),
        )));
    }
    let of = rules_of(records, org).await?;
    let r = &of["rules"];
    let most = r["perHour"].as_i64().unwrap_or(1);
    if this_hour(records, org, channel, &to).await? >= most {
        return Ok(Err(no(
            "identifier",
            &format!("{most} codes went there in the last hour. Try again later"),
        )));
    }
    let numbers: Map<String, Value> = LIMITS
        .iter()
        .map(|(key, ..)| ((*key).to_owned(), r[*key].clone()))
        .collect();
    let values = json!({
        "identifier": to, "channel": channel, "purpose": purpose, "status": "queued", "requestedAt": rules::iso(routes::now_ms()),
        "returnUrl": back, "rules": Value::Object(numbers).to_string(), "template": r["template"], "templateLanguage": r["templateLanguage"],
    });
    Ok(Ok(values.as_object().cloned().unwrap_or_default()))
}

/// Sends a code because a person asked.
pub async fn send(records: &Records, org: &str, ask: &Ask, actor: &Actor) -> ApiResult<RecordView> {
    match row(records, org, ask).await? {
        Err((field, why)) => Err(ApiError::invalid(FieldErrors::from([(
            field.to_owned(),
            why,
        )]))),
        Ok(mut values) => {
            values.insert("requestedBy".into(), json!(actor.email));
            records.create(org, MODULE, &values, None, actor).await
        }
    }
}

/// What another portal asked for, or what Integrations says became of a code. Is it one of these events, from whom it
/// has to be?
pub fn is_mine(ev: &Envelope) -> bool {
    let asked = ev.kind.strip_suffix(ASKED) == Some(ev.source.as_str());
    asked && ev.source != "communications" || ev.kind == RESULT && ev.source == "integrations"
}

pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let empty = Map::new();
    let values = ev.data["values"].as_object().unwrap_or(&empty);
    if ev.kind == RESULT {
        return result(records, ev, values).await;
    }
    let Some(source) = source_ref(ev).filter(|_| ev.hops < MAX_HOPS) else {
        return Ok(());
    };
    // Once, however often the event comes, also when the row was deleted from the log since.
    let seen = doc! { "orgId": &ev.org_id, "source": &source };
    if records.coll(MODULE).find_one(seen).await?.is_some() {
        return Ok(());
    }
    let t = |key: &str| text(values, key);
    let ask = Ask {
        identifier: t("identifier"),
        channel: t("channel"),
        purpose: t("purpose"),
        return_url: t("returnUrl"),
    };
    let mut made = match row(records, &ev.org_id, &ask).await? {
        Ok(values) => values,
        // The portal hears why from the row, so that the person does not wait for a code that never comes.
        Err((_, why)) => {
            let known = CHANNELS.iter().any(|(c, _)| *c == ask.channel);
            let cut = |s: &str| s.chars().take(120).collect::<String>();
            let to = cut(ask.identifier.trim());
            let values = json!({
                "identifier": if to.is_empty() { "—" } else { &to }, "purpose": cut(ask.purpose.trim()), "status": "failed",
                "channel": if known { ask.channel.as_str() } else { "sms" }, "error": why,
                "requestedAt": rules::iso(routes::now_ms()),
            });
            values.as_object().cloned().unwrap_or_default()
        }
    };
    made.insert("requestedBy".into(), json!(ev.source));
    made.insert(
        "userIp".into(),
        json!(t("userIp").chars().take(64).collect::<String>()),
    );
    let actor = Actor {
        email: ev.actor.clone(),
        hops: ev.hops + 1,
    };
    records
        .create(&ev.org_id, MODULE, &made, Some(source), &actor)
        .await?;
    Ok(())
}

/// A portal may make and check a code itself and only have it carried from here, as a message of the category
/// authentication. The log shows that it went out; whether it was typed, only that portal knows.
pub async fn own_code(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let empty = Map::new();
    let values = ev.data["values"].as_object().unwrap_or(&empty);
    let from = ev.data["source"].as_str().and_then(|s| s.split_once('.'));
    let status = match text(values, "status").as_str() {
        "sent" | "delivered" | "read" => "sent",
        "failed" => "failed",
        _ => return Ok(()),
    };
    let (Some((from, _)), "authentication") = (from, text(values, "category").as_str()) else {
        return Ok(());
    };
    let source = format!(
        "communications.messages:{}",
        ev.data["id"].as_str().unwrap_or_default()
    );
    let actor = Actor {
        email: ev.actor.clone(),
        hops: ev.hops + 1,
    };
    let known = doc! { "orgId": &ev.org_id, "source": &source };
    if records.coll(MODULE).find_one(known).await?.is_some() {
        // A failed one may go out after all.
        let row = records.find_by_source(&ev.org_id, MODULE, &source).await?;
        if let Some(r) = row.filter(|r| status == "sent" && text(&r.values, "status") == "failed") {
            let mut now = r.values.clone();
            now.extend(carried(values, from, status));
            count(&mut now, 1, "");
            records
                .update(&ev.org_id, MODULE, &r.id, &now, r.version, &actor)
                .await?;
        }
        return Ok(());
    }
    let mut made = carried(values, from, status);
    if status == "sent" {
        count(&mut made, 1, "");
    }
    records
        .create(&ev.org_id, MODULE, &made, Some(source), &actor)
        .await?;
    Ok(())
}

/// The row of a message that carried another portal's own code. Its subject may hold the code, so it is left out.
fn carried(message: &Map<String, Value>, from: &str, status: &str) -> Map<String, Value> {
    let t = |key: &str| text(message, key);
    let at = |key: &str| Some(t(key)).filter(|v| !v.is_empty());
    let values = json!({
        "identifier": t("recipient"), "channel": t("channel"), "purpose": format!("Code or sign-in link of {from}"),
        "status": status, "requestedAt": at("queuedAt").or_else(|| at("sentAt")), "sentAt": at("sentAt"),
        "reference": t("reference"), "error": t("error"), "requestedBy": from, "ownCode": true,
    });
    values.as_object().cloned().unwrap_or_default()
}

/* ------------------------------- how it stands ------------------------------- */

/// A row that can no longer change: verified, out of time, or given up on after it went out.
fn over(values: &Map<String, Value>) -> bool {
    match text(values, "status").as_str() {
        "verified" | "expired" => true,
        "failed" => !text(values, "sentAt").is_empty(),
        _ => false,
    }
}

/// Runs on what Integrations reports about the sending. Reports come twice, late and out of order: a finished row stays
/// finished, and only what it did not know yet is added.
pub fn keep(was: &Map<String, Value>, values: &mut Map<String, Value>) {
    let mut now = if over(was) {
        was.clone()
    } else {
        values.clone()
    };
    for key in ["sentAt", "reference", "page"] {
        let (old, new) = (text(was, key), text(values, key));
        let value = if old.is_empty() { new } else { old };
        now.insert(
            key.into(),
            if value.is_empty() {
                Value::Null
            } else {
                json!(value)
            },
        );
    }
    if text(values, "status") == "sent" {
        count(&mut now, 1, "");
    }
    *values = now;
}

#[allow(clippy::cast_possible_truncation)]
fn whole(values: &Map<String, Value>, key: &str) -> i64 {
    number(values, key).unwrap_or(0.0) as i64
}

/// `total` codes went out, the last one by `by`: adds those not counted yet.
fn count(values: &mut Map<String, Value>, total: i64, by: &str) {
    let counted: i64 = CHANNELS.iter().map(|(_, key)| whole(values, key)).sum();
    let channel = if by.is_empty() {
        text(values, "channel")
    } else {
        by.to_owned()
    };
    if let Some((_, key)) = CHANNELS.iter().find(|(c, _)| *c == channel)
        && total > counted
    {
        let n = whole(values, key) + total - counted;
        values.insert((*key).into(), json!(n));
    }
}

/// The row after a result of Integrations.
fn settled(was: &Map<String, Value>, said: &Map<String, Value>) -> Map<String, Value> {
    let mut now = was.clone();
    let more = |key: &str, new: &str| json!(whole(was, key).max(whole(said, new)));
    now.insert("verifyAttempts".into(), more("verifyAttempts", "tries"));
    now.insert("retries".into(), more("retries", "resends"));
    let sent = now["retries"].as_i64().unwrap_or(0) + 1;
    count(&mut now, sent, &text(said, "by"));
    if over(was) {
        return now;
    }
    let status = text(said, "status");
    now.insert("error".into(), json!(text(said, "why")));
    if status == "verified" {
        now.insert("verified".into(), json!(true));
        now.insert("tokenVerified".into(), json!(true));
        now.insert("verifiedAt".into(), json!(text(said, "at")));
    }
    now.insert("status".into(), json!(status));
    if text(was, "sentAt").is_empty() {
        now.insert("sentAt".into(), json!(text(said, "at")));
    }
    now
}

async fn result(records: &Records, ev: &Envelope, said: &Map<String, Value>) -> ApiResult<()> {
    let source = ev.data["source"].as_str().unwrap_or_default();
    let Some(id) = source.strip_prefix("communications.otp-logs:") else {
        return Ok(());
    };
    if !matches!(
        text(said, "status").as_str(),
        "sent" | "verified" | "failed" | "expired"
    ) {
        return Ok(());
    }
    let actor = Actor {
        email: "integrations@communications".into(),
        hops: ev.hops + 1,
    };
    // Someone else may write the row at the same moment.
    for _ in 0..5 {
        let Some(r) = records
            .get(&ev.org_id, MODULE, id)
            .await?
            .filter(|r| r.deleted_at.is_none())
        else {
            return Ok(());
        };
        let now = settled(&r.values, said);
        if now == r.values {
            return Ok(());
        }
        if !matches!(
            records
                .update(&ev.org_id, MODULE, id, &now, r.version, &actor)
                .await?,
            Outcome::Conflict(_)
        ) {
            return Ok(());
        }
    }
    Err(ApiError::internal(&"the row of a code keeps changing"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn an_address_is_written_one_way() {
        assert_eq!(address("email", " Asha@X.com "), Ok("asha@x.com".into()));
        assert_eq!(
            address("sms", "+44 (0) 20-7946 0958"),
            Ok("+4402079460958".into())
        );
        assert_eq!(
            address("voice", "0044 20 7946 0958"),
            Ok("442079460958".into())
        );
        for (channel, to) in [
            ("email", "a@x.com, b@x.com"),
            ("email", "asha"),
            ("sms", "asha@x.com"),
            ("whatsapp", "12"),
            ("sms", "+447946095800;+447946095801"),
            ("sms", ""),
        ] {
            assert_eq!(address(channel, to).unwrap_err().0, "identifier", "{to}");
        }
    }

    #[test]
    fn a_report_that_comes_late_changes_nothing_that_is_over() {
        let sent = json!({ "status": "sent", "sentAt": "2026-12-19T10:00:00Z", "reference": "r1", "page": "https://i/s/x" });
        let asked = map(json!({ "channel": "sms", "status": "queued" }));
        let mut now = asked.clone();
        now.extend(map(sent.clone()));
        keep(&asked, &mut now);
        assert_eq!(
            (&now["status"], &now["smsCount"]),
            (&json!("sent"), &json!(1))
        );
        let done = settled(
            &now,
            &map(json!({ "status": "verified", "tries": 2, "at": "2026-12-19T10:01:00Z" })),
        );
        assert_eq!(
            (&done["status"], &done["verified"], &done["verifyAttempts"]),
            (&json!("verified"), &json!(true), &json!(2))
        );
        // The same report again, and a result that comes after the end.
        let mut again = done.clone();
        again.extend(map(sent));
        keep(&done, &mut again);
        assert_eq!(again, done);
        let late = settled(&done, &map(json!({ "status": "expired", "why": "late" })));
        assert_eq!(late["status"], "verified");
        // The result was faster than the report.
        let first = settled(
            &asked,
            &map(json!({ "status": "verified", "tries": 1, "at": "2026-12-19T10:01:00Z" })),
        );
        let mut now = first.clone();
        now.extend(map(
            json!({ "status": "sent", "sentAt": "2026-12-19T10:00:00Z", "page": "https://i/s/x" }),
        ));
        keep(&first, &mut now);
        assert_eq!(
            (&now["status"], &now["smsCount"]),
            (&json!("verified"), &json!(1))
        );
        assert_eq!(now["page"], "https://i/s/x");
    }

    #[test]
    fn counts_each_code_once_by_the_way_it_went() {
        let sent = map(json!({ "channel": "sms", "status": "sent", "smsCount": 1, "sentAt": "x" }));
        let again = map(json!({ "status": "sent", "resends": 1, "by": "voice" }));
        let now = settled(&sent, &again);
        assert_eq!(
            (&now["smsCount"], &now["voiceCount"], &now["retries"]),
            (&json!(1), &json!(1), &json!(1))
        );
        assert_eq!(settled(&now, &again), now);
        // A code that could not be sent may go out after all.
        let failed = map(json!({ "channel": "email", "status": "failed", "error": "no" }));
        let mut now = map(
            json!({ "channel": "email", "status": "sent", "error": "", "sentAt": "2026-12-19T10:00:00Z" }),
        );
        keep(&failed, &mut now);
        assert_eq!(
            (&now["status"], &now["emailCount"]),
            (&json!("sent"), &json!(1))
        );
    }
}
