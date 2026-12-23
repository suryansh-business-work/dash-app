//! Store managers. The engine knows owners, admins and plain members; here an owner or admin can make a plain member a
//! store manager, who may do what the shop's owners and admins do in the shop (give money back, delete, change how the
//! shop works) without being an administrator of the organization. Only owners and admins say who is one.

use crate::in_tx;
use crate::own::{self, read, write};
use crate::routes::Staff;
use crate::util::{bad_field, now_ms};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, put};
use axum::{Json, Router};
use mongodb::bson::{DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const COLL: &str = "_shop_team";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Manager {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    email: String,
    by: String,
    at: i64,
}

fn key(org: &str, email: &str) -> String {
    format!("{org}|{}", email.to_lowercase())
}

/// Is this member a store manager?
pub async fn is_manager(records: &Records, org: &str, email: &str) -> ApiResult<bool> {
    let one = doc! { "_id": key(org, email), "orgId": org };
    Ok(!own::some(records, COLL, one, 1).await?.is_empty())
}

/// The members of the organization with the shop, and who of them is a store manager or a seller.
pub async fn list(records: &Records, org: &str, q: Option<&str>) -> ApiResult<Value> {
    let found = records.staff().search(org, q, &[], 100).await?;
    let managers = own::some(records, COLL, doc! { "orgId": org }, 500).await?;
    let managers: Vec<Manager> = managers.into_iter().map(read).collect::<ApiResult<_>>()?;
    let mut items = Vec::new();
    for p in found {
        let seller = crate::vendors::of_login(records, org, &p.email)
            .await?
            .map(|v| v.name);
        let store_manager = managers.iter().any(|m| m.email == p.email.to_lowercase());
        items.push(json!({ "email": p.email, "name": p.name, "role": p.role, "storeManager": store_manager, "seller": seller }));
    }
    Ok(json!({ "items": items }))
}

/// Makes a plain member a store manager, or takes it away.
pub async fn set(
    records: &Records,
    org: &str,
    email: &str,
    manager: bool,
    actor: &Actor,
) -> ApiResult<Value> {
    let email = email.trim().to_lowercase();
    let found = records
        .staff()
        .search(org, None, std::slice::from_ref(&email), 1)
        .await?;
    let Some(person) = found.first() else {
        return Err(ApiError::not_found("This person cannot open this portal."));
    };
    if manager {
        if person.role != "member" {
            return Err(bad_field(
                "email",
                "Owners and admins can do everything already.",
            ));
        }
        if crate::vendors::of_login(records, org, &email)
            .await?
            .is_some()
        {
            return Err(bad_field(
                "email",
                "This person is a seller. A seller cannot be a store manager.",
            ));
        }
    }
    in_tx!(records, org, actor, |tx| {
        let id = key(org, &email);
        tx.remove(COLL, doc! { "_id": &id, "orgId": org }).await?;
        if manager {
            let row = Manager {
                id,
                org_id: org.to_owned(),
                email: email.clone(),
                by: actor.email.clone(),
                at: now_ms(),
            };
            let mut d = write(&row)?;
            d.insert("createdAt", DateTime::now());
            tx.insert(COLL, d).await?;
        }
        Ok(())
    })?;
    list(records, org, None).await
}

#[derive(Deserialize)]
struct Find {
    #[serde(default)]
    q: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    manager: bool,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/shop/team", get(all))
        .route("/o/{org}/shop/team/{email}", put(change))
}

async fn all(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<Find>,
    h: HeaderMap,
) -> ApiResult<Json<Value>> {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_admin("see who is a store manager")?;
    let q = Some(q.q.trim()).filter(|q| !q.is_empty());
    Ok(Json(list(&w.records, &org, q).await?))
}

async fn change(
    State(st): State<AppState>,
    Path((org, email)): Path<(String, String)>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    let w = Staff::of(&st, &h, &org).await?;
    w.must_admin("choose store managers")?;
    let s: Set = serde_json::from_value(body)
        .map_err(|e| ApiError::bad_request(format!("The request is not right: {e}.")))?;
    Ok(Json(
        set(&w.records, &org, &email, s.manager, &w.actor).await?,
    ))
}
