//! What the AI apps' model costs an organization per million tokens, to estimate what the calls cost. The tokens are
//! an estimate too: four characters each. The model reads the answer of a tool and writes what the tool is given.

use crate::store::{self, coll, iso};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use mongodb::bson::{DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The prices of each organization.
const PRICES: &str = "mcp_prices";
const MOST: f64 = 10_000.0;

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prices {
    /// For a million tokens the model reads.
    pub input: Option<f64>,
    /// For a million tokens the model writes.
    pub output: Option<f64>,
    #[serde(default)]
    pub currency: String,
    #[serde(default)]
    pub version: i64,
}

impl Prices {
    /// The cost of this many tokens, when prices are set.
    #[allow(clippy::cast_precision_loss)] // far fewer tokens than 2^52
    pub fn cost(&self, read: i64, written: i64) -> Option<f64> {
        let cost = (read as f64 * self.input? + written as f64 * self.output?) / 1_000_000.0;
        Some((cost * 10_000.0).round() / 10_000.0)
    }
}

/// About how many tokens this many characters are.
pub fn tokens(chars: i64) -> i64 {
    (chars + 3) / 4
}

/// The prices, with who saved them when.
async fn kept(records: &Records, org: &str) -> ApiResult<(Prices, Value)> {
    let row = coll(&records.db, PRICES)
        .find_one(doc! { "_id": org })
        .await?
        .unwrap_or_default();
    let prices = Prices {
        input: row.get_f64("input").ok(),
        output: row.get_f64("output").ok(),
        currency: row.get_str("currency").unwrap_or_default().to_owned(),
        version: row.get_i64("version").unwrap_or(0),
    };
    let mut shown = json!(prices);
    shown["savedBy"] = json!(row.get_str("by").ok());
    shown["savedAt"] = json!(row.get_datetime("at").ok().map(|t| iso(*t)));
    Ok((prices, shown))
}

pub async fn of(records: &Records, org: &str) -> ApiResult<Prices> {
    Ok(kept(records, org).await?.0)
}

fn check(p: &Prices) -> ApiResult<()> {
    let mut errors = FieldErrors::new();
    for (field, price, other) in [("input", p.input, p.output), ("output", p.output, p.input)] {
        if price.is_some_and(|x| !(0.0..=MOST).contains(&x)) {
            errors.insert(field.into(), "Choose an amount from 0 to 10000.".into());
        } else if price.is_none() && other.is_some() {
            errors.insert(field.into(), "Fill in both prices, or none.".into());
        }
    }
    let code = p.currency.len() == 3 && p.currency.chars().all(|c| c.is_ascii_uppercase());
    if !code && (p.input.is_some() || !p.currency.is_empty()) {
        errors.insert("currency".into(), "Three letters, like USD.".into());
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(ApiError::invalid(errors))
    }
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/o/{org}/mcp/prices", get(read).put(save))
}

async fn read(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    Ok(Json(kept(&state.records, &org).await?.1))
}

async fn save(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Prices>,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    if limited(&user, &access) {
        return Err(ApiError::forbidden(format!(
            "Only owners and admins of {} change the prices.",
            access.name
        )));
    }
    check(&body)?;
    let records = &state.records;
    // Two people saving at once: the first one's version counts. The very first save makes the row; a second one at
    // the same moment finds its id taken.
    let saved = coll(&records.db, PRICES)
        .update_one(
            doc! { "_id": &org, "version": body.version },
            doc! { "$set": { "input": body.input, "output": body.output, "currency": &body.currency,
            "version": body.version.saturating_add(1), "by": &user.email, "at": DateTime::now() } },
        )
        .upsert(body.version == 0)
        .await;
    let taken = match saved {
        Ok(r) => r.matched_count == 0 && r.upserted_id.is_none(),
        Err(e) if e.to_string().contains("E11000") => true,
        Err(e) => return Err(e.into()),
    };
    let (now, shown) = kept(records, &org).await?;
    if taken {
        return Err(ApiError::conflict(shown));
    }
    let event = json!({ "id": org, "title": "Prices of AI tokens", "changed": ["input", "output", "currency"],
        "values": { "input": now.input, "output": now.output, "currency": now.currency } });
    store::queue(records, "mcp.prices.updated", &org, &user.email, event)
        .await
        .map_err(|e| ApiError::internal(&e))?;
    Ok(Json(shown))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_are_checked_and_counted() {
        let p = |input, output, currency: &str| Prices {
            input,
            output,
            currency: currency.into(),
            version: 0,
        };
        assert!(check(&p(Some(3.0), Some(15.0), "USD")).is_ok());
        assert!(check(&Prices::default()).is_ok());
        for (bad, field) in [
            (p(Some(-1.0), Some(1.0), "USD"), "input"),
            (p(Some(1.0), Some(10_001.0), "USD"), "output"),
            (p(None, Some(1.0), ""), "input"),
            (p(Some(1.0), None, "USD"), "output"),
            (p(Some(1.0), Some(1.0), "usd"), "currency"),
            (p(None, None, "dollar"), "currency"),
        ] {
            let (_, fields) = check(&bad).unwrap_err().extra.unwrap();
            assert!(fields.get(field).is_some(), "{field}: {fields}");
        }
        assert_eq!((tokens(0), tokens(1), tokens(4001)), (0, 1, 1001));
        assert_eq!(
            p(Some(3.0), Some(15.0), "USD").cost(1_000_000, 100_000),
            Some(4.5)
        );
        assert_eq!(Prices::default().cost(1, 1), None);
    }
}
