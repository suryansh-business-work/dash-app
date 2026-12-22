//! Waiting for a place to open: people leave their address on a public page (`/waitlist/<organization>`) for a planned
//! place or for a city where there is none yet, the Admin page counts them, and when it opens each of them gets one
//! email (`mails`, as marketing: never to somebody who unsubscribed, and with a link to do so).

use crate::locations;
use crate::mails::{self, Letter, paragraph};
use crate::onboarding::{literal, say};
use crate::people::Caller;
use crate::plans;
use crate::routes::{invalid, one, str_of};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use portal_engine::values::{FieldErrors, is_email, stamp};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};

const ROWS: &str = "_location_waitlist";
/// What became of the launch emails.
const RESULTS: &str = "communications.messages.*";
const PAGE: i64 = 25;
/// Emails of one launch; a second click sends the rest.
const AT_ONCE: usize = 5000;
const BATCH: usize = 500;
const READS: Limit = Limit::per_minute(60, 3000);
const JOINS: Limit = Limit::per_minute(5, 300);

fn rows(records: &Records) -> Collection<Document> {
    records.db.collection(ROWS)
}

pub async fn ensure(records: &Records) -> ApiResult<()> {
    let once = IndexOptions::builder().unique(true).build();
    let person = doc! { "orgId": 1, "place": 1, "key": 1, "email": 1 };
    let person = IndexModel::builder().keys(person).options(once).build();
    let letter = IndexModel::builder().keys(doc! { "letter": 1 }).build();
    rows(records).create_indexes([person, letter]).await?;
    Ok(())
}

pub fn binding() -> String {
    RESULTS.to_owned()
}

/// Whether an event tells what became of a letter; a launch email is marked with it.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<bool> {
    if !ev.kind.starts_with("communications.messages.") {
        return Ok(false);
    }
    if let Some((id, status, why)) = mails::result(ev) {
        let mine = doc! { "orgId": &ev.org_id, "letter": id };
        let set = doc! { "$set": { "status": status, "error": why.chars().take(300).collect::<String>() } };
        rows(records).update_one(mine, set).await?;
    }
    Ok(true)
}

/// A city as it is compared: small letters, single spaces.
pub(crate) fn key(city: &str) -> String {
    let words: Vec<String> = city.split_whitespace().map(str::to_lowercase).collect();
    words.join(" ")
}

fn city_of(l: &RecordView) -> &str {
    Some(str_of(&l.values, "city"))
        .filter(|c| !c.trim().is_empty())
        .unwrap_or_else(|| str_of(&l.values, "name"))
        .trim()
}

/// The places people can wait for.
fn opens(l: &RecordView) -> bool {
    let is = |k: &str| l.values.get(k).and_then(Value::as_bool).unwrap_or(false);
    is("active") && ["planned", "coming-soon"].contains(&str_of(&l.values, "launchStatus"))
}

// ---- For anyone ----

pub fn public_router() -> Router<AppState> {
    Router::new().route("/p/{org}/waitlist", get(get_page).post(post_join))
}

async fn get_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("admin-waitlist", ip.as_deref(), &org, READS)?;
    plans::known(&state.records, &org).await?;
    let all = state
        .records
        .all(&org, locations::MODULE, &Map::new())
        .await?;
    let soon = all.iter().filter(|l| opens(l)).map(|l| {
        // A place that is only planned says no day: nobody promised one yet.
        let date = if str_of(&l.values, "launchStatus") == "planned" { &Value::Null } else { &l.values["launchDate"] };
        json!({ "id": l.id, "name": str_of(&l.values, "name"), "city": city_of(l), "date": date, "note": str_of(&l.values, "launchNote") })
    });
    let name = tenancy::org_name(&state.records.db, &org).await?;
    Ok(Json(
        json!({ "org": name, "places": soon.collect::<Vec<_>>() }),
    ))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Join {
    email: String,
    name: String,
    /// The id of a place, or nothing and a city.
    place: String,
    city: String,
    /// A field people never see: only a robot fills it in.
    website: String,
}

async fn post_join(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Join>,
) -> ApiResult<Json<Value>> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("admin-waitlist-join", ip.as_deref(), &org, JOINS)?;
    plans::known(&state.records, &org).await?;
    join(&state.records, &org, &input).await?;
    Ok(Json(json!({ "ok": true })))
}

/// What somebody typed as it is kept, with a space after each dot. The launch email repeats it, also to an address
/// somebody else typed, so an email app never finds a link in it.
pub(crate) fn typed(text: &str) -> String {
    let apart = text.replace('.', ". ");
    apart.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn links(text: &str) -> bool {
    text.contains(['/', '@', ':'])
}

/// Puts somebody on the list. It answers the same whether they were on it or not, so nobody can find out who is.
async fn join(records: &Records, org: &str, input: &Join) -> ApiResult<()> {
    let mut wrong = FieldErrors::new();
    let email = input.email.trim().to_lowercase();
    if !is_email(&email) {
        let m = "Enter an email address like name@example.com.";
        wrong.insert("email".into(), m.into());
    }
    let name = typed(&input.name);
    if name.chars().count() > 120 {
        wrong.insert("name".into(), "Use at most 120 characters.".into());
    } else if links(&name) {
        wrong.insert("name".into(), "Enter only your name.".into());
    }
    let place = input.place.trim();
    let mut city = typed(&input.city);
    if !place.is_empty() {
        match records.get(org, locations::MODULE, place).await? {
            Some(l) if l.deleted_at.is_none() && opens(&l) => city = city_of(&l).to_owned(),
            _ => {
                wrong.insert("place".into(), "Choose a place of the list.".into());
            }
        }
    } else if !(2..=80).contains(&city.chars().count()) {
        wrong.insert("city".into(), "Enter your city.".into());
    } else if links(&city) {
        wrong.insert("city".into(), "Enter only your city.".into());
    }
    if !wrong.is_empty() {
        return Err(invalid(wrong));
    }
    if !input.website.trim().is_empty() {
        return Ok(());
    }
    let person = doc! { "orgId": org, "place": place, "key": key(&city), "email": email };
    let row = doc! { "$setOnInsert": { "city": city, "name": name, "at": DateTime::now(), "status": "waiting" } };
    let all = rows(records);
    all.update_one(person, row).upsert(true).await?;
    Ok(())
}

// ---- For owners and admins ----

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/admin/waitlist", get(get_counts))
        .route("/o/{org}/admin/waitlist/people", get(get_people))
        .route("/o/{org}/admin/waitlist/launch", post(post_launch))
        .route("/o/{org}/admin/waitlist/remove", post(post_remove))
}

/// How many wait, by place and by city: `{ page, places, cities }`.
pub async fn counts(records: &Records, org: &str, who: &Caller) -> ApiResult<Value> {
    who.must_manage()?;
    let group = [
        doc! { "$match": { "orgId": org } },
        doc! { "$sort": { "at": 1 } },
        doc! { "$group": { "_id": { "place": "$place", "key": "$key", "status": "$status" }, "n": { "$sum": 1 }, "city": { "$first": "$city" } } },
    ];
    let mut found = rows(records).aggregate(group).await?;
    let mut by: BTreeMap<(String, String), (String, BTreeMap<String, i64>)> = BTreeMap::new();
    while found.advance().await? {
        let d = found.deserialize_current()?;
        let id = d.get_document("_id").cloned().unwrap_or_default();
        let word = |d: &Document, k: &str| d.get_str(k).unwrap_or_default().to_owned();
        let place = word(&id, "place");
        let of = if place.is_empty() {
            word(&id, "key")
        } else {
            String::new()
        };
        let line = by
            .entry((place, of))
            .or_insert_with(|| (word(&d, "city"), BTreeMap::new()));
        let n = i64::from(d.get_i32("n").unwrap_or_default());
        *line.1.entry(word(&id, "status")).or_default() += n;
    }
    let shown = |n: Option<&(String, BTreeMap<String, i64>)>| {
        let get = |k: &str| n.and_then(|n| n.1.get(k)).copied().unwrap_or(0);
        json!({ "waiting": get("waiting"), "told": get("sent") + get("queued"), "skipped": get("skipped"), "failed": get("failed") })
    };
    let all = records.all(org, locations::MODULE, &Map::new()).await?;
    let mut places = Vec::new();
    for l in &all {
        let n = by.get(&(l.id.clone(), String::new()));
        if (n.is_none() && !opens(l)) || within(who, &l.id, "").is_err() {
            continue;
        }
        let v = &l.values;
        places.push(json!({ "id": l.id, "name": str_of(v, "name"), "city": city_of(l), "status": str_of(v, "launchStatus"),
            "date": v.get("launchDate"), "target": v.get("launchTarget"), "people": shown(n) }));
    }
    let free = by
        .iter()
        .filter(|((place, key), _)| place.is_empty() && within(who, "", key).is_ok());
    let mut cities: Vec<Value> = free
        .map(|((_, key), n)| json!({ "key": key, "city": n.0, "people": shown(Some(n)) }))
        .collect();
    cities.sort_by_key(|c| -c["people"]["waiting"].as_i64().unwrap_or_default());
    let page = format!("{}/waitlist/{org}", portal_url("admin"));
    Ok(json!({ "page": page, "places": places, "cities": cities }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Which {
    place: String,
    city: String,
    q: String,
    page: i64,
}

/// A limited admin reads and writes the lists of their own places and cities only.
fn within(who: &Caller, place: &str, city: &str) -> ApiResult<()> {
    match &who.place {
        Some(own) if !own.holds_target(place, city) => {
            Err(ApiError::forbidden("This place is not one of yours."))
        }
        _ => Ok(()),
    }
}

/// Everybody who waits for a place, or for a city without one.
fn target(org: &str, place: &str, city: &str) -> ApiResult<Document> {
    match (place.trim(), key(city)) {
        ("", city) if city.is_empty() => Err(one("place", "Choose a place or a city.")),
        ("", city) => Ok(doc! { "orgId": org, "place": "", "key": city }),
        (place, _) => Ok(doc! { "orgId": org, "place": place }),
    }
}

async fn people(records: &Records, org: &str, who: &Caller, q: &Which) -> ApiResult<Value> {
    who.must_manage()?;
    within(who, &q.place, &q.city)?;
    let mut filter = target(org, &q.place, &q.city)?;
    let words: String = q.q.trim().chars().take(100).collect();
    if !words.is_empty() {
        let like = doc! { "$regex": literal(&words), "$options": "i" };
        filter.insert("$or", vec![doc! { "email": &like }, doc! { "name": like }]);
    }
    let total = rows(records).count_documents(filter.clone()).await?;
    let skip = u64::try_from(q.page.clamp(1, 10_000) - 1).unwrap_or(0) * PAGE.unsigned_abs();
    let mut found = rows(records)
        .find(filter)
        .sort(doc! { "at": -1, "_id": 1 })
        .skip(skip)
        .limit(PAGE)
        .await?;
    let mut items = Vec::new();
    while found.advance().await? {
        let d = found.deserialize_current()?;
        let word = |k: &str| d.get_str(k).unwrap_or_default();
        items.push(json!({ "email": word("email"), "name": word("name"), "status": word("status"), "error": word("error"),
            "at": d.get_datetime("at").ok().map(|a| stamp(*a)) }));
    }
    Ok(json!({ "items": items, "total": total, "pageSize": PAGE }))
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct Launch {
    /// The id of a place.
    pub place: String,
    /// Or a city without one, as read.
    pub city: String,
    /// The subject of the email.
    pub subject: String,
    /// Its text. `{{name}}` is the person's name and `{{city}}` the city.
    pub text: String,
}

/// Emails everybody who still waits, once each. Says how many that were, and how many are left for another time.
pub async fn launch(
    records: &Records,
    org: &str,
    who: &Caller,
    input: &Launch,
) -> ApiResult<Value> {
    who.must_manage()?;
    within(who, &input.place, &input.city)?;
    let mut filter = target(org, &input.place, &input.city)?;
    let (subject, text) = (input.subject.trim(), input.text.trim());
    let mut wrong = FieldErrors::new();
    if subject.is_empty() || subject.chars().count() > 150 {
        wrong.insert("subject".into(), "Use from 1 to 150 characters.".into());
    }
    if text.is_empty() || text.chars().count() > 4000 {
        wrong.insert("text".into(), "Use from 1 to 4000 characters.".into());
    }
    if !wrong.is_empty() {
        return Err(invalid(wrong));
    }
    if !records.events {
        let m = "Emails cannot be sent from this server now.";
        return Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, m));
    }
    filter.insert("status", "waiting");
    let all = rows(records);
    let mut told: HashSet<String> = HashSet::new();
    loop {
        let mut found = all.find(filter.clone()).limit(BATCH as i64).await?;
        let mut letters = Vec::new();
        while found.advance().await? {
            let d = found.deserialize_current()?;
            let word = |k: &str| d.get_str(k).unwrap_or_default();
            let id = mails::new_id();
            // Marked first, and only once: two clicks at the same time do not send two emails.
            let mine = doc! { "_id": d.get("_id").cloned(), "status": "waiting" };
            let set = doc! { "$set": { "status": "queued", "letter": &id, "toldAt": DateTime::now(), "toldBy": &who.email } };
            if all.update_one(mine, set).await?.modified_count == 0
                || !told.insert(word("email").into())
            {
                continue;
            }
            let fill = |t: &str| {
                let name = Some(word("name")).filter(|n| !n.is_empty());
                t.replace("{{name}}", name.unwrap_or("there"))
                    .replace("{{city}}", word("city"))
            };
            let body = fill(text)
                .split("\n\n")
                .map(paragraph)
                .collect::<Vec<_>>()
                .concat();
            let letter = Letter {
                to: word("email"),
                category: "marketing",
                subject: &fill(subject),
                body,
            };
            letters.push(mails::envelope(org, &who.email, &id, &letter));
        }
        let none = letters.is_empty();
        say(records, letters).await?;
        if none || told.len() >= AT_ONCE {
            break;
        }
    }
    let left = all.count_documents(filter).await?;
    Ok(json!({ "sent": told.len(), "left": left }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Remove {
    place: String,
    city: String,
    email: String,
}

/// Takes somebody off the list who asked for it: nothing about them is kept.
async fn remove(records: &Records, org: &str, who: &Caller, r: &Remove) -> ApiResult<()> {
    who.must_manage()?;
    within(who, &r.place, &r.city)?;
    let mut mine = target(org, &r.place, &r.city)?;
    mine.insert("email", r.email.trim().to_lowercase());
    if rows(records).delete_one(mine).await?.deleted_count == 0 {
        return Err(ApiError::not_found("This address is not on the list."));
    }
    Ok(())
}

async fn get_counts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(counts(&state.records, &org, &who).await?))
}

async fn get_people(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(which): Query<Which>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(people(&state.records, &org, &who, &which).await?))
}

async fn post_launch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Launch>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(launch(&state.records, &org, &who, &input).await?))
}

async fn post_remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<Remove>,
) -> ApiResult<StatusCode> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    remove(&state.records, &org, &who, &input).await?;
    Ok(StatusCode::NO_CONTENT)
}
