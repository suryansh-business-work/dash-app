//! Alert rules (`alert-rules`) at work. Finance listens to its own record events; each one that is an alert event (a
//! withdrawal requested, a transfer failed, …) queues one `alert-messages` record per enabled rule for that event.
//! The Communications portal sends them (a reaction there turns each into a message or Slack message) and its
//! reactions report the result back onto the alert message.

use mongodb::bson::DateTime;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::money::money;
use portal_engine::records::{Actor, Records};
use serde_json::{Map, Value, json};

/// The own events alerts are raised from (the extension binds them).
pub const EVENTS: &[&str] = &[
    "finance.withdrawals.created",
    "finance.withdrawals.updated",
    "finance.transfers.updated",
    "finance.payouts.created",
    "finance.payroll.created",
    "finance.refunds.created",
    "finance.refunds.updated",
    "finance.failed-payments.created",
    "finance.expenses.created",
    "finance.salaries.updated",
];

/// One alert event, read off a record event.
#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    /// An option of `alert-rules.event`.
    pub event: &'static str,
    pub amount: Option<f64>,
    pub subject: String,
    pub body: String,
    /// `<module>:<id>` of the record it is about.
    pub record: String,
}

fn values(data: &Value) -> &Value {
    data.get("values").unwrap_or(&Value::Null)
}

fn text<'a>(data: &'a Value, key: &str) -> &'a str {
    values(data)
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
}

fn num(data: &Value, key: &str) -> Option<f64> {
    values(data).get(key).and_then(Value::as_f64)
}

/// Did this change set `field` to `value`?
fn changed_to(data: &Value, field: &str, value: &str) -> bool {
    text(data, field) == value
        && data
            .get("changed")
            .and_then(Value::as_array)
            .is_some_and(|c| c.iter().any(|k| k.as_str() == Some(field)))
}

/// The alert a record event raises, if any.
pub fn alert_of(kind: &str, data: &Value, currency: &str) -> Option<Alert> {
    let mut parts = kind.splitn(3, '.');
    let (_, module, action) = (parts.next()?, parts.next()?, parts.next()?);
    let title = data
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let (event, label, amount, detail): (&'static str, &str, Option<f64>, &str) =
        match (module, action) {
            ("withdrawals", "created") => (
                "withdrawal-requested",
                "A withdrawal is requested",
                num(data, "amountRequested"),
                "",
            ),
            ("withdrawals", "updated") if changed_to(data, "status", "failed") => (
                "withdrawal-failed",
                "A withdrawal payout failed",
                num(data, "approvedAmount").or_else(|| num(data, "amountRequested")),
                text(data, "failureReason"),
            ),
            ("transfers", "updated") if changed_to(data, "status", "failed") => (
                "transfer-failed",
                "A transfer failed",
                num(data, "amount"),
                text(data, "failureReason"),
            ),
            ("transfers", "updated") if changed_to(data, "status", "reversed") => (
                "payout-reversed",
                "The bank reversed a payout",
                num(data, "amount"),
                text(data, "failureReason"),
            ),
            ("payouts", "created") => (
                "release-submitted",
                "A payment release is submitted",
                num(data, "amountRequested"),
                text(data, "description"),
            ),
            ("payroll", "created") => (
                "payroll-approved",
                "HR approved a payroll run",
                num(data, "net"),
                "",
            ),
            ("refunds", "created")
                if text(data, "kind") == "cancellation" && text(data, "status") == "requested" =>
            {
                (
                    "cancellation-refund-due",
                    "A cancellation refund is due",
                    num(data, "amount"),
                    text(data, "reason"),
                )
            }
            ("refunds", "updated") if changed_to(data, "status", "failed") => (
                "refund-refused",
                "A refund failed",
                num(data, "amount"),
                text(data, "error"),
            ),
            ("failed-payments", "created") => (
                "payment-claim",
                "A customer claims a failed payment",
                num(data, "amount"),
                text(data, "error"),
            ),
            ("salaries", "updated") if changed_to(data, "status", "failed") => (
                "payroll-payout-failed",
                "A salary payout failed",
                None,
                text(data, "error"),
            ),
            ("expenses", "created") => (
                "expense-claim",
                "An expense was submitted",
                num(data, "amount"),
                text(data, "submittedBy"),
            ),
            _ => return None,
        };
    let id = data.get("id").and_then(Value::as_str)?;
    let mut body = format!("{label}: {title}.");
    if let Some(a) = amount {
        body.push_str(&format!("\nAmount: {}", money(a, currency)));
    }
    if !detail.trim().is_empty() {
        body.push_str(&format!("\n{}", detail.trim()));
    }
    Some(Alert {
        event,
        amount,
        subject: format!("{label}: {title}").chars().take(200).collect(),
        body,
        record: format!("{module}:{id}"),
    })
}

/// A rule goes where it can: an email address, a chosen Slack channel, a WhatsApp number.
pub fn check_rule(rule: &Map<String, Value>) -> ApiResult<()> {
    let word = |k: &str| rule.get(k).and_then(Value::as_str).unwrap_or_default();
    match crate::slack::destination_problem(word("channel"), word("destination")) {
        Some(why) => Err(crate::routes::one_error("destination", why)),
        None => Ok(()),
    }
}

/// Does an alert rule (its values) take this alert?
pub fn rule_takes(rule: &Map<String, Value>, alert: &Alert) -> bool {
    let enabled = rule.get("enabled").and_then(Value::as_bool).unwrap_or(true);
    let at_least = rule.get("minAmount").and_then(Value::as_f64);
    let big_enough = match (at_least, alert.amount) {
        (Some(min), Some(a)) => a >= min,
        _ => true,
    };
    enabled
        && rule.get("event").and_then(Value::as_str) == Some(alert.event)
        && big_enough
        && rule
            .get("destination")
            .and_then(Value::as_str)
            .is_some_and(|d| !d.trim().is_empty())
}

/// Queues the alert messages a Finance record event raises. Each rule alerts once per record and event, so a
/// repeated event queues nothing new.
pub async fn raise(records: &Records, ev: &Envelope) -> ApiResult<usize> {
    if ev.source != records.def.id || !EVENTS.contains(&ev.kind.as_str()) {
        return Ok(0);
    }
    let Some(alert) = alert_of(&ev.kind, &ev.data, &records.currency(&ev.org_id)) else {
        return Ok(0);
    };
    let by = if ev.actor.is_empty() {
        "finance@events"
    } else {
        &ev.actor
    };
    queue(records, &ev.org_id, by, &alert).await
}

/// How long after a test the same rule may send another one.
const TEST_EVERY_MS: i64 = 60_000;

/// Alerts about refunds that do not move on. Each refund alerts once per rule.
pub async fn stuck_refunds(records: &Records, org: &str) -> ApiResult<usize> {
    let before =
        portal_engine::calendar::add_days(&crate::rules::today(), -crate::orders::STUCK_DAYS);
    let currency = records.currency(org);
    let mut queued = 0;
    for status in ["requested", "processing"] {
        let waiting = Map::from_iter([("status".to_owned(), json!(status))]);
        for r in records.all(org, "refunds", &waiting).await? {
            let since = r
                .values
                .get("statusAt")
                .and_then(Value::as_str)
                .unwrap_or(&r.created_at);
            if since.get(..10).unwrap_or_default() > before.as_str() {
                continue;
            }
            let get = |k: &str| r.values.get(k).and_then(Value::as_str).unwrap_or_default();
            let amount = r.values.get("amount").and_then(Value::as_f64);
            let alert = Alert {
                event: "refund-stuck",
                amount,
                subject: format!("A refund is stuck: {}", get("reference")),
                body: format!(
                    "The refund {} to {} has been {status} since {}.\nAmount: {}",
                    get("reference"),
                    if get("customer").is_empty() {
                        "the customer"
                    } else {
                        get("customer")
                    },
                    since.get(..10).unwrap_or_default(),
                    money(amount.unwrap_or(0.0), &currency)
                ),
                record: format!("refunds:{}", r.id),
            };
            queued += queue(records, org, "finance@events", &alert).await?;
        }
    }
    Ok(queued)
}

/// Sends one rule's alert as a trial, so the team sees where it arrives. A second click within a minute sends nothing.
pub async fn test(records: &Records, org: &str, by: &str, id: &str) -> ApiResult<Value> {
    let rule = crate::routes::one(records, org, "alert-rules", id).await?;
    let word = |k: &str| crate::rules::text(&rule.values, k).unwrap_or_default();
    let (channel, to) = (word("channel"), word("destination"));
    crate::locks::hold(records, org, "alert-test", async {
        let key = Map::from_iter([("record".to_owned(), json!(format!("alert-rules:{id}")))]);
        let now = DateTime::now().timestamp_millis();
        let just_now = records
            .all(org, "alert-messages", &key)
            .await?
            .iter()
            .any(|m| {
                DateTime::parse_rfc3339_str(&m.created_at)
                    .is_ok_and(|at| now - at.timestamp_millis() < TEST_EVERY_MS)
            });
        if just_now {
            return Err(crate::routes::refuse(
                "A test went out a moment ago. Try again in a minute.",
            ));
        }
        let mut values = key;
        values.extend(crate::routes::obj(json!({
            "event": word("event"), "channel": channel, "to": to, "rule": word("name"), "status": "queued",
            "subject": format!("Test of the alert \"{}\"", word("name")),
            "body": "This is a test. Alerts of this rule arrive here. Nothing happened to any money.",
        })));
        let actor = Actor::person(by);
        let sent = records
            .create(org, "alert-messages", &values, None, &actor)
            .await?;
        Ok(json!({ "record": sent, "to": to, "channel": channel }))
    })
    .await
}

/// One message per enabled rule that takes the alert; a rule alerts once per record and event.
pub async fn queue(records: &Records, org: &str, by: &str, alert: &Alert) -> ApiResult<usize> {
    let rules = records
        .all(
            org,
            "alert-rules",
            &Map::from_iter([("event".to_owned(), json!(alert.event))]),
        )
        .await?;
    let actor = Actor::person(by);
    let mut queued = 0;
    for rule in rules.iter().filter(|r| rule_takes(&r.values, alert)) {
        let channel = rule
            .values
            .get("channel")
            .and_then(Value::as_str)
            .unwrap_or("email");
        let to = rule
            .values
            .get("destination")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let key = Map::from_iter([
            ("record".to_owned(), json!(alert.record)),
            ("event".to_owned(), json!(alert.event)),
            ("channel".to_owned(), json!(channel)),
            ("to".to_owned(), json!(to)),
        ]);
        if !records.all(org, "alert-messages", &key).await?.is_empty() {
            continue;
        }
        let mut values = key;
        values.insert("subject".into(), json!(alert.subject));
        values.insert("body".into(), json!(alert.body));
        values.insert("amount".into(), json!(alert.amount));
        values.insert(
            "rule".into(),
            rule.values.get("name").cloned().unwrap_or(Value::Null),
        );
        values.insert("status".into(), json!("queued"));
        records
            .create(org, "alert-messages", &values, None, &actor)
            .await?;
        queued += 1;
    }
    Ok(queued)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(values: Value, changed: &[&str]) -> Value {
        json!({ "id": "r1", "title": "Asha", "values": values, "changed": changed, "source": null })
    }

    #[test]
    fn reads_alert_events_off_record_events() {
        let a = alert_of(
            "finance.withdrawals.created",
            &data(json!({ "amountRequested": 2500.5 }), &["amountRequested"]),
            "INR",
        )
        .unwrap();
        assert_eq!(a.event, "withdrawal-requested");
        assert_eq!(a.amount, Some(2500.5));
        assert_eq!(a.record, "withdrawals:r1");
        assert_eq!(a.subject, "A withdrawal is requested: Asha");
        assert!(a.body.contains("₹2,500.50"));

        let failed = data(
            json!({ "status": "failed", "amount": 10, "failureReason": "Account closed" }),
            &["status"],
        );
        let t = alert_of("finance.transfers.updated", &failed, "INR").unwrap();
        assert_eq!(t.event, "transfer-failed");
        assert!(t.body.ends_with("Account closed"));
        // Failed before, changed something else: no new alert.
        let still = data(json!({ "status": "failed", "amount": 10 }), &["notes"]);
        assert!(alert_of("finance.transfers.updated", &still, "INR").is_none());
        let reversed = data(json!({ "status": "reversed", "amount": 10 }), &["status"]);
        assert_eq!(
            alert_of("finance.transfers.updated", &reversed, "INR")
                .unwrap()
                .event,
            "payout-reversed"
        );
        let refund = data(
            json!({ "kind": "cancellation", "status": "requested", "amount": 5 }),
            &["kind"],
        );
        assert_eq!(
            alert_of("finance.refunds.created", &refund, "INR")
                .unwrap()
                .event,
            "cancellation-refund-due"
        );
        let goodwill = data(json!({ "kind": "goodwill", "status": "requested" }), &[]);
        assert!(alert_of("finance.refunds.created", &goodwill, "INR").is_none());
        assert!(alert_of("finance.invoices.created", &refund, "INR").is_none());
        assert_eq!(
            alert_of(
                "finance.payroll.created",
                &data(json!({ "net": 9 }), &[]),
                "INR"
            )
            .unwrap()
            .event,
            "payroll-approved"
        );
    }

    #[test]
    fn rules_take_their_event_above_their_minimum() {
        let alert = Alert {
            event: "transfer-failed",
            amount: Some(500.0),
            subject: String::new(),
            body: String::new(),
            record: "transfers:1".into(),
        };
        let rule = |v: Value| v.as_object().unwrap().clone();
        assert!(rule_takes(
            &rule(json!({ "event": "transfer-failed", "destination": "#finance" })),
            &alert
        ));
        assert!(rule_takes(
            &rule(json!({ "event": "transfer-failed", "destination": "a@b.co", "minAmount": 500 })),
            &alert
        ));
        assert!(!rule_takes(
            &rule(json!({ "event": "transfer-failed", "destination": "a@b.co", "minAmount": 501 })),
            &alert
        ));
        assert!(!rule_takes(
            &rule(json!({ "event": "transfer-failed", "destination": "a@b.co", "enabled": false })),
            &alert
        ));
        assert!(!rule_takes(
            &rule(json!({ "event": "order-failed", "destination": "a@b.co" })),
            &alert
        ));
        assert!(!rule_takes(
            &rule(json!({ "event": "transfer-failed", "destination": " " })),
            &alert
        ));
    }
}
