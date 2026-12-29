//! What was spent on boosted posts and ads, as Integrations read it from Meta. Money is kept in the ad account's own
//! currency and never added up across currencies.

use super::{SYSTEM, cut, web};
use crate::common::s;
use crate::store::{self, Kept, Row, key};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const ADS: &str = "_social_ads";
/// How many ads are listed, the dearest first.
const SHOWN: usize = 50;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Ad {
    pub connection: String,
    pub ad: String,
    pub name: String,
    pub status: String,
    pub ad_account: String,
    pub currency: String,
    pub spend: f64,
    pub impressions: i64,
    pub reach: i64,
    pub clicks: i64,
    pub url: String,
}

impl Kept for Ad {
    const COLL: &'static str = ADS;
    const GONE: &'static str = "That ad was not read.";
}

pub async fn on_ads(records: &Records, org: &str, v: &Value) -> ApiResult<()> {
    for x in v["ads"].as_array().into_iter().flatten() {
        let ad = Ad {
            connection: s(&v["connection"]),
            ad: s(&x["id"]),
            name: cut(&s(&x["name"]), 500),
            status: s(&x["status"]),
            ad_account: cut(&s(&x["adAccount"]), 200),
            currency: s(&x["currency"]),
            spend: x["spend"].as_f64().unwrap_or(0.0),
            impressions: x["impressions"].as_i64().unwrap_or(0),
            reach: x["reach"].as_i64().unwrap_or(0),
            clicks: x["clicks"].as_i64().unwrap_or(0),
            url: web(&x["url"]).unwrap_or_default(),
        };
        if ad.connection.is_empty() || ad.ad.is_empty() {
            continue;
        }
        let about = format!("{}:{}", ad.connection, ad.ad);
        if store::once(records, org, &about, ad.clone(), SYSTEM)
            .await?
            .is_none()
        {
            let id = key(org, &about);
            store::change::<Ad>(records, org, &id, |d| d.clone_from(&ad)).await?;
        }
    }
    Ok(())
}

/// What was spent in each currency, and the ads that cost most.
pub async fn spent(records: &Records, org: &str) -> ApiResult<Value> {
    let mut all = store::find::<Ad>(records, org, doc! {}).await?;
    all.sort_by(|a, b| b.data.spend.total_cmp(&a.data.spend));
    let mut by: BTreeMap<&str, (f64, i64, i64, i64)> = BTreeMap::new();
    for a in &all {
        let t = by.entry(a.data.currency.as_str()).or_default();
        t.0 += a.data.spend;
        t.1 += a.data.impressions;
        t.2 += a.data.clicks;
        t.3 += 1;
    }
    let total: Vec<Value> = by
        .into_iter()
        .map(|(currency, (spend, impressions, clicks, ads))| {
            json!({ "currency": currency, "spend": (spend * 100.0).round() / 100.0, "impressions": impressions,
                "clicks": clicks, "ads": ads })
        })
        .collect();
    let ads: Vec<Value> = all.iter().take(SHOWN).map(Row::json).collect();
    Ok(json!({ "total": total, "ads": ads }))
}
