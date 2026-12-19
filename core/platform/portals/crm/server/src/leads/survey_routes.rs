//! Routes of the open survey links, under `/api/o/{org}/crm/…`: sharing a survey and ending that (an owner or admin),
//! what came in, the dashboard over every survey and the insights of one (every member).

use crate::leads::open_surveys::{self, ResponseFilter, ShareInput};
use crate::leads::survey_numbers::{self, Period};
use crate::leads::tab_routes::{manager, member};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{delete, get, put};
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde_json::Value;

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/crm/survey-dashboard", get(dashboard))
        .route(
            "/o/{org}/crm/surveys/{survey}/share",
            put(share).delete(close),
        )
        .route("/o/{org}/crm/surveys/{survey}/insights", get(insights))
        .route("/o/{org}/crm/surveys/{survey}/responses", get(responses))
        .route("/o/{org}/crm/survey-responses/{id}", delete(remove))
}

async fn share(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, survey)): Path<(String, String)>,
    Json(b): Json<ShareInput>,
) -> Res {
    let by = manager(&state, &headers, &org).await?;
    Ok(Json(
        open_surveys::share(&state.records, &org, &survey, &b, &by).await?,
    ))
}

async fn close(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, survey)): Path<(String, String)>,
) -> Res {
    manager(&state, &headers, &org).await?;
    Ok(Json(
        open_surveys::close(&state.records, &org, &survey).await?,
    ))
}

async fn responses(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, survey)): Path<(String, String)>,
    Query(f): Query<ResponseFilter>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(
        open_surveys::responses(&state.records, &org, &survey, &f).await?,
    ))
}

async fn remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    manager(&state, &headers, &org).await?;
    Ok(Json(
        open_surveys::delete_response(&state.records, &org, &id).await?,
    ))
}

async fn dashboard(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(p): Query<Period>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(
        survey_numbers::dashboard(&state.records, &org, &p).await?,
    ))
}

async fn insights(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, survey)): Path<(String, String)>,
    Query(p): Query<Period>,
) -> Res {
    member(&state, &headers, &org).await?;
    Ok(Json(
        survey_numbers::one(&state.records, &org, &survey, &p).await?,
    ))
}
