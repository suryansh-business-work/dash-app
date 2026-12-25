//! The portal's own pages. Every route finds out who asks (`Viewer`) and answers only what that person may see: their own
//! time, the people they manage, or everybody for owners and admins.

use crate::people::{Grant, PersonInput, Viewer};
use crate::releases::ReleaseInput;
use crate::settings::Settings;
use crate::{
    billing, claims, consent, device, hours, messages, pair, people, places, policies, projects,
    releases, reports, settings, shots, team,
};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

type Answer = ApiResult<Json<Value>>;
type Queries = Query<HashMap<String, String>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/device-links/{code}", get(link))
        .route("/device-links/{code}/approve", post(link_yes))
        .route("/device-links/{code}/deny", post(link_no))
        .route("/releases", get(all_releases).post(release_new))
        .route("/releases/{id}", put(release_save).delete(release_delete))
        .route("/o/{org}/me", get(me))
        .route("/o/{org}/me/consent", post(my_consent))
        .route("/o/{org}/me/presence", put(my_presence))
        .route("/o/{org}/me/time-zone", put(my_zone))
        .route("/o/{org}/me/projects", get(my_projects))
        .route("/o/{org}/me/claims", get(my_claims).post(claim))
        .route("/o/{org}/me/claims/{id}/withdraw", post(claim_withdraw))
        .route("/o/{org}/me/messages", get(my_messages).post(write))
        .route("/o/{org}/me/notices", get(my_notices))
        .route("/o/{org}/me/notices/{id}/seen", post(notice_seen))
        .route("/o/{org}/days", get(days))
        .route("/o/{org}/day", get(day))
        .route("/o/{org}/places", get(places))
        .route("/o/{org}/earnings", get(earnings))
        .route("/o/{org}/screenshots/{id}", get(image).delete(image_delete))
        .route("/o/{org}/team/live", get(live))
        .route("/o/{org}/team/claims", get(team_claims))
        .route("/o/{org}/team/claims/{id}/decision", post(decide))
        .route("/o/{org}/team/messages", get(threads))
        .route("/o/{org}/team/messages/{email}", get(thread).post(answer))
        .route("/o/{org}/team/notices", get(notices).post(announce))
        .route("/o/{org}/team/notices/{id}", delete(notice_back))
        .route("/o/{org}/reports/hours", get(report))
        .route("/o/{org}/reports/hours/{kind}", get(report_file))
        .route("/o/{org}/reports/project", get(project_time))
        .route("/o/{org}/billing", get(bill))
        .route("/o/{org}/billing/invoices", post(invoice))
        .route("/o/{org}/billing/file/{kind}", get(bill_file))
        .route("/o/{org}/billing/rates", put(rate))
        .route("/o/{org}/people", get(roster).post(give))
        .route("/o/{org}/people/{email}", put(change).delete(end))
        .route("/o/{org}/devices", get(devices))
        .route("/o/{org}/devices/{id}", delete(revoke))
        .route("/o/{org}/settings", get(read_settings).put(save_settings))
        .route("/o/{org}/settings/preview", post(preview))
        .route("/o/{org}/setup", get(setup).post(setup_step))
}

fn of<'a>(q: &'a HashMap<String, String>, k: &str) -> &'a str {
    q.get(k).map(String::as_str).unwrap_or_default()
}

async fn viewer(s: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Viewer> {
    Viewer::of(s, headers, org).await
}

/// The signed-in person with their own access.
async fn myself(s: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<(Viewer, Grant)> {
    let v = viewer(s, headers, org).await?;
    let g = v.person(&s.records, "").await?;
    if !g.active {
        return Err(ApiError::forbidden(
            "Your access to the Time Tracker ended.",
        ));
    }
    Ok((v, g))
}

// ── Connecting a computer ────────────────────────────────────────────────────────────────────────────────────────────

async fn link(State(s): State<AppState>, headers: HeaderMap, Path(code): Path<String>) -> Answer {
    Ok(Json(pair::asked(&s, &headers, &code).await?))
}

#[derive(Deserialize)]
struct OrgInput {
    org: String,
}

async fn link_yes(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
    Json(input): Json<OrgInput>,
) -> Answer {
    Ok(Json(
        pair::answer(&s, &headers, &code, Some(&input.org)).await?,
    ))
}

async fn link_no(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(code): Path<String>,
) -> Answer {
    Ok(Json(pair::answer(&s, &headers, &code, None).await?))
}

// ── Releases, for the platform team ──────────────────────────────────────────────────────────────────────────────────

async fn all_releases(State(s): State<AppState>, headers: HeaderMap) -> Answer {
    releases::must_be_platform(&s.user(&headers)?)?;
    Ok(Json(
        json!({ "releases": releases::list(&s.records, &s.cfg.public_origin, false).await? }),
    ))
}

async fn release_new(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ReleaseInput>,
) -> Answer {
    let user = s.user(&headers)?;
    releases::must_be_platform(&user)?;
    Ok(Json(
        json!({ "release": releases::save(&s.records, None, input, &user.email).await? }),
    ))
}

async fn release_save(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<ReleaseInput>,
) -> Answer {
    let user = s.user(&headers)?;
    releases::must_be_platform(&user)?;
    releases::exists(&s.records, &id).await?;
    Ok(Json(
        json!({ "release": releases::save(&s.records, Some(&id), input, &user.email).await? }),
    ))
}

async fn release_delete(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Answer {
    releases::must_be_platform(&s.user(&headers)?)?;
    releases::delete(&s.records, &id).await?;
    Ok(Json(json!({ "deleted": true })))
}

// ── Me ───────────────────────────────────────────────────────────────────────────────────────────────────────────────

async fn me(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    Ok(Json(team::me(&s.records, &v).await?))
}

#[derive(Deserialize)]
struct ConsentInput {
    version: String,
    accept: bool,
    #[serde(default)]
    name: String,
}

async fn my_consent(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<ConsentInput>,
) -> Answer {
    let (v, g) = myself(&s, &headers, &org).await?;
    if input.accept {
        let text = consent::current(&s.records, &org).await?;
        if text.version != input.version {
            return Err(ApiError::conflict(text.json()));
        }
        let name = consent::name(&settings::read(&s.records, &org).await?.0, &input.name)?;
        consent::accept(&s.records, &org, &g.email, &text, "", &name).await?;
    } else {
        device::stop(&s, &org, &g.email).await?;
    }
    Ok(Json(team::me(&s.records, &v).await?))
}

#[derive(Deserialize)]
struct PresenceInput {
    state: String,
    #[serde(default)]
    note: String,
}

async fn my_presence(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<PresenceInput>,
) -> Answer {
    let (_, g) = myself(&s, &headers, &org).await?;
    Ok(Json(
        json!({ "presence": people::set_presence(&s.records, &org, &g.email, &input.state, &input.note).await? }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ZoneInput {
    time_zone: String,
}

async fn my_zone(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<ZoneInput>,
) -> Answer {
    let (_, g) = myself(&s, &headers, &org).await?;
    let zone = people::choose_zone(&s.records, &org, &g, &input.time_zone, "").await?;
    Ok(Json(json!({ "timeZone": zone })))
}

async fn my_projects(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    Ok(Json(projects::choices(&s.records, &org, &v.email).await?))
}

async fn my_claims(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    let (set, _) = settings::read(&s.records, &org).await?;
    let reasons = settings::choices(&s.records.offered(&org, "claims", "reason"));
    Ok(Json(json!({
        "claims": claims::of_person(&s.records, &org, &v.email, 200).await?, "enabled": set.off_computer.enabled,
        "maxDaysBack": set.off_computer.max_days_back, "reasons": reasons,
        "access": people::find(&s.records, &org, &v.email).await?.is_some_and(|g| g.active),
    })))
}

async fn claim(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<claims::ClaimInput>,
) -> Answer {
    let (_, g) = myself(&s, &headers, &org).await?;
    Ok(Json(
        json!({ "claim": claims::add(&s.records, &s.cfg.public_origin, &org, &g, input).await? }),
    ))
}

async fn claim_withdraw(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    Ok(Json(
        json!({ "claim": claims::withdraw(&s.records, &org, &v.email, &id).await? }),
    ))
}

async fn my_messages(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let (_, g) = myself(&s, &headers, &org).await?;
    conversation(&s, &org, &g, messages::Side::Person).await
}

/// A conversation as one end opens it, which reads it.
async fn conversation(s: &AppState, org: &str, g: &Grant, side: messages::Side) -> Answer {
    let list = messages::list(&s.records, org, &g.email, side, None).await?;
    let last = list.iter().filter_map(|m| m["at"].as_i64()).max();
    if let Some(last) = last.filter(|_| list.iter().any(|m| m["from"] != "me"))
        && messages::unread(&s.records, org, &g.email, side).await? > 0
    {
        messages::read(&s.records, org, g, side, last).await?;
    }
    Ok(Json(
        json!({ "messages": list, "person": { "email": g.email, "name": g.called() } }),
    ))
}

#[derive(Deserialize)]
struct TextInput {
    text: String,
}

async fn write(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<TextInput>,
) -> Answer {
    let (v, g) = myself(&s, &headers, &org).await?;
    let by = messages::Writer {
        side: messages::Side::Person,
        email: &v.email,
        name: &v.name,
    };
    Ok(Json(
        json!({ "message": messages::write(&s.records, &org, &g, &by, "", &input.text).await? }),
    ))
}

async fn notice_seen(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    messages::seen(&s.records, &org, &v.email, &id).await?;
    Ok(Json(json!({ "seen": true })))
}

// ── Days, of oneself or of somebody one manages ──────────────────────────────────────────────────────────────────────

async fn days(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Queries,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    let g = v.person(&s.records, of(&q, "person")).await?;
    let mut out = hours::of_person(&s.records, &org, &g, of(&q, "from"), of(&q, "to")).await?;
    out["person"] = json!({ "email": g.email, "name": g.called(), "timeZone": g.zone });
    Ok(Json(out))
}

/// What the hours earned, for the person and the owners; `null` for everybody else and without a rate.
async fn earnings(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Queries,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    let g = v.person(&s.records, of(&q, "person")).await?;
    let found = billing::earnings(&s.records, &v, &g, of(&q, "from"), of(&q, "to")).await?;
    Ok(Json(json!({ "earnings": found })))
}

async fn places(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Queries,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    let g = v.person(&s.records, of(&q, "person")).await?;
    hours::range(of(&q, "from"), of(&q, "to"))?;
    let found = places::seen(&s.records, &v, &g, of(&q, "from"), of(&q, "to")).await?;
    Ok(Json(json!({ "places": found, "timeZone": g.zone })))
}

async fn day(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Queries,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    let g = v.person(&s.records, of(&q, "person")).await?;
    Ok(Json(team::day(&s.records, &v, &g, of(&q, "day")).await?))
}

async fn image(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Queries,
) -> ApiResult<Response> {
    let v = viewer(&s, &headers, &org).await?;
    let g = v.person(&s.records, of(&q, "person")).await?;
    shots::image(&s.records, &v, &g, &id, of(&q, "size") == "thumb").await
}

async fn image_delete(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Queries,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    let g = v.person(&s.records, of(&q, "person")).await?;
    Ok(Json(shots::delete(&s.records, &v, &g, &id).await?))
}

// ── The team ─────────────────────────────────────────────────────────────────────────────────────────────────────────

async fn live(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    Ok(Json(team::live(&s.records, &v).await?))
}

async fn team_claims(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Queries,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    v.must_lead()?;
    let mut filter = if v.all {
        Document::new()
    } else {
        doc! { "values.employee": { "$in": &v.reports } }
    };
    if !of(&q, "status").is_empty() {
        filter.insert("values.status", of(&q, "status"));
    }
    let names: HashMap<String, String> = people::list(&s.records, &org, v.team())
        .await?
        .into_iter()
        .map(|g| (g.email.clone(), g.called()))
        .collect();
    let mut rows = claims::list(&s.records, &org, filter, 500).await?;
    for r in &mut rows {
        r["name"] = json!(names.get(r["person"].as_str().unwrap_or_default()));
    }
    let reasons = settings::choices(&s.records.offered(&org, "claims", "reason"));
    Ok(Json(json!({ "claims": rows, "reasons": reasons })))
}

#[derive(Deserialize)]
struct Decision {
    approve: bool,
    #[serde(default)]
    note: String,
}

async fn decide(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Decision>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    let done = claims::decide(
        &s.records,
        &s.cfg.public_origin,
        &v,
        &id,
        input.approve,
        &input.note,
    )
    .await?;
    Ok(Json(json!({ "claim": done })))
}

async fn threads(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    v.must_lead()?;
    Ok(Json(
        json!({ "threads": messages::threads(&s.records, &v).await? }),
    ))
}

async fn thread(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    v.must_lead()?;
    let g = v.person(&s.records, &email).await?;
    conversation(&s, &org, &g, messages::Side::Manager).await
}

async fn answer(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
    Json(input): Json<TextInput>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    let g = v.person(&s.records, &email).await?;
    Ok(Json(
        json!({ "message": messages::to_person(&s.records, &s.cfg.public_origin, &v, &g, &input.text).await? }),
    ))
}

/// What was told to me, seen or not.
async fn my_notices(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let (_, g) = myself(&s, &headers, &org).await?;
    let notices = messages::past(&s.records, &org, &g.email, None).await?;
    Ok(Json(json!({ "notices": notices })))
}

async fn notices(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    Ok(Json(
        json!({ "notices": messages::notices(&s.records, &v).await? }),
    ))
}

async fn announce(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<messages::NoticeInput>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    Ok(Json(
        json!({ "notice": messages::announce(&s.records, &v, &input).await? }),
    ))
}

async fn notice_back(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    messages::take_back(&s.records, &v, &id).await?;
    Ok(Json(json!({ "deleted": true })))
}

// ── Reports and billing ──────────────────────────────────────────────────────────────────────────────────────────────

async fn ask_report(
    s: &AppState,
    headers: &HeaderMap,
    org: &str,
    q: &HashMap<String, String>,
) -> ApiResult<(Viewer, reports::Report)> {
    let v = viewer(s, headers, org).await?;
    let (from, to) = (of(q, "from"), of(q, "to"));
    let r = reports::asked(&s.records, &v, Some(of(q, "person")), from, to).await?;
    Ok((v, r))
}

async fn report(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Queries,
) -> Answer {
    Ok(Json(json!(ask_report(&s, &headers, &org, &q).await?.1)))
}

fn no_file() -> ApiError {
    ApiError::not_found("Reports come as pdf, csv or xlsx.")
}

async fn report_file(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, kind)): Path<(String, String)>,
    Query(q): Queries,
) -> ApiResult<Response> {
    let (v, r) = ask_report(&s, &headers, &org, &q).await?;
    match kind.as_str() {
        "csv" | "xlsx" => reports::hours_sheet(&r, kind == "xlsx"),
        "pdf" => reports::hours_pdf(&s.records, &v, &r).await,
        _ => Err(no_file()),
    }
}

async fn ask_bill(
    s: &AppState,
    headers: &HeaderMap,
    org: &str,
    q: &HashMap<String, String>,
) -> ApiResult<billing::Bill> {
    let v = viewer(s, headers, org).await?;
    hours::range(of(q, "from"), of(q, "to"))?;
    billing::bill(&s.records, &v, of(q, "from"), of(q, "to")).await
}

async fn bill(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Queries,
) -> Answer {
    Ok(Json(json!(ask_bill(&s, &headers, &org, &q).await?)))
}

async fn bill_file(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, kind)): Path<(String, String)>,
    Query(q): Queries,
) -> ApiResult<Response> {
    let b = ask_bill(&s, &headers, &org, &q).await?;
    let (from, to) = (of(&q, "from"), of(&q, "to"));
    match kind.as_str() {
        "csv" | "xlsx" => reports::billing_sheet(&b, from, to, kind == "xlsx"),
        "pdf" => reports::billing_pdf(&s.records, &org, &b, from, to).await,
        _ => Err(no_file()),
    }
}

async fn invoice(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<billing::InvoiceInput>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    Ok(Json(
        json!({ "invoice": billing::invoice(&s.records, &v, &input).await? }),
    ))
}

async fn project_time(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Queries,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    let (project, from, to) = (of(&q, "project"), of(&q, "from"), of(&q, "to"));
    Ok(Json(
        team::project_time(&s.records, &v, project, from, to).await?,
    ))
}

async fn rate(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<billing::RateInput>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    Ok(Json(billing::save_rate(&s.records, &v, &input).await?))
}

// ── People, devices, settings ────────────────────────────────────────────────────────────────────────────────────────

async fn roster(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    let (set, _) = settings::read(&s.records, &org).await?;
    Ok(Json(
        json!({ "people": team::roster(&s.records, &v).await?, "mayEdit": v.all, "work": set.work }),
    ))
}

async fn give(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<PersonInput>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    Ok(Json(
        json!({ "person": people::give(&s, &v, input).await?.json() }),
    ))
}

async fn change(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
    Json(input): Json<PersonInput>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    let input = PersonInput { email, ..input };
    Ok(Json(
        json!({ "person": people::change(&s.records, &v, input).await?.json() }),
    ))
}

async fn end(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    v.must_own()?;
    let g = v.person(&s.records, &email).await?;
    people::end(&s.records, &org, &g.email).await?;
    Ok(Json(
        json!({ "person": v.person(&s.records, &email).await?.json() }),
    ))
}

async fn devices(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    v.must_lead()?;
    let names: HashMap<String, String> = people::list(&s.records, &org, v.team())
        .await?
        .into_iter()
        .map(|g| (g.email.clone(), g.called()))
        .collect();
    let mut rows = team::devices(&s.records, &v, v.team()).await?;
    for r in &mut rows {
        r["person"] = json!(names.get(r["email"].as_str().unwrap_or_default()));
    }
    let newest = releases::list(&s.records, &s.cfg.public_origin, true)
        .await?
        .first()
        .map(|r| r["version"].clone());
    Ok(Json(json!({ "devices": rows, "newest": newest })))
}

async fn revoke(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    pair::revoke(&s.records, &v, &id).await?;
    Ok(Json(json!({ "revoked": true })))
}

/// The settings with the consent text they make.
async fn shown(s: &AppState, v: &Viewer, set: &Settings, version: i64) -> Answer {
    let name = portal_engine::tenancy::org_name(&s.records.db, &v.org).await?;
    let policy = policies::one(&s.records, &v.org, &set.consent_policy).await?;
    Ok(Json(json!({
        "settings": set, "version": version, "consent": consent::write(&name, set, policy).json(), "mayEdit": v.all,
        "currency": s.records.currency(&v.org), "policies": policies::choices(&s.records, &v.org).await?,
        "projects": projects::open_names(&s.records, &v.org).await?,
    })))
}

async fn read_settings(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    v.must_lead()?;
    let (set, version) = settings::read(&s.records, &org).await?;
    shown(&s, &v, &set, version).await
}

#[derive(Deserialize)]
struct SettingsInput {
    settings: Settings,
    version: i64,
}

async fn save_settings(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<SettingsInput>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    v.must_own()?;
    let (set, version) =
        settings::save(&s.records, &org, input.settings, input.version, &v.email).await?;
    consent::current(&s.records, &org).await?;
    shown(&s, &v, &set, version).await
}

/// The consent text that settings would make, before anybody saves them.
async fn preview(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<SettingsInput>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    v.must_own()?;
    shown(&s, &v, &input.settings, input.version).await
}

async fn setup(State(s): State<AppState>, headers: HeaderMap, Path(org): Path<String>) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    Ok(Json(team::setup(&s.records, &v).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepInput {
    consent: Option<String>,
    hidden: Option<bool>,
}

async fn setup_step(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<StepInput>,
) -> Answer {
    let v = viewer(&s, &headers, &org).await?;
    Ok(Json(
        team::setup_step(&s.records, &v, input.consent.as_deref(), input.hidden).await?,
    ))
}
