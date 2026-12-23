//! The lead routes under `/api/o/{org}/crm/…`: the leads list, the lead form (create, edit, delete), the status
//! (forward only), the live duplicate check, recalculating every score, email statuses for the badges, the city
//! list, the AI stage suggestion and one-field dynamic field changes. Members of the organization work leads;
//! settings need an owner or admin.

use crate::leads::inbound;
use crate::leads::model::Contact;
use crate::leads::places::{self, Location};
use crate::leads::service::{self, Near};
use crate::leads::table::{Filter, Query};
use crate::leads::{LOCATE_JOB, RESCORE_JOB, choices, settings};
use crate::rules::CustomField;
use crate::who::{Who, who};
use axum::Json;
use axum::Router;
use axum::extract::{Path, Query as Params, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::jobs::NewJob;
use serde::Deserialize;
use serde_json::{Map, Value, json};

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/crm/leads", get(list).post(create))
        .route("/o/{org}/crm/leads/meta", get(meta))
        .route("/o/{org}/crm/leads/duplicates", post(duplicates))
        .route("/o/{org}/crm/leads/rescore", post(rescore))
        .route(
            "/o/{org}/crm/leads/{id}/form",
            get(form).put(update).delete(remove),
        )
        .route(
            "/o/{org}/crm/leads/{id}/status",
            get(status).post(set_status),
        )
        .route("/o/{org}/crm/email-statuses", post(email_statuses))
        .route("/o/{org}/crm/places", get(places))
        .route("/o/{org}/crm/leads/locate", post(locate))
        .route("/o/{org}/crm/leads/service-titles", get(service_titles))
        .route(
            "/o/{org}/crm/settings/locations",
            get(locations).put(save_locations),
        )
        .route(
            "/o/{org}/crm/settings/lead-form",
            get(lead_form).put(save_lead_form),
        )
        .route(
            "/o/{org}/crm/settings/incoming-mail",
            get(incoming_mail).put(save_incoming_mail),
        )
        .route("/o/{org}/crm/choices", get(choice_counts))
        .route("/o/{org}/crm/choices/replace", post(replace_choice))
        .route("/o/{org}/crm/settings/stages/suggest", post(suggest))
        .route("/o/{org}/crm/settings/fields/reorder", post(reorder_fields))
        .route(
            "/o/{org}/crm/settings/fields/{key}",
            put(save_field).delete(delete_field),
        )
}

async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Who> {
    crate::who::manager(
        state,
        headers,
        org,
        "Only the organization's owners and admins can change CRM settings.",
    )
    .await
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ListParams {
    #[serde(default)]
    q: String,
    #[serde(default)]
    page: Option<usize>,
    #[serde(default)]
    page_size: Option<usize>,
    #[serde(default)]
    sort: Option<String>,
    #[serde(default)]
    dir: Option<String>,
    /// The column filters as JSON (`[{ field, op, value?, values? }]`).
    #[serde(default)]
    filters: Option<String>,
    #[serde(default)]
    lat: Option<f64>,
    #[serde(default)]
    lng: Option<f64>,
    #[serde(default)]
    radius_km: Option<f64>,
    /// Nearby around a city (and area) of the location list instead of a position.
    #[serde(default)]
    city: Option<String>,
    #[serde(default)]
    area: Option<String>,
}

/// The centre of a nearby search: a position, or a city (and area) from the location list.
pub async fn near_centre(
    records: &portal_engine::records::Records,
    org: &str,
    lat: Option<f64>,
    lng: Option<f64>,
    city: Option<&str>,
    area: Option<&str>,
    radius_km: Option<f64>,
) -> ApiResult<Option<Near>> {
    let radius_km = radius_km.unwrap_or(5.0);
    match (lat, lng) {
        (Some(lat), Some(lng)) => {
            return Ok(Some(Near {
                lat,
                lng,
                radius_km,
            }));
        }
        (Some(_), None) | (None, Some(_)) => {
            return Err(ApiError::bad_request(
                "Give a valid latitude and longitude together",
            ));
        }
        (None, None) => {}
    }
    let Some(city) = city.map(str::trim).filter(|c| !c.is_empty()) else {
        return Ok(None);
    };
    let (list, _) = crate::store::locations_of(records, org).await?;
    match places::city_area_point(&list, city, area) {
        Some((lat, lng)) => Ok(Some(Near {
            lat,
            lng,
            radius_km,
        })),
        None => Err(ApiError::new(
            StatusCode::PRECONDITION_FAILED,
            "This place cannot be put on the map yet",
        )),
    }
}

async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Params(p): Params<ListParams>,
) -> Res {
    who(&state, &headers, &org).await?;
    let filters: Vec<Filter> = match p.filters.as_deref().filter(|f| !f.trim().is_empty()) {
        Some(f) => serde_json::from_str(f)
            .map_err(|_| ApiError::bad_request("filters must be a JSON list of column filters."))?,
        None => Vec::new(),
    };
    let q = Query {
        q: p.q,
        page: p.page.unwrap_or(1),
        page_size: p.page_size.unwrap_or(25),
        sort: p.sort,
        dir: p.dir,
        filters,
    };
    let near = near_centre(
        &state.records,
        &org,
        p.lat,
        p.lng,
        p.city.as_deref(),
        p.area.as_deref(),
        p.radius_km,
    )
    .await?;
    Ok(Json(service::table(&state.records, &org, &q, near).await?))
}

async fn meta(State(state): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Res {
    let w = who(&state, &headers, &org).await?;
    let mut v = service::form_meta(&state.records, &org, None).await?;
    v["canManage"] = json!(w.manager);
    Ok(Json(v))
}

async fn form(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let mut v = service::form_meta(&state.records, &org, Some(&id)).await?;
    v["canManage"] = json!(w.manager);
    Ok(Json(v))
}

#[derive(Deserialize)]
struct LeadBody {
    values: Map<String, Value>,
    #[serde(default)]
    version: Option<i64>,
}

async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<LeadBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let w = who(&state, &headers, &org).await?;
    require_category(&b.values)?;
    let saved = service::create(&state.records, &org, &b.values, &w.email).await?;
    Ok((StatusCode::CREATED, Json(json!({ "lead": saved.json() }))))
}

async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<LeadBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    require_category(&b.values)?;
    let saved = service::update(&state.records, &org, &id, &b.values, b.version, &w.email).await?;
    Ok(Json(json!({ "lead": saved.json() })))
}

/// The lead form always sends its Category, which it requires (picked from a select): a form that sends it
/// blank is refused. Agents and imports that leave it out are not.
fn require_category(values: &Map<String, Value>) -> ApiResult<()> {
    match values.get("category") {
        Some(Value::String(c)) if c.trim().is_empty() => {}
        Some(Value::Null) => {}
        _ => return Ok(()),
    }
    let mut f = std::collections::BTreeMap::new();
    f.insert("category".to_owned(), "Category is required".to_owned());
    Err(service::invalid(f))
}

#[derive(Deserialize)]
struct VersionParam {
    #[serde(default)]
    version: Option<i64>,
}

async fn remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Params(p): Params<VersionParam>,
) -> ApiResult<StatusCode> {
    let w = who(&state, &headers, &org).await?;
    service::delete(&state.records, &org, &id, p.version, &w.email).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(service::status(&state.records, &org, &id).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatusBody {
    #[serde(default)]
    stage: String,
    #[serde(default)]
    version: Option<i64>,
    #[serde(default)]
    lost_reason: Option<String>,
}

async fn set_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<StatusBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let (saved, view) = service::set_status(
        &state.records,
        &org,
        &id,
        &b.stage,
        b.version,
        b.lost_reason.as_deref(),
        &w.email,
    )
    .await?;
    Ok(Json(json!({ "lead": saved.json(), "status": view })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DupBody {
    #[serde(default)]
    contacts: Vec<Contact>,
    #[serde(default)]
    website: String,
    #[serde(default)]
    exclude: Option<String>,
}

async fn duplicates(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<DupBody>,
) -> Res {
    who(&state, &headers, &org).await?;
    let items = service::duplicates_check(
        &state.records,
        &org,
        &b.contacts,
        &b.website,
        b.exclude.as_deref(),
    )
    .await?;
    Ok(Json(json!({ "items": items })))
}

async fn rescore(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let w = who(&state, &headers, &org).await?;
    let job = state
        .records
        .jobs()
        .start(
            &org,
            NewJob::new(RESCORE_JOB, "Recalculate lead quality scores", &w.email).url("/leads"),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(json!(job))))
}

#[derive(Deserialize)]
struct EmailsBody {
    emails: Vec<String>,
}

async fn email_statuses(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<EmailsBody>,
) -> Res {
    who(&state, &headers, &org).await?;
    let statuses = service::email_statuses(&state.records, &org, &b.emails).await?;
    Ok(Json(json!({ "statuses": statuses })))
}

/// The cities (with their areas) a nearby search can start from: the organization's location list.
async fn places(State(state): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Res {
    who(&state, &headers, &org).await?;
    let (items, _) = crate::store::locations_of(&state.records, &org).await?;
    Ok(Json(json!({ "items": items })))
}

async fn locations(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    who(&state, &headers, &org).await?;
    let (cities, revision) = crate::store::locations_of(&state.records, &org).await?;
    Ok(Json(json!({ "cities": cities, "revision": revision })))
}

#[derive(Deserialize)]
struct LocationsBody {
    cities: Vec<Location>,
    #[serde(default)]
    revision: i64,
}

/// Saves the location list (owners and admins), then places every lead again in the background.
async fn save_locations(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<LocationsBody>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let (cities, revision, job) =
        super::save_locations(&state.records, &org, &b.cities, b.revision, &w.email).await?;
    Ok(Json(
        json!({ "cities": cities, "revision": revision, "job": job }),
    ))
}

/// "Locate leads": places every lead again from its map link, area or city, 1000 a step.
async fn locate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let w = who(&state, &headers, &org).await?;
    let job = state
        .records
        .jobs()
        .start(
            &org,
            NewJob::new(LOCATE_JOB, "Locate leads on the map", &w.email).url("/leads"),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(json!(job))))
}

/// The inboxes whose unknown senders become leads (none until chosen).
async fn incoming_mail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let mut out = inbound::view(&state.records, &org).await?;
    out["canManage"] = json!(w.manager);
    Ok(Json(out))
}

async fn save_incoming_mail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<inbound::Choice>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let mut out = inbound::save(&state.records, &org, &b, &w.email).await?;
    out["canManage"] = json!(true);
    Ok(Json(out))
}

/// What leads pick from lists, with how many hold each value; `canManage`: whether the asker may change them.
async fn choice_counts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let mut out = choices::view(&state.records, &org).await?;
    out["canManage"] = json!(w.manager);
    Ok(Json(out))
}

/// One value changed for another on every lead that has it, in the background (owners and admins).
async fn replace_choice(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(m): Json<choices::Move>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let w = manager(&state, &headers, &org).await?;
    let job = choices::start_replace(&state.records, &org, m, &w.email).await?;
    Ok((StatusCode::CREATED, Json(job)))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TitlesParams {
    #[serde(default)]
    lead_type: String,
    #[serde(default)]
    category: String,
}

/// The Services Offered catalogue titles the lead form offers for this lead type and category: the active
/// titles filed under the group named like the category; none until a category
/// is picked.
async fn service_titles(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Params(p): Params<TitlesParams>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(json!({
        "titles": super::service_titles(&state.records, &org, &p.lead_type, &p.category).await?
    })))
}

#[derive(Deserialize)]
struct SuggestBody {
    #[serde(default, rename = "leadType")]
    lead_type: String,
    #[serde(default)]
    goal: String,
}

async fn suggest(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<SuggestBody>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    Ok(Json(
        settings::suggest_stages(&state.records, &org, &b.lead_type, &b.goal, &w.email).await?,
    ))
}

async fn lead_form(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(super::form::read(&state.records, &org).await?))
}

#[derive(Deserialize)]
struct LeadFormBody {
    groups: super::form::Groups,
    #[serde(default)]
    revision: i64,
}

async fn save_lead_form(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<LeadFormBody>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    Ok(Json(
        super::form::save(&state.records, &org, &b.groups, b.revision, &w.email).await?,
    ))
}

#[derive(Deserialize)]
struct ReorderBody {
    keys: Vec<String>,
}

async fn reorder_fields(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<ReorderBody>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let fields = settings::reorder_fields(&state.records, &org, &b.keys, &w.email).await?;
    let (_, revision) = crate::store::fields_of(&state.records.db, &org).await?;
    Ok(Json(json!({ "fields": fields, "revision": revision })))
}

async fn save_field(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, key)): Path<(String, String)>,
    Json(mut field): Json<CustomField>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    field.key = if key == "new" { String::new() } else { key };
    let saved = settings::save_field(&state.records, &org, field, &w.email).await?;
    let (_, revision) = crate::store::fields_of(&state.records.db, &org).await?;
    Ok(Json(json!({ "field": saved, "revision": revision })))
}

async fn delete_field(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, key)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let w = manager(&state, &headers, &org).await?;
    settings::delete_field(&state.records, &org, &key, &w.email).await?;
    Ok(StatusCode::NO_CONTENT)
}
