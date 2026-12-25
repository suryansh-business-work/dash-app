//! The partners Admin tells about: what a page needs of each, kept from `admin.partners.*`. Their phone number, notes
//! and commission are never kept; the email only finds whose page it is.

use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const EVENTS: &str = "admin.partners.*";
const KEPT: &str = "_partners";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Partner {
    #[serde(rename = "_id")]
    key: String,
    org: String,
    pub id: String,
    pub name: String,
    pub email: String,
    /// `reseller`, `referral`, or one of the organization's own.
    pub kinds: Vec<String>,
    pub website: String,
    pub since: String,
    /// `prospect`, `onboarding`, `active`, `paused` or `ended`.
    pub status: String,
}

impl Partner {
    pub fn key(&self) -> String {
        format!("partner-{}", self.id)
    }

    /// Somebody the organization works with now.
    pub fn works(&self) -> bool {
        ["active", "onboarding"].contains(&self.status.as_str())
    }
}

fn kept(records: &Records) -> Collection<Partner> {
    records.db.collection(KEPT)
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    let index = IndexModel::builder()
        .keys(doc! { "org": 1, "email": 1 })
        .build();
    db.collection::<Document>(KEPT)
        .create_index(index)
        .await
        .map(|_| ())
}

pub async fn keep(records: &Records, ev: &Envelope) -> Result<(), String> {
    let Some(action) = ev.kind.strip_prefix("admin.partners.") else {
        return Ok(());
    };
    let Some(id) = ev.data["id"].as_str().filter(|i| !i.is_empty()) else {
        return Ok(());
    };
    let org = &ev.org_id;
    let one = doc! { "_id": format!("{org}:{id}") };
    if action == "deleted" {
        let gone = kept(records).delete_one(one).await;
        return gone.map(|_| ()).map_err(|e| e.to_string());
    }
    let v = &ev.data["values"];
    let said = |key: &str| v[key].as_str().unwrap_or_default().trim().to_owned();
    let kinds = v["type"].as_array().into_iter().flatten();
    let row = Partner {
        key: format!("{org}:{id}"),
        org: org.clone(),
        id: id.to_owned(),
        name: said("name"),
        email: said("email").to_lowercase(),
        kinds: kinds.filter_map(Value::as_str).map(str::to_owned).collect(),
        website: said("website"),
        since: said("since"),
        status: said("status"),
    };
    kept(records)
        .replace_one(one, &row)
        .upsert(true)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Every partner, by name.
pub async fn all(records: &Records, org: &str) -> ApiResult<Vec<Partner>> {
    let table = kept(records);
    let found = table.find(doc! { "org": org }).sort(doc! { "name": 1 });
    Ok(found.await?.try_collect().await?)
}

pub async fn one(records: &Records, org: &str, id: &str) -> ApiResult<Option<Partner>> {
    let one = doc! { "_id": format!("{org}:{id}") };
    Ok(kept(records).find_one(one).await?)
}

pub async fn by_email(records: &Records, org: &str, email: &str) -> ApiResult<Option<Partner>> {
    let one = doc! { "org": org, "email": email };
    Ok(kept(records).find_one(one).await?)
}
