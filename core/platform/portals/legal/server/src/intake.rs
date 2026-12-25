//! What anyone can read and send without signing in, as far as the organization opened it in its settings: its
//! published policies, its grievance officer, and the forms for a grievance, an appeal, a request to legal and a report of content. The
//! hosted pages are at `/p/{org}`; an organization's own website or app may call the same addresses (any origin).

use crate::copies::pdf_of;
use crate::mail::org_name;
use crate::reports::{self, ReportInput};
use crate::routes::{OFFICER, field_error, find_one, having, new_appeal, new_grievance, wording};
use crate::rules::{self, AppealInput, GrievanceInput, text};
use crate::settings::{self, Settings};
use crate::work::{ASKS, RequestInput, new_request};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy::{self, ORGS};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const READS: Limit = Limit::per_minute(60, 3000);
const FORMS: Limit = Limit::per_minute(5, 120);
/// Who a public form is written by.
const VISITOR: &str = "public@legal";
pub const NOT_OPEN: &str = "This page is not available";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/public/legal/{org}", get(center))
        .route("/public/legal/{org}/logo", get(logo))
        .route("/public/legal/{org}/policies/{slug}", get(policy))
        .route("/public/legal/{org}/policies/{slug}/pdf", get(policy_pdf))
        .route("/public/legal/{org}/forms/{form}", post(form))
}

/// The organization's settings, when it is active and has opened what `open` asks for.
async fn opened(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    limit: (&str, Limit),
    open: impl Fn(&Settings) -> bool,
) -> ApiResult<Settings> {
    let ip = client_ip(headers);
    state.limiter.check(limit.0, ip.as_deref(), org, limit.1)?;
    let records = &state.records;
    let active = doc! { "_id": org, "status": { "$nin": ["suspended", "deleted", "disabled"] } };
    let known = records
        .db
        .collection::<Document>(ORGS)
        .count_documents(active)
        .await?;
    let chosen = settings::read(records, org).await?;
    if known == 1 && open(&chosen) {
        Ok(chosen)
    } else {
        Err(ApiError::not_found(NOT_OPEN))
    }
}

fn part(r: &RecordView, key: &str) -> Option<String> {
    text(&r.values, key)
}

/// The organization's published policies by their sort order. Those for staff or HR stay out, and so do consent
/// forms: they are personal.
async fn published(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    let mut all = having(records, org, "policies", "status", "published").await?;
    all.retain(|p| {
        part(p, "category").as_deref() != Some("consent")
            && rules::audience(&p.values) == rules::EVERYONE
    });
    let order = |p: &RecordView| {
        p.values
            .get("sortOrder")
            .and_then(Value::as_f64)
            .unwrap_or_default()
    };
    all.sort_by(|a, b| order(a).total_cmp(&order(b)));
    Ok(all)
}

async fn center(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let chosen = opened(
        &state,
        &headers,
        &org,
        ("legal.read", READS),
        Settings::any_public,
    )
    .await?;
    let records = &state.records;
    let mut policies = Vec::new();
    let mut officer = Value::Null;
    if chosen.public_pages {
        let labels = records.choices(&org, "policies", "category");
        for p in published(records, &org).await? {
            let category = part(&p, "category").unwrap_or_default();
            let label = labels.iter().find(|(v, _)| *v == category);
            policies.push(json!({
                "slug": part(&p, "slug"), "title": part(&p, "title"),
                "category": label.map(|(_, l)| l),
                "effectiveDate": part(&p, "effectiveDate"), "updatedAt": p.updated_at,
            }));
        }
        if let Some(o) = find_one(records, &org, OFFICER).await? {
            officer = json!({
                "name": part(&o, "name"), "email": part(&o, "email"),
                "phone": part(&o, "phone"), "address": part(&o, "address"),
            });
        }
    }
    let kinds: Vec<Value> = records
        .offered(&org, ASKS, "kind")
        .iter()
        .map(|(value, label)| json!({ "value": value, "label": label }))
        .collect();
    let has_logo = tenancy::logo(&records.db, &org).await?.is_some();
    Ok(Json(json!({
        "org": {
            "name": org_name(records, &org).await?,
            "logo": has_logo.then(|| format!("/api/public/legal/{org}/logo")),
        },
        "policies": policies,
        "officer": officer,
        "forms": {
            "grievance": chosen.public_grievances,
            "appeal": chosen.public_appeals,
            "request": chosen.public_requests,
            "report": chosen.public_reports,
        },
        "requestKinds": if chosen.public_requests { kinds } else { Vec::new() },
        "reporting": if chosen.public_reports { reports::choices(records, &org).await? } else { Value::Null },
    })))
}

async fn logo(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Response> {
    let scope = ("legal.read", READS);
    opened(&state, &headers, &org, scope, Settings::any_public).await?;
    let (mime, bytes) = tenancy::logo(&state.records.db, &org)
        .await?
        .ok_or_else(|| ApiError::not_found("No logo."))?;
    let names = [
        (header::CONTENT_TYPE, mime),
        (header::CACHE_CONTROL, "public, max-age=3600".into()),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox".into(),
        ),
    ];
    Ok((names, bytes).into_response())
}

/// A published policy by its slug, or by one it had before: an old link goes on working.
async fn by_slug(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    slug: &str,
) -> ApiResult<RecordView> {
    let scope = ("legal.read", READS);
    opened(state, headers, org, scope, |s| s.public_pages).await?;
    let records = &state.records;
    let mut all = published(records, org).await?;
    let mut at = all
        .iter()
        .position(|p| part(p, "slug").as_deref() == Some(slug));
    if at.is_none() {
        let earlier = having(records, org, "policy-versions", "slug", slug).await?;
        let ids: Vec<String> = earlier.iter().filter_map(|v| part(v, "policy")).collect();
        at = all.iter().position(|p| ids.contains(&p.id));
    }
    at.map(|i| all.swap_remove(i))
        .ok_or_else(|| ApiError::not_found("No such policy"))
}

async fn policy(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, slug)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let p = by_slug(&state, &headers, &org, &slug).await?;
    Ok(Json(json!({
        "slug": part(&p, "slug"), "title": part(&p, "title"),
        "revision": part(&p, "revision"), "effectiveDate": part(&p, "effectiveDate"),
        "content": wording(&p.values), "contentHash": rules::content_hash(wording(&p.values)),
        "updatedAt": p.updated_at,
    })))
}

async fn policy_pdf(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, slug)): Path<(String, String)>,
) -> ApiResult<Response> {
    let p = by_slug(&state, &headers, &org, &slug).await?;
    let (name, bytes) = pdf_of(&state.records, &org, "policies", &p).await?;
    Ok(files::made(&name, "application/pdf", bytes))
}

pub fn read_form<T: DeserializeOwned>(body: Value) -> ApiResult<T> {
    serde_json::from_value(body)
        .map_err(|_| ApiError::bad_request("This form could not be read. Reload the page."))
}

/// A grievance, an appeal, a request or a report of content sent from a public form. `website` is a field people never see: whatever
/// fills it in is a robot, which gets a thank-you and nothing else.
async fn form(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, form)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let scope = ("legal.form", FORMS);
    opened(&state, &headers, &org, scope, |s| match form.as_str() {
        "grievance" => s.public_grievances,
        "appeal" => s.public_appeals,
        "request" => s.public_requests,
        "report" => s.public_reports,
        _ => false,
    })
    .await?;
    let robot = body["website"].as_str().is_some_and(|w| !w.is_empty());
    if robot {
        return Ok((StatusCode::CREATED, Json(json!({ "reference": "" }))));
    }
    let records = &state.records;
    let (made, number) = match form.as_str() {
        "grievance" => {
            let mut input: GrievanceInput = read_form(body)?;
            if input.raised_via.as_deref() != Some("app") {
                input.raised_via = Some("website".into());
            }
            let g = new_grievance(records, &org, VISITOR, &input).await?;
            (g, "grievanceNo")
        }
        "appeal" => {
            let input: AppealInput = read_form(body)?;
            let a = new_appeal(records, &org, VISITOR, &input).await?;
            (a, "appealNo")
        }
        "report" => {
            let mut input: ReportInput = read_form(body)?;
            // Whose content it is, and what it said, is not for a visitor to claim.
            input = ReportInput {
                content_kind: input.content_kind,
                content_url: input.content_url,
                reporter_name: input.reporter_name,
                reporter_email: input.reporter_email,
                reason: input.reason,
                details: input.details,
                ..ReportInput::default()
            };
            if input.content_url.trim().is_empty() {
                let say = "Paste the address of what you report";
                return Err(field_error("contentUrl", say));
            }
            let r = reports::receive(records, &org, VISITOR, &input, "website").await?;
            (r, "reportNo")
        }
        _ => {
            let input: RequestInput = read_form(body)?;
            let r = new_request(records, &org, VISITOR, &input, "website").await?;
            (r, "requestNo")
        }
    };
    Ok((
        StatusCode::CREATED,
        Json(json!({ "reference": part(&made, number) })),
    ))
}
