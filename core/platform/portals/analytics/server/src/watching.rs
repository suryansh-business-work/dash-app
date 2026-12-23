//! What screen recordings (recordings.rs) and visit replays (replays.rs) share: one kept setting per organization, the
//! newest-first page of what was kept, and the three owner-only routes that list, watch (with a reason) and delete.

use crate::store::coll;
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const PAGE: u64 = 50;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Paged {
    pub page: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Why {
    pub reason: String,
}

/// The setting kept for an organization, or its default when none was saved.
pub async fn load_setting<T: DeserializeOwned + Default>(
    db: &Database,
    name: &str,
    org: &str,
) -> ApiResult<T> {
    let found = coll(db, name).find_one(doc! { "_id": org }).await?;
    Ok(found
        .and_then(|d| {
            d.get_str("v")
                .ok()
                .and_then(|v| serde_json::from_str(v).ok())
        })
        .unwrap_or_default())
}

/// Keeps the setting for an organization, with who changed it and when.
pub async fn store_setting<T: Serialize>(
    records: &Records,
    name: &str,
    org: &str,
    by: &str,
    s: &T,
) -> ApiResult<()> {
    let v = serde_json::to_string(s).unwrap_or_default();
    coll(&records.db, name)
        .update_one(
            doc! { "_id": org },
            doc! { "$set": { "v": v, "by": by, "at": DateTime::now() } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// One page of what an organization kept, newest first: `{ total, page, pageSize, items }`.
pub async fn newest(
    db: &Database,
    name: &str,
    org: &str,
    page: u64,
    row: fn(&Document) -> Value,
) -> ApiResult<Value> {
    let f = doc! { "orgId": org };
    let total = coll(db, name).count_documents(f.clone()).await?;
    let rows: Vec<Document> = coll(db, name)
        .find(f)
        .sort(doc! { "started": -1 })
        .skip(page.saturating_sub(1) * PAGE)
        .limit(PAGE as i64)
        .await?
        .try_collect()
        .await?;
    Ok(
        json!({ "total": total, "page": page.max(1), "pageSize": PAGE, "items": rows.iter().map(row).collect::<Vec<_>>() }),
    )
}

/// The routes `listed`, `watched` and `removed` of a module that has `list`, `watch` and `remove`.
macro_rules! owner_routes {
    ($what:expr) => {
        async fn listed(
            axum::extract::State(state): axum::extract::State<portal_engine::http::AppState>,
            headers: axum::http::HeaderMap,
            axum::extract::Path(org): axum::extract::Path<String>,
            axum::extract::Query(p): axum::extract::Query<crate::watching::Paged>,
        ) -> portal_engine::error::ApiResult<axum::Json<serde_json::Value>> {
            crate::routes::manager(&state, &headers, &org, $what).await?;
            Ok(axum::Json(list(&state.records.db, &org, p.page).await?))
        }

        async fn watched(
            axum::extract::State(state): axum::extract::State<portal_engine::http::AppState>,
            headers: axum::http::HeaderMap,
            axum::extract::Path((org, id)): axum::extract::Path<(String, String)>,
            axum::Json(why): axum::Json<crate::watching::Why>,
        ) -> portal_engine::error::ApiResult<axum::Json<serde_json::Value>> {
            let user = crate::routes::manager(&state, &headers, &org, $what).await?;
            Ok(axum::Json(
                watch(&state.records, &org, &user.email, &id, &why.reason).await?,
            ))
        }

        async fn removed(
            axum::extract::State(state): axum::extract::State<portal_engine::http::AppState>,
            headers: axum::http::HeaderMap,
            axum::extract::Path((org, id)): axum::extract::Path<(String, String)>,
        ) -> portal_engine::error::ApiResult<axum::Json<serde_json::Value>> {
            let user = crate::routes::manager(&state, &headers, &org, $what).await?;
            Ok(axum::Json(
                remove(&state.records, &org, &user.email, &id).await?,
            ))
        }
    };
}
pub(crate) use owner_routes;
