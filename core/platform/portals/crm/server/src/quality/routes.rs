//! The lead-quality API under `/api/o/{org}/crm/…`: the scoring models (`quality/model` is the
//! shared one, `quality/{leadType}` a lead type's own), each lead's quality (details, history, diagnostics,
//! evidence, recalculate, reverify, preview), search by quality, bulk preview and recalculation, and the analytics.
//! Members of the organization score and decide evidence; the model and bulk recalculation need an owner or admin.

use crate::Crm;
use crate::quality::engine::{self, Decision, Run};
use crate::quality::events::{self, Trigger, Via};
use crate::quality::providers::Outside;
use crate::quality::search::Search;
use crate::quality::{self, Mode, analytics, model, preview, recalc, search};
use crate::who::{Who, who};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

type Ext = Extension<Arc<Crm>>;
type Res = ApiResult<Json<Value>>;

pub fn router(ext: Arc<Crm>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/crm/quality/analytics", get(get_analytics))
        .route("/o/{org}/crm/quality/validate", post(validate))
        .route("/o/{org}/crm/quality/preview", post(preview_many))
        .route("/o/{org}/crm/quality/search", post(search_leads))
        .route("/o/{org}/crm/quality/recalculate", post(recalculate_many))
        .route("/o/{org}/crm/quality/{kind}", get(get_model))
        .route(
            "/o/{org}/crm/quality/{kind}/draft",
            axum::routing::put(save_draft).delete(discard_draft),
        )
        .route("/o/{org}/crm/quality/{kind}/publish", post(publish))
        .route("/o/{org}/crm/quality/{kind}/share", post(share))
        .route("/o/{org}/crm/quality/{kind}/changes", get(change_log))
        .route(
            "/o/{org}/crm/quality/{kind}/versions/{version}/draft",
            post(draft_from_version),
        )
        .route("/o/{org}/crm/leads/{id}/quality", get(lead_quality))
        .route("/o/{org}/crm/leads/{id}/quality/history", get(lead_history))
        .route(
            "/o/{org}/crm/leads/{id}/quality/diagnostics",
            get(lead_diagnostics),
        )
        .route(
            "/o/{org}/crm/leads/{id}/quality/recalculate",
            post(recalculate_one),
        )
        .route("/o/{org}/crm/leads/{id}/quality/preview", post(preview_one))
        .route("/o/{org}/crm/leads/{id}/quality/evidence", post(decide))
        .route("/o/{org}/crm/leads/{id}/quality/reverify", post(reverify))
        // The older single-item evidence and checks paths.
        .route(
            "/o/{org}/crm/leads/{id}/evidence",
            axum::routing::put(record_evidence),
        )
        .route("/o/{org}/crm/leads/{id}/checks", post(run_checks))
        .layer(Extension(ext))
}

async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Who> {
    crate::who::manager(
        state,
        headers,
        org,
        "Only the organization's owners and admins can change the lead quality score.",
    )
    .await
}

/// `quality/{kind}`: `model` for the shared one, or a lead type.
async fn scope_of(state: &AppState, org: &str, kind: &str) -> ApiResult<Option<String>> {
    model::scope_of(&state.records, org, Some(kind)).await
}

// ---- Model ----

async fn get_model(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind)): Path<(String, String)>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let scope = scope_of(&state, &org, &kind).await?;
    Ok(Json(
        model::settings(&state.records, &org, scope.as_deref(), w.manager).await?,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ValidateBody {
    config: Value,
    #[serde(default)]
    mode: String,
}

async fn validate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<ValidateBody>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(validate_json(&b.config, &b.mode)))
}

pub fn validate_json(config: &Value, mode: &str) -> Value {
    let cfg = quality::from_input(config);
    let mode = if mode == "publish" {
        Mode::Publish
    } else {
        Mode::Draft
    };
    json!({ "issues": quality::validate(&cfg, mode), "total": quality::weightage_total(&cfg.criteria), "config": cfg })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DraftBody {
    config: Value,
    #[serde(default)]
    revision: Option<i64>,
    #[serde(default)]
    change_note: String,
}

async fn save_draft(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind)): Path<(String, String)>,
    Json(b): Json<DraftBody>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let scope = scope_of(&state, &org, &kind).await?;
    Ok(Json(
        model::save_draft(
            &state.records.db,
            &org,
            scope.as_deref(),
            &b.config,
            b.revision,
            &b.change_note,
            &w.email,
            Via::Manual,
        )
        .await?,
    ))
}

async fn discard_draft(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind)): Path<(String, String)>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let scope = scope_of(&state, &org, &kind).await?;
    Ok(Json(
        model::discard(
            &state.records.db,
            &org,
            scope.as_deref(),
            &w.email,
            Via::Manual,
        )
        .await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct PublishBody {
    revision: Option<i64>,
    change_note: Option<String>,
}

async fn publish(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind)): Path<(String, String)>,
    body: Option<Json<PublishBody>>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let scope = scope_of(&state, &org, &kind).await?;
    let b = body.map(|Json(b)| b).unwrap_or_default();
    Ok(Json(
        model::publish(
            &state.records,
            &org,
            scope.as_deref(),
            b.revision,
            b.change_note.as_deref(),
            &w.email,
            Via::Manual,
        )
        .await?,
    ))
}

/// A lead type goes back to the shared model.
async fn share(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind)): Path<(String, String)>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let scope = scope_of(&state, &org, &kind).await?;
    Ok(Json(
        model::share(
            &state.records,
            &org,
            scope.as_deref(),
            &w.email,
            Via::Manual,
        )
        .await?,
    ))
}

#[derive(Deserialize)]
struct LimitQuery {
    limit: Option<i64>,
}

async fn change_log(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind)): Path<(String, String)>,
    Query(q): Query<LimitQuery>,
) -> Res {
    who(&state, &headers, &org).await?;
    let scope = scope_of(&state, &org, &kind).await?;
    Ok(Json(
        json!({ "events": events::change_log(&state.records.db, &org, scope.as_deref(), q.limit).await? }),
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FromVersionQuery {
    /// The version is one of the shared model's.
    shared: bool,
}

async fn draft_from_version(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind, version)): Path<(String, String, i64)>,
    Query(q): Query<FromVersionQuery>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let scope = scope_of(&state, &org, &kind).await?;
    Ok(Json(
        model::draft_from_version(
            &state.records.db,
            &org,
            scope.as_deref(),
            version,
            q.shared,
            &w.email,
            Via::Manual,
        )
        .await?,
    ))
}

// ---- Many leads ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnalyticsQuery {
    #[serde(default, alias = "type")]
    lead_type: Option<String>,
}

async fn get_analytics(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<AnalyticsQuery>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(
        analytics::load(
            &state.records,
            &org,
            q.lead_type.as_deref().filter(|t| !t.is_empty()),
        )
        .await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct PreviewBody {
    /// Only the leads this type's model scores (and, with `useDraft`, its draft).
    lead_type: Option<String>,
    limit: Option<usize>,
    use_draft: bool,
}

async fn preview_many(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<PreviewBody>,
) -> Res {
    who(&state, &headers, &org).await?;
    let scope = model::scope_of(&state.records, &org, b.lead_type.as_deref()).await?;
    Ok(Json(
        preview::bulk(&state.records, &org, scope.as_deref(), b.limit, b.use_draft).await?,
    ))
}

async fn search_leads(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Search>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(search::search(&state.records, &org, &s).await?))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RecalcBody {
    lead_ids: Vec<String>,
    external: bool,
    deep: bool,
    only_unscored: bool,
}

async fn recalculate_many(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<RecalcBody>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let p = recalc::Params {
        trigger: "recalculate".into(),
        ids: b.lead_ids,
        external: b.external,
        deep: b.deep,
        only_unscored: b.only_unscored,
        via: "manual".into(),
        ..recalc::Params::default()
    };
    let started = recalc::start(
        &state.records,
        &org,
        &w.email,
        p,
        "Recalculate lead quality scores",
    )
    .await?;
    Ok(Json(json!(started)))
}

// ---- One lead ----

async fn lead_quality(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let l = engine::lead(&state.records, &org, &id).await?;
    let mut v = engine::details(&state.records, &org, &l).await?;
    v["canManage"] = json!(w.manager);
    Ok(Json(v))
}

async fn lead_history(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<LimitQuery>,
) -> Res {
    who(&state, &headers, &org).await?;
    engine::lead(&state.records, &org, &id).await?;
    Ok(Json(
        json!({ "events": events::of_lead(&state.records.db, &org, &id, q.limit).await? }),
    ))
}

async fn lead_diagnostics(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    who(&state, &headers, &org).await?;
    let l = engine::lead(&state.records, &org, &id).await?;
    Ok(Json(engine::diagnostics(&state.records, &org, &l).await?))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct ScoreBody {
    external: bool,
    deep: bool,
}

async fn recalculate_one(
    State(state): State<AppState>,
    Extension(crm): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    body: Option<Json<ScoreBody>>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let l = engine::lead(&state.records, &org, &id).await?;
    let outside = Outside::when(b.external || b.deep, &crm, &state.records, &org).await;
    let mut run = Run::new(Trigger::Recalculate, Via::Manual, &w.email);
    run.outside = outside.as_ref();
    run.deep = b.deep;
    Ok(Json(
        engine::score(&state.records, &org, &l, run).await?.json(),
    ))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct PreviewOne {
    use_draft: bool,
}

async fn preview_one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    body: Option<Json<PreviewOne>>,
) -> Res {
    who(&state, &headers, &org).await?;
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let l = engine::lead(&state.records, &org, &id).await?;
    Ok(Json(
        preview::lead(&state.records, &org, &l, b.use_draft).await?,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DecideBody {
    decisions: Vec<Decision>,
    #[serde(default, alias = "run_external_checks")]
    run_external_checks: bool,
}

/// Records up to 50 evidence decisions, then scores the lead (with the outside checks when asked).
#[allow(clippy::too_many_arguments)]
pub async fn decide_as(
    crm: &Crm,
    state: &AppState,
    org: &str,
    id: &str,
    decisions: &[Decision],
    external: bool,
    by: &str,
    via: Via,
) -> ApiResult<Value> {
    let l = engine::lead(&state.records, org, id).await?;
    let m = model::current(&state.records.db, org, &engine::lead_type(&l)).await?;
    let clean = engine::check_decisions(&quality::enabled_items(&m.config), decisions, via)
        .map_err(engine::refuse_problems)?;
    let outside = Outside::when(external, crm, &state.records, org).await;
    let mut run = Run::new(Trigger::Evidence, via, by);
    run.decisions = clean;
    run.outside = outside.as_ref();
    Ok(engine::score(&state.records, org, &l, run).await?.json())
}

async fn decide(
    State(state): State<AppState>,
    Extension(crm): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<DecideBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(
        decide_as(
            &crm,
            &state,
            &org,
            &id,
            &b.decisions,
            b.run_external_checks,
            &w.email,
            Via::Manual,
        )
        .await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct ReverifyBody {
    deep: bool,
}

/// Starts a job that reverifies the lead with the outside providers (deep: also the mail servers).
pub async fn reverify_as(
    state: &AppState,
    org: &str,
    id: &str,
    deep: bool,
    by: &str,
    via: &str,
) -> ApiResult<Value> {
    let l = engine::lead(&state.records, org, id).await?;
    let label = format!(
        "{} {}",
        if deep {
            "Deep verification of"
        } else {
            "Reverify"
        },
        crate::rules::text(&l.values, "name").unwrap_or_else(|| "a lead".into())
    );
    let p = recalc::Params {
        trigger: "recalculate".into(),
        ids: vec![l.id.clone()],
        external: true,
        deep,
        via: via.into(),
        ..recalc::Params::default()
    };
    Ok(json!(
        recalc::start(&state.records, org, by, p, &label).await?
    ))
}

async fn reverify(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    body: Option<Json<ReverifyBody>>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let b = body.map(|Json(b)| b).unwrap_or_default();
    Ok(Json(
        reverify_as(&state, &org, &id, b.deep, &w.email, "manual").await?,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvidenceBody {
    key: String,
    status: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    source: String,
}

async fn record_evidence(
    State(state): State<AppState>,
    Extension(crm): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<EvidenceBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let d = Decision {
        key: b.key,
        status: b.status,
        evidence: b.note,
        source: b.source,
        sources: Vec::new(),
        notes: String::new(),
    };
    Ok(Json(
        decide_as(&crm, &state, &org, &id, &[d], false, &w.email, Via::Manual).await?,
    ))
}

async fn run_checks(
    State(state): State<AppState>,
    Extension(crm): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let l = engine::lead(&state.records, &org, &id).await?;
    let outside = Outside::of(&crm, &state.records, &org).await;
    let mut run = Run::new(Trigger::Recalculate, Via::Manual, &w.email);
    run.outside = Some(&outside);
    Ok(Json(
        engine::score(&state.records, &org, &l, run).await?.json(),
    ))
}
