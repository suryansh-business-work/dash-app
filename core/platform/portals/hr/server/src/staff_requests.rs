//! What people ask for on the Employee portal (equipment, letters, remote days). The requests and their answers stay
//! there; HR keeps a copy of their state (`_staff_requests`) for its report, from Employee's own events.

use crate::store::{s, today};
use futures::TryStreamExt;
use mongodb::bson::doc;
use mongodb::{Collection, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::Map;

const STORE: &str = "_staff_requests";
pub const EVENTS: &str = "employee.requests.";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StaffRequest {
    /// `<org>.<record id>`
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    pub email: String,
    pub title: String,
    pub kind: String,
    pub priority: String,
    pub status: String,
    /// Empty for one from before HR listened.
    pub asked_on: String,
    pub needed_by: String,
    pub handled_by: String,
}

fn store(records: &Records) -> Collection<StaffRequest> {
    records.db.collection(STORE)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let index = IndexModel::builder()
        .keys(doc! { "orgId": 1, "askedOn": 1 })
        .build();
    store(records).create_index(index).await.map(|_| ())
}

pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let id = ev.data["id"].as_str().unwrap_or_default();
    if id.is_empty() || ev.source != "employee" {
        return Ok(());
    }
    let id = format!("{}.{id}", ev.org_id);
    let one = doc! { "_id": &id };
    if ev.kind.ends_with(".deleted") {
        store(records).delete_one(one).await?;
        return Ok(());
    }
    let none = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&none);
    let known = store(records).find_one(one.clone()).await?;
    let asked_on = match known {
        Some(k) => k.asked_on,
        None if ev.kind.ends_with(".created") => today(records, &ev.org_id).await,
        None => String::new(),
    };
    let text = |key: &str| s(v, key).to_owned();
    let it = StaffRequest {
        id,
        org_id: ev.org_id.clone(),
        email: text("employee").to_lowercase(),
        title: text("title"),
        kind: text("type"),
        priority: text("priority"),
        status: text("status"),
        asked_on,
        needed_by: text("neededBy"),
        handled_by: text("assignee"),
    };
    store(records).replace_one(one, &it).upsert(true).await?;
    Ok(())
}

pub async fn all(records: &Records, org: &str) -> ApiResult<Vec<StaffRequest>> {
    Ok(store(records)
        .find(doc! { "orgId": org })
        .sort(doc! { "askedOn": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?)
}
