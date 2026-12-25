//! What other currencies are worth in the organization's own, typed in by a person for a day. A rate counts from its day
//! until the next one of that currency. No rate is fetched from outside, and an amount without a rate is never guessed.

use crate::billing::{major, minor};
use crate::history;
use crate::orders::word;
use crate::routes::one_error;
use crate::rules::{is_day, now_rfc3339};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

const RATES: &str = "_fx_rates";
/// Rates are kept in whole millionths, so they are exact.
const WHOLE: f64 = 1_000_000.0;
const MOST: f64 = 1_000_000.0;
const SHOWN: i64 = 500;

/// The rate of one currency from a day on.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Rate {
    /// Three letters, like USD.
    pub currency: String,
    /// The first day it counts, `YYYY-MM-DD`.
    pub day: String,
    /// What one unit is worth in the organization's currency, up to 6 decimals; nothing deletes the rate of that day.
    pub rate: Option<f64>,
}

fn coll(records: &Records) -> Collection<Document> {
    records.db.collection(RATES)
}

fn rate_of(d: &Document) -> i64 {
    d.get_i64("rate").unwrap_or(0)
}

#[allow(clippy::cast_precision_loss)]
fn shown(rate: i64) -> f64 {
    rate as f64 / WHOLE
}

pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let rows: Vec<Document> = coll(records)
        .find(doc! { "orgId": org })
        .sort(doc! { "day": -1, "currency": 1 })
        .limit(SHOWN)
        .await?
        .try_collect()
        .await?;
    let rates: Vec<Value> = rows
        .iter()
        .map(|d| {
            json!({ "currency": word(d, "currency"), "day": word(d, "day"), "rate": shown(rate_of(d)), "by": word(d, "by") })
        })
        .collect();
    Ok(json!({ "own": records.currency(org), "rates": rates }))
}

/// Writes a rate down, writes over the one of that day, or deletes it.
pub async fn save(records: &Records, org: &str, by: &str, r: &Rate) -> ApiResult<Value> {
    let currency = r.currency.trim().to_uppercase();
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(one_error(
            "currency",
            "Write the three letters of the currency, like USD.",
        ));
    }
    if currency == records.currency(org).to_uppercase() {
        return Err(one_error("currency", "This is your own currency."));
    }
    let day = r.day.trim();
    if !is_day(day) {
        return Err(one_error("day", "Pick the day the rate starts."));
    }
    if r.rate.is_some_and(|n| !(1.0 / WHOLE..=MOST).contains(&n)) {
        return Err(one_error("rate", "Enter a rate greater than 0."));
    }
    let mine = doc! { "_id": format!("{org}|{currency}|{day}"), "orgId": org };
    let was = if let Some(rate) = r.rate {
        #[allow(clippy::cast_possible_truncation)]
        let kept = (rate * WHOLE).round() as i64;
        let set =
            doc! { "currency": &currency, "day": day, "rate": kept, "by": by, "at": now_rfc3339() };
        coll(records)
            .find_one_and_update(mine, doc! { "$set": set })
            .upsert(true)
            .await?
    } else {
        let gone = coll(records).find_one_and_delete(mine).await?;
        if gone.is_none() {
            return Err(ApiError::not_found("This rate no longer exists."));
        }
        gone
    };
    let was = was.map(|d| shown(rate_of(&d)));
    let change = json!({ "label": format!("{currency} from {day}"), "from": was, "to": r.rate });
    history::note_as(records, org, by, "Exchange rates", vec![change]).await?;
    list(records, org).await
}

/// `amount` of `currency` in the organization's own on `day`, with the rate and its first day; none without a rate.
pub async fn convert(
    records: &Records,
    org: &str,
    currency: &str,
    amount: f64,
    day: &str,
) -> ApiResult<Option<(f64, f64, String)>> {
    let mine =
        doc! { "orgId": org, "currency": currency.trim().to_uppercase(), "day": { "$lte": day } };
    let found = coll(records)
        .find_one(mine)
        .sort(doc! { "day": -1 })
        .await?;
    Ok(found.map(|d| {
        let rate = rate_of(&d);
        (
            major(times(minor(amount), rate)),
            shown(rate),
            word(&d, "day").to_owned(),
        )
    }))
}

/// Minor units times a rate in millionths, rounded half up.
fn times(amount: i64, rate: i64) -> i64 {
    let exact = i128::from(amount) * i128::from(rate);
    i64::try_from((exact + 500_000).div_euclid(1_000_000)).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_keeps_amounts_whole() {
        assert_eq!(times(125_000, 83_104_500), 10_388_063);
        assert_eq!(times(100, 1), 0);
        assert_eq!(times(1, 500_000), 1);
        assert_eq!(times(i64::MAX, 2_000_000), i64::MAX);
    }
}
