//! Draft invoices from tracked time. The Tracker asks with one `tracker.invoice-requests.created` event per project and
//! period; each makes one draft, however often it arrives, also when somebody deleted the draft since. A draft has no
//! number and went to nobody: people check it, choose the tax and issue it.

use crate::billing::{LineInput, major, minor};
use crate::fx;
use crate::intake::BY;
use crate::invoices::{self, InvoiceInput};
use crate::locks::hold;
use crate::routes::{every, obj};
use crate::rules::{is_day, number, text, today};
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Records};
use serde_json::{Map, Value};

pub const EVENT: &str = "tracker.invoice-requests.created";
const SOURCE: &str = "tracker.invoice-requests:";
/// What an invoice line may cost at most.
const MOST: f64 = 1_000_000_000.0;

/// The line of the time: hours at their price when that comes to the asked amount exactly, else one piece of it.
fn line(v: &Map<String, Value>, amount: f64) -> LineInput {
    let hours = number(v, "hours");
    let what = text(v, "projectName").unwrap_or_else(|| "Work".into());
    let (from, to) = (text(v, "from"), text(v, "to"));
    let days = match (from, to) {
        (Some(a), Some(b)) if is_day(&a) && is_day(&b) => format!(", {a} to {b}"),
        _ => String::new(),
    };
    let what: String = what.trim().chars().take(200).collect();
    let price = if hours > 0.0 {
        major(minor(amount / hours))
    } else {
        0.0
    };
    let even = price > 0.0 && minor(price * hours) == minor(amount);
    if even {
        return LineInput {
            description: format!("{what}{days}"),
            unit: "hour".into(),
            quantity: hours,
            unit_price: price,
            ..LineInput::default()
        };
    }
    let hours = if hours > 0.0 {
        format!(" ({hours} hours)")
    } else {
        String::new()
    };
    LineInput {
        description: format!("{what}{days}{hours}"),
        quantity: 1.0,
        unit_price: amount,
        ..LineInput::default()
    }
}

/// The address, tax number and phone this customer had on their last invoice.
async fn known(records: &Records, org: &str, customer: &str) -> ApiResult<Map<String, Value>> {
    let same = |n: Option<String>| n.is_some_and(|n| n.trim().eq_ignore_ascii_case(customer));
    let mut all = every(records, org, "invoices").await?;
    all.retain(|r| same(text(&r.values, "customer")));
    let last = all
        .into_iter()
        .max_by(|a, b| a.created_at.cmp(&b.created_at));
    Ok(last.map(|r| r.values).unwrap_or_default())
}

pub async fn take(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let (Some(id), Some(v)) = (ev.data["id"].as_str(), ev.data["values"].as_object()) else {
        return Ok(());
    };
    let org = ev.org_id.as_str();
    let customer: String = text(v, "client").unwrap_or_default();
    let customer = customer.trim();
    let amount = major(minor(number(v, "amount")));
    if ev.source != "tracker" || customer.is_empty() || !(0.01..=MOST).contains(&amount) {
        tracing::warn!(
            org,
            request = id,
            "a request for an invoice says no client or amount"
        );
        return Ok(());
    }
    let source = format!("{SOURCE}{id}");
    hold(records, org, &source, async {
        let made = doc! { "orgId": org, "source": &source };
        if records.coll("invoices").find_one(made).await?.is_some() {
            return Ok(());
        }
        let ours = records.currency(org);
        let theirs = text(v, "currency").unwrap_or_else(|| ours.clone());
        let mut line = line(v, amount);
        let mut notes = String::new();
        if !theirs.eq_ignore_ascii_case(&ours) {
            // An amount of another currency is never taken for one of ours: it takes a rate somebody wrote down.
            let ours_now = fx::convert(records, org, &theirs, amount, &today()).await?;
            if let Some((worth, rate, day)) = ours_now.filter(|(n, _, _)| (0.01..=MOST).contains(n))
            {
                line = self::line(v, worth);
                notes = format!(
                    "The time came to {amount:.2} {theirs}, at {rate} {ours} each (rate of {day})."
                );
            } else {
                line.quantity = 1.0;
                line.unit_price = 0.0;
                line.unit = String::new();
                notes =
                    format!("The time came to {amount:.2} {theirs}. Enter the price in {ours}.");
            }
        }
        let before = known(records, org, customer).await?;
        let kept = |k: &str| text(&before, k).unwrap_or_default();
        let input = InvoiceInput {
            customer: customer.to_owned(),
            customer_email: kept("customerEmail"),
            customer_phone: kept("customerPhone"),
            billing_address: kept("billingAddress"),
            customer_tax_id: kept("customerTaxId"),
            reference: text(v, "reference")
                .unwrap_or_default()
                .chars()
                .take(200)
                .collect(),
            lines: vec![line],
            notes,
            ..InvoiceInput::default()
        };
        let desk = invoices::desk(records, org).await?;
        let values = invoices::draft_values(&input, &desk, &[]).map_err(ApiError::invalid)?;
        let by = text(&obj(ev.data["values"].clone()), "askedBy").unwrap_or_else(|| BY.into());
        records
            .create(
                org,
                "invoices",
                &values,
                Some(source.clone()),
                &Actor::person(&by),
            )
            .await?;
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn time_is_billed_by_the_hour_when_that_adds_up() {
        let v = obj(
            json!({ "projectName": "Website", "from": "2026-12-01", "to": "2026-12-15", "hours": 12.5 }),
        );
        let l = line(&v, 1250.0);
        assert_eq!(
            (l.quantity, l.unit_price, l.unit.as_str()),
            (12.5, 100.0, "hour")
        );
        assert_eq!(l.description, "Website, 2026-12-01 to 2026-12-15");
        // Two people with two prices: no single price an hour comes to this.
        let v = obj(json!({ "projectName": "Website", "hours": 3 }));
        let l = line(&v, 100.0);
        assert_eq!((l.quantity, l.unit_price), (1.0, 100.0));
        assert_eq!(l.description, "Website (3 hours)");
        assert_eq!(line(&Map::new(), 5.0).description, "Work");
    }
}
