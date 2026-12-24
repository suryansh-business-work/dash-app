//! Stops an AI call whose feature is switched off, or whose person, channel or portal used up its allowance. The AI
//! portal owns the switches, the limits and the priced usage log; it says each change as an event, and this keeps what
//! is needed to answer "may this call run?" without asking anybody. Every call to a model goes through here, so a
//! limit set there holds for every portal.
//!
//! The rules are the AI portal's own: the monthly budget of the whole organization comes first; then a call counts against its person, its channel and its portal, the first
//! allowance that is used up stops it, and all of them start again each day, week or month in the organization's
//! time zone. The allowance everybody has by default holds once the organization's limit settings were heard.

use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Database, IndexModel};
use portal_engine::calendar::{add_days, day_number, weekday};
use portal_engine::events::Envelope;
use portal_engine::tenancy;
use serde_json::{Map, Value, json};
use std::time::Duration;

/// Switches, limits and settings, one document per record of the AI portal.
const RULES: &str = "_ai_rules";
/// What each call cost, for as long as the longest period.
const SPENT: &str = "_ai_spent";
const KEEP_DAYS: u64 = 40;
const DAY_MS: i64 = 86_400_000;
/// The AI portal's modules the rules are in.
const MODULES: [&str; 3] = ["features", "limits", "limit-settings"];
/// All rules of an organization at once: the answer to this portal's question when it starts.
const SNAPSHOT: &str = "ai.rules.snapshot";
/// Channels with the default allowance; background work has none until somebody sets one.
const BUDGETED: &str = "portal";

/// A call that may not run, and why.
#[derive(Debug, PartialEq)]
pub struct Stopped {
    /// "feature" (switched off), "plan" (of the organization) or "limit".
    pub by: &'static str,
    pub message: String,
}

/// Who asks for what.
pub struct Call<'a> {
    pub org: &'a str,
    /// The portal's id and name: limits are written for either.
    pub portal: &'a str,
    pub portal_name: &'a str,
    pub feature: &'a str,
    pub person: &'a str,
}

pub fn bindings() -> Vec<String> {
    MODULES
        .iter()
        .flat_map(|m| ["created", "updated", "deleted", "restored"].map(|a| format!("ai.{m}.{a}")))
        .chain(["ai.usage.created", "ai.usage.updated", SNAPSHOT].map(str::to_owned))
        .collect()
}

pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    let of_org = IndexModel::builder().keys(doc! { "org": 1 }).build();
    db.collection::<Document>(RULES)
        .create_index(of_org)
        .await?;
    let spent = db.collection::<Document>(SPENT);
    let by_time = IndexModel::builder()
        .keys(doc! { "org": 1, "at": 1 })
        .build();
    spent.create_index(by_time).await?;
    let gone = IndexOptions::builder()
        .expire_after(Duration::from_secs(KEEP_DAYS * 86_400))
        .build();
    let gone = IndexModel::builder()
        .keys(doc! { "at": 1 })
        .options(gone)
        .build();
    spent.create_index(gone).await?;
    Ok(())
}

fn text(v: &Map<String, Value>, key: &str) -> String {
    let s = v.get(key).and_then(Value::as_str);
    s.unwrap_or_default().trim().to_owned()
}

fn num(v: &Map<String, Value>, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

fn flag(v: &Map<String, Value>, key: &str, default: bool) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn moment(s: &str) -> Option<DateTime> {
    DateTime::parse_rfc3339_str(s).ok()
}

/// Is the event one of the AI portal's that this keeps?
pub fn is_one(ev: &Envelope) -> bool {
    ev.source == "ai" && bindings().contains(&ev.kind)
}

/// Keeps a switch, a limit, the settings or what a call cost.
pub async fn hear(db: &Database, ev: &Envelope) -> Result<(), String> {
    if ev.kind == SNAPSHOT {
        let org = ev.data["org"].as_str().unwrap_or_default();
        let at = ev.data["at"].as_str().and_then(moment);
        let at = at.unwrap_or_else(DateTime::now);
        for r in ev.data["rules"].as_array().into_iter().flatten() {
            let (Some(module), Some(id)) = (r["module"].as_str(), r["id"].as_str()) else {
                continue;
            };
            let values = r["values"].as_object().cloned().unwrap_or_default();
            if MODULES.contains(&module) && !org.is_empty() {
                keep(db, org, module, id, &values, false, at).await?;
            }
        }
        return Ok(());
    }
    let mut parts = ev.kind.split('.').skip(1);
    let (module, action) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    let Some(id) = ev.data["id"].as_str() else {
        return Err("the event has no record id".into());
    };
    let values = ev.data["values"].as_object().cloned().unwrap_or_default();
    if module == "usage" {
        return spent(db, &ev.org_id, id, &values, &ev.occurred_at).await;
    }
    let at = moment(&ev.occurred_at).unwrap_or_else(DateTime::now);
    keep(db, &ev.org_id, module, id, &values, action == "deleted", at).await
}

async fn keep(
    db: &Database,
    org: &str,
    module: &str,
    id: &str,
    values: &Map<String, Value>,
    gone: bool,
    at: DateTime,
) -> Result<(), String> {
    let key = format!("{org}|{module}|{id}");
    let rule = doc! {
        "org": org,
        "module": module,
        "gone": gone,
        "values": kept(module, values).to_string(),
        "at": at,
    };
    let rules = db.collection::<Document>(RULES);
    // Events may come late or twice: an older one never takes back a newer one.
    let older = doc! { "_id": &key, "$or": [{ "at": { "$lte": at } }, { "at": Bson::Null }] };
    let res = rules
        .update_one(older, doc! { "$set": rule })
        .upsert(true)
        .await;
    match res {
        // The document is there, and newer.
        Err(e) if crate::store::duplicate(&e) => Ok(()),
        other => other.map(|_| ()).map_err(|e| e.to_string()),
    }
}

/// Only what the check reads.
fn kept(module: &str, values: &Map<String, Value>) -> Value {
    let keys: &[&str] = match module {
        "features" => &["key", "name", "enabled", "whenOff"],
        "limits" => &[
            "target",
            "scope",
            "limitUsd",
            "limitTokens",
            "unlimited",
            "blocked",
            "bonusUsd",
            "bonusPeriod",
        ],
        _ => &[
            "name",
            "enabled",
            "period",
            "defaultPersonUsd",
            "defaultPersonTokens",
            "defaultChannelUsd",
            "exemptFeatures",
            "utcOffsetMinutes",
            "monthlyBudgetUsd",
        ],
    };
    let few = values.iter().filter(|(k, _)| keys.contains(&k.as_str()));
    Value::Object(few.map(|(k, v)| (k.clone(), v.clone())).collect())
}

async fn spent(
    db: &Database,
    org: &str,
    id: &str,
    v: &Map<String, Value>,
    heard: &str,
) -> Result<(), String> {
    // A call that was stopped cost nothing.
    if text(v, "status") == "skipped" {
        return Ok(());
    }
    let at = moment(&text(v, "at"))
        .or_else(|| moment(heard))
        .unwrap_or_else(DateTime::now);
    let tokens = num(v, "tokensIn").unwrap_or(0.0) + num(v, "tokensOut").unwrap_or(0.0);
    let row = doc! {
        "org": org,
        "at": at,
        "person": text(v, "person").to_lowercase(),
        "channel": text(v, "channel"),
        "app": text(v, "app").to_lowercase(),
        "cost": num(v, "cost").unwrap_or(0.0),
        "tokens": tokens,
    };
    db.collection::<Document>(SPENT)
        .update_one(doc! { "_id": format!("{org}|{id}") }, doc! { "$set": row })
        .upsert(true)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/* ----------------------------------- time ---------------------------------- */

/// Monday 1 … Sunday 7.
fn day_of_week(day: &str) -> i64 {
    match weekday(day) {
        Some(0) | None => 7,
        Some(d) => i64::from(d),
    }
}

/// A period: its key as the AI portal writes it (`2026-12`, `2026-W49`, `2026-12-01`), its first day, and the first
/// day of the next.
#[derive(Debug, PartialEq)]
struct Period {
    key: String,
    first: String,
    next: String,
}

impl Period {
    fn of(kind: &str, today: &str) -> Self {
        match kind {
            "day" => Self {
                key: today.to_owned(),
                first: today.to_owned(),
                next: add_days(today, 1),
            },
            "week" => {
                // The week belongs to the year its Thursday falls in.
                let first = add_days(today, 1 - day_of_week(today));
                let thursday = add_days(&first, 3);
                let year = &thursday[0..4];
                let jan1 = day_number(&format!("{year}-01-01")).unwrap_or(0);
                let nth = (day_number(&thursday).unwrap_or(0) - jan1) / 7 + 1;
                Self {
                    key: format!("{year}-W{nth:02}"),
                    next: add_days(&first, 7),
                    first,
                }
            }
            _ => {
                let first = format!("{}-01", &today[0..7]);
                let in_next = add_days(&first, 31);
                Self {
                    key: today[0..7].to_owned(),
                    next: format!("{}-01", &in_next[0..7]),
                    first,
                }
            }
        }
    }
}

/* ----------------------------------- rules --------------------------------- */

/// The organization's switches, limits and settings.
#[derive(Default)]
struct Rules {
    features: Vec<Map<String, Value>>,
    limits: Vec<Map<String, Value>>,
    settings: Option<Map<String, Value>>,
}

async fn rules(db: &Database, org: &str) -> mongodb::error::Result<Rules> {
    let all = db.collection::<Document>(RULES);
    let mut rows = all.find(doc! { "org": org, "gone": false }).await?;
    let mut out = Rules::default();
    while let Some(d) = rows.try_next().await? {
        let json = d.get_str("values").unwrap_or_default();
        let values: Map<String, Value> = serde_json::from_str(json).unwrap_or_default();
        match d.get_str("module").unwrap_or_default() {
            "features" => out.features.push(values),
            "limits" => out.limits.push(values),
            _ if out.settings.is_none() || text(&values, "name") == "default" => {
                out.settings = Some(values);
            }
            _ => {}
        }
    }
    Ok(out)
}

/// The AI portal's key of a portal's prompt: `crm.lead.score`.
fn feature_key(portal: &str, prompt: &str) -> String {
    let full = if prompt.starts_with(&format!("{portal}.")) {
        prompt.to_owned()
    } else {
        format!("{portal}.{prompt}")
    };
    let letter = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c);
    let same = |c: char| if letter(c) { c } else { '-' };
    full.to_lowercase().chars().map(same).take(64).collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Who {
    Person,
    Channel,
    App,
}

/// What one allowance of a call is, and the rule somebody set for it.
struct Allowance<'a> {
    who: Who,
    /// The field and the values its calls are found by.
    field: &'static str,
    keys: Vec<String>,
    label: &'a str,
}

/// `(USD, tokens)` a period allows; None where there is no ceiling.
fn ceilings(
    who: Who,
    channel: &str,
    rule: Option<&Map<String, Value>>,
    settings: Option<&Map<String, Value>>,
    period: &str,
) -> (Option<f64>, Option<f64>) {
    if rule.is_some_and(|r| flag(r, "unlimited", false)) {
        return (None, None);
    }
    let default = |key: &str| settings.map(|s| num(s, key).unwrap_or(5.0));
    let usd = match who {
        Who::Person => default("defaultPersonUsd"),
        Who::Channel if channel == BUDGETED => default("defaultChannelUsd"),
        _ => None,
    };
    let usd = rule.and_then(|r| num(r, "limitUsd")).or(usd);
    let bonus = rule
        .filter(|r| text(r, "bonusPeriod") == period)
        .and_then(|r| num(r, "bonusUsd"))
        .unwrap_or(0.0);
    let tokens = settings
        .filter(|_| who == Who::Person)
        .and_then(|s| num(s, "defaultPersonTokens"))
        .filter(|n| *n >= 1.0);
    (
        usd.map(|u| u + bonus),
        rule.and_then(|r| num(r, "limitTokens")).or(tokens),
    )
}

/// "12,345".
fn thousands(n: f64) -> String {
    let digits = format!("{:.0}", n.abs());
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

impl Allowance<'_> {
    fn blocked(&self) -> String {
        match self.who {
            Who::Person => "AI usage is switched off for your account. Ask an admin.".into(),
            _ => format!("AI usage is switched off for {}.", self.label),
        }
    }

    fn used_up(&self, limit: &str, next: &str) -> String {
        let whose = match self.who {
            Who::Person => "Your".to_owned(),
            _ => format!("The {}", self.label),
        };
        format!(
            "{whose} AI usage limit of {limit} is used up. It starts again on {next}. An admin can raise it in the AI portal."
        )
    }

    /// `(USD, tokens)` used since `from`.
    async fn used(
        &self,
        db: &Database,
        org: &str,
        from: DateTime,
    ) -> mongodb::error::Result<(f64, f64)> {
        let mut of = doc! { "org": org, "at": { "$gte": from } };
        of.insert(self.field, doc! { "$in": &self.keys });
        cost_since(db, of).await
    }
}

/// What the organization paid for AI since `from`. People's own AI apps run on their own subscriptions.
async fn spent_since(db: &Database, org: &str, from: DateTime) -> mongodb::error::Result<f64> {
    let of = doc! { "org": org, "at": { "$gte": from }, "channel": { "$ne": "own-ai-app" } };
    let sum = doc! { "_id": Bson::Null, "cost": { "$sum": "$cost" } };
    let mut rows = db
        .collection::<Document>(SPENT)
        .aggregate([doc! { "$match": of }, doc! { "$group": sum }])
        .await?;
    let row = rows.try_next().await?.unwrap_or_default();
    Ok((row.get_f64("cost").unwrap_or(0.0) * 1e6).round() / 1e6)
}

/// May this call run? None when it may.
pub async fn check(db: &Database, call: &Call<'_>) -> Result<Option<Stopped>, String> {
    let now = DateTime::now().timestamp_millis();
    stops(db, call, now).await.map_err(|e| e.to_string())
}

/// What to say when the DashApp plan of the organization allows no more AI this month. Nobody inside it can lift this
/// one, and it holds for exempt features too. The apps people bring themselves cost it nothing.
async fn plan_cap(
    db: &Database,
    org: &str,
    today: &str,
    shift: i64,
) -> mongodb::error::Result<Option<String>> {
    let plan = tenancy::plan(db, org).await?;
    let Some((name, cap)) = plan.and_then(|p| Some((p.name, p.ai_monthly_usd?))) else {
        return Ok(None);
    };
    let month = Period::of("month", today);
    let from = day_number(&month.first).unwrap_or(0) * DAY_MS - shift;
    let used = cost_since(
        db,
        doc! { "org": org, "at": { "$gte": DateTime::from_millis(from) }, "channel": { "$ne": "own-ai-app" } },
    )
    .await?
    .0;
    Ok((used >= cap).then(|| {
        format!(
            "The AI usage of the {name} plan (${cap:.2} a month) is used up. It starts again on {}. An owner or admin can change the plan under My organizations, Plan.",
            month.next
        )
    }))
}

/// `(USD, tokens)` of the calls `of` finds.
async fn cost_since(db: &Database, of: Document) -> mongodb::error::Result<(f64, f64)> {
    let sum =
        doc! { "_id": Bson::Null, "cost": { "$sum": "$cost" }, "tokens": { "$sum": "$tokens" } };
    let mut rows = db
        .collection::<Document>(SPENT)
        .aggregate([doc! { "$match": of }, doc! { "$group": sum }])
        .await?;
    let row = rows.try_next().await?.unwrap_or_default();
    let n = |k: &str| row.get_f64(k).unwrap_or(0.0);
    // Cents added up as floating point: 4.999999999 of 5 is all of it.
    Ok(((n("cost") * 1e6).round() / 1e6, n("tokens")))
}

async fn stops(
    db: &Database,
    call: &Call<'_>,
    now: i64,
) -> mongodb::error::Result<Option<Stopped>> {
    let rules = rules(db, call.org).await?;
    let names = [
        feature_key(call.portal_name, call.feature),
        feature_key(call.portal, call.feature),
    ];
    let feature = rules
        .features
        .iter()
        .find(|f| names.contains(&text(f, "key")));
    if let Some(f) = feature.filter(|f| !flag(f, "enabled", true)) {
        let own = text(f, "whenOff");
        return Ok(Some(Stopped {
            by: "feature",
            message: if own.is_empty() {
                format!("{} is switched off in the AI portal.", text(f, "name"))
            } else {
                own
            },
        }));
    }
    let settings = rules.settings.as_ref();
    #[allow(clippy::cast_possible_truncation)]
    let offset = settings
        .and_then(|s| num(s, "utcOffsetMinutes"))
        .map_or(330, |n| n.round() as i64)
        .clamp(-12 * 60, 14 * 60);
    let shift = offset * 60_000;
    let today = add_days("1970-01-01", (now + shift).div_euclid(DAY_MS));
    if let Some(message) = plan_cap(db, call.org, &today, shift).await? {
        return Ok(Some(Stopped {
            by: "plan",
            message,
        }));
    }
    let exempt = settings
        .and_then(|s| s.get("exemptFeatures"))
        .and_then(Value::as_array)
        .is_some_and(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .any(|k| names.iter().any(|n| n == k))
        });
    if exempt || settings.is_some_and(|s| !flag(s, "enabled", true)) {
        return Ok(None);
    }
    let kind = settings.map(|s| text(s, "period")).unwrap_or_default();
    let period = Period::of(&kind, &today);
    let from = day_number(&period.first).unwrap_or(0) * DAY_MS - shift;
    let from = DateTime::from_millis(from);

    if let Some(limit) = settings.and_then(|s| num(s, "monthlyBudgetUsd")) {
        let month = Period::of("month", &today);
        let from = day_number(&month.first).unwrap_or(0) * DAY_MS - shift;
        if spent_since(db, call.org, DateTime::from_millis(from)).await? >= limit {
            return Ok(Some(Stopped {
                by: "limit",
                message: format!(
                    "The AI budget of your organization for this month, ${limit:.2}, is used up. AI starts again on {}, or when an owner or admin raises the budget.",
                    month.next
                ),
            }));
        }
    }

    let person = call.person.trim().to_lowercase();
    let channel = if person.is_empty() {
        "system"
    } else {
        BUDGETED
    };
    let one = |who, field, keys, label| Allowance {
        who,
        field,
        keys,
        label,
    };
    let mut all = Vec::new();
    if !person.is_empty() {
        all.push(one(Who::Person, "person", vec![person], ""));
    }
    let what = if channel == BUDGETED {
        "portals"
    } else {
        "background work"
    };
    all.push(one(Who::Channel, "channel", vec![channel.to_owned()], what));
    let app = vec![call.portal_name.to_lowercase(), call.portal.to_lowercase()];
    all.push(one(Who::App, "app", app, call.portal_name));

    for a in &all {
        let rule = rules.limits.iter().find(|r| {
            text(r, "scope") == a.field && a.keys.contains(&text(r, "target").to_lowercase())
        });
        let stopped = |message: String| {
            Ok(Some(Stopped {
                by: "limit",
                message,
            }))
        };
        if rule.is_some_and(|r| flag(r, "blocked", false)) {
            return stopped(a.blocked());
        }
        let (usd, tokens) = ceilings(a.who, channel, rule, settings, &period.key);
        if usd.is_none() && tokens.is_none() {
            continue;
        }
        let used = a.used(db, call.org, from).await?;
        if let Some(limit) = usd.filter(|l| used.0 >= *l) {
            return stopped(a.used_up(&format!("${limit:.2}"), &period.next));
        }
        if let Some(limit) = tokens.filter(|l| used.1 >= *l) {
            let limit = format!("{} tokens", thousands(limit));
            return stopped(a.used_up(&limit, &period.next));
        }
    }
    Ok(None)
}

/// What an AI connection's diagnostics say about the limits: how many switches are off, and how many limits are kept.
pub async fn known(db: &Database, org: &str) -> mongodb::error::Result<Value> {
    let r = rules(db, org).await?;
    let off = r.features.iter().filter(|f| !flag(f, "enabled", true));
    Ok(json!({
        "off": off.map(|f| text(f, "name")).collect::<Vec<_>>(),
        "limits": r.limits.len(),
        "on": r.settings.as_ref().is_some_and(|s| flag(s, "enabled", true)),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periods_are_the_ai_portals() {
        let p = |kind: &str, day: &str| {
            let p = Period::of(kind, day);
            (p.key, p.first, p.next)
        };
        let of = |a: &str, b: &str, c: &str| (a.to_owned(), b.to_owned(), c.to_owned());
        assert_eq!(
            p("month", "2026-12-19"),
            of("2026-12", "2026-12-01", "2027-01-01")
        );
        assert_eq!(
            p("", "2026-02-28"),
            of("2026-02", "2026-02-01", "2026-03-01")
        );
        assert_eq!(
            p("day", "2026-12-31"),
            of("2026-12-31", "2026-12-31", "2027-01-01")
        );
        // 2027-01-01 is a Friday: still the last week of 2026.
        assert_eq!(
            p("week", "2027-01-01"),
            of("2026-W53", "2026-12-28", "2027-01-04")
        );
        assert_eq!(
            p("week", "2026-12-06"),
            of("2026-W49", "2026-11-30", "2026-12-07")
        );
    }

    #[test]
    fn features_are_named_as_the_ai_portal_names_them() {
        assert_eq!(feature_key("CRM", "score.user"), "crm.score.user");
        assert_eq!(feature_key("crm", "crm.score"), "crm.score");
        assert_eq!(feature_key("AI Agents", "Reply!"), "ai-agents.reply-");
        assert_eq!(thousands(1_234_567.0), "1,234,567");
        assert_eq!(thousands(12.0), "12");
    }
}
