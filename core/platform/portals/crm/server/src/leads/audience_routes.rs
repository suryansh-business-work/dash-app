//! Routes of the audience (filter, lists, bulk, clean, AI) and of broadcasts with a sending plan, under
//! `/api/o/{org}/crm/…`. Members work them; deleting leads in bulk, "Clean data" and the safety settings need an
//! owner or admin.

use crate::leads::audience::{self, BulkEdit, ListInput, Selector, TableQuery};
use crate::leads::broadcasts::{self, RecipientQuery, SafetyInput};
use crate::who::{Who, who};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/crm/audience/stats", get(stats))
        .route("/o/{org}/crm/audience/facets", get(facets))
        .route("/o/{org}/crm/audience/table", post(table))
        .route("/o/{org}/crm/audience/count", post(count))
        .route("/o/{org}/crm/audience/export", post(export))
        .route("/o/{org}/crm/audience/lists", get(lists).post(create_list))
        .route(
            "/o/{org}/crm/audience/lists/{id}",
            put(update_list).delete(delete_list),
        )
        .route("/o/{org}/crm/audience/bulk", post(bulk))
        .route("/o/{org}/crm/audience/bulk-delete", post(bulk_delete))
        .route("/o/{org}/crm/audience/clean", post(clean))
        .route("/o/{org}/crm/audience/ai-filter", post(ai_filter))
        .route("/o/{org}/crm/audience/ai-lists", post(ai_lists))
        .route(
            "/o/{org}/crm/audience/insight/{lead}",
            get(last_insight).post(insight),
        )
        .route("/o/{org}/crm/audience/ai-tag", post(ai_tag))
        .route("/o/{org}/crm/broadcasts/{id}/detail", get(detail))
        .route("/o/{org}/crm/broadcasts/{id}/check", post(check))
        .route("/o/{org}/crm/broadcasts/{id}/status", post(status))
        .route("/o/{org}/crm/broadcasts/{id}/recipients", get(recipients))
        .route(
            "/o/{org}/crm/broadcasts/{id}/recipients/{lead}/outcome",
            post(outcome),
        )
        .route(
            "/o/{org}/crm/broadcast-safety",
            get(safety).put(save_safety),
        )
        .route("/o/{org}/crm/broadcast-safety/pause-all", post(pause_all))
        .route("/o/{org}/crm/broadcasts-write", post(write))
}

async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Who> {
    crate::who::manager(
        state,
        headers,
        org,
        "Only an owner or admin of the organization can do this.",
    )
    .await
}

async fn stats(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    who(&s, &h, &org).await?;
    Ok(Json(audience::stats(&s.records, &org).await?))
}

async fn facets(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    who(&s, &h, &org).await?;
    Ok(Json(audience::facets(&s.records, &org).await?))
}

async fn table(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(q): Json<TableQuery>,
) -> Res {
    who(&s, &h, &org).await?;
    Ok(Json(audience::table(&s.records, &org, &q).await?))
}

/// The whole selection as a CSV file's text, for the Export button.
async fn export(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(q): Json<TableQuery>,
) -> Res {
    who(&s, &h, &org).await?;
    let rows = audience::export(&s.records, &org, &q).await?;
    let bytes = portal_engine::sheets::write_csv(&audience::EXPORT_HEADERS, &rows)
        .map_err(|e| ApiError::internal(&e))?;
    let csv = String::from_utf8(bytes).map_err(|e| ApiError::internal(&e.to_string()))?;
    Ok(Json(json!({ "csv": csv, "total": rows.len() })))
}

async fn count(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(sel): Json<Selector>,
) -> Res {
    who(&s, &h, &org).await?;
    Ok(Json(audience::count(&s.records, &org, &sel).await?))
}

async fn lists(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    who(&s, &h, &org).await?;
    Ok(Json(audience::lists(&s.records, &org).await?))
}

async fn create_list(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<ListInput>,
) -> Res {
    let w = who(&s, &h, &org).await?;
    Ok(Json(
        audience::save_list(&s.records, &org, None, &b, &w.email).await?,
    ))
}

async fn update_list(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<ListInput>,
) -> Res {
    let w = who(&s, &h, &org).await?;
    Ok(Json(
        audience::save_list(&s.records, &org, Some(&id), &b, &w.email).await?,
    ))
}

async fn delete_list(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    who(&s, &h, &org).await?;
    audience::delete_list(&s.records, &org, &id).await?;
    Ok(Json(json!({ "deleted": id })))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct BulkBody {
    #[serde(flatten)]
    selector: Selector,
    edit: BulkEdit,
}

async fn bulk(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<BulkBody>,
) -> Res {
    let w = who(&s, &h, &org).await?;
    Ok(Json(
        audience::bulk_edit(&s.records, &org, &b.selector, &b.edit, &w.email).await?,
    ))
}

async fn bulk_delete(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(sel): Json<Selector>,
) -> Res {
    let w = manager(&s, &h, &org).await?;
    Ok(Json(
        audience::bulk_delete(&s.records, &org, &sel, &w.email).await?,
    ))
}

async fn clean(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    let w = manager(&s, &h, &org).await?;
    Ok(Json(audience::clean(&s.records, &org, &w.email).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AskBody {
    ask: String,
}

async fn ai_filter(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<AskBody>,
) -> Res {
    let w = who(&s, &h, &org).await?;
    Ok(Json(
        audience::ai_filter(&s.records, &org, &b.ask, &w.email).await?,
    ))
}

async fn ai_lists(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    let w = who(&s, &h, &org).await?;
    Ok(Json(audience::ai_lists(&s.records, &org, &w.email).await?))
}

async fn last_insight(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, lead)): Path<(String, String)>,
) -> Res {
    who(&s, &h, &org).await?;
    Ok(Json(audience::last_insight(&s.records, &org, &lead).await?))
}

async fn insight(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, lead)): Path<(String, String)>,
) -> Res {
    let w = who(&s, &h, &org).await?;
    Ok(Json(
        audience::insight(&s.records, &org, &lead, &w.email).await?,
    ))
}

async fn ai_tag(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(sel): Json<Selector>,
) -> Res {
    let w = who(&s, &h, &org).await?;
    Ok(Json(
        audience::start_tagging(&s.records, &org, &sel, &w.email).await?,
    ))
}

async fn detail(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    who(&s, &h, &org).await?;
    Ok(Json(broadcasts::detail(&s.records, &org, &id).await?))
}

async fn check(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    who(&s, &h, &org).await?;
    Ok(Json(broadcasts::preview(&s.records, &org, &id).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct StatusBody {
    action: String,
    agree: bool,
}

async fn status(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<StatusBody>,
) -> Res {
    let w = who(&s, &h, &org).await?;
    Ok(Json(
        broadcasts::set_status(&s.records, &org, &id, &b.action, b.agree, &w.email).await?,
    ))
}

async fn recipients(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<RecipientQuery>,
) -> Res {
    who(&s, &h, &org).await?;
    Ok(Json(
        broadcasts::recipients(&s.records, &org, &id, &q).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct OutcomeBody {
    outcome: String,
}

async fn outcome(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id, lead)): Path<(String, String, String)>,
    Json(b): Json<OutcomeBody>,
) -> Res {
    let w = who(&s, &h, &org).await?;
    Ok(Json(
        broadcasts::set_outcome(&s.records, &org, &id, &lead, &b.outcome, &w.email).await?,
    ))
}

async fn safety(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    who(&s, &h, &org).await?;
    Ok(Json(broadcasts::safety(&s.records, &org).await?))
}

async fn save_safety(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<SafetyInput>,
) -> Res {
    let w = manager(&s, &h, &org).await?;
    Ok(Json(
        broadcasts::save_safety(&s.records, &org, &b, &w.email).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct OnBody {
    on: bool,
}

async fn pause_all(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<OnBody>,
) -> Res {
    who(&s, &h, &org).await?;
    Ok(Json(broadcasts::pause_all(&s.records, &org, b.on).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct WriteBody {
    goal: String,
    channel: String,
}

async fn write(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<WriteBody>,
) -> Res {
    let w = who(&s, &h, &org).await?;
    Ok(Json(
        broadcasts::write_message(&s.records, &org, &b.goal, &b.channel, &w.email).await?,
    ))
}
