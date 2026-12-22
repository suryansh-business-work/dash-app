//! Payment logs: one row for each payment of the Finance portal, whatever became of it (waiting, paid, failed,
//! given back). Finance tells every change of a payment by an event; the row follows, so a failed or refunded payment
//! reaches the Logs too, and nobody writes one by hand.

use crate::campaigns::upsert;
use crate::find::PAYMENTS;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde_json::{Map, Value, json};

/// What Finance calls a payment's state, in the words of this log.
fn state(status: &str) -> Option<&'static str> {
    Some(match status {
        "pending" => "created",
        "success" => "captured",
        "failed" => "failed",
        "partially-refunded" => "partially-refunded",
        "refunded" => "refunded",
        _ => return None,
    })
}

fn text(v: &Map<String, Value>, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// The log of a payment: the first of the words that are filled in.
fn first(v: &Map<String, Value>, keys: &[&str]) -> Option<Value> {
    keys.iter().find_map(|k| text(v, k)).map(Value::from)
}

fn money(v: &Map<String, Value>, keys: &[&str]) -> Option<Value> {
    keys.iter()
        .find_map(|k| v.get(*k).filter(|n| n.is_number()).cloned())
}

/// A payment was made, or changed, in Finance.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let created = ev.kind == "finance.payments.created";
    if ev.source != "finance" || !(created || ev.kind == "finance.payments.updated") {
        return Ok(());
    }
    let (Some(id), Some(v)) = (ev.data["id"].as_str(), ev.data["values"].as_object()) else {
        return Ok(());
    };
    let Some(status) = text(v, "status").as_deref().and_then(state) else {
        return Ok(());
    };
    let name = ev.data["title"]
        .as_str()
        .filter(|t| !t.is_empty())
        .map(str::to_owned);
    let reference = text(v, "reference");
    let customer = text(v, "customer");
    let summary = match (name.or_else(|| reference.clone()), customer) {
        (Some(a), Some(b)) => format!("{a} · {b}"),
        (Some(a), None) => a,
        (None, b) => b.unwrap_or_else(|| "Payment".into()),
    };
    let mut out = Map::new();
    out.insert(
        "summary".into(),
        json!(summary.chars().take(300).collect::<String>()),
    );
    out.insert("status".into(), json!(status));
    for (key, value) in [
        (
            "amount",
            money(v, &["total", "subtotal"]).or_else(|| Some(json!(0))),
        ),
        ("fee", money(v, &["gatewayFee", "fee"])),
        ("refundedAmount", money(v, &["refundedAmount"])),
        ("method", first(v, &["method"])),
        ("gateway", first(v, &["gateway"])),
        ("reference", first(v, &["gatewayPaymentId", "reference"])),
        ("payerName", first(v, &["customer"])),
        ("payerEmail", first(v, &["customerEmail"])),
        ("error", first(v, &["error"])),
        ("notes", first(v, &["description"])),
        ("occurredAt", first(v, &["paidAt", "statusAt"])),
    ] {
        if let Some(value) = value {
            out.insert(key.into(), value);
        }
    }
    upsert(
        records,
        &ev.org_id,
        PAYMENTS,
        &format!("finance.payments:{id}"),
        out,
    )
    .await
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finance_states_are_said_the_way_logs_say_them() {
        let said: Vec<_> = [
            "pending",
            "success",
            "failed",
            "refunded",
            "partially-refunded",
            "odd",
        ]
        .iter()
        .map(|s| state(s))
        .collect();
        assert_eq!(
            said,
            [
                Some("created"),
                Some("captured"),
                Some("failed"),
                Some("refunded"),
                Some("partially-refunded"),
                None
            ]
        );
    }
}
