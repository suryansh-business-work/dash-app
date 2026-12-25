//! How the courier connection stands, as Integrations tells it: whether parcels can be booked, and the last words about
//! a wallet that runs low. Integrations says how much is left only then, so a wallet with enough money has no figure.

use crate::in_tx;
use crate::own;
use crate::util::{Values, millis, now_ms, s, yes};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const COLL: &str = "_shop_courier_lines";
const ALERTS: &str = "integrations.alerts.created";
pub const EVENTS: [&str; 3] = [
    "integrations.slots.created",
    "integrations.slots.updated",
    ALERTS,
];
/// What Integrations calls its connections to couriers.
const SLOT: &str = "shipping";
/// An alert that no news about the connection followed for this long says nothing any more.
const FRESH: i64 = 7 * 86_400_000;

/// One per organization.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Line {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    /// `working`, `attention`, `off` or `none`.
    state: String,
    message: String,
    provider: String,
    /// When Integrations said so, in milliseconds.
    at: i64,
    /// Such as "Shiprocket has 12.00 INR left."
    low: String,
    low_at: i64,
}

impl Line {
    fn hear(&mut self, alert: bool, v: &Values, at: i64) {
        if alert {
            if at > self.low_at {
                s(v, "message").clone_into(&mut self.low);
                self.low_at = at;
            }
        } else if at >= self.at {
            for (kept, key) in [
                (&mut self.state, "state"),
                (&mut self.message, "message"),
                (&mut self.provider, "provider"),
            ] {
                s(v, key).clone_into(kept);
            }
            self.at = at;
            // It works again, so the wallet was filled.
            if self.state == "working" && at > self.low_at {
                self.low.clear();
            }
        }
    }
}

pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let values = ev.data.get("values").and_then(Value::as_object);
    let Some(v) = values.filter(|v| s(v, "slot") == SLOT) else {
        return Ok(());
    };
    let alert = ev.kind == ALERTS;
    // Parcels go with the connection chosen for them; the others do not matter here.
    if alert && (s(v, "kind") != "low-balance" || !yes(v, "isDefault")) {
        return Ok(());
    }
    keep(records, ev, alert, v).await.map_err(|e| e.message)
}

async fn keep(records: &Records, ev: &Envelope, alert: bool, v: &Values) -> ApiResult<()> {
    let org = ev.org_id.as_str();
    let at = millis(&ev.occurred_at).unwrap_or_else(now_ms);
    let by = Actor {
        email: super::COURIER.into(),
        hops: ev.hops + 1,
    };
    in_tx!(records, org, &by, |tx| {
        let filter = doc! { "_id": org, "orgId": org };
        let found = tx.find_one(COLL, filter.clone()).await?;
        let old = found.map(own::read::<Line>).transpose()?;
        let mut line = old.clone().unwrap_or_default();
        line.hear(alert, v, at);
        (line.id, line.org_id) = (org.to_owned(), org.to_owned());
        let mut d = own::write(&line)?;
        if old.is_none() {
            tx.insert(COLL, d).await?;
        } else {
            d.remove("_id");
            tx.update(COLL, filter, doc! { "$set": d }).await?;
        }
        Ok(())
    })
}

/// What the shipping desk shows of it; nothing before Integrations said anything.
pub async fn view(records: &Records, org: &str) -> ApiResult<Value> {
    let found = own::some(records, COLL, doc! { "_id": org, "orgId": org }, 1).await?;
    let Some(d) = found.into_iter().next() else {
        return Ok(Value::Null);
    };
    let line: Line = own::read(d)?;
    let low = !line.low.is_empty() && (line.state == "attention" || now_ms() - line.low_at < FRESH);
    Ok(json!({
        "state": line.state, "message": line.message, "provider": line.provider,
        "low": low.then(|| json!({ "text": line.low, "at": line.low_at })),
    }))
}
