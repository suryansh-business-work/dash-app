//! Links: creating a short link (code, tags, own site or external), its click statistics, erasing clicks, and the
//! organization's link privacy settings (retention, privacy signals, blocked and own domains).

use crate::common::{CLICKS, POLICY, every, fields, live, manager, opt, refuse, s, save, viewer};
use crate::journeys::JOURNEYS;
use crate::links::{self, Click, Utm};
use crate::util::{DAY_MS, now_ms, text};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post, routing::put};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/links/new", post(create))
        .route("/o/{org}/links/check", get(check_code))
        .route("/o/{org}/links/page", post(page_route))
        .route("/o/{org}/links/policy", get(get_policy).put(put_policy))
        .route("/o/{org}/links/policy/sweep", post(sweep_now))
        .route("/o/{org}/links/policy/rotate", post(rotate))
        .route("/o/{org}/links/{id}/stats", get(stats))
        .route("/o/{org}/links/{id}/erase", post(erase))
        .route("/o/{org}/links/{id}", put(edit))
}

#[derive(Debug, Clone)]
pub struct Policy {
    pub own: Vec<String>,
    pub blocked: Vec<String>,
    pub retention_days: i64,
    pub honour: bool,
    pub salt: String,
    pub salt_rotated_at: Option<i64>,
    pub last_purge_at: Option<i64>,
    pub last_purged: i64,
}

fn strings(d: &Document, key: &str) -> Vec<String> {
    d.get_array(key)
        .map(|a| {
            a.iter()
                .filter_map(|b| b.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn new_salt() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// The organization's link settings, made on first use.
pub async fn policy(records: &Records, org: &str) -> ApiResult<Policy> {
    let coll = records.db.collection::<Document>(POLICY);
    let d = match coll.find_one(doc! { "_id": org }).await? {
        Some(d) => d,
        None => {
            let d = doc! { "_id": org, "own": [], "blocked": [], "retentionDays": links::RETENTION_DEFAULT, "honour": true, "salt": new_salt(), "saltRotatedAt": now_ms(), "lastPurged": 0_i64 };
            let _ = coll.insert_one(d.clone()).await;
            coll.find_one(doc! { "_id": org }).await?.unwrap_or(d)
        }
    };
    Ok(Policy {
        own: strings(&d, "own"),
        blocked: strings(&d, "blocked"),
        retention_days: d
            .get_i64("retentionDays")
            .unwrap_or(links::RETENTION_DEFAULT),
        honour: d.get_bool("honour").unwrap_or(true),
        salt: d.get_str("salt").unwrap_or_default().to_owned(),
        salt_rotated_at: d.get_i64("saltRotatedAt").ok(),
        last_purge_at: d.get_i64("lastPurgeAt").ok(),
        last_purged: d.get_i64("lastPurged").unwrap_or(0),
    })
}

pub fn short_url(state: &AppState, org: &str, code: &str) -> String {
    format!(
        "{}/api/r/{org}/{code}",
        state.cfg.public_origin.trim_end_matches('/')
    )
}

/// Is a custom path free? The problem message, or None.
async fn code_problem(records: &Records, org: &str, code: &str) -> ApiResult<Option<&'static str>> {
    if !links::is_custom_code(code) {
        return Ok(Some(links::CUSTOM_CODE_MESSAGE));
    }
    Ok(taken(records, org, code)
        .await?
        .then_some(links::TAKEN_MESSAGE))
}

async fn taken(records: &Records, org: &str, code: &str) -> ApiResult<bool> {
    let mut m = Map::new();
    m.insert("code".into(), json!(code));
    // Deleted links keep their path, so a printed link never starts pointing somewhere else.
    let live = !records.all(org, "links", &m).await?.is_empty();
    let deleted = records
        .coll("links")
        .count_documents(doc! { "orgId": org, "values.code": code })
        .await?
        > 0;
    Ok(live || deleted)
}

#[derive(Deserialize)]
struct CodeQuery {
    code: String,
}

async fn check_code(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<CodeQuery>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let code = q.code.trim().to_lowercase();
    let problem = code_problem(&state.records, &org, &code).await?;
    Ok(Json(
        json!({ "code": code, "available": problem.is_none(), "problem": problem, "url": short_url(&state, &org, &code) }),
    ))
}

/// Pages opened for one person's address, and for one organization, in a minute.
const PAGES: portal_engine::ratelimit::Limit = portal_engine::ratelimit::Limit::per_minute(30, 120);

#[derive(Deserialize)]
struct PageInput {
    url: String,
}

/// The title, text and picture the destination shows of itself.
async fn page_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<PageInput>,
) -> ApiResult<Json<crate::link_page::Page>> {
    viewer(&state, &headers, &org).await?;
    let ip = crate::api_public::client_ip(&headers);
    state
        .limiter
        .check("marketing-link-page", ip.as_deref(), &org, PAGES)?;
    Ok(Json(crate::link_page::open(&i.url).await?))
}

/// The checks of the new-link form, by field.
pub fn check_input(input: &Value) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    let label = s(&input["label"]);
    if label.chars().count() < 3 {
        out.push(("label", "Label must be at least 3 characters"));
    } else if label.chars().count() > 120 {
        out.push(("label", "Label must be 120 characters or fewer"));
    }
    if s(&input["destination"]).is_empty() {
        out.push(("destination", "Destination is required"));
    }
    let channel = s(&input["channel"]);
    if !links::SOURCES.iter().any(|(v, _)| *v == channel) {
        out.push(("channel", "Pick where this link is going"));
    } else if channel == "other" && s(&input["channelOther"]).is_empty() {
        out.push(("channelOther", "Say what the channel is"));
    }
    let medium = s(&input["medium"]);
    if !links::MEDIUMS.iter().any(|(v, _)| *v == medium) {
        out.push(("medium", "Pick a medium"));
    } else if medium == "other" && s(&input["mediumOther"]).is_empty() {
        out.push(("mediumOther", "Say what the medium is"));
    }
    for k in ["channelOther", "mediumOther"] {
        if s(&input[k]).chars().count() > 60 {
            out.push((k, "Keep it under 60 characters"));
        }
    }
    out
}

/// Checks the form, classifies the destination and makes the utm tags: every value of a link but its path.
/// `code_problem` is what is wrong with the path, when one was asked for.
async fn shape(
    records: &Records,
    org: &str,
    input: &Value,
    code_problem: Option<&'static str>,
) -> ApiResult<Map<String, Value>> {
    let mut problems: Vec<(&str, String)> = check_input(input)
        .into_iter()
        .map(|(k, m)| (k, m.to_owned()))
        .collect();
    let pol = policy(records, org).await?;
    let destination = s(&input["destination"]);
    let external = if destination.is_empty() {
        false
    } else {
        match links::classify(&destination, &pol.own, &pol.blocked) {
            Ok(e) => e,
            Err(message) => {
                problems.push(("destination", message));
                false
            }
        }
    };
    if let Some(p) = code_problem {
        problems.push(("code", p.to_owned()));
    }
    let campaign = opt(&input["campaign"]);
    let campaign_name = match &campaign {
        Some(id) => match records
            .get(org, "campaigns", id)
            .await?
            .filter(|c| c.deleted_at.is_none())
        {
            Some(c) => text(&c.values, "name"),
            None => {
                problems.push(("campaign", "That campaign no longer exists".to_owned()));
                None
            }
        },
        None => None,
    };
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    let channel = s(&input["channel"]);
    let medium = s(&input["medium"]);
    let utm = Utm {
        source: links::utm_of(
            links::SOURCES,
            &channel,
            opt(&input["channelOther"]).as_deref(),
        )
        .unwrap_or_default(),
        medium: links::utm_of(
            links::MEDIUMS,
            &medium,
            opt(&input["mediumOther"]).as_deref(),
        )
        .unwrap_or_default(),
        campaign: campaign_name
            .map(|n| links::utm_slug(&n))
            .filter(|c| !c.is_empty()),
    };
    let mut values = Map::new();
    values.insert("label".into(), json!(s(&input["label"])));
    values.insert("destination".into(), json!(destination));
    values.insert(
        "kind".into(),
        json!(if external { "external" } else { "short" }),
    );
    values.insert("channel".into(), json!(channel));
    values.insert("medium".into(), json!(medium));
    for k in [
        "channelOther",
        "mediumOther",
        "previewTitle",
        "previewDescription",
        "previewImage",
        "campaign",
    ] {
        values.insert(k.into(), json!(opt(&input[k])));
    }
    values.insert("utmSource".into(), json!(utm.source));
    values.insert("utmMedium".into(), json!(utm.medium));
    values.insert("utmCampaign".into(), json!(utm.campaign));
    Ok(values)
}

async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Value>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&state, &headers, &org).await?;
    let link = make(&state.records, &org, &input, &who.email).await?;
    let code = text(&link.values, "code").unwrap_or_default();
    Ok(Json(
        json!({ "link": link.json(), "shortUrl": short_url(&state, &org, &code) }),
    ))
}

/// Creates a link under the path asked for, or a short random one.
pub async fn make(records: &Records, org: &str, input: &Value, by: &str) -> ApiResult<RecordView> {
    let wanted = s(&input["code"]).to_lowercase();
    let problem = if wanted.is_empty() {
        None
    } else {
        code_problem(records, org, &wanted).await?
    };
    let mut values = shape(records, org, input, problem).await?;
    values.insert("active".into(), json!(true));
    values.insert("clicks".into(), json!(0));
    let custom = !wanted.is_empty();
    for _ in 0..5 {
        let code = if custom {
            wanted.clone()
        } else {
            let random: Vec<u8> = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()]
                .iter()
                .flat_map(|u| *u.as_bytes())
                .collect();
            links::generate_code(&random)
        };
        if !custom && taken(records, org, &code).await? {
            continue;
        }
        values.insert("code".into(), json!(code));
        let link = records
            .create(org, "links", &values, None, &Actor::person(by))
            .await;
        return match link {
            Ok(r) => Ok(r),
            Err(e) if custom => Err(e),
            Err(_) => continue,
        };
    }
    Err(refuse("Could not allocate a short code, please try again"))
}

/// Changes a link that is in use: the path stays, so what was printed or sent keeps working.
async fn edit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Value>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&state, &headers, &org).await?;
    let records = &state.records;
    let link = live(records, &org, "links", &id).await?;
    let mut values = shape(records, &org, &input, None).await?;
    if let Some(on) = input["active"].as_bool() {
        values.insert("active".into(), json!(on));
    }
    let link = save(records, &org, "links", &link, values, &who.email).await?;
    Ok(Json(json!({ "link": link.json() })))
}

#[derive(Deserialize)]
struct DaysQuery {
    days: Option<i64>,
}

pub async fn clicks_of(
    records: &Records,
    org: &str,
    link: &str,
    since: i64,
) -> ApiResult<Vec<Click>> {
    let docs: Vec<Document> = records
        .db
        .collection::<Document>(CLICKS)
        .find(doc! { "orgId": org, "link": link, "at": { "$gte": since } })
        .sort(doc! { "at": -1 })
        .limit(50_000)
        .await?
        .try_collect()
        .await?;
    Ok(docs.iter().map(click_of).collect())
}

pub fn click_of(d: &Document) -> Click {
    let o = |k: &str| d.get_str(k).ok().map(str::to_owned);
    Click {
        at: d.get_i64("at").unwrap_or(0),
        platform: o("platform").unwrap_or_default(),
        referrer_host: o("referrerHost"),
        device: o("device").unwrap_or_default(),
        os: o("os").unwrap_or_default(),
        browser: o("browser").unwrap_or_default(),
        country: o("country"),
        city: o("city"),
        ip_hash: o("ipHash"),
        consent: o("consent"),
    }
}

async fn stats(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<DaysQuery>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let link = live(&state.records, &org, "links", &id).await?;
    let days = q.days.unwrap_or(0).clamp(0, 3650);
    let now = now_ms();
    let since = if days > 0 { now - days * DAY_MS } else { 0 };
    let clicks = clicks_of(&state.records, &org, &id, since).await?;
    let code = text(&link.values, "code").unwrap_or_default();
    let utm = Utm {
        source: text(&link.values, "utmSource").unwrap_or_default(),
        medium: text(&link.values, "utmMedium").unwrap_or_default(),
        campaign: text(&link.values, "utmCampaign"),
    };
    let external = text(&link.values, "kind").as_deref() == Some("external");
    let recent: Vec<Value> = clicks.iter().take(100).map(|c| json!(c)).collect();
    Ok(Json(json!({
        "link": link.json(),
        "shortUrl": short_url(&state, &org, &code),
        "tagged": links::tagged(&text(&link.values, "destination").unwrap_or_default(), &utm, &code, None, external),
        "stats": links::stats(&clicks, days, now),
        "recent": recent,
    })))
}

async fn erase(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    live(&state.records, &org, "links", &id).await?;
    let r = state
        .records
        .db
        .collection::<Document>(CLICKS)
        .delete_many(doc! { "orgId": &org, "link": &id })
        .await?;
    let after = doc! { "link": &id };
    crate::store::remove(&state.records, &org, JOURNEYS, after).await?;
    Ok(Json(json!({ "erased": r.deleted_count })))
}

fn policy_json(p: &Policy, stored: u64, past: u64, minimised: u64) -> Value {
    json!({
        "ownDomains": p.own, "blockedDomains": p.blocked, "retentionDays": p.retention_days, "honourConsent": p.honour,
        "saltRotatedAt": p.salt_rotated_at.map(crate::util::instant), "lastPurgeAt": p.last_purge_at.map(crate::util::instant),
        "lastPurged": p.last_purged, "stored": stored, "pastRetention": past, "minimised": minimised,
        "limits": { "min": links::RETENTION_MIN, "max": links::RETENTION_MAX },
    })
}

async fn policy_view(records: &Records, org: &str) -> ApiResult<Value> {
    let p = policy(records, org).await?;
    let c = records.db.collection::<Document>(CLICKS);
    let stored = c.count_documents(doc! { "orgId": org }).await?;
    let cutoff = now_ms() - p.retention_days * DAY_MS;
    let past = c
        .count_documents(doc! { "orgId": org, "at": { "$lt": cutoff } })
        .await?;
    let minimised = c
        .count_documents(doc! { "orgId": org, "consent": { "$ne": null } })
        .await?;
    Ok(policy_json(&p, stored, past, minimised))
}

async fn get_policy(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    Ok(Json(policy_view(&state.records, &org).await?))
}

/// Retention days: a whole number from 30 to 1095.
pub fn check_retention(v: &Value) -> Result<i64, &'static str> {
    let n = v.as_f64().ok_or("Retention has to be a number of days")?;
    if n.fract() != 0.0 {
        return Err("Retention has to be a whole number of days");
    }
    #[allow(clippy::cast_possible_truncation)]
    let n = n as i64;
    if n < links::RETENTION_MIN {
        return Err("Keep clicks for at least 30 days");
    }
    if n > links::RETENTION_MAX {
        return Err("Keep clicks for at most 1095 days");
    }
    Ok(n)
}

fn domain_list(v: &Value) -> Result<Vec<String>, &'static str> {
    let raw: Vec<String> = match v {
        Value::Array(a) => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        Value::String(t) => t.lines().map(str::to_owned).collect(),
        _ => Vec::new(),
    };
    if raw.iter().any(|l| l.trim().contains(' ')) {
        return Err("One domain per line, with no spaces");
    }
    Ok(links::normalize_domains(&raw))
}

async fn put_policy(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Value>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    policy(&state.records, &org).await?;
    let mut problems = Vec::new();
    let retention = check_retention(&input["retentionDays"])
        .map_err(|m| problems.push(("retentionDays", m)))
        .ok();
    let blocked = domain_list(&input["blockedDomains"])
        .map_err(|m| problems.push(("blockedDomains", m)))
        .ok();
    let own = domain_list(&input["ownDomains"])
        .map_err(|m| problems.push(("ownDomains", m)))
        .ok();
    if !problems.is_empty() {
        return Err(fields(&problems));
    }
    state
        .records
        .db
        .collection::<Document>(POLICY)
        .update_one(
            doc! { "_id": &org },
            doc! { "$set": { "retentionDays": retention, "blocked": blocked, "own": own, "honour": input["honourConsent"].as_bool().unwrap_or(true) } },
        )
        .await?;
    Ok(Json(policy_view(&state.records, &org).await?))
}

/// Deletes clicks older than the retention window; returns how many.
pub async fn sweep(records: &Records, org: &str, now: i64) -> ApiResult<u64> {
    let p = policy(records, org).await?;
    let cutoff = now - p.retention_days * DAY_MS;
    let r = records
        .db
        .collection::<Document>(CLICKS)
        .delete_many(doc! { "orgId": org, "at": { "$lt": cutoff } })
        .await?;
    let old = doc! { "at": { "$lt": cutoff } };
    crate::store::remove(records, org, JOURNEYS, old).await?;
    records
        .db
        .collection::<Document>(POLICY)
        .update_one(doc! { "_id": org }, doc! { "$set": { "lastPurgeAt": now, "lastPurged": i64::try_from(r.deleted_count).unwrap_or(0) } })
        .await?;
    Ok(r.deleted_count)
}

async fn sweep_now(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    let n = sweep(&state.records, &org, now_ms()).await?;
    Ok(Json(json!({ "deleted": n })))
}

async fn rotate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    policy(&state.records, &org).await?;
    state
        .records
        .db
        .collection::<Document>(POLICY)
        .update_one(
            doc! { "_id": &org },
            doc! { "$set": { "salt": new_salt(), "saltRotatedAt": now_ms() } },
        )
        .await?;
    Ok(Json(policy_view(&state.records, &org).await?))
}

/// Clicks per link over a window, for analytics: (link id → (clicks, unique visitors)).
pub async fn clicks_by_link(
    records: &Records,
    org: &str,
    from: i64,
    to: i64,
) -> ApiResult<(Vec<Click>, HashMap<String, i64>)> {
    let docs: Vec<Document> = records
        .db
        .collection::<Document>(CLICKS)
        .find(doc! { "orgId": org, "at": { "$gte": from, "$lt": to } })
        .limit(200_000)
        .await?
        .try_collect()
        .await?;
    let mut by = HashMap::new();
    for d in &docs {
        *by.entry(d.get_str("link").unwrap_or_default().to_owned())
            .or_insert(0) += 1;
    }
    Ok((docs.iter().map(click_of).collect(), by))
}

/// Link titles for analytics tables.
pub async fn link_titles(records: &Records, org: &str) -> ApiResult<HashMap<String, String>> {
    Ok(every(records, org, "links")
        .await?
        .into_iter()
        .map(|l| (l.id.clone(), text(&l.values, "label").unwrap_or_default()))
        .collect())
}
