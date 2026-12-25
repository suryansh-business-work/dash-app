//! The organization's own phone apps, for the "Get our app" buttons of an email. They belong to the Mobile Apps portal;
//! the CRM keeps the store links of those in use from its events.

use crate::rules::text;
use crate::store;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde_json::{Map, Value, json};

pub const EVENTS: &str = "mobile.apps.*";
const APPS: &str = "crm_apps";

pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let Some(what) = ev.kind.strip_prefix("mobile.apps.") else {
        return Ok(());
    };
    let Some(id) = ev.data["id"].as_str() else {
        return Ok(());
    };
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let link = |k: &str| {
        text(v, k)
            .filter(|l| l.starts_with("https://"))
            .unwrap_or_default()
    };
    let (play, app_store) = (link("playUrl"), link("appStoreUrl"));
    let coll = store::coll(&records.db, APPS);
    let key = doc! { "_id": format!("{}:{id}", ev.org_id) };
    let gone = what == "deleted" || v.get("active") == Some(&json!(false));
    let done = if gone || (play.is_empty() && app_store.is_empty()) {
        coll.delete_one(key).await.map(|_| ())
    } else {
        let name = ev.data["title"].as_str().unwrap_or_default();
        let set = doc! { "org": &ev.org_id, "name": name, "play": play, "appStore": app_store };
        coll.update_one(key, doc! { "$set": set })
            .upsert(true)
            .await
            .map(|_| ())
    };
    done.map_err(|e| e.to_string())
}

/// The apps with a link in a store, by name.
pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let found: Vec<Document> = store::coll(&records.db, APPS)
        .find(doc! { "org": org })
        .sort(doc! { "name": 1 })
        .await?
        .try_collect()
        .await?;
    let of = |d: &Document, k: &str| d.get_str(k).unwrap_or_default().to_owned();
    let apps: Vec<Value> = found
        .iter()
        .map(|d| json!({ "name": of(d, "name"), "play": of(d, "play"), "appStore": of(d, "appStore") }))
        .collect();
    Ok(json!({ "apps": apps }))
}
