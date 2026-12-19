//! What became of the draft invoices Finance was asked for (`billing::invoice`). Finance names the request in the
//! `source` of its invoice, and its ordinary events tell the rest: here is a copy of the status and the number, and a
//! link to the invoice. Nothing is asked of Finance.

use mongodb::bson::DateTime;
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Outcome, Records};
use serde_json::{Value, json};

pub const BINDING: &str = "finance.invoices.*";
const MODULE: &str = "invoice-requests";
const SOURCE: &str = "tracker.invoice-requests:";
const STATES: [&str; 6] = [
    "draft",
    "sent",
    "partially-paid",
    "paid",
    "overdue",
    "cancelled",
];

/// The moment of an event, in milliseconds: they can come out of order.
pub fn moment(at: &str) -> i64 {
    DateTime::parse_rfc3339_str(at).map_or(0, DateTime::timestamp_millis)
}

pub fn said(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let (source, invoice) = (said(&ev.data["source"]), said(&ev.data["id"]));
    let Some(id) = source
        .strip_prefix(SOURCE)
        .filter(|_| ev.source == "finance")
    else {
        return Ok(());
    };
    let gone = ev.kind.ends_with(".deleted");
    let status = if gone {
        "deleted".to_owned()
    } else {
        said(&ev.data["values"]["status"])
    };
    if invoice.is_empty() || !(gone || STATES.contains(&status.as_str())) {
        return Ok(());
    }
    let org = ev.org_id.as_str();
    let by = Actor {
        email: ev.actor.clone(),
        hops: ev.hops + 1,
    };
    let link = if gone {
        String::new()
    } else {
        format!(
            "{}/o/{org}/invoices?invoice={invoice}",
            portal_url("finance")
        )
    };
    // Somebody may change the record at the same moment.
    for _ in 0..3 {
        let found = records.get(org, MODULE, id).await?;
        let Some(r) = found.filter(|r| r.deleted_at.is_none()) else {
            return Ok(());
        };
        let before = r.values.get("toldAt").map(said).unwrap_or_default();
        if moment(&before) > moment(&ev.occurred_at) {
            return Ok(()); // an older word that came late
        }
        let mut values = r.values.clone();
        let number = said(&ev.data["values"]["number"]);
        for (k, v) in [
            ("status", &status),
            ("invoiceNumber", &number),
            ("invoice", &link),
            ("toldAt", &ev.occurred_at),
        ] {
            values.insert(k.into(), json!(v));
        }
        let saved = records
            .update(org, MODULE, id, &values, r.version, &by)
            .await?;
        if !matches!(saved, Outcome::Conflict(_)) {
            return Ok(());
        }
    }
    Err(ApiError::internal(
        &"the request changed again and again meanwhile",
    ))
}
