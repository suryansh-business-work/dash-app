//! Lead research: the review queue of candidates (search, filters, sort, the candidate
//! drawer, approving and rejecting in bulk) and the discoveries that fill it. Any CRM member may read, save, approve
//! and reject candidates and start discoveries; only the person who started a discovery may cancel it.

pub mod candidate;
pub mod discovery;
pub mod merge;
pub mod places;
pub mod repeat;
pub mod service;

#[cfg(test)]
mod tests;

use crate::Crm;
use crate::data::table::{Filter, Sort, TableQuery};
use crate::leads::site_emails;
use crate::quality::engine::Decision;
use crate::quality::events::Via;
use crate::quality::providers::Outside;
use crate::rules::text;
pub(crate) use crate::who::who;
use axum::extract::{Extension, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use candidate::Input;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::jobs::{Job, JobQuery};
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

type Ext = Extension<Arc<Crm>>;
type Res = ApiResult<Json<Value>>;

pub fn prompts() -> Vec<portal_engine::ai::PromptDef> {
    discovery::prompts()
}

pub fn router(crm: Arc<Crm>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/crm/research/candidates", get(list).post(save))
        .route("/o/{org}/crm/research/candidates/{id}", get(one))
        .route(
            "/o/{org}/crm/research/candidates/{id}/evidence",
            post(evidence),
        )
        .route("/o/{org}/crm/research/approve", post(approve))
        .route("/o/{org}/crm/research/reject", post(reject))
        .route("/o/{org}/crm/research/check-duplicates", post(duplicates))
        .route("/o/{org}/crm/research/places", post(find_places))
        .route("/o/{org}/crm/research/merge", post(add_missing))
        .route(
            "/o/{org}/crm/research/discoveries",
            get(discoveries).post(discover),
        )
        .route("/o/{org}/crm/research/discoveries/{id}", get(discovery_one))
        .route(
            "/o/{org}/crm/research/discoveries/{id}/cancel",
            post(cancel),
        )
        .route("/o/{org}/crm/research/discoveries/{id}/retry", post(retry))
        .route(
            "/o/{org}/crm/research/settings",
            get(get_settings).put(put_settings),
        )
        .route(
            "/o/{org}/crm/companies/{id}/google-rating",
            post(google_rating),
        )
        .merge(repeat::router())
        .layer(Extension(crm))
}

async fn google_rating(
    State(state): State<AppState>,
    Extension(crm): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let by = who(&state, &headers, &org).await?.email;
    let outside = Outside::of(&crm, &state.records, &org).await;
    Ok(Json(
        site_emails::rate(&state.records, &outside, &org, &id, &by).await?,
    ))
}

/// Owners, admins and the operator manage every repeat; a member only their own.
fn is_manager(call: &ToolCall) -> bool {
    call.person.as_ref().is_none_or(|p| p.manages())
}

/// The list protocol every server-side table here uses: `?q=&page=&pageSize=&sort=&dir=&filters=<JSON>`.
pub(crate) fn table_query(q: &HashMap<String, String>) -> TableQuery {
    let num = |k: &str, d: usize| q.get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    TableQuery {
        search: q.get("q").cloned().unwrap_or_default(),
        page: num("page", 1),
        page_size: num("pageSize", 25),
        sort: q.get("sort").filter(|s| !s.is_empty()).map(|f| Sort {
            field: f.clone(),
            dir: q.get("dir").cloned().unwrap_or_else(|| "asc".into()),
        }),
        filters: q
            .get("filters")
            .and_then(|f| serde_json::from_str::<Vec<Filter>>(f).ok())
            .unwrap_or_default(),
    }
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(
        service::table(&state.records, &org, &table_query(&q)).await?,
    ))
}

#[derive(Deserialize)]
struct SaveBody {
    candidates: Vec<Input>,
}

async fn save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<SaveBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let opts = service::SaveOpts {
        origin: "manual",
        job: None,
        via: Via::Manual,
        outside: None,
    };
    Ok(Json(
        service::save(&state.records, &org, &w.email, &b.candidates, &opts).await?,
    ))
}

async fn one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(service::detail(&state.records, &org, &id).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvidenceBody {
    decisions: Vec<Decision>,
    #[serde(default)]
    run_external_checks: bool,
}

async fn evidence(
    State(state): State<AppState>,
    Extension(crm): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<EvidenceBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let outside = Outside::when(b.run_external_checks, &crm, &state.records, &org).await;
    Ok(Json(
        service::verify(
            &state.records,
            &org,
            &id,
            &b.decisions,
            Via::Manual,
            &w.email,
            outside.as_ref(),
        )
        .await?,
    ))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DecideBody {
    /// Candidate ids, 1 to 50.
    #[serde(alias = "candidate_ids")]
    pub ids: Vec<String>,
    /// Add even when not qualified (approve only).
    #[serde(default, alias = "allow_unqualified")]
    pub allow_unqualified: bool,
    /// Saved with the decision, at most 300 characters.
    #[serde(default)]
    pub note: String,
}

async fn approve(
    State(state): State<AppState>,
    Extension(crm): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<DecideBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(
        service::approve(
            &crm,
            &state.records,
            &org,
            &b.ids,
            b.allow_unqualified,
            &b.note,
            &w.email,
            Via::Manual,
        )
        .await?,
    ))
}

async fn reject(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<DecideBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(
        service::reject(&state.records, &org, &b.ids, &b.note, &w.email).await?,
    ))
}

async fn duplicates(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Input>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(
        service::check_duplicates(&state.records, &org, &b).await?,
    ))
}

async fn add_missing(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<merge::Merge>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(merge::merge(&state.records, &org, b, &w.email).await?))
}

async fn find_places(
    State(state): State<AppState>,
    Extension(crm): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<places::Search>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(places::search(&crm, &state.records, &org, &b).await?))
}

// ---- Discoveries ----

fn job_json(job: Job) -> Value {
    serde_json::to_value(job).unwrap_or(Value::Null)
}

async fn cities(records: &Records, org: &str) -> ApiResult<Vec<String>> {
    let mut set = BTreeSet::new();
    for l in records.all(org, "leads", &Map::new()).await? {
        if let Some(c) = text(&l.values, "city") {
            set.insert(c);
        }
    }
    Ok(set.into_iter().collect())
}

/// Up to 20 discoveries, newest first, with whether discovery is set up and the cities already in leads.
pub async fn list_jobs(
    crm: &Crm,
    records: &Records,
    org: &str,
    email: &str,
    manager: bool,
    limit: i64,
) -> ApiResult<Value> {
    let (jobs, total) = records
        .jobs()
        .list(
            org,
            email,
            manager,
            &JobQuery {
                kind: Some(discovery::KIND.into()),
                page: 1,
                page_size: limit.clamp(1, 100),
                dismissed: true,
                ..JobQuery::default()
            },
        )
        .await?;
    Ok(json!({
        "jobs": jobs.into_iter().map(job_json).collect::<Vec<_>>(), "total": total,
        "configured": Outside::of(crm, records, org).await.searches(),
        "cities": cities(records, org).await?,
        "defaults": discovery::settings(records, org).await?["sources"],
    }))
}

async fn discoveries(
    State(state): State<AppState>,
    Extension(crm): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(
        list_jobs(&crm, &state.records, &org, &w.email, w.manager, 20).await?,
    ))
}

async fn discover(
    State(state): State<AppState>,
    Extension(crm): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(r): Json<discovery::Request>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(
        discovery::start(&crm, &state.records, &org, &w.email, r).await?,
    ))
}

async fn job_of(records: &Records, org: &str, id: &str) -> ApiResult<Job> {
    records
        .jobs()
        .get(org, id)
        .await?
        .filter(|j| j.kind == discovery::KIND)
        .ok_or_else(|| ApiError::not_found("No such discovery."))
}

/// A discovery and the candidates it found (`only_new`: still in the queue).
pub async fn job_status(
    records: &Records,
    org: &str,
    id: &str,
    email: &str,
    manager: bool,
    candidate_limit: usize,
    only_new: bool,
) -> ApiResult<Value> {
    let job = job_of(records, org, id).await?.for_viewer(email, manager);
    let mut filters = vec![Filter {
        field: "job".into(),
        op: "eq".into(),
        value: Some(id.to_owned()),
        values: None,
    }];
    if only_new {
        filters.push(Filter {
            field: "status".into(),
            op: "eq".into(),
            value: Some("new".into()),
            values: None,
        });
    }
    let q = TableQuery {
        page_size: candidate_limit.clamp(1, 100),
        sort: Some(Sort {
            field: "score".into(),
            dir: "desc".into(),
        }),
        filters,
        ..TableQuery::default()
    };
    let candidates = service::table(records, org, &q).await?;
    Ok(
        json!({ "job": job_json(job), "candidates": candidates["rows"], "candidateTotal": candidates["total"] }),
    )
}

async fn discovery_one(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(
        job_status(&state.records, &org, &id, &w.email, w.manager, 25, false).await?,
    ))
}

/// Cancels a running discovery: only the person who started it.
pub async fn cancel_job(records: &Records, org: &str, id: &str, email: &str) -> ApiResult<Value> {
    let job = job_of(records, org, id).await?;
    if job.started_by != email {
        return Err(ApiError::forbidden(
            "Only the person who started this discovery can cancel it.",
        ));
    }
    Ok(job_json(
        records.jobs().cancel(org, id, email, false).await?,
    ))
}

/// Runs a finished discovery again with the same request.
pub async fn retry_job(records: &Records, org: &str, id: &str, email: &str) -> ApiResult<Value> {
    let job = job_of(records, org, id).await?;
    if job.status == "running" {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "That discovery is still running.",
        ));
    }
    Ok(job_json(records.jobs().retry(org, id, email, true).await?))
}

async fn cancel(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(cancel_job(&state.records, &org, &id, &w.email).await?))
}

async fn retry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    Ok(Json(retry_job(&state.records, &org, &id, &w.email).await?))
}

async fn get_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(discovery::settings(&state.records, &org).await?))
}

#[derive(Deserialize)]
struct SettingsBody {
    sources: Value,
    #[serde(default)]
    revision: i64,
}

async fn put_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<SettingsBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    if !w.manager {
        return Err(ApiError::forbidden(
            "Only the organization's owners and admins can change CRM settings.",
        ));
    }
    Ok(Json(
        discovery::save_settings(
            &state.records,
            &org,
            &json!({ "sources": b.sources }),
            b.revision,
            &w.email,
        )
        .await?,
    ))
}

// ---- MCP ----

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListArgs {
    /// Words to find in the name, city, area, social profile, website or category.
    #[serde(default)]
    pub search: String,
    /// new, added, rejected or duplicate.
    #[serde(default)]
    pub status: Option<String>,
    /// One lead type.
    #[serde(default)]
    pub lead_type: Option<String>,
    /// qualified, not-qualified or pending-verification.
    #[serde(default)]
    pub qualification: Option<String>,
    /// discovery, mcp or manual.
    #[serde(default)]
    pub origin: Option<String>,
    /// Only candidates one discovery found.
    #[serde(default)]
    pub job_id: Option<String>,
    /// score, createdAt, name, city, status, qualification or leadType (default createdAt).
    #[serde(default)]
    pub sort: Option<String>,
    /// asc or desc (default desc).
    #[serde(default)]
    pub dir: Option<String>,
    #[serde(default)]
    pub page: Option<usize>,
    /// 1 to 100 (default 25).
    #[serde(default)]
    pub page_size: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IdArgs {
    pub candidate_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DupArgs {
    #[serde(default)]
    pub phones: Vec<String>,
    #[serde(default)]
    pub emails: Vec<String>,
    #[serde(default)]
    pub website: String,
    /// A social profile link or handle.
    #[serde(default)]
    pub social_profile: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveArgs {
    /// 1 to 50 candidates you researched, each with the public pages it was found on (sources) and any evidence
    /// for the scoring model's items (read get_lead_quality_settings for the keys).
    pub candidates: Vec<Input>,
    /// Also run the checks that call out (website, maps listing, social profile).
    #[serde(default)]
    pub external_checks: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerifyArgs {
    pub candidate_id: String,
    /// 1 to 50 decisions; verified needs evidence and the public source link.
    pub decisions: Vec<Decision>,
    #[serde(default)]
    pub run_external_checks: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApproveArgs {
    /// 1 to 50 candidate ids.
    pub candidate_ids: Vec<String>,
    /// Add candidates that are not qualified too (only when the person checked them).
    #[serde(default)]
    pub allow_unqualified: bool,
    /// At most 300 characters.
    #[serde(default)]
    pub note: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RejectArgs {
    /// 1 to 50 candidate ids.
    pub candidate_ids: Vec<String>,
    /// At most 300 characters.
    #[serde(default)]
    pub note: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiscoverArgs {
    #[serde(default)]
    pub lead_type: String,
    pub city: String,
    #[serde(default)]
    pub locality: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub keywords: String,
    /// 1 to 100 (default 20).
    #[serde(default)]
    pub target_count: Option<u32>,
    #[serde(default)]
    pub min_score: Option<f64>,
    /// maps and/or social (default: the lead type's).
    #[serde(default)]
    pub sources: Vec<String>,
    /// Default true.
    #[serde(default)]
    pub ai_evidence: Option<bool>,
}

/// A discovery and how often it repeats (the discovery fields of discover_external_leads, flattened).
#[derive(Deserialize, JsonSchema)]
pub struct RepeatArgs {
    #[serde(flatten)]
    pub discover: DiscoverArgs,
    /// 7, 14, 30 or 90.
    pub every_days: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepeatChangeArgs {
    pub repeat_id: String,
    /// 7, 14, 30 or 90; the next run moves to one period from now.
    #[serde(default)]
    pub every_days: Option<i64>,
    /// Pause or resume.
    #[serde(default)]
    pub paused: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepeatIdArgs {
    pub repeat_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoArgs {}

impl DiscoverArgs {
    pub fn request(self) -> discovery::Request {
        discovery::Request {
            lead_type: self.lead_type,
            city: self.city,
            area: self.locality,
            category: self.category,
            keywords: self.keywords,
            target_count: self.target_count,
            min_score: self.min_score,
            sources: self.sources,
            ai_evidence: self.ai_evidence,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobArgs {
    pub job_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobStatusArgs {
    pub job_id: String,
    /// 1 to 100 (default 25).
    #[serde(default)]
    pub candidate_limit: Option<usize>,
    /// Only candidates still in the queue (default true).
    #[serde(default)]
    pub only_new: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompanyArgs {
    /// Company id.
    pub company: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobsArgs {
    /// 1 to 100 (default 20).
    #[serde(default)]
    pub limit: Option<i64>,
}

fn eq(field: &str, v: Option<String>) -> Option<Filter> {
    v.filter(|v| !v.is_empty()).map(|v| Filter {
        field: field.into(),
        op: "eq".into(),
        value: Some(v),
        values: None,
    })
}

#[allow(clippy::too_many_lines)]
pub fn mcp_tools(crm: Arc<Crm>) -> Vec<McpTool> {
    let rating = crm.clone();
    let (c0, c1, c2, c3, c4) = (crm.clone(), crm.clone(), crm.clone(), crm.clone(), crm);
    vec![
        McpTool::write(
            "crm_google_rating",
            "Looks a company up on Google and keeps its rating, number of reviews and profile link on the company.",
            move |call: ToolCall, a: CompanyArgs| {
                let crm = rating.clone();
                async move {
                    let (records, org) = (&call.state.records, &call.org);
                    let outside = Outside::of(&crm, records, org).await;
                    site_emails::rate(records, &outside, org, &a.company, &call.actor.email).await
                }
            },
        ),
        McpTool::read(
            "list_lead_candidates",
            "The lead-research review queue: candidates with their score, qualification, duplicates in the CRM, missing \
             evidence, origin and status. Search, filter (status, lead type, qualification, origin, discovery job), sort \
             and page.",
            |call: ToolCall, a: ListArgs| async move {
                let filters = [
                    eq("status", a.status),
                    eq("leadType", a.lead_type),
                    eq("qualification", a.qualification),
                    eq("origin", a.origin),
                    eq("job", a.job_id),
                ]
                .into_iter()
                .flatten()
                .collect();
                let q = TableQuery {
                    search: a.search,
                    page: a.page.unwrap_or(1),
                    page_size: a.page_size.unwrap_or(25),
                    sort: Some(Sort {
                        field: a.sort.unwrap_or_else(|| "createdAt".into()),
                        dir: a.dir.unwrap_or_else(|| "desc".into()),
                    }),
                    filters,
                };
                service::table(&call.state.records, &call.org, &q).await
            },
        ),
        McpTool::read(
            "get_lead_candidate",
            "One candidate in full: facts, the pages it was found on, its duplicates in the CRM, the score breakdown, the \
             evidence per item, the items still missing evidence, the checks that could not run and the decision.",
            |call: ToolCall, a: IdArgs| async move {
                service::detail(&call.state.records, &call.org, &a.candidate_id).await
            },
        ),
        McpTool::read(
            "check_lead_duplicates",
            "Whether a phone, email, website or social profile is already in the CRM (any lead type) or in the research \
             queue. Check before saving a candidate.",
            |call: ToolCall, a: DupArgs| async move {
                let input = Input {
                    phones: a.phones,
                    emails: a.emails,
                    website: a.website,
                    social_profile: a.social_profile,
                    ..Input::default()
                };
                service::check_duplicates(&call.state.records, &call.org, &input).await
            },
        ),
        McpTool::read(
            "find_places_on_map",
            "Businesses of one kind inside a circle (lat, lng, radiusKm) or a drawn area (its corners), from the \
             organization's web search provider: name, address, phone, website, rating and place, and which lead or \
             company of the CRM each already is. Saves nothing: queue the good ones with save_lead_candidates.",
            move |call: ToolCall, a: places::Search| {
                let crm = c0.clone();
                async move { places::search(&crm, &call.state.records, &call.org, &a).await }
            },
        ),
        McpTool::write(
            "save_lead_candidates",
            "Queues 1 to 50 leads you researched for a person to review. Each needs a name, a way to verify it (social \
             profile, website, phone or email) and the public pages it was found on; evidence is checked with the \
             evidence rules. Already queued ones are reported, not saved; CRM duplicates are saved as duplicate. Never \
             invent leads, contacts or evidence.",
            move |call: ToolCall, a: SaveArgs| {
                let crm = c1.clone();
                async move {
                    let outside = Outside::when(a.external_checks, &crm, &call.state.records, &call.org).await;
                    let opts = service::SaveOpts {
                        origin: "mcp",
                        job: None,
                        via: Via::Mcp,
                        outside: outside.as_ref(),
                    };
                    service::save(&call.state.records, &call.org, &call.actor.email, &a.candidates, &opts).await
                }
            },
        ),
        McpTool::write(
            "verify_lead_candidate_evidence",
            "Records evidence for a candidate's scoring items (the same rules as verify_lead_evidence: verified needs \
             what proves it and the public source link) and rescores it.",
            move |call: ToolCall, a: VerifyArgs| {
                let crm = c2.clone();
                async move {
                    let outside = Outside::when(a.run_external_checks, &crm, &call.state.records, &call.org).await;
                    service::verify(&call.state.records, &call.org, &a.candidate_id, &a.decisions, Via::Mcp, &call.actor.email, outside.as_ref()).await
                }
            },
        ),
        McpTool::write(
            "crm_add_missing_details",
            "Puts what was found about a business into the lead it is already: only where the lead has nothing yet, and \
             new phones and emails as contacts. Give the lead with a `candidate` of the review queue, or with the details.",
            |call: ToolCall, a: merge::Merge| async move {
                merge::merge(&call.state.records, &call.org, a, &call.actor.email).await
            },
        ),
        McpTool::write(
            "add_qualified_leads",
            "Adds 1 to 50 NEW candidates to the CRM as leads, only after the person says yes. A candidate that is not \
             qualified is refused unless allow_unqualified; a duplicate is never added. Answers each candidate's outcome \
             (added, duplicate, not-qualified, skipped, failed) with the new lead's id.",
            move |call: ToolCall, a: ApproveArgs| {
                let crm = c3.clone();
                async move {
                    service::approve(&crm, &call.state.records, &call.org, &a.candidate_ids, a.allow_unqualified, &a.note, &call.actor.email, Via::Mcp).await
                }
            },
        )
        .confirmed(),
        McpTool::write(
            "reject_lead_candidates",
            "Rejects 1 to 50 NEW candidates with an optional note (at most 300 characters), only after the person says \
             yes.",
            |call: ToolCall, a: RejectArgs| async move {
                service::reject(&call.state.records, &call.org, &a.candidate_ids, &a.note, &call.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "discover_external_leads",
            "Starts a discovery: searches the web (maps and social profiles) for leads of one type in a city and queues \
             what it finds as candidates, until target_count qualifying ones are found. Reaches outside the CRM. Follow \
             it with get_lead_search_job_status.",
            move |call: ToolCall, a: DiscoverArgs| {
                let crm = c4.clone();
                async move {
                    discovery::start(&crm, &call.state.records, &call.org, &call.actor.email, a.request()).await
                }
            },
        ),
        McpTool::read(
            "list_lead_search_jobs",
            "The discoveries, newest first: label, status, progress, stats (found, saved, qualifying, duplicates, already \
             queued, refused, searches) and the request.",
            |call: ToolCall, a: JobsArgs| async move {
                let crm_ref = call.state.records.clone();
                let (jobs, total) = crm_ref
                    .jobs()
                    .list(&call.org, &call.actor.email, true, &JobQuery {
                        kind: Some(discovery::KIND.into()),
                        page: 1,
                        page_size: a.limit.unwrap_or(20).clamp(1, 100),
                        dismissed: true,
                        ..JobQuery::default()
                    })
                    .await?;
                Ok(json!({ "jobs": jobs.into_iter().map(job_json).collect::<Vec<_>>(), "total": total }))
            },
        ),
        McpTool::read(
            "get_lead_search_job_status",
            "One discovery's progress and the candidates it found (best score first).",
            |call: ToolCall, a: JobStatusArgs| async move {
                job_status(&call.state.records, &call.org, &a.job_id, &call.actor.email, true, a.candidate_limit.unwrap_or(25), a.only_new.unwrap_or(true)).await
            },
        ),
        McpTool::write(
            "cancel_lead_search_job",
            "Cancels a running discovery you started. The candidates it already saved stay in the queue.",
            |call: ToolCall, a: JobArgs| async move {
                cancel_job(&call.state.records, &call.org, &a.job_id, &call.actor.email).await
            },
        )
        .confirmed(),
        McpTool::write(
            "retry_lead_search_job",
            "Runs a finished discovery again with the same request (not while it runs).",
            |call: ToolCall, a: JobArgs| async move {
                retry_job(&call.state.records, &call.org, &a.job_id, &call.actor.email).await
            },
        ),
        McpTool::read(
            "list_research_repeats",
            "The researches that repeat on their own: the discovery, how often (days), the next run, the last run, the \
             discovery it last started and the last error.",
            |call: ToolCall, _a: NoArgs| async move { repeat::list(&call.state.records, &call.org).await },
        ),
        McpTool::write(
            "schedule_research_repeat",
            "Repeats a discovery every 7, 14, 30 or 90 days, as you. The first run is one period away; it stops when you \
             can no longer open the CRM. At most 20 per organization.",
            |call: ToolCall, a: RepeatArgs| async move {
                let b = repeat::RepeatBody { every_days: a.every_days, request: a.discover.request() };
                repeat::create(&call.state.records, &call.org, &call.actor.email, b).await
            },
        ),
        McpTool::write(
            "change_research_repeat",
            "Changes how often a repeating research runs, or pauses or resumes it (yours, or any as an owner or admin).",
            |call: ToolCall, a: RepeatChangeArgs| async move {
                let b = repeat::ChangeBody { every_days: a.every_days, paused: a.paused };
                let manager = is_manager(&call);
                repeat::change(&call.state.records, &call.org, &a.repeat_id, &call.actor.email, manager, b).await
            },
        ),
        McpTool::write(
            "delete_research_repeat",
            "Deletes a repeating research, only after the person says yes. The discoveries it started stay.",
            |call: ToolCall, a: RepeatIdArgs| async move {
                let manager = is_manager(&call);
                repeat::delete(&call.state.records, &call.org, &a.repeat_id, &call.actor.email, manager).await
            },
        )
        .confirmed(),
    ]
}
