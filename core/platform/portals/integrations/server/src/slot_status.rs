//! How each kind of connection stands, for the status cards other portals show ("Email: working, through Resend").
//!
//! One record of the module `slots` per organization and kind with at least one connection, kept up to date every
//! minute. Portals hear `integrations.slots.created` and `.updated` (and all of them again on
//! `platform.snapshot.requested`); a person or an AI client can ask the same with `GET /slots` and the tool
//! `get_connection_status`. It names connections and what is wrong, never a key or an address.

use crate::routes::slot_of;
use crate::store;
use crate::{dispatch, providers};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub const MODULE: &str = "slots";

fn actor() -> Actor {
    Actor::person("integrations@events")
}

fn text(d: &Document, key: &str) -> String {
    d.get_str(key).unwrap_or_default().to_owned()
}

/// What a kind of connection comes to, from its connections.
pub fn status(slot: &str, docs: &[&Document]) -> Map<String, Value> {
    let name = providers::slot_name(slot);
    let (state, message, shown) = match docs.iter().find(|d| d.get_bool("isDefault") == Ok(true)) {
        None => (
            "off",
            "No connection is chosen to send through.".to_owned(),
            None,
        ),
        Some(d) => {
            let label = text(d, "name");
            let failed = d
                .get_document("lastTest")
                .is_ok_and(|t| t.get_bool("ok") == Ok(false));
            let low = d
                .get_document("balance")
                .is_ok_and(|b| b.get_bool("low") == Ok(true));
            if d.get_bool("active") == Ok(false) {
                ("off", format!("{label} is switched off."), Some(*d))
            } else if text(d, "status") != store::Status::Connected.as_str() {
                let why = text(d, "statusMessage");
                let why = if why.is_empty() {
                    "test it, or fix its keys.".to_owned()
                } else {
                    why
                };
                (
                    "attention",
                    format!("{label} does not work: {why}"),
                    Some(*d),
                )
            } else if failed {
                (
                    "attention",
                    format!("The last test of {label} failed."),
                    Some(*d),
                )
            } else if low {
                ("attention", format!("{label} is low on credit."), Some(*d))
            } else {
                ("working", format!("Sends through {label}."), Some(*d))
            }
        }
    };
    let provider = shown
        .and_then(|d| providers::provider(d.get_str("provider").unwrap_or_default()))
        .map_or_else(String::new, |p| p.name.clone());
    let v = json!({
        "slot": slot, "name": name, "state": state, "message": message, "provider": provider,
        "connection": shown.map(|d| text(d, "name")).unwrap_or_default(),
        "connections": docs.len(),
    });
    v.as_object().cloned().unwrap_or_default()
}

async fn connections(db: &mongodb::Database, org: &str) -> ApiResult<Vec<Document>> {
    Ok(store::coll(db)
        .find(doc! { "org": org })
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?)
}

/// Each kind with a connection, as it stands.
pub fn of_docs(docs: &[Document]) -> BTreeMap<String, Map<String, Value>> {
    let mut by: BTreeMap<String, Vec<&Document>> = BTreeMap::new();
    for d in docs {
        by.entry(slot_of(d)).or_default().push(d);
    }
    by.into_iter()
        .map(|(s, l)| (s.clone(), status(&s, &l)))
        .collect()
}

/// Every kind of connection there is, with those that have none as "none".
pub async fn overview(db: &mongodb::Database, org: &str) -> ApiResult<Vec<Value>> {
    let mut have = of_docs(&connections(db, org).await?);
    Ok(providers::registry()
        .slots
        .iter()
        .map(|s| {
            let v = have.remove(&s.id).unwrap_or_else(|| {
                let none = json!({ "slot": s.id, "name": s.name, "state": "none", "message": "Nothing is connected.",
                    "provider": "", "connection": "", "connections": 0 });
                none.as_object().cloned().unwrap_or_default()
            });
            let mut v = v;
            v.insert(
                "group".into(),
                json!(crate::access::group_of(&s.id).unwrap_or_default()),
            );
            Value::Object(v)
        })
        .collect())
}

/// The connections of one kind a person can choose to send through: `{ id, name, provider, isDefault }`, the default
/// one first.
pub async fn choices(
    db: &mongodb::Database,
    org: &str,
    slot: &str,
    portal: &str,
) -> ApiResult<Vec<Value>> {
    let all = connections(db, org).await?;
    let fit = |d: &&Document| slot_of(d) == slot && dispatch::usable(d, portal, "", "").is_ok();
    let mut items: Vec<Value> = all
        .iter()
        .filter(fit)
        .map(|d| {
            let provider = providers::provider(d.get_str("provider").unwrap_or_default());
            json!({
                "id": text(d, "_id"), "name": text(d, "name"), "provider": provider.map(|p| p.name.as_str()),
                "isDefault": d.get_bool("isDefault").unwrap_or(false),
            })
        })
        .collect();
    items.sort_by_key(|i| i["isDefault"] != true);
    Ok(items)
}

async fn kept(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    let all: Vec<Document> = records
        .coll(MODULE)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null })
        .await?
        .try_collect()
        .await?;
    Ok(all.iter().map(RecordView::from_doc).collect())
}

fn same(a: &Map<String, Value>, b: &Map<String, Value>) -> bool {
    b.iter().all(|(k, v)| a.get(k) == Some(v))
}

/// Brings the kept records of one organization in line with its connections. Only what changed is written.
pub async fn sync_org(records: &Records, org: &str) -> Result<(), String> {
    let docs = connections(&records.db, org).await.map_err(|e| e.message)?;
    let mut want = of_docs(&docs);
    for r in kept(records, org).await.map_err(|e| e.message)? {
        let slot = r
            .values
            .get("slot")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        match want.remove(&slot) {
            Some(v) if same(&r.values, &v) => {}
            Some(v) => {
                records
                    .update(org, MODULE, &r.id, &v, r.version, &actor())
                    .await
                    .map_err(|e| e.message)?;
            }
            // The last connection of the kind was removed.
            None if r.values.get("state") != Some(&json!("none")) => {
                let mut v = status(&slot, &[]);
                v.insert("state".into(), json!("none"));
                v.insert("message".into(), json!("Nothing is connected."));
                records
                    .update(org, MODULE, &r.id, &v, r.version, &actor())
                    .await
                    .map_err(|e| e.message)?;
            }
            None => {}
        }
    }
    for (_, v) in want {
        records
            .create(org, MODULE, &v, None, &actor())
            .await
            .map_err(|e| e.message)?;
    }
    Ok(())
}

/// The schedule: every organization that has connections.
pub async fn sweep(records: &Records) -> Result<(), String> {
    let mut orgs: Vec<String> = Vec::new();
    let with = store::coll(&records.db).distinct("org", doc! {}).await;
    // An organization whose last connection went is still brought in line.
    let had = records.coll(MODULE).distinct("orgId", doc! {}).await;
    for found in [with, had] {
        for org in found
            .map_err(|e| e.to_string())?
            .iter()
            .filter_map(Bson::as_str)
        {
            if !orgs.iter().any(|o| o == org) {
                orgs.push(org.to_owned());
            }
        }
    }
    for org in &orgs {
        sync_org(records, org).await?;
    }
    Ok(())
}

pub fn routes() -> axum::Router<portal_engine::http::AppState> {
    axum::Router::new().route("/o/{org}/slots", axum::routing::get(list))
}

/// What every kind of connection comes to; any member may ask.
async fn list(
    axum::extract::State(state): axum::extract::State<portal_engine::http::AppState>,
    headers: axum::http::HeaderMap,
    axum::extract::Path(org): axum::extract::Path<String>,
) -> ApiResult<axum::Json<Value>> {
    state.org(&headers, &org).await?;
    Ok(axum::Json(
        json!({ "slots": overview(&state.records.db, &org).await? }),
    ))
}

#[derive(serde::Deserialize, portal_engine::mcp::schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct One {
    /// A kind of connection, like email or whatsapp; empty for all of them.
    #[serde(default)]
    slot: String,
}

pub fn tools() -> Vec<portal_engine::mcp::McpTool> {
    use portal_engine::mcp::{McpTool, ToolCall};
    vec![
        McpTool::read(
            "get_connection_status",
            "How each kind of connection stands (email, WhatsApp, storage ...): working, needs attention, switched off or \
             not connected, with the connection and the reason. For a status card in another portal. No key is shown.",
            |call: ToolCall, a: One| async move {
                let all = overview(&call.state.records.db, &call.org).await?;
                let slot = a.slot.trim().to_owned();
                let shown: Vec<Value> = all
                    .into_iter()
                    .filter(|s| slot.is_empty() || s["slot"] == slot.as_str())
                    .collect();
                Ok(json!({ "slots": shown }))
            },
        )
        .for_members(),
    ]
}
