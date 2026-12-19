//! The pages an organization puts online for everybody (the status page, the page to ask for a deletion). Each has one
//! link at a time, which is public on purpose, so it may be read again, unlike the engine's other links.

use crate::clock::format;
use crate::monitors::whole;
use crate::store::SETTINGS;
use mongodb::Collection;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::links::NewLink;
use portal_engine::records::Records;
use serde_json::{Value, json};

/// A page: the kind of its link, and where the settings keep the link.
pub struct Online {
    pub kind: &'static str,
    pub field: &'static str,
}

fn settings(records: &Records) -> Collection<Document> {
    records.db.collection(SETTINGS)
}

impl Online {
    pub async fn link(&self, records: &Records, org: &str) -> ApiResult<Option<Value>> {
        let kept = settings(records).find_one(doc! { "_id": org }).await?;
        Ok(kept.and_then(|d| {
            let l = d.get_document(self.field).ok()?;
            Some(json!({ "id": l.get_str("id").ok()?, "url": l.get_str("url").ok()?, "createdAt": format(whole(l, "at")) }))
        }))
    }

    /// Puts the page online at a new address; the old one stops working.
    pub async fn publish(&self, records: &Records, org: &str, by: &str) -> ApiResult<Value> {
        self.withdraw(records, org).await?;
        let new = NewLink::new(self.kind, org, by);
        let made = records.links().create(org, new).await?;
        let kept = doc! { "id": &made.id, "url": made.url.as_deref().unwrap_or_default(), "at": DateTime::now() };
        settings(records)
            .update_one(doc! { "_id": org }, doc! { "$set": { self.field: kept } })
            .upsert(true)
            .await?;
        Ok(json!({ "link": self.link(records, org).await? }))
    }

    /// Takes the page offline.
    pub async fn withdraw(&self, records: &Records, org: &str) -> ApiResult<()> {
        let Some(old) = self.link(records, org).await? else {
            return Ok(());
        };
        let id = old["id"].as_str().unwrap_or_default();
        records.links().revoke(org, id).await?;
        settings(records)
            .update_one(doc! { "_id": org }, doc! { "$unset": { self.field: "" } })
            .await?;
        Ok(())
    }
}
