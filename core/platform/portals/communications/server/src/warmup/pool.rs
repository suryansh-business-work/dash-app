//! The pool: the mailboxes that send each other mail. A mailbox is made from an account of Integrations (a connected
//! Gmail mailbox, or one of the organization's email senders), switched on and off, given limits of its own, and
//! removed. Integrations keeps the sign-in; the record here only names the connection.

use super::plan::{
    DAY_MS, MAX_MAILBOXES, PER_DAY_MAX, RATE_MAX, Rules, Status, daily_quota, day_number,
};
use super::provider::Provider;
use super::settings::{MODULE, Plan};
use crate::routes::{self, now_ms};
use crate::rules::{self, flag, iso, number, text};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Sends and receives.
    Gmail,
    /// Only sends.
    Smtp,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Gmail => "gmail",
            Kind::Smtp => "smtp",
        }
    }

    fn parse(s: &str) -> Option<Kind> {
        match s {
            "gmail" => Some(Kind::Gmail),
            "smtp" => Some(Kind::Smtp),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Mailbox {
    pub id: String,
    pub email: String,
    pub kind: Kind,
    pub enabled: bool,
    pub status: Status,
    pub health: Option<i64>,
    pub started_ms: Option<i64>,
    pub resumed_ms: Option<i64>,
    pub max_per_day: Option<i64>,
    pub reply_rate: Option<i64>,
    pub languages: Vec<String>,
    /// The connection in Integrations.
    pub connection: String,
    pub last_error: String,
    pub last_error_at: String,
}

fn whole(values: &Map<String, Value>, key: &str) -> Option<i64> {
    #[allow(clippy::cast_possible_truncation)]
    number(values, key).map(|n| n as i64)
}

impl Mailbox {
    pub fn from(r: &RecordView) -> Mailbox {
        let v = &r.values;
        Mailbox {
            id: r.id.clone(),
            email: text(v, "email").to_lowercase(),
            kind: Kind::parse(&text(v, "kind")).unwrap_or(Kind::Gmail),
            enabled: flag(v, "enabled"),
            status: Status::parse(&text(v, "status")),
            health: whole(v, "health"),
            started_ms: rules::millis(&text(v, "startedAt")),
            resumed_ms: rules::millis(&text(v, "resumedAt")),
            max_per_day: whole(v, "maxPerDay"),
            reply_rate: whole(v, "replyRate"),
            languages: v
                .get("languages")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|l| l.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            connection: text(v, "connection"),
            last_error: text(v, "lastError"),
            last_error_at: text(v, "lastErrorAt"),
        }
    }

    /// The domain of the address.
    pub fn domain(&self) -> &str {
        self.email.rsplit('@').next().unwrap_or_default()
    }

    /// On, and signed in.
    pub fn is_live(&self) -> bool {
        self.enabled && self.status != Status::Error
    }

    /// Today's number of new mails.
    pub fn quota(&self, rules: &Rules, now: i64) -> i64 {
        let day = day_number(self.started_ms, now);
        daily_quota(
            day,
            rules,
            self.max_per_day,
            self.status == Status::NeedsRecovery,
        )
    }
}

fn missing() -> ApiError {
    ApiError::not_found("That warm-up mailbox does not exist.")
}

/// Every mailbox of the pool, oldest first.
pub async fn all(records: &Records, org: &str) -> ApiResult<Vec<Mailbox>> {
    let rows = records.all(org, MODULE, &Map::new()).await?;
    Ok(rows.iter().map(Mailbox::from).collect())
}

pub async fn find(records: &Records, org: &str, id: &str) -> ApiResult<Mailbox> {
    records
        .get(org, MODULE, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .map(|r| Mailbox::from(&r))
        .ok_or_else(missing)
}

/// Changes a mailbox as it is now: `change` edits its values. A change made at the same moment by someone else is
/// not lost, the edit is made again on top of it.
pub async fn patch(
    records: &Records,
    org: &str,
    id: &str,
    actor: &Actor,
    change: impl Fn(&mut Map<String, Value>),
) -> ApiResult<Mailbox> {
    for _ in 0..4 {
        let Some(r) = records
            .get(org, MODULE, id)
            .await?
            .filter(|r| r.deleted_at.is_none())
        else {
            return Err(missing());
        };
        let mut values = r.values.clone();
        change(&mut values);
        if values == r.values {
            return Ok(Mailbox::from(&r));
        }
        match records
            .update(org, MODULE, id, &values, r.version, actor)
            .await?
        {
            Outcome::Done(done) => return Ok(Mailbox::from(&done)),
            Outcome::NotFound => return Err(missing()),
            Outcome::Conflict(_) => {}
        }
    }
    Err(ApiError::internal(&"the mailbox kept changing"))
}

/// Last 7 days of one mailbox's sent mail.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Week {
    pub sent: i64,
    pub inbox: i64,
    pub spam: i64,
    pub replies: i64,
}

/// What a person sees of a mailbox. `warmup` (what its Gmail connection may do for the warm-up) is told by [`super::mailboxes`].
pub fn show(m: &Mailbox, week: Week, plan: &Plan, now: i64) -> Value {
    let started = m.started_ms.map(iso);
    json!({
        "id": m.id, "email": m.email, "kind": m.kind.as_str(), "enabled": m.enabled, "status": m.status.as_str(),
        "connection": m.connection, "warmup": null,
        "health": m.health, "startedAt": started, "day": m.started_ms.map_or(0, |_| day_number(m.started_ms, now)),
        "todayQuota": if m.enabled { m.quota(&plan.rules(), now) } else { 0 },
        "maxPerDay": m.max_per_day, "replyRate": m.reply_rate, "languages": m.languages,
        "lastError": m.last_error, "lastErrorAt": m.last_error_at,
        "sent7d": week.sent, "inbox7d": week.inbox, "spam7d": week.spam, "replies7d": week.replies,
    })
}

/// The pool with what each mailbox did in the last week.
pub async fn list(records: &Records, org: &str, now: i64) -> ApiResult<Value> {
    let plan = super::settings::get(records, org).await?;
    let weeks = super::log::weeks(records, org, now - 7 * DAY_MS).await?;
    let boxes = all(records, org).await?;
    let items: Vec<Value> = boxes
        .iter()
        .map(|m| show(m, weeks.get(&m.id).copied().unwrap_or_default(), &plan, now))
        .collect();
    Ok(json!({ "items": items, "most": MAX_MAILBOXES, "plan": plan.json() }))
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct New {
    /// The id of the account, from list_warmup_accounts.
    pub connection: String,
    /// gmail for a mailbox that sends and receives, smtp for an email sender that only sends.
    pub kind: String,
}

/// Puts an account of Integrations in the pool. A Gmail mailbox must have given the warm-up its permission (`ready`);
/// an email sender needs none. One that is in it already (signed in again, perhaps) takes the new
/// connection and its problem is cleared.
pub async fn add(
    records: &Records,
    org: &str,
    provider: &dyn Provider,
    new: &New,
    actor: &Actor,
) -> ApiResult<Value> {
    let Some(kind) = Kind::parse(new.kind.trim()) else {
        return Err(routes::invalid(&[(
            "kind",
            "Choose gmail or smtp.".to_owned(),
        )]));
    };
    let accounts = provider.accounts(org, actor).await?;
    let list = if kind == Kind::Gmail {
        &accounts.gmail
    } else {
        &accounts.senders
    };
    let Some(account) = list.iter().find(|a| a.id == new.connection.trim()) else {
        let why = "Choose one of the accounts offered.".to_owned();
        return Err(routes::invalid(&[("connection", why)]));
    };
    if kind == Kind::Gmail && account.warmup.as_deref() != Some("ready") {
        let why = match account.warmup.as_deref() {
            Some("reauthorize") => "Warm-up needs permission again. Press Authorize again first.",
            _ => "Warm-up is not allowed for this mailbox yet. Press Authorize first.",
        };
        return Err(routes::invalid(&[("connection", why.to_owned())]));
    }
    let boxes = all(records, org).await?;
    let made = match boxes.iter().find(|m| m.email == account.address) {
        Some(m) if m.kind != kind => {
            let was = if m.kind == Kind::Gmail {
                "a Gmail mailbox"
            } else {
                "an email sender"
            };
            return Err(routes::invalid(&[(
                "connection",
                format!("This address is in the pool already, as {was}."),
            )]));
        }
        Some(m) => {
            let connection = account.id.clone();
            let was_wrong = m.status == Status::Error;
            patch(records, org, &m.id, actor, move |v| {
                v.insert("connection".into(), json!(connection));
                if was_wrong {
                    v.insert("status".into(), json!("paused"));
                    v.insert("enabled".into(), json!(false));
                    v.insert("lastError".into(), Value::Null);
                    v.insert("lastErrorAt".into(), Value::Null);
                }
            })
            .await?
        }
        None => {
            if boxes.len() >= MAX_MAILBOXES {
                return Err(routes::refuse(format!(
                    "The pool holds at most {MAX_MAILBOXES} mailboxes. Remove one first."
                )));
            }
            let values = json!({ "email": account.address, "kind": kind.as_str(), "enabled": false, "status": "paused",
                "connection": account.id });
            let values = values.as_object().cloned().unwrap_or_default();
            let r = records.create(org, MODULE, &values, None, actor).await?;
            Mailbox::from(&r)
        }
    };
    let plan = super::settings::get(records, org).await?;
    Ok(show(&made, Week::default(), &plan, now_ms()))
}

/// Warm-up on or off. Switching on starts the ramp from day 1 only the first time.
pub async fn set_enabled(
    records: &Records,
    org: &str,
    id: &str,
    enabled: bool,
    actor: &Actor,
) -> ApiResult<Value> {
    let m = find(records, org, id).await?;
    if enabled && m.status == Status::Error {
        return Err(routes::refuse(
            "Connect this mailbox again before switching warm-up on.",
        ));
    }
    let now = iso(now_ms());
    let first = m.started_ms.is_none();
    let m = patch(records, org, id, actor, |v| {
        v.insert("enabled".into(), json!(enabled));
        v.insert(
            "status".into(),
            json!(if enabled { "warming" } else { "paused" }),
        );
        v.insert("lastError".into(), Value::Null);
        v.insert("lastErrorAt".into(), Value::Null);
        if enabled {
            v.insert("resumedAt".into(), json!(now));
            if first {
                v.insert("startedAt".into(), json!(now));
            }
        }
    })
    .await?;
    let plan = super::settings::get(records, org).await?;
    let week = super::log::weeks(records, org, now_ms() - 7 * DAY_MS).await?;
    Ok(show(
        &m,
        week.get(&m.id).copied().unwrap_or_default(),
        &plan,
        now_ms(),
    ))
}

/// A mailbox's own limits; what is left out follows the plan.
#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct Limits {
    /// The most mails a day (0 to 100); empty follows the plan.
    pub max_per_day: Option<i64>,
    /// How many percent of the mails it receives it answers (0 to 100); empty follows the plan.
    pub reply_rate: Option<i64>,
    /// Codes of the languages its mails are written in; empty follows the plan.
    pub languages: Vec<String>,
}

pub async fn set_limits(
    records: &Records,
    org: &str,
    id: &str,
    limits: &Limits,
    actor: &Actor,
) -> ApiResult<Value> {
    find(records, org, id).await?;
    let known: Vec<String> = records
        .choices(org, MODULE, "languages")
        .into_iter()
        .map(|(v, _)| v)
        .collect();
    let mut errors = FieldErrors::new();
    if limits
        .max_per_day
        .is_some_and(|n| !(0..=PER_DAY_MAX).contains(&n))
    {
        errors.insert(
            "maxPerDay".into(),
            format!("Enter a whole number from 0 to {PER_DAY_MAX}."),
        );
    }
    if limits
        .reply_rate
        .is_some_and(|n| !(0..=RATE_MAX).contains(&n))
    {
        errors.insert(
            "replyRate".into(),
            format!("Enter a whole number from 0 to {RATE_MAX}."),
        );
    }
    if limits.languages.iter().any(|l| !known.contains(l)) {
        errors.insert("languages".into(), "Pick languages from the list.".into());
    }
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    let m = patch(records, org, id, actor, |v| {
        v.insert("maxPerDay".into(), json!(limits.max_per_day));
        v.insert("replyRate".into(), json!(limits.reply_rate));
        v.insert("languages".into(), json!(limits.languages));
    })
    .await?;
    let plan = super::settings::get(records, org).await?;
    let week = super::log::weeks(records, org, now_ms() - 7 * DAY_MS).await?;
    Ok(show(
        &m,
        week.get(&m.id).copied().unwrap_or_default(),
        &plan,
        now_ms(),
    ))
}

/// Takes a mailbox out of the pool, with its warm-up history. Its connection in Integrations stays.
pub async fn remove(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<Value> {
    let m = find(records, org, id).await?;
    records
        .set_deleted(org, MODULE, id, true, None, actor)
        .await?;
    let gone = super::log::forget(records, org, id).await?;
    Ok(json!({ "removed": true, "email": m.email, "logRows": gone }))
}

/// A mailbox that needs signing in to again: it stops until it is connected.
pub async fn stop_for_sign_in(
    records: &Records,
    org: &str,
    m: &Mailbox,
    why: &str,
    actor: &Actor,
) -> ApiResult<()> {
    let now = iso(now_ms());
    let why: String = why.chars().take(500).collect();
    patch(records, org, &m.id, actor, |v| {
        v.insert("status".into(), json!("error"));
        v.insert("lastError".into(), json!(why));
        v.insert("lastErrorAt".into(), json!(now));
    })
    .await
    .map(|_| ())
}
