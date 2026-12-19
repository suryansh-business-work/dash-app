//! What Finance tells customers and payees. A notice is one `alert-messages` record (email, `queued`): the
//! Communications portal sends it and reports back, like the team's own alerts.

use crate::documents::{Desk, Paper, Party, Sum, sum_paper};
use crate::locks::hold;
use crate::routes::{obj, one, status_of};
use crate::rules::{number, text};
use mongodb::bson::DateTime;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::NewLink;
use portal_engine::money::money;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::json;

/// The public page of a payee's payment statement.
pub const STATEMENT: &str = "statement";

pub struct Notice<'a> {
    /// An option of `alert-messages.event`.
    pub event: &'a str,
    /// `<module>:<id>` of the record it is about.
    pub record: String,
    pub to: &'a str,
    pub subject: String,
    pub body: String,
    pub amount: Option<f64>,
}

/// Queues a notice, unless the same one (record, event and address) went out in the last `again_after` seconds;
/// without it, unless it ever did. One that failed does not stop a person from sending it again; it does stop a job, which
/// would try forever. Says whether it was queued.
pub async fn queue(
    records: &Records,
    org: &str,
    by: &str,
    n: Notice<'_>,
    again_after: Option<i64>,
) -> ApiResult<bool> {
    hold(records, org, &format!("notice:{}", n.record), async {
        let key = obj(
            json!({ "record": n.record, "event": n.event, "channel": "email", "to": n.to.trim() }),
        );
        let now = DateTime::now().timestamp_millis();
        let recent = records
            .all(org, "alert-messages", &key)
            .await?
            .iter()
            .any(|r| {
                again_after.is_none_or(|secs| {
                    status_of(r) != "failed"
                        && DateTime::parse_rfc3339_str(&r.created_at)
                            .is_ok_and(|at| now - at.timestamp_millis() < secs * 1000)
                })
            });
        if recent {
            return Ok(false);
        }
        let mut values = key;
        values.extend(obj(json!({
            "subject": n.subject.chars().take(200).collect::<String>(),
            "body": n.body, "amount": n.amount, "status": "queued",
        })));
        records
            .create(org, "alert-messages", &values, None, &Actor::person(by))
            .await?;
        Ok(true)
    })
    .await
}

/// The kind of document (`documents::KINDS`) a payee gets.
fn kind_of(r: &RecordView) -> String {
    let kind = text(&r.values, "kind").or_else(|| text(&r.values, "payeeType"));
    format!("payout-{}", kind.as_deref().unwrap_or("other"))
}

/// Who is paid, at which address, how much and with which bank reference, read off a payout, withdrawal or transfer.
fn payee_of(r: &RecordView) -> (String, String, f64, String) {
    let v = &r.values;
    let first = |keys: &[&str]| keys.iter().find_map(|k| text(v, k)).unwrap_or_default();
    let amount = ["approvedAmount", "amountRequested", "amount"]
        .iter()
        .map(|k| number(v, k))
        .find(|n| *n > 0.0)
        .unwrap_or(0.0);
    (
        first(&["payee", "recipient"]),
        first(&["payeeEmail", "recipientEmail"]),
        amount,
        first(&["utr", "payoutReference"]),
    )
}

/// The statement of a payment that was made (`subject`: `<module>:<id>`).
pub async fn statement(
    records: &Records,
    org: &str,
    desk: &Desk,
    subject: &str,
) -> ApiResult<Paper> {
    let gone = || ApiError::not_found("This statement is not available.");
    let (module, id) = subject
        .split_once(':')
        .filter(|(m, _)| matches!(*m, "payouts" | "withdrawals" | "transfers"))
        .ok_or_else(gone)?;
    let r = one(records, org, module, id).await?;
    if status_of(&r) != "paid" {
        return Err(gone());
    }
    let (name, email, amount, reference) = payee_of(&r);
    let what = text(&r.values, "description")
        .or_else(|| text(&r.values, "reason"))
        .unwrap_or_else(|| "Payment".into());
    let day = text(&r.values, "paidAt").unwrap_or_else(|| r.updated_at.clone());
    Ok(sum_paper(
        desk,
        &kind_of(&r),
        Party {
            name,
            email,
            ..Party::default()
        },
        &Sum {
            number: &reference,
            day: day.get(..10).unwrap_or_default(),
            what: &what,
            amount,
        },
    ))
}

/// Tells the payee what was decided about their money, when the organization has that on and the record has their
/// address. The decision is already saved: a notice that cannot be queued is logged, never an error.
pub async fn payee(records: &Records, org: &str, by: &str, module: &str, r: &RecordView) {
    if let Err(e) = try_payee(records, org, by, module, r).await {
        tracing::warn!(module, id = %r.id, error = %e.message, "payee not told");
    }
}

async fn try_payee(
    records: &Records,
    org: &str,
    by: &str,
    module: &str,
    r: &RecordView,
) -> ApiResult<bool> {
    let (name, to, amount, reference) = payee_of(r);
    let desk = crate::invoices::desk(records, org).await?;
    if to.is_empty() || !desk.docs.notify_payees {
        return Ok(false);
    }
    let cash = money(amount, &desk.currency);
    let reason = text(&r.values, "decisionReason").or_else(|| text(&r.values, "approvalReason"));
    let (event, subject, mut lines) = match status_of(r).as_str() {
        "approved" | "partially-approved" => (
            "payee-approved",
            format!("Your payment of {cash} is approved"),
            vec![format!(
                "Your payment of {cash} is approved. We will write again when it is sent."
            )],
        ),
        crate::wallets::IN_WALLET => (
            "payee-wallet",
            format!("{cash} is in your wallet"),
            vec![format!(
                "Your payment of {cash} is approved and in your wallet. You can withdraw it when you like."
            )],
        ),
        "rejected" => (
            "payee-rejected",
            "Your payment request was not approved".to_owned(),
            vec![format!("Your request for {cash} was not approved.")],
        ),
        "paid" => (
            "payee-paid",
            format!("We sent you {cash}"),
            vec![format!("We sent you {cash}.")],
        ),
        "failed" | "reversed" => (
            "payee-failed",
            format!("Your payment of {cash} did not go through"),
            vec![format!(
                "Your payment of {cash} did not go through. We are looking into it and will write again."
            )],
        ),
        _ => return Ok(false),
    };
    let record = format!("{module}:{}", r.id);
    if event == "payee-paid" {
        if !reference.is_empty() {
            lines.push(format!("Bank reference: {reference}"));
        }
        let link = records
            .links()
            .create(org, NewLink::new(STATEMENT, &record, by))
            .await?;
        lines.push(format!(
            "Your statement: {}",
            link.url.as_deref().unwrap_or_default()
        ));
    } else if let Some(why) = reason.filter(|_| event != "payee-failed") {
        lines.push(format!("Note: {why}"));
    }
    let note = desk.docs.template(&kind_of(r), &desk.tax).note;
    let body = letter(&name, &note, &lines, &desk);
    queue(
        records,
        org,
        by,
        Notice {
            event,
            record,
            to: &to,
            subject,
            body,
            amount: Some(amount),
        },
        None,
    )
    .await
}

/// A plain letter: a greeting, the organization's own words, the facts, and who it is from.
pub fn letter(name: &str, note: &str, lines: &[String], desk: &Desk) -> String {
    let mut parts = vec![format!("Hello {name},")];
    if !note.trim().is_empty() {
        parts.push(note.trim().to_owned());
    }
    parts.push(lines.join("\n"));
    let mut from = vec![desk.business()];
    from.extend(
        [&desk.docs.support_email, &desk.docs.support_phone]
            .into_iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()),
    );
    parts.push(from.join("\n"));
    parts.join("\n\n")
}
