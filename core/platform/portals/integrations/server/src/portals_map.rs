//! Which connection each portal uses, slot by slot, and giving a portal another one. It shows what
//! [`crate::dispatch::pick`] would take: a connection kept for the portal, else the slot's default.

use crate::providers;
use crate::routes::{can_manage, manager};
use crate::store::{self, Status};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};

pub fn routes() -> Router<AppState> {
    Router::new().route("/o/{org}/portals", get(map_route).put(assign_route))
}

fn text<'a>(d: &'a Document, key: &str) -> &'a str {
    d.get_str(key).unwrap_or_default()
}

fn kept_for(d: &Document) -> Vec<String> {
    let of = |a: &Vec<_>| a.iter().filter_map(bson_text).collect();
    d.get_array("portals").map(of).unwrap_or_default()
}

fn bson_text(b: &mongodb::bson::Bson) -> Option<String> {
    b.as_str().map(str::to_owned)
}

fn is_default(d: &Document) -> bool {
    d.get_bool("isDefault").unwrap_or(false)
}

fn is_on(d: &Document) -> bool {
    d.get_bool("active").unwrap_or(true)
}

/// The organization's connections, as [`crate::dispatch::pick`] sorts them.
async fn all(state: &AppState, org: &str, slot: Option<&str>) -> ApiResult<Vec<Document>> {
    let mut which = store::all_of(org);
    if let Some(s) = slot {
        which.insert("slot", s);
    }
    Ok(store::coll(&state.records.db)
        .find(which)
        .sort(doc! { "isDefault": -1, "createdAt": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?)
}

/// What a portal sends through in a slot, and whether that is kept for it.
fn used<'a>(docs: &'a [Document], portal: &str, slot: &str) -> Option<(&'a Document, bool)> {
    let mut here = docs.iter().filter(|d| text(d, "slot") == slot);
    let own = here
        .clone()
        .find(|d| is_on(d) && kept_for(d).iter().any(|p| p == portal));
    own.map(|d| (d, true))
        .or_else(|| here.find(|d| is_default(d)).map(|d| (d, false)))
}

/// Why nothing would go out, if so.
fn problem(d: &Document, kept: bool) -> Option<&'static str> {
    if !is_on(d) {
        Some("It is switched off.")
    } else if text(d, "status") != Status::Connected.as_str() {
        Some("It is not working: test it, or fix its keys.")
    } else if !kept && !kept_for(d).is_empty() {
        Some("The default is kept for other portals.")
    } else {
        None
    }
}

/// Every portal with the connection it uses in each slot that has one.
pub async fn map(state: &AppState, org: &str) -> ApiResult<Vec<Value>> {
    let docs = all(state, org, None).await?;
    let slots: Vec<&str> = providers::registry()
        .slots
        .iter()
        .map(|s| s.id.as_str())
        .filter(|s| docs.iter().any(|d| text(d, "slot") == *s))
        .collect();
    let of = |portal: &str, slot: &str| {
        let Some((d, kept)) = used(&docs, portal, slot) else {
            return json!({ "slot": slot, "connection": null, "name": "", "kept": false,
                "problem": "No default is chosen." });
        };
        json!({ "slot": slot, "connection": text(d, "_id"), "name": text(d, "name"), "kept": kept,
            "problem": problem(d, kept) })
    };
    Ok(catalog()
        .apps
        .iter()
        .filter(|a| a.id != "integrations")
        .map(|a| {
            json!({ "id": a.id, "name": a.name,
                "slots": slots.iter().map(|s| of(&a.id, s)).collect::<Vec<_>>() })
        })
        .collect())
}

/// Lets a portal send through `connection` in its slot, or through the slot's default when that is empty. Other
/// connections of the slot are no longer kept for the portal.
pub async fn assign(
    state: &AppState,
    org: &str,
    portal: &str,
    slot: &str,
    connection: &str,
) -> ApiResult<()> {
    let known = |p: &str| catalog().apps.iter().any(|a| a.id == p) && p != "integrations";
    if !known(portal) {
        return Err(ApiError::bad_request("Unknown portal."));
    }
    if !providers::registry().slots.iter().any(|s| s.id == slot) {
        return Err(ApiError::bad_request("Unknown kind of connection."));
    }
    let docs = all(state, org, Some(slot)).await?;
    let chosen = if connection.is_empty() {
        docs.iter()
            .find(|d| is_default(d))
            .ok_or_else(|| ApiError::bad_request("There is no default: make one first."))?
    } else {
        docs.iter()
            .find(|d| text(d, "_id") == connection)
            .ok_or_else(|| ApiError::not_found("No such connection."))?
    };
    if !is_on(chosen) {
        return Err(ApiError::bad_request(format!(
            "{} is switched off: switch it on first.",
            text(chosen, "name")
        )));
    }
    let mut changes: Vec<(&Document, Vec<String>)> = Vec::new();
    for d in docs.iter().filter(|d| *d != chosen) {
        let mut left = kept_for(d);
        let before = left.len();
        left.retain(|p| p != portal);
        if left.len() == before {
            continue;
        }
        if left.is_empty() && is_default(d) {
            return Err(ApiError::bad_request(format!(
                "{} is the default and kept for this portal alone: without it, every portal would send through it. \
                 Change its portals on its card.",
                text(d, "name")
            )));
        }
        changes.push((d, left));
    }
    let mut mine = kept_for(chosen);
    // A default that is kept for nobody is everybody's already.
    let open = is_default(chosen) && mine.is_empty();
    if !open && !mine.iter().any(|p| p == portal) {
        mine.push(portal.to_owned());
        changes.push((chosen, mine));
    }
    write(state, org, &changes).await
}

/// All or nothing, and only on what was read: two people assigning at once must not undo each other.
async fn write(state: &AppState, org: &str, changes: &[(&Document, Vec<String>)]) -> ApiResult<()> {
    let db = &state.records.db;
    let mut session = db.client().start_session().await?;
    session.start_transaction().await?;
    for (d, portals) in changes {
        let mut as_read = doc! { "_id": text(d, "_id"), "org": org };
        as_read.insert("version", d.get_i64("version").unwrap_or(1));
        let set = doc! { "portals": portals, "updatedAt": store::now() };
        let done = store::coll(db)
            .update_one(as_read, doc! { "$set": set, "$inc": { "version": 1_i64 } })
            .session(&mut session)
            .await;
        if !done.is_ok_and(|r| r.matched_count == 1) {
            session.abort_transaction().await?;
            return Err(ApiError {
                status: StatusCode::CONFLICT,
                message: "Someone else changed a connection at the same moment. Try again.".into(),
                extra: None,
            });
        }
    }
    session.commit_transaction().await?;
    Ok(())
}

async fn map_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    Ok(Json(
        json!({ "portals": map(&state, &org).await?, "canManage": can_manage(&user, &access) }),
    ))
}

#[derive(Deserialize)]
struct AssignBody {
    portal: String,
    slot: String,
    /// Empty: the slot's default.
    #[serde(default)]
    connection: String,
}

async fn assign_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<AssignBody>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    assign(&state, &org, &b.portal, &b.slot, &b.connection).await?;
    Ok(Json(
        json!({ "portals": map(&state, &org).await?, "canManage": true }),
    ))
}
