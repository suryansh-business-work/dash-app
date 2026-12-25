//! "Money was taken but my order did not go through": a customer says so in the Client portal, and a failed-payment
//! case opens here, once for each claim and never two open ones for the same payment. The team reads what the customer
//! wrote, checks the payment and decides; every later step goes out as `finance.failed-payments.updated`, with the
//! claim as its source, so the Client portal shows the customer how it ends.

use crate::billing::{major, minor};
use crate::intake::BY;
use crate::locks::hold;
use crate::routes::{log_line, obj, opt_text, save, status_of};
use crate::rules::{now_rfc3339, number, text};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Map, Value, json};

pub const EVENT: &str = "client.payment-claims.created";
const SOURCE: &str = "client.payment-claims:";
/// What a claim may ask for at most.
const MOST: f64 = 1_000_000_000.0;

fn word(v: &Map<String, Value>, key: &str, most: usize) -> String {
    let t = text(v, key).unwrap_or_default();
    t.trim().chars().take(most).collect()
}

/// The customer's own payment with the reference they typed: ours, the bank's or the gateway's.
async fn named(
    records: &Records,
    org: &str,
    email: &str,
    reference: &str,
) -> ApiResult<Option<RecordView>> {
    if reference.is_empty() {
        return Ok(None);
    }
    for key in ["reference", "bankReference", "gatewayOrderId"] {
        let want = obj(json!({ key: reference }));
        let mut found = records.all(org, "payments", &want).await?;
        found.retain(|p| {
            text(&p.values, "customerEmail").is_some_and(|e| e.eq_ignore_ascii_case(email))
        });
        if let Some(p) = found.pop() {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

pub async fn take(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let org = ev.org_id.as_str();
    let id = ev.data["id"].as_str().unwrap_or_default();
    let v = obj(ev.data["values"].clone());
    let email = word(&v, "email", 200).to_lowercase();
    let reference = word(&v, "reference", 100);
    let asked = major(minor(number(&v, "amount")));
    if ev.source != "client"
        || !(1..=100).contains(&id.len())
        || !crate::documents::is_email(&email)
        || !(0.0..=MOST).contains(&asked)
    {
        tracing::warn!(org, source = %ev.source, "a payment claim that says too little is dropped");
        return Ok(());
    }
    let source = format!("{SOURCE}{id}");
    hold(records, org, &format!("claim:{email}"), async {
        if records
            .find_by_source(org, "failed-payments", &source)
            .await?
            .is_some()
        {
            return Ok(());
        }
        let payment = named(records, org, &email, &reference).await?;
        let mut said = word(&v, "message", 1000);
        if payment.is_none() && !reference.is_empty() {
            said = format!("{said} (their reference: {reference})").trim().to_owned();
        }
        if let Some(p) = &payment {
            let same = obj(json!({ "payment": p.id }));
            let open = records.all(org, "failed-payments", &same).await?;
            if let Some(c) = open.iter().find(|c| status_of(c) == "open") {
                // One case for one payment: what they add goes on its log.
                let set = obj(json!({
                    "log": log_line(c, &email, "the customer wrote again", &said),
                }));
                save(records, org, "failed-payments", c, set, BY).await?;
                return Ok(());
            }
        }
        let amount = payment.as_ref().map_or(asked, |p| number(&p.values, "total"));
        let values = obj(json!({
            "customer": Some(word(&v, "name", 120)).filter(|n| !n.is_empty()).unwrap_or_else(|| email.clone()),
            "customerEmail": email, "payment": payment.as_ref().map(|p| p.id.clone()), "amount": amount,
            "error": opt_text(&said), "verification": "pending", "mode": "refundable", "status": "open",
            "ticketNo": opt_text(&word(&v, "ticket", 60)),
            "log": json!([{
                "at": now_rfc3339(), "by": email, "action": "asked in the client portal", "note": opt_text(&said),
            }]).to_string(),
        }));
        let values = crate::rules::stamped("failed-payments", values, None);
        records
            .create(org, "failed-payments", &values, Some(source.clone()), &Actor::person(BY))
            .await?;
        Ok(())
    })
    .await
}
