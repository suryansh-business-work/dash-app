//! The messaging dashboards: what went out in a period against the one before it (per channel, day, category and
//! template), what it cost, why messages did not go, how the month stands against its target. And the watch for
//! messages that silently stop: waiting with nobody taking them, or every recent one refused.

use crate::{logs, outbox, routes, rules, secrets};
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::calendar;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

const MAX_DAYS: i64 = 366;
const DEFAULT_DAYS: i64 = 30;
/// A queued message nobody answered for this long is stuck.
const STUCK_MS: i64 = 15 * 60_000;
/// The currencies a call is priced in here.
const CURRENCIES: [&str; 4] = ["inr", "usd", "eur", "gbp"];
/// So many refusals in a row mean the channel is down, not the address.
const FAILING_RUN: usize = 3;

/// The days a dashboard covers (both included) as YYYY-MM-DD in UTC.
#[derive(Debug, Clone, PartialEq)]
pub struct Range {
    pub from: String,
    pub to: String,
}

impl Range {
    /// What was asked, checked; nothing asked is the last 30 days.
    pub fn parse(from: &str, to: &str, today: &str) -> ApiResult<Self> {
        let (from, to) = (from.trim(), to.trim());
        let to = if to.is_empty() { today } else { to };
        let mut errors = FieldErrors::new();
        let end = calendar::day_number(to);
        if end.is_none() {
            errors.insert("to".into(), "Enter a date".into());
        }
        let from = if from.is_empty() && end.is_some() {
            calendar::add_days(to, 1 - DEFAULT_DAYS)
        } else {
            from.to_owned()
        };
        match (calendar::day_number(&from), end) {
            (None, Some(_)) => {
                errors.insert("from".into(), "Enter a date".into());
            }
            (Some(a), Some(b)) if a > b => {
                errors.insert("from".into(), "The first day comes after the last".into());
            }
            (Some(a), Some(b)) if b - a >= MAX_DAYS => {
                errors.insert("from".into(), format!("At most {MAX_DAYS} days"));
            }
            _ => {}
        }
        if !errors.is_empty() {
            return Err(ApiError::invalid(errors));
        }
        Ok(Self {
            from,
            to: to.to_owned(),
        })
    }

    pub fn days(&self) -> i64 {
        calendar::each_day(&self.from, &self.to)
            .len()
            .try_into()
            .unwrap_or(i64::MAX)
    }

    fn before(&self) -> Self {
        Self {
            from: calendar::add_days(&self.from, -self.days()),
            to: calendar::add_days(&self.from, -1),
        }
    }

    fn holds(&self, day: &str) -> bool {
        self.from.as_str() <= day && day <= self.to.as_str()
    }

    /// The instants it covers, as a filter on `createdAt`.
    fn window(&self) -> Document {
        let start = |day: &str| {
            let ms = rules::millis(&format!("{day}T00:00:00Z")).unwrap_or(0);
            Bson::DateTime(DateTime::from_millis(ms))
        };
        doc! { "$gte": start(&self.from), "$lt": start(&calendar::add_days(&self.to, 1)) }
    }
}

/// One message as the dashboards read it.
#[derive(Debug, Clone, Default)]
struct Row {
    day: String,
    channel: String,
    category: String,
    template: String,
    status: String,
    error: String,
    cost: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub total: u64,
    /// The provider took it (delivered and read ones included).
    pub sent: u64,
    pub delivered: u64,
    pub read: u64,
    pub failed: u64,
    pub skipped: u64,
    /// Scheduled, queued or on hold.
    pub waiting: u64,
    pub cost: f64,
}

impl Counts {
    fn add(&mut self, r: &Row) {
        let s = r.status.as_str();
        self.total += 1;
        self.sent += u64::from(outbox::OUT.contains(&s));
        self.delivered += u64::from(matches!(s, "delivered" | "read"));
        self.read += u64::from(s == "read");
        self.failed += u64::from(s == "failed");
        self.skipped += u64::from(s == "skipped");
        self.waiting += u64::from(matches!(s, "scheduled" | "held") || secrets::on_its_way(s));
        self.cost = ((self.cost + r.cost) * 100.0).round() / 100.0;
    }

    fn with(&self, key: &str, value: &str) -> Value {
        let mut v = json!(self);
        v[key] = json!(value);
        v
    }
}

fn count<'a>(rows: impl Iterator<Item = &'a Row>) -> Counts {
    let mut c = Counts::default();
    rows.for_each(|r| c.add(r));
    c
}

/// Rows grouped by one of their texts, the busiest first.
fn grouped(rows: &[&Row], key: fn(&Row) -> &str, most: usize) -> Vec<Value> {
    let mut by: BTreeMap<&str, Counts> = BTreeMap::new();
    for r in rows {
        by.entry(key(r)).or_default().add(r);
    }
    let mut all: Vec<(&str, Counts)> = by.into_iter().filter(|(k, _)| !k.is_empty()).collect();
    all.sort_by(|a, b| b.1.total.cmp(&a.1.total).then_with(|| a.0.cmp(b.0)));
    all.truncate(most);
    all.into_iter().map(|(k, c)| c.with("key", k)).collect()
}

/// Why messages did not go, the most common reason first, each with what to do about it.
fn failures(rows: &[&Row]) -> Vec<Value> {
    let mut by: HashMap<&str, (logs::Advice, u64)> = HashMap::new();
    for r in rows
        .iter()
        .filter(|r| matches!(r.status.as_str(), "failed" | "skipped" | "held"))
    {
        if let Some(a) = logs::explain(&r.error) {
            by.entry(a.code).or_insert((a, 0)).1 += 1;
        }
    }
    let mut all: Vec<_> = by.into_values().collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.code.cmp(b.0.code)));
    all.into_iter()
        .map(|(a, n)| json!({ "code": a.code, "title": a.title, "advice": a.advice, "count": n }))
        .collect()
}

async fn rows(records: &Records, org: &str, channel: &str, range: &Range) -> ApiResult<Vec<Row>> {
    let mut filter = doc! {
        "orgId": org, "deletedAt": Bson::Null, "values.status": { "$nin": ["draft", "cancelled"] }, "createdAt": range.window(),
    };
    if !channel.is_empty() {
        filter.insert("values.channel", channel);
    }
    let mut cursor = records
        .coll("messages")
        .find(filter)
        .projection(doc! { "values.body": 0, "values.variables": 0 })
        .await?;
    let mut out = Vec::new();
    while cursor.advance().await? {
        let r = RecordView::from_doc(&cursor.deserialize_current()?);
        let t = |k: &str| rules::text(&r.values, k);
        out.push(Row {
            day: r.created_at.chars().take(10).collect(),
            channel: t("channel"),
            category: t("category"),
            template: t("template"),
            status: t("status"),
            error: t("error"),
            cost: rules::number(&r.values, "cost").unwrap_or(0.0),
        });
    }
    Ok(out)
}

/// How many rows of another log the period holds, and how many of them failed.
async fn other(records: &Records, org: &str, module: &str, range: &Range) -> ApiResult<Value> {
    let base = doc! { "orgId": org, "deletedAt": Bson::Null, "createdAt": range.window() };
    let mut failed = base.clone();
    failed.insert("values.status", "failed");
    let coll = records.coll(module);
    Ok(
        json!({ "total": coll.count_documents(base).await?, "failed": coll.count_documents(failed).await? }),
    )
}

/// The dashboard of every channel ("") or of one.
pub async fn dashboard(
    records: &Records,
    org: &str,
    channel: &str,
    range: &Range,
) -> ApiResult<Value> {
    if !channel.is_empty() && !outbox::CHANNELS.contains(&channel) {
        return Err(ApiError::bad_request(
            "channel must be email, sms or whatsapp.",
        ));
    }
    let before = range.before();
    let whole = Range {
        from: before.from.clone(),
        to: range.to.clone(),
    };
    let all = rows(records, org, channel, &whole).await?;
    let now: Vec<&Row> = all.iter().filter(|r| range.holds(&r.day)).collect();
    let daily: Vec<Value> = calendar::each_day(&range.from, &range.to)
        .iter()
        .map(|d| count(now.iter().copied().filter(|r| r.day == *d)).with("date", d))
        .collect();

    let today: String = rules::iso(routes::now_ms()).chars().take(10).collect();
    let month = Range {
        from: calendar::first_day_of(&today[..7]),
        to: today,
    };
    let mut targets = Vec::new();
    for c in outbox::CHANNELS
        .into_iter()
        .filter(|c| channel.is_empty() || channel == *c)
    {
        let goal = outbox::rules_of(records, org, c).await?.monthly_target;
        if goal > 0 {
            let sent = count(rows(records, org, c, &month).await?.iter()).sent;
            targets.push(json!({ "channel": c, "goal": goal, "sent": sent }));
        }
    }
    let others = if channel.is_empty() {
        json!({
            "slack": other(records, org, "slack-messages", range).await?,
            "otp": other(records, org, "otp-logs", range).await?,
            "calls": other(records, org, "calls", range).await?,
        })
    } else {
        Value::Null
    };
    Ok(json!({
        "channel": channel, "from": range.from, "to": range.to, "days": range.days(),
        "totals": count(now.iter().copied()),
        "previous": count(all.iter().filter(|r| before.holds(&r.day))),
        "daily": daily,
        "channels": grouped(&now, |r| &r.channel, 3),
        "categories": grouped(&now, |r| &r.category, 10),
        "templates": grouped(&now, |r| &r.template, 10),
        "failures": failures(&now),
        "targets": targets,
        "others": others,
        "alerts": health(records, org, channel).await?,
    }))
}

// ---- Messages that silently stop ----

/// What a person calls each watched log, and where it is kept.
const WATCHED: [(&str, &str, &str); 5] = [
    ("email", "Email", "messages"),
    ("sms", "SMS", "messages"),
    ("whatsapp", "WhatsApp", "messages"),
    ("slack", "Slack", "slack-messages"),
    ("otp", "OTP", "otp-logs"),
];

/// The channels that look dead right now: messages waiting a quarter of an hour with no answer, or the last ones
/// all refused. "" watches them all.
pub async fn health(records: &Records, org: &str, channel: &str) -> ApiResult<Vec<Value>> {
    let mut out = Vec::new();
    for (id, name, module) in WATCHED {
        if !channel.is_empty() && channel != id {
            continue;
        }
        let mut base = doc! { "orgId": org, "deletedAt": Bson::Null };
        if module == "messages" {
            base.insert("values.channel", id);
        }
        let coll = records.coll(module);
        let mut stuck = base.clone();
        stuck.insert(
            "values.status",
            doc! { "$in": ["queued", secrets::SENDING] },
        );
        let late = DateTime::from_millis(routes::now_ms() - STUCK_MS);
        stuck.insert("updatedAt", doc! { "$lt": late });
        // One that Integrations tries again later is not stuck.
        let soon = rules::iso(routes::now_ms() - STUCK_MS);
        stuck.insert(
            "$or",
            vec![
                doc! { "values.nextTryAt": Bson::Null },
                doc! { "values.nextTryAt": { "$lt": soon } },
            ],
        );
        let waiting = coll.count_documents(stuck.clone()).await?;
        if waiting > 0 {
            let oldest = coll.find_one(stuck).sort(doc! { "updatedAt": 1 }).await?;
            out.push(json!({
                "channel": id, "name": name, "kind": "stuck", "count": waiting,
                "since": oldest.map(|d| RecordView::from_doc(&d).updated_at),
                "reason": "Nothing took these messages for more than 15 minutes.",
                "advice": "Check that Integrations is running and has a working default connection for this channel.",
            }));
            continue;
        }
        base.insert(
            "values.status",
            doc! { "$in": ["sent", "delivered", "read", "verified", "failed"] },
        );
        let mut cursor = coll
            .find(base)
            .sort(doc! { "updatedAt": -1, "_id": -1 })
            .limit(20)
            .await?;
        let mut run: Vec<RecordView> = Vec::new();
        while cursor.advance().await? {
            let r = RecordView::from_doc(&cursor.deserialize_current()?);
            if rules::text(&r.values, "status") != "failed" {
                break;
            }
            run.push(r);
        }
        if run.len() >= FAILING_RUN {
            let reason = rules::text(&run[0].values, "error");
            let advice = logs::explain(&reason)
                .map_or("Open the log to see what the provider answered.", |a| {
                    a.advice
                });
            out.push(json!({
                "channel": id, "name": name, "kind": "failing", "count": run.len(),
                "since": run.last().map(|r| r.updated_at.clone()), "reason": reason, "advice": advice,
            }));
        }
    }
    Ok(out)
}

// ---- The life of a call ----

/// What Integrations reports about a call, as a line of the call's event log: (message, kind, level).
pub fn call_event(values: &Map<String, Value>) -> Option<(String, &'static str, &'static str)> {
    if rules::text(values, "channel") != "call" {
        return None;
    }
    let or = |key: &str, other: &str| {
        let v = rules::text(values, key);
        if v.is_empty() { other.to_owned() } else { v }
    };
    match step(values).as_str() {
        "agent-ringing" => Some(("The agent's phone rings".to_owned(), "status", "info")),
        "customer-ringing" => Some(("The customer's phone rings".to_owned(), "status", "info")),
        "talking" => Some(("Both are talking".to_owned(), "status", "info")),
        "priced" => Some((
            format!(
                "The call cost {} {}",
                rules::number(values, "cost").unwrap_or_default(),
                or("currency", "")
            ),
            "cost",
            "info",
        )),
        "initiated" => Some((
            format!("Call placed through {}", or("provider", "the carrier")),
            "placed",
            "info",
        )),
        "completed" => Some(("Call completed".to_owned(), "status", "info")),
        "failed" => {
            let text = format!("Call failed: {}", or("error", "no reason given"));
            Some((text.chars().take(200).collect(), "error", "error"))
        }
        _ => None,
    }
}

/// Where a call is: the step while it goes on, else its status, and `priced` once its cost is known.
pub fn step(values: &Map<String, Value>) -> String {
    let status = rules::text(values, "status");
    let phase = rules::text(values, "phase");
    if status == "initiated" && !phase.is_empty() {
        return phase;
    }
    if status == "completed" && rules::number(values, "cost").is_some() {
        return "priced".into();
    }
    status
}

/// What the carrier reported, on the call: that it rings or goes on, how long they talked and what it cost.
pub async fn follow(
    records: &Records,
    org: &str,
    call: RecordView,
    told: &Map<String, Value>,
) -> ApiResult<RecordView> {
    let mut news = Map::new();
    match step(told).as_str() {
        "agent-ringing" | "customer-ringing" => news.insert("status".into(), json!("ringing")),
        "talking" => news.insert("status".into(), json!("in-progress")),
        _ => None,
    };
    let from = rules::text(told, "fromNumber");
    if !from.is_empty() {
        news.insert("fromNumber".into(), json!(from));
    }
    // Until the carrier says how long they talked, it is the time the request took, never whole seconds.
    let ms = rules::number(told, "durationMs").filter(|ms| *ms > 0.0 && ms % 1000.0 == 0.0);
    if let Some(ms) = ms.filter(|_| rules::text(told, "status") == "completed") {
        news.insert("durationSeconds".into(), json!(ms / 1000.0));
    }
    if let Some(cost) = rules::number(told, "cost") {
        news.insert("cost".into(), json!(cost));
        let currency = rules::text(told, "currency").to_lowercase();
        if CURRENCIES.contains(&currency.as_str()) {
            news.insert("costCurrency".into(), json!(currency));
        }
    }
    let recording = rules::text(told, "recordingUrl");
    if !recording.is_empty() {
        news.insert("recordingUrl".into(), json!(recording));
    }
    change(records, org, call, &news).await
}

/// Writes news on a call, whoever else writes on it at the same time.
pub async fn change(
    records: &Records,
    org: &str,
    mut call: RecordView,
    news: &Map<String, Value>,
) -> ApiResult<RecordView> {
    for _ in 0..5 {
        // Reports may come late: a call that is over does not ring again.
        let over = ["completed", "failed"].contains(&rules::text(&call.values, "status").as_str());
        let mut values = call.values.clone();
        values.extend(
            news.clone()
                .into_iter()
                .filter(|(k, _)| !over || k != "status"),
        );
        if values == call.values {
            return Ok(call);
        }
        let actor = Actor::person("integrations@communications");
        let done = records.update(org, "calls", &call.id, &values, call.version, &actor);
        match done.await? {
            Outcome::Done(now) => return Ok(now),
            Outcome::Conflict(now) => call = now,
            Outcome::NotFound => return Ok(call),
        }
    }
    Ok(call)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_period() {
        let range = |from: &str, to: &str| Range {
            from: from.into(),
            to: to.into(),
        };
        let r = Range::parse("", "", "2026-12-18").unwrap();
        assert_eq!(r, range("2026-11-19", "2026-12-18"));
        assert_eq!(r.days(), 30);
        assert_eq!(r.before(), range("2026-10-20", "2026-11-18"));
        for (from, to) in [
            ("x", ""),
            ("", "x"),
            ("2026-12-02", "2026-12-01"),
            ("2024-01-01", "2026-01-01"),
        ] {
            assert!(Range::parse(from, to, "2026-12-18").is_err(), "{from} {to}");
        }
    }

    #[test]
    fn counts_groups_and_explains() {
        let row = |status: &str, template: &str, error: &str| Row {
            status: status.into(),
            template: template.into(),
            error: error.into(),
            cost: 0.1,
            ..Row::default()
        };
        let rows = [
            row("read", "a", ""),
            row("delivered", "a", ""),
            row("sent", "b", ""),
            row("failed", "a", "No default SMS connection"),
            row("skipped", "", "Opted out of marketing email"),
            row("held", "", "SMS sending is paused"),
            row("queued", "", ""),
        ];
        let c = count(rows.iter());
        assert_eq!((c.total, c.sent, c.delivered, c.read), (7, 3, 2, 1));
        assert_eq!((c.failed, c.skipped, c.waiting), (1, 1, 2));
        assert!((c.cost - 0.7).abs() < 1e-9);
        let refs: Vec<&Row> = rows.iter().collect();
        let t = grouped(&refs, |r| &r.template, 1);
        assert_eq!(t.len(), 1);
        assert_eq!((&t[0]["key"], &t[0]["total"]), (&json!("a"), &json!(3)));
        let codes: Vec<Value> = failures(&refs).iter().map(|f| f["code"].clone()).collect();
        assert_eq!(codes, ["no-connection", "opted-out", "paused"]);
    }

    #[test]
    fn tells_the_life_of_a_call() {
        let ev = |v: Value| call_event(v.as_object().unwrap());
        assert_eq!(ev(json!({ "channel": "sms", "status": "sent" })), None);
        assert_eq!(ev(json!({ "channel": "call", "status": "queued" })), None);
        let placed = ev(json!({ "channel": "call", "status": "initiated", "provider": "Twilio" }));
        assert_eq!(placed.unwrap().0, "Call placed through Twilio");
        let done = ev(json!({ "channel": "call", "status": "completed" }));
        assert_eq!(done.unwrap().1, "status");
        let failed = ev(json!({ "channel": "call", "status": "failed" }));
        assert_eq!(failed.unwrap().0, "Call failed: no reason given");
    }
}
