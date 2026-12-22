//! Commission offers: for a time, the shop asks some or all sellers less commission than usual, for example to bring
//! in new sellers. The commission on a sold line is the lowest of the seller's (or the product's) own and every offer
//! that was on the day the order was placed.

use super::{basis, percent};
use crate::in_tx;
use crate::own::{self, read, write};
use crate::util::{bad_field, clean, millis, new_id, now_ms};
use mongodb::bson::{DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const COLL: &str = "_shop_commission_offers";
const MISSING: &str = "There is no such offer.";
const MOST: i64 = 200;
const DAY: i64 = 86_400_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Offer {
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    pub name: String,
    /// The commission while it holds, in hundredths of a percent.
    pub commission: i64,
    /// The first and the last day, in milliseconds; 0 for no limit.
    pub from: i64,
    pub until: i64,
    /// For every seller, or only for `vendors`.
    pub all: bool,
    pub vendors: Vec<String>,
    pub active: bool,
    pub created_at: i64,
}

impl Offer {
    /// Does it hold for `vendor` at `time`?
    pub fn applies(&self, vendor: &str, time: i64) -> bool {
        self.active
            && (self.all || self.vendors.iter().any(|v| v == vendor))
            && (self.from == 0 || time >= self.from)
            && (self.until == 0 || time < self.until + DAY)
    }

    fn json(&self) -> Value {
        let day = |ms: i64| {
            (ms > 0).then(|| crate::util::iso(DateTime::from_millis(ms))[..10].to_owned())
        };
        json!({ "id": self.id, "name": self.name, "commission": percent(self.commission), "from": day(self.from), "until": day(self.until),
            "all": self.all, "vendors": self.vendors, "active": self.active })
    }
}

/// The commission of a sold line: the seller's or the product's own, lowered by the offers of that day.
pub fn rate(own: i64, offers: &[Offer], vendor: &str, time: i64) -> i64 {
    offers
        .iter()
        .filter(|o| o.applies(vendor, time))
        .map(|o| o.commission)
        .fold(own, i64::min)
}

pub async fn all(records: &Records, org: &str) -> ApiResult<Vec<Offer>> {
    let found = own::some(records, COLL, doc! { "orgId": org }, MOST).await?;
    found.into_iter().map(read).collect()
}

pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let mut all = all(records, org).await?;
    all.sort_by_key(|o| std::cmp::Reverse(o.created_at));
    Ok(json!({ "items": all.iter().map(Offer::json).collect::<Vec<_>>() }))
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Input {
    /// Such as "Launch month".
    pub name: String,
    /// The commission while it holds, in percent with at most two decimals.
    pub commission: f64,
    /// The first day (`2026-03-01`); empty for from now on.
    pub from: String,
    /// The last day; empty for no end.
    pub until: String,
    /// Every seller, or only those in `vendors`.
    pub all: bool,
    /// The ids of the sellers it is for.
    pub vendors: Vec<String>,
    pub active: bool,
}

fn day(text: &str, field: &str) -> ApiResult<i64> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    millis(&format!("{text}T00:00:00Z"))
        .filter(|_| text.len() == 10)
        .ok_or_else(|| bad_field(field, "Use a date like 2026-03-01."))
}

/// Adds (`id` None) or changes an offer.
pub async fn save(
    records: &Records,
    org: &str,
    id: Option<&str>,
    input: &Input,
    actor: &Actor,
) -> ApiResult<Value> {
    let name = clean(&input.name, 80, "name")?;
    if name.is_empty() {
        return Err(bad_field("name", "Name the offer."));
    }
    let commission = basis(input.commission, "commission")?;
    let (from, until) = (day(&input.from, "from")?, day(&input.until, "until")?);
    if until > 0 && until < from {
        return Err(bad_field("until", "The last day comes before the first."));
    }
    if !input.all && input.vendors.is_empty() {
        return Err(bad_field(
            "vendors",
            "Choose the sellers it is for, or all.",
        ));
    }
    if input.vendors.len() > 200 {
        return Err(bad_field("vendors", "Choose at most 200 sellers."));
    }
    let known = own::some(
        records,
        super::COLL,
        doc! { "orgId": org, "_id": { "$in": &input.vendors } },
        MOST,
    )
    .await?;
    if known.len()
        != input
            .vendors
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    {
        return Err(bad_field("vendors", "Choose from the shop's sellers."));
    }
    let offer = Offer {
        id: id.map_or_else(new_id, str::to_owned),
        org_id: org.to_owned(),
        name,
        commission,
        from,
        until,
        all: input.all,
        vendors: if input.all {
            Vec::new()
        } else {
            input.vendors.clone()
        },
        active: input.active,
        created_at: now_ms(),
    };
    in_tx!(records, org, actor, |tx| {
        let filter = doc! { "_id": &offer.id, "orgId": org };
        let mut set = write(&offer)?;
        set.remove("_id");
        if id.is_none() {
            tx.insert(COLL, write(&offer)?).await?;
        } else {
            set.remove("createdAt");
            if !tx.update(COLL, filter, doc! { "$set": set }).await? {
                return Err(ApiError::not_found(MISSING));
            }
        }
        Ok(())
    })?;
    list(records, org).await
}

pub async fn delete(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<Value> {
    in_tx!(records, org, actor, |tx| {
        if tx
            .find_one(COLL, doc! { "_id": id, "orgId": org })
            .await?
            .is_none()
        {
            return Err(ApiError::not_found(MISSING));
        }
        tx.remove(COLL, doc! { "_id": id, "orgId": org }).await
    })?;
    list(records, org).await
}
