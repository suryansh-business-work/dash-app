//! The desktop app's API, as DEVICE_API.md writes it. These routes skip the write guard of the pages: they never look at
//! the session cookie, only at the device's own token (`pair::caller`), which no browser holds.

use crate::consent::{self, Consents};
use crate::pair::{self, CALL_LIMIT, Caller, PART_LIMIT};
use crate::refusal::{Answer, invalid, read, refuse};
use crate::store::{DEVICES, SESSIONS, coll, key, now, opt_int, text};
use crate::{
    attend, billing, breaks, claims, hours, messages, people, places, projects, releases, settings,
    shots, sync, team, zone,
};
use axum::body::Bytes;
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::values::is_date;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

const VERSION: &str = "1";
const VERSION_HEADER: &str = "x-device-api";
/// Facts anybody may read: releases.
const PUBLIC_LIMIT: Limit = Limit::per_minute(120, 6000);
const STATES: [&str; 4] = ["recording", "paused", "idle", "stopped"];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/device/pair", post(begin))
        .route("/device/token", post(exchange))
        .route("/device/update", get(update))
        .route("/device/releases", get(all_releases))
        .route("/device/heartbeat", post(heartbeat))
        .route("/device/consent", get(consent_text).post(consent_answer))
        .route("/device/sync", post(sync_all))
        .route("/device/screenshots", post(shot))
        .route("/device/screenshots/{id}", get(shot_image))
        .route("/device/screenshots/{id}/parts/{n}", post(shot_part))
        .route("/device/screenshots/{id}/delete", post(shot_delete))
        .route("/device/projects", get(choices))
        .route("/device/days", get(days))
        .route("/device/day", get(day))
        .route("/device/earnings", get(earnings))
        .route("/device/time-zone", post(time_zone))
        .route("/device/claims", get(my_claims).post(claim))
        .route("/device/claims/{id}/withdraw", post(claim_withdraw))
        .route("/device/presence", post(presence))
        .route("/device/locations", get(my_places).post(locations))
        .route("/device/attendance", get(attendance).post(attendance_mark))
        .route("/device/messages", get(thread).post(write))
        .route("/device/messages/read", post(read_up_to))
        .route("/device/notices", get(past_notices))
        .route("/device/notices/{id}/seen", post(notice_seen))
        .route("/device/sign-out", post(sign_out))
        .layer(middleware::from_fn(versioned))
}

/// Both sides say which version of the contract they speak; releases can be read without one.
async fn versioned(req: Request, next: Next) -> Response {
    let asked = req
        .headers()
        .get(VERSION_HEADER)
        .map(|v| v.to_str().unwrap_or_default().to_owned());
    let open = req.uri().path().ends_with("/device/releases")
        || req.method() == axum::http::Method::OPTIONS;
    let mut res = if asked.as_deref() == Some(VERSION) || (open && asked.is_none()) {
        next.run(req).await
    } else {
        refuse(
            400,
            "api-version",
            "This server speaks version 1 of the device API. Update the app.",
        )
        .into_response()
    };
    res.headers_mut()
        .insert(VERSION_HEADER, HeaderValue::from_static(VERSION));
    res
}

type Queries = Query<HashMap<String, String>>;

async fn who(s: &AppState, headers: &HeaderMap) -> Answer<Caller> {
    pair::caller(s, headers, ("tracker-device", CALL_LIMIT)).await
}

async fn begin(State(s): State<AppState>, headers: HeaderMap, body: Bytes) -> Answer<Response> {
    let made = pair::begin(&s, &headers, read(&body)?).await?;
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

async fn exchange(State(s): State<AppState>, headers: HeaderMap, body: Bytes) -> Answer {
    Ok(Json(pair::exchange(&s, &headers, read(&body)?).await?))
}

async fn update(State(s): State<AppState>, headers: HeaderMap, Query(q): Queries) -> Answer {
    s.limiter.check(
        "tracker-public",
        client_ip(&headers).as_deref(),
        "all",
        PUBLIC_LIMIT,
    )?;
    let of = |k: &str| q.get(k).map(String::as_str).unwrap_or_default();
    let found = releases::update(
        &s.records,
        &s.cfg.public_origin,
        of("platform"),
        of("arch"),
        of("version"),
    )
    .await?;
    Ok(Json(found))
}

/// What the public downloads page shows.
async fn all_releases(State(s): State<AppState>, headers: HeaderMap) -> Answer {
    s.limiter.check(
        "tracker-public",
        client_ip(&headers).as_deref(),
        "all",
        PUBLIC_LIMIT,
    )?;
    let mut list = releases::list(&s.records, &s.cfg.public_origin, true).await?;
    for r in list.iter_mut().filter_map(Value::as_object_mut) {
        r.remove("by");
    }
    Ok(Json(json!({ "releases": list })))
}

// ── Heartbeat and consent ────────────────────────────────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Beat {
    client_now: i64,
    #[serde(default)]
    state: String,
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    waiting: Waiting,
    #[serde(default)]
    device: Option<pair::Facts>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
struct Waiting {
    intervals: u32,
    screenshots: u32,
}

/// Keeps what the app said about itself; true when its state is another one than before.
async fn keep_facts(s: &AppState, c: &mut Caller, b: &Beat) -> Answer<bool> {
    if !STATES.contains(&b.state.as_str()) {
        return Err(invalid("state", "Use recording, paused, idle or stopped."));
    }
    let mut set = match &b.device {
        Some(facts) => facts.checked(false)?,
        None => Document::new(),
    };
    set.extend(doc! {
        "state": &b.state, "lastSeenAt": now(), "clockOffsetMs": now().saturating_sub(b.client_now),
        "waiting": { "intervals": b.waiting.intervals, "screenshots": b.waiting.screenshots },
    });
    let changed = text(&c.device, "state") != b.state;
    coll(&s.records.db, DEVICES)
        .update_one(doc! { "_id": &c.id }, doc! { "$set": &set })
        .await?;
    c.device.extend(set);
    c.grant.zone =
        people::settle_zone(&s.records, &c.org, &c.grant, &text(&c.device, "timeZone")).await?;
    Ok(changed)
}

/// May the app record now? Not while one of these holds; the app hears of the first.
fn may_record(against: [(bool, &'static str, &'static str); 4]) -> Value {
    match against.into_iter().find(|(holds, ..)| *holds) {
        Some((_, code, message)) => json!({ "ok": false, "code": code, "message": message }),
        None => json!({ "ok": true, "code": null, "message": null }),
    }
}

async fn session(s: &AppState, c: &Caller, id: Option<&str>) -> Answer<Value> {
    let Some(id) = id else { return Ok(Value::Null) };
    let found = coll(&s.records.db, SESSIONS)
        .find_one(doc! { "_id": key(&c.org, c.email(), id) })
        .await?;
    Ok(found.map_or(Value::Null, |d| {
        json!({ "id": id, "endedAt": opt_int(&d, "endedAt"), "endReason": d.get_str("endReason").ok() })
    }))
}

async fn heartbeat(State(s): State<AppState>, headers: HeaderMap, body: Bytes) -> Answer {
    let mut c = who(&s, &headers).await?;
    let b: Beat = read(&body)?;
    let records = &s.records;
    let changed = keep_facts(&s, &mut c, &b).await?;
    let (set, version) = settings::read(records, &c.org).await?;
    let text_now = consent::current(records, &c.org).await?;
    let yes = Consents::load(records, &c.org, c.email())
        .await?
        .accepted(&text_now.version);
    if yes.is_none() {
        // A new text ends what runs: nothing is recorded until they say yes to it.
        people::end_sessions(
            records,
            doc! { "org": &c.org, "email": c.email() },
            "consent",
            now(),
        )
        .await?;
        breaks::end(records, doc! { "org": &c.org, "email": c.email() }).await?;
    }
    let (platform, app) = (text(&c.device, "platform"), text(&c.device, "appVersion"));
    let old = releases::required(records, &platform, &app).await?;
    let newest = releases::update(records, "", &platform, &text(&c.device, "arch"), &app).await?;
    if changed {
        sync::tell_live(records, &c, "state").await;
    }
    let today = hours::today(records, &c.org, &c.grant).await?;
    let unmarked = set.asks_attendance() && today["present"] == false;
    let may = may_record([
        (
            old,
            "update-required",
            "This version of the app is too old to record. Install the newest one.",
        ),
        (
            yes.is_none(),
            "consent",
            "Read and accept what is recorded first.",
        ),
        (
            set.keeps_free(&today),
            "day-off",
            "Today is free for you, and your organization does not record on days off.",
        ),
        (
            unmarked,
            "attendance",
            "Mark your attendance for today first.",
        ),
    ]);
    Ok(Json(json!({
        "serverNow": now(), "clockOffsetMs": now().saturating_sub(b.client_now),
        "person": { "email": c.email(), "name": c.grant.called(), "timeZone": c.zone() },
        "org": pair::org_json(records, &c.org).await?,
        "mayRecord": may,
        "consent": { "version": text_now.version, "accepted": yes.is_some(), "acceptedAt": yes },
        "settings": set.for_device(version, &records.offered(&c.org, "claims", "reason")),
        "today": today,
        "presence": c.grant.presence(),
        "session": session(&s, &c, b.session_id.as_deref()).await?,
        "projectsVersion": projects::choices(records, &c.org, c.email()).await?["version"],
        "notices": messages::unseen(records, &c.org, c.email()).await?,
        "unreadMessages": messages::unread(records, &c.org, c.email(), messages::Side::Person).await?,
        "update": { "available": newest["available"], "required": old, "version": newest["version"] },
    })))
}

async fn consent_text(State(s): State<AppState>, headers: HeaderMap) -> Answer {
    let c = who(&s, &headers).await?;
    let t = consent::current(&s.records, &c.org).await?;
    let yes = Consents::load(&s.records, &c.org, c.email())
        .await?
        .accepted(&t.version);
    let mut out = t.json();
    out["accepted"] = json!(yes.is_some());
    out["acceptedAt"] = json!(yes);
    out["nameRequired"] = json!(settings::read(&s.records, &c.org).await?.0.asks_name());
    Ok(Json(out))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConsentInput {
    version: String,
    answer: String,
    #[serde(default)]
    name: String,
}

async fn consent_answer(State(s): State<AppState>, headers: HeaderMap, body: Bytes) -> Answer {
    let c = who(&s, &headers).await?;
    let input: ConsentInput = read(&body)?;
    let t = consent::current(&s.records, &c.org).await?;
    match input.answer.as_str() {
        "accept" => {
            if input.version != t.version {
                return Err(refuse(
                    409,
                    "consent-changed",
                    "The text changed. Read the new one.",
                ));
            }
            let name = consent::name(&settings::read(&s.records, &c.org).await?.0, &input.name)?;
            let device = text(&c.device, "name");
            let at = consent::accept(&s.records, &c.org, c.email(), &t, &device, &name).await?;
            Ok(Json(json!({ "accepted": true, "acceptedAt": at })))
        }
        "decline" | "withdraw" => {
            stop(&s, &c.org, c.email()).await?;
            Ok(Json(json!({ "accepted": false, "acceptedAt": null })))
        }
        _ => Err(invalid("answer", "Use accept, decline or withdraw.")),
    }
}

/// Takes the consent back and ends what runs.
pub async fn stop(s: &AppState, org: &str, email: &str) -> portal_engine::error::ApiResult<()> {
    consent::withdraw(&s.records, org, email).await?;
    people::end_sessions(
        &s.records,
        doc! { "org": org, "email": email },
        "consent",
        now(),
    )
    .await
}

// ── What was recorded ────────────────────────────────────────────────────────────────────────────────────────────────

async fn sync_all(State(s): State<AppState>, headers: HeaderMap, body: Bytes) -> Answer {
    let c = who(&s, &headers).await?;
    Ok(Json(sync::sync(&s.records, &c, read(&body)?).await?))
}

async fn shot(State(s): State<AppState>, headers: HeaderMap, body: Bytes) -> Answer {
    let c = who(&s, &headers).await?;
    Ok(Json(shots::begin(&s.records, &c, read(&body)?).await?))
}

async fn shot_part(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((id, n)): Path<(String, i64)>,
    body: Bytes,
) -> Answer {
    let c = pair::caller(&s, &headers, ("tracker-parts", PART_LIMIT)).await?;
    Ok(Json(shots::part(&s.records, &c, &id, n, &body).await?))
}

/// One of the person's own pictures, whole or small (`?size=thumb`).
async fn shot_image(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Queries,
) -> Answer<Response> {
    let c = pair::caller(&s, &headers, ("tracker-pictures", PART_LIMIT)).await?;
    let small = q.get("size").is_some_and(|size| size == "thumb");
    shots::own(&s.records, &c, &id, small).await
}

async fn shot_delete(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Answer {
    let c = who(&s, &headers).await?;
    Ok(Json(
        shots::delete_own(&s.records, &c.org, c.email(), &id).await?,
    ))
}

async fn locations(State(s): State<AppState>, headers: HeaderMap, body: Bytes) -> Answer {
    let c = who(&s, &headers).await?;
    Ok(Json(places::add(&s.records, &c, read(&body)?).await?))
}

/// Where the person was on a day, today unless they ask for another.
async fn my_places(State(s): State<AppState>, headers: HeaderMap, Query(q): Queries) -> Answer {
    let c = who(&s, &headers).await?;
    let day = match q.get("day") {
        Some(_) => day_of(&q)?.to_owned(),
        None => zone::local(&s.records.db, c.zone(), now()).await?.day,
    };
    let places = places::between(&s.records, &c.org, c.email(), &day, &day).await?;
    Ok(Json(json!({ "day": day, "places": places })))
}

async fn attendance(State(s): State<AppState>, headers: HeaderMap) -> Answer {
    let c = who(&s, &headers).await?;
    Ok(Json(attend::read(&s.records, &c).await?))
}

async fn attendance_mark(State(s): State<AppState>, headers: HeaderMap, body: Bytes) -> Answer {
    let c = who(&s, &headers).await?;
    let marked = attend::mark(&s.records, &c, read(&body)?).await?;
    sync::tell_live(&s.records, &c, "state").await;
    Ok(Json(marked))
}

// ── The person's own pages in the app ────────────────────────────────────────────────────────────────────────────────

async fn choices(State(s): State<AppState>, headers: HeaderMap) -> Answer {
    let c = who(&s, &headers).await?;
    Ok(Json(
        projects::choices(&s.records, &c.org, c.email()).await?,
    ))
}

async fn days(State(s): State<AppState>, headers: HeaderMap, Query(q): Queries) -> Answer {
    let c = who(&s, &headers).await?;
    let of = |k: &str| q.get(k).map(String::as_str).unwrap_or_default();
    let mut out = hours::of_person(&s.records, &c.org, &c.grant, of("from"), of("to")).await?;
    if let Some(o) = out.as_object_mut() {
        o.remove("today");
    }
    Ok(Json(out))
}

fn day_of(q: &HashMap<String, String>) -> Answer<&str> {
    q.get("day")
        .filter(|d| is_date(d))
        .map(String::as_str)
        .ok_or_else(|| invalid("day", "Use a day like 2026-09-21."))
}

async fn day(State(s): State<AppState>, headers: HeaderMap, Query(q): Queries) -> Answer {
    let c = who(&s, &headers).await?;
    let day = day_of(&q)?;
    Ok(Json(
        team::device_day(&s.records, &c.org, &c.grant, day).await?,
    ))
}

async fn earnings(State(s): State<AppState>, headers: HeaderMap) -> Answer {
    let c = who(&s, &headers).await?;
    let today = zone::local(&s.records.db, c.zone(), now()).await?.day;
    let first = format!("{}-01", &today[..7]);
    let of = async |from: &str| billing::earned(&s.records, &c.org, &c.grant, from, &today).await;
    let (day, month) = (of(&today).await?, of(&first).await?);
    Ok(Json(json!({
        "currency": month.currency, "rate": month.rate,
        "today": { "workedMs": day.ms, "amount": day.amount }, "month": { "workedMs": month.ms, "amount": month.amount },
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ZoneInput {
    time_zone: String,
}

async fn time_zone(State(s): State<AppState>, headers: HeaderMap, body: Bytes) -> Answer {
    let c = who(&s, &headers).await?;
    let input: ZoneInput = read(&body)?;
    let device = text(&c.device, "timeZone");
    let zone = people::choose_zone(&s.records, &c.org, &c.grant, &input.time_zone, &device).await?;
    Ok(Json(json!({ "timeZone": zone })))
}

async fn my_claims(State(s): State<AppState>, headers: HeaderMap) -> Answer {
    let c = who(&s, &headers).await?;
    off_computer(&s, &c).await?;
    Ok(Json(
        json!({ "claims": claims::of_person(&s.records, &c.org, c.email(), 100).await? }),
    ))
}

async fn off_computer(s: &AppState, c: &Caller) -> Answer<()> {
    if settings::read(&s.records, &c.org)
        .await?
        .0
        .off_computer
        .enabled
    {
        return Ok(());
    }
    Err(refuse(
        403,
        "off",
        "This organization does not use off-computer time.",
    ))
}

async fn claim(State(s): State<AppState>, headers: HeaderMap, body: Bytes) -> Answer {
    let c = who(&s, &headers).await?;
    off_computer(&s, &c).await?;
    let input: claims::ClaimInput = read(&body)?;
    if !sync::is_uuid(&input.id) {
        return Err(invalid("id", "Use a lowercase UUID."));
    }
    let made = claims::add(&s.records, &s.cfg.public_origin, &c.org, &c.grant, input).await?;
    Ok(Json(json!({ "claim": made })))
}

async fn claim_withdraw(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Answer {
    let c = who(&s, &headers).await?;
    Ok(Json(
        json!({ "claim": claims::withdraw(&s.records, &c.org, c.email(), &id).await? }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PresenceInput {
    state: String,
    #[serde(default)]
    note: String,
}

async fn presence(State(s): State<AppState>, headers: HeaderMap, body: Bytes) -> Answer {
    let c = who(&s, &headers).await?;
    let input: PresenceInput = read(&body)?;
    let now_is =
        people::set_presence(&s.records, &c.org, c.email(), &input.state, &input.note).await?;
    sync::tell_live(&s.records, &c, "presence").await;
    Ok(Json(json!({ "presence": now_is })))
}

// ── Messages ─────────────────────────────────────────────────────────────────────────────────────────────────────────

/// A moment in the address, in milliseconds.
fn moment(q: &HashMap<String, String>, name: &str) -> Answer<Option<i64>> {
    let at = q.get(name).map(|a| a.parse::<i64>()).transpose();
    at.map_err(|_| invalid(name, "Use a time in milliseconds."))
}

async fn thread(State(s): State<AppState>, headers: HeaderMap, Query(q): Queries) -> Answer {
    let c = who(&s, &headers).await?;
    let after = moment(&q, "after")?;
    Ok(Json(json!({
        "messages": messages::list(&s.records, &c.org, c.email(), messages::Side::Person, after).await?,
        "unread": messages::unread(&s.records, &c.org, c.email(), messages::Side::Person).await?,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MessageInput {
    id: String,
    text: String,
}

async fn write(State(s): State<AppState>, headers: HeaderMap, body: Bytes) -> Answer {
    let c = who(&s, &headers).await?;
    let input: MessageInput = read(&body)?;
    if !sync::is_uuid(&input.id) {
        return Err(invalid("id", "Use a lowercase UUID."));
    }
    let name = c.grant.called();
    let by = messages::Writer {
        side: messages::Side::Person,
        email: c.email(),
        name: &name,
    };
    let sent = messages::write(&s.records, &c.org, &c.grant, &by, &input.id, &input.text).await?;
    Ok(Json(json!({ "message": sent })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpTo {
    up_to: i64,
}

async fn read_up_to(State(s): State<AppState>, headers: HeaderMap, body: Bytes) -> Answer {
    let c = who(&s, &headers).await?;
    let input: UpTo = read(&body)?;
    let unread = messages::read(
        &s.records,
        &c.org,
        &c.grant,
        messages::Side::Person,
        input.up_to,
    )
    .await?;
    Ok(Json(json!({ "unread": unread })))
}

async fn past_notices(State(s): State<AppState>, headers: HeaderMap, Query(q): Queries) -> Answer {
    let c = who(&s, &headers).await?;
    let before = moment(&q, "before")?;
    let notices = messages::past(&s.records, &c.org, c.email(), before).await?;
    Ok(Json(json!({ "notices": notices })))
}

async fn notice_seen(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Answer {
    let c = who(&s, &headers).await?;
    messages::seen(&s.records, &c.org, c.email(), &id).await?;
    Ok(Json(json!({})))
}

async fn sign_out(State(s): State<AppState>, headers: HeaderMap) -> Answer {
    let c = who(&s, &headers).await?;
    pair::sign_out(&s.records, &c).await?;
    sync::tell_live(&s.records, &c, "state").await;
    Ok(Json(json!({})))
}
