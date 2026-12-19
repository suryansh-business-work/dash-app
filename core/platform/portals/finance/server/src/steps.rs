//! The steps of a payment, kept as they happen: made, received, failed, refunded. Finance listens to its own payment
//! events, so a step is kept however the payment came in, and each event counts once. A step that waits too long is
//! stuck. What failed or waits says how it can be tried again (`retry`): the receipt is sent again, the gateway is asked
//! what became of the payment, a refund that failed is sent again. The same try twice at once counts once.

use crate::gateway::{self, Keys, Question, ToSend};
use crate::invoices::matches_of;
use crate::locks::is_duplicate;
use crate::orders::STUCK_DAYS;
use crate::payments;
use crate::routes::{check, log_line, obj, one, one_error, refuse, save, status_of};
use crate::rules::{self, text};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

const STEPS: &str = "_payment_steps";
/// The ways to try again; a refund's is this and its id.
const RECEIPT: &str = "receipt";
const ASK: &str = "ask";
const REFUND: &str = "refund:";

/// The step a payment's status stands for.
fn step_of(status: &str) -> Option<&'static str> {
    Some(match status {
        "pending" => "made",
        "success" => "received",
        "failed" => "failed",
        "partially-refunded" | "refunded" => "refunded",
        _ => return None,
    })
}

/// Keeps the step a payment event stands for, when its status (or what was refunded) changed.
pub async fn keep(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let made = ev.kind == "finance.payments.created";
    if !made && ev.kind != "finance.payments.updated" {
        return Ok(());
    }
    let moved = ev.data["changed"].as_array().is_some_and(|c| {
        c.iter()
            .any(|k| matches!(k.as_str(), Some("status" | "refundedAmount")))
    });
    let v = &ev.data["values"];
    let (Some(id), Some(step)) = (
        ev.data["id"].as_str(),
        step_of(v["status"].as_str().unwrap_or_default()),
    ) else {
        return Ok(());
    };
    if !made && !moved {
        return Ok(());
    }
    let coll: Collection<Document> = records.db.collection(STEPS);
    let amount = if step == "refunded" {
        &v["refundedAmount"]
    } else {
        &v["total"]
    };
    let kept = coll
        .insert_one(doc! {
            "_id": &ev.id, "orgId": &ev.org_id, "payment": id, "step": step, "at": &ev.occurred_at,
            "by": &ev.actor, "amount": amount.as_f64(), "why": v["error"].as_str().filter(|_| step == "failed"),
        })
        .await;
    match kept {
        Err(e) if !is_duplicate(&e) => Err(e.into()),
        _ => Ok(()),
    }
}

/// Keeps that the customer's bank holds the money of a payment: it is here only once the gateway takes it.
pub async fn authorised(
    records: &Records,
    org: &str,
    payment: &str,
    key: &str,
    at: &str,
    amount: f64,
) -> ApiResult<()> {
    let coll: Collection<Document> = records.db.collection(STEPS);
    let step = doc! {
        "_id": key, "orgId": org, "payment": payment, "step": "authorised", "at": at, "by": crate::intake::BY,
        "amount": amount, "why": null,
    };
    match coll.insert_one(step).await {
        Err(e) if !is_duplicate(&e) => Err(e.into()),
        _ => Ok(()),
    }
}

/// Since when a payment waits, when that is too long.
pub fn stuck_since(p: &RecordView) -> Option<String> {
    let since = text(&p.values, "statusAt").unwrap_or_else(|| p.created_at.clone());
    let limit = add_days(&rules::today(), -STUCK_DAYS);
    let late = status_of(p) == "pending" && since.get(..10).unwrap_or_default() <= limit.as_str();
    late.then_some(since)
}

/// Where a payment stands: the steps kept, then what follows a payment (its invoice, its receipt), each done, waiting
/// or failed.
pub async fn of(records: &Records, org: &str, p: &RecordView) -> ApiResult<Value> {
    let coll: Collection<Document> = records.db.collection(STEPS);
    let kept: Vec<Document> = coll
        .find(doc! { "orgId": org, "payment": &p.id })
        .sort(doc! { "at": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?;
    let mut steps: Vec<Value> = kept
        .iter()
        .map(|d| {
            let t = |k: &str| d.get_str(k).ok();
            let state = if t("step") == Some("failed") {
                "failed"
            } else {
                "done"
            };
            json!({
                "step": t("step"), "state": state, "at": t("at"), "by": t("by"), "why": t("why"),
                "amount": d.get_f64("amount").ok(),
            })
        })
        .collect();
    // The gateway may know more than we heard, when it knows the payment at all.
    let ask = text(&p.values, "gatewayPaymentId").map(|_| ASK);
    match status_of(p).as_str() {
        "pending" => {
            let state = if stuck_since(p).is_some() {
                "stuck"
            } else {
                "waiting"
            };
            steps.push(json!({ "step": "received", "state": state, "retry": ask }));
        }
        "failed" => {
            let last = steps.iter_mut().rev().find(|s| s["step"] == "failed");
            match last {
                Some(last) => last["retry"] = json!(ask),
                // A payment from before its steps were kept.
                None => steps.push(json!({
                    "step": "failed", "state": "failed", "why": text(&p.values, "error"), "retry": ask,
                })),
            }
        }
        _ => {
            steps.extend(after(records, org, p).await?);
            steps.extend(failed_refunds(records, org, p).await?);
        }
    }
    Ok(json!({ "steps": steps, "stuckSince": stuck_since(p) }))
}

/// What follows money that came in.
async fn after(records: &Records, org: &str, p: &RecordView) -> ApiResult<Vec<Value>> {
    let matched = matches_of(records, org, "payment", &p.id).await?;
    let invoice = match matched.first() {
        Some(m) => json!({ "step": "matched", "state": "done", "at": m.at, "by": m.by }),
        None => json!({ "step": "matched", "state": "waiting" }),
    };
    let about = obj(json!({ "record": format!("payments:{}", p.id), "event": "receipt" }));
    let sent = records.all(org, "alert-messages", &about).await?;
    let last = sent.iter().max_by(|a, b| a.created_at.cmp(&b.created_at));
    let receipt = match last {
        None => json!({ "step": "receipt", "state": "waiting" }),
        Some(m) => {
            let state = match status_of(m).as_str() {
                "sent" => "done",
                "failed" => "failed",
                _ => "waiting",
            };
            json!({
                "step": "receipt", "state": state, "at": m.created_at, "by": m.created_by,
                "why": text(&m.values, "error"), "retry": (state == "failed").then_some(RECEIPT),
            })
        }
    };
    Ok(vec![invoice, receipt])
}

/// The refunds of a payment the gateway could not send. One that goes back another way is paid by hand, not retried.
async fn failed_refunds(records: &Records, org: &str, p: &RecordView) -> ApiResult<Vec<Value>> {
    let key = obj(json!({ "payment": p.id, "status": "failed", "mode": "to-source" }));
    let all = records.all(org, "refunds", &key).await?;
    Ok(all
        .iter()
        .map(|r| {
            json!({
                "step": "refund", "state": "failed", "at": text(&r.values, "statusAt"), "by": null,
                "why": text(&r.values, "error"), "amount": rules::number(&r.values, "amount"),
                "retry": format!("{REFUND}{}", r.id),
            })
        })
        .collect())
}

/// Which steps to try again.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Retry {
    /// The `retry` of each step, as payment_detail gives them; empty for every step that can be tried again.
    pub steps: Vec<String>,
}

/// Tries steps of a payment again. One that does not work does not stop the others; tried alone, it says why.
pub async fn retry(
    records: &Records,
    keys: &Keys,
    org: &str,
    by: &str,
    id: &str,
    r: &Retry,
) -> ApiResult<Value> {
    let p = one(records, org, "payments", id).await?;
    let now = of(records, org, &p).await?;
    let offered: Vec<String> = now["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["retry"].as_str().map(str::to_owned))
        .collect();
    if offered.is_empty() || r.steps.iter().any(|s| !offered.contains(s)) {
        return Err(refuse(
            "There is nothing left to try again here. Reload to see where the payment stands.",
        ));
    }
    let mut wanted = if r.steps.is_empty() {
        offered
    } else {
        r.steps.clone()
    };
    wanted.sort();
    wanted.dedup();
    let mut failed = Vec::new();
    for s in &wanted {
        match once_more(records, keys, org, by, &p, s).await {
            Ok(()) => {}
            Err(e) if wanted.len() == 1 => return Err(e),
            Err(e) => failed.push(json!({ "step": s, "why": e.message })),
        }
    }
    Ok(json!({ "tried": wanted.len() - failed.len(), "failed": failed }))
}

async fn once_more(
    records: &Records,
    keys: &Keys,
    org: &str,
    by: &str,
    p: &RecordView,
    step: &str,
) -> ApiResult<()> {
    if let Some(refund) = step.strip_prefix(REFUND) {
        let s = ToSend {
            module: "refunds".into(),
            ids: vec![refund.to_owned()],
        };
        return gateway::send_all(records, keys, org, by, &s)
            .await
            .map(|_| ());
    }
    if step == ASK {
        let q = Question {
            module: "payments".into(),
            id: p.id.clone(),
        };
        return gateway::ask(records, org, by, &q).await.map(|_| ());
    }
    if payments::send_receipt(records, org, by, p).await? {
        return Ok(());
    }
    Err(refuse(
        "A receipt went out a moment ago, or the payment has no email address.",
    ))
}

/// What became of a payment that waits.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Outcome {
    /// received or failed.
    pub outcome: String,
    /// The bank's or gateway's reference; needed for received.
    pub reference: String,
    /// How you know; kept on the payment.
    pub note: String,
}

/// Ends the wait of a payment by hand, after a person looked at the bank or the gateway.
pub async fn settle(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    o: &Outcome,
) -> ApiResult<Value> {
    let p = one(records, org, "payments", id).await?;
    if status_of(&p) != "pending" {
        return Err(refuse("Only a payment that waits can be settled."));
    }
    check(rules::required_note(&o.note, 500, "Say how you know."))?;
    let note = o.note.trim();
    let reference = o.reference.trim();
    let mut set = match o.outcome.as_str() {
        "received" if reference.is_empty() => {
            return Err(one_error("reference", "Enter the bank reference."));
        }
        "received" => {
            obj(json!({ "status": "success", "bankReference": reference, "error": null }))
        }
        "failed" => obj(json!({ "status": "failed", "error": note })),
        _ => return Err(one_error("outcome", "Choose received or failed.")),
    };
    let line = format!("{}: {} by {by}. {note}", rules::today(), o.outcome);
    let notes = [text(&p.values, "notes"), Some(line)];
    let notes: Vec<String> = notes.into_iter().flatten().collect();
    set.insert("notes".into(), json!(notes.join("\n")));
    let saved = save(records, org, "payments", &p, set, by).await?;
    Ok(json!({ "record": saved }))
}

/// What the portal's own books say about the money of a failed-payment case: is it here after all?
pub async fn evidence(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let case = one(records, org, "failed-payments", id).await?;
    let v = &case.values;
    let amount = rules::number(v, "amount");
    let linked = match text(v, "payment") {
        Some(p) => records.get(org, "payments", &p).await?,
        None => None,
    };
    let received =
        |p: &RecordView| matches!(status_of(p).as_str(), "success" | "partially-refunded");
    let email = text(v, "customerEmail").map(|e| e.to_lowercase());
    let from = add_days(case.created_at.get(..10).unwrap_or_default(), -30);
    let same: Vec<Value> = crate::routes::every(records, org, "payments")
        .await?
        .iter()
        .filter(|p| {
            let theirs = text(&p.values, "customerEmail").map(|e| e.to_lowercase());
            received(p)
                && email.is_some()
                && theirs == email
                && (rules::number(&p.values, "total") - amount).abs() < 0.005
                && p.created_at.as_str() >= from.as_str()
        })
        .map(|p| {
            json!({
                "id": p.id, "reference": p.values["reference"], "total": p.values["total"],
                "status": status_of(p), "day": p.created_at.get(..10),
            })
        })
        .collect();
    let found = linked.as_ref().is_some_and(received) || !same.is_empty();
    let refunded = linked.as_ref().is_some_and(|p| status_of(p) == "refunded");
    let suggested = if refunded {
        "reversed-by-bank"
    } else if found {
        "captured"
    } else {
        "not-captured"
    };
    Ok(json!({
        "suggested": suggested, "now": text(v, "verification"),
        "linked": linked.map(|p| json!({ "id": p.id, "reference": p.values["reference"], "status": status_of(&p) })),
        "same": same,
    }))
}

/// What a person found out about a case's money.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Verified {
    /// captured, not-captured or reversed-by-bank.
    pub verification: String,
    /// Where you looked and what it said.
    pub note: String,
}

/// Writes down on an open case whether its money arrived. Money that never came, or went back, is not refunded.
pub async fn verify(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    r: &Verified,
) -> ApiResult<Value> {
    let case = one(records, org, "failed-payments", id).await?;
    if status_of(&case) != "open" {
        return Err(refuse("This case is already decided."));
    }
    let mode = match r.verification.as_str() {
        "captured" => "refundable",
        "not-captured" | "reversed-by-bank" => "not-refundable",
        _ => return Err(one_error("verification", "Choose what you found.")),
    };
    check(rules::required_note(&r.note, 500, "Say where you looked."))?;
    let set = obj(json!({
        "verification": r.verification, "mode": mode,
        "log": log_line(&case, by, &r.verification, &r.note),
    }));
    let saved = save(records, org, "failed-payments", &case, set, by).await?;
    Ok(json!({ "record": saved }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_stand_for_steps() {
        for (status, step) in [
            ("pending", Some("made")),
            ("success", Some("received")),
            ("failed", Some("failed")),
            ("refunded", Some("refunded")),
            ("?", None),
        ] {
            assert_eq!(step_of(status), step);
        }
    }
}
