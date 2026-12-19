//! A second look before the server's keys open: a code sent to the platform admin's own address, which opens them for
//! that person for a while. It is off until a platform admin switches it on, and that takes a code that arrived: a
//! server that cannot send email never locks its own people out.

use crate::clock::{MINUTE_MS, format, now_ms};
use crate::codes::{self, hidden};
use crate::mails::Letter;
use crate::monitors::whole;
use crate::routes::{field_error, platform};
use crate::trail;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::Collection;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};

const UNLOCKS: &str = "tech_unlocks";
const SETTING: &str = "setting";
const PURPOSE: &str = "server-keys";
const OPEN_MINUTES: i64 = 15;
const PLACE: &str = "platform";

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(UNLOCKS)
}

/// Whether a code is asked for at all.
async fn on(records: &Records) -> ApiResult<bool> {
    let d = table(records).find_one(doc! { "_id": SETTING }).await?;
    Ok(d.is_some_and(|d| d.get_bool("on").unwrap_or_default()))
}

/// Until when the keys are open for this person.
async fn until(records: &Records, email: &str) -> ApiResult<i64> {
    let key = doc! { "_id": hidden(PLACE, email) };
    let d = table(records).find_one(key).await?.unwrap_or_default();
    Ok(whole(&d, "until"))
}

/// Refuses unless the keys are open for this person.
pub async fn check(records: &Records, email: &str) -> ApiResult<()> {
    if !on(records).await? || until(records, email).await? > now_ms() {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "Type the code from your email first: the server's keys are locked.",
    ))
}

pub async fn state(records: &Records, email: &str) -> ApiResult<Value> {
    let until = until(records, email).await?;
    let open = (until > now_ms()).then(|| format(until));
    Ok(json!({ "on": on(records).await?, "openUntil": open, "minutes": OPEN_MINUTES }))
}

/// Sends a code to the person who asks.
async fn send(records: &Records, org: &str, email: &str) -> ApiResult<Value> {
    let about = json!(null);
    let Some(asked) = codes::issue(records, PLACE, PURPOSE, email, &about).await? else {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "You asked for many codes. Use the last one, or try again in an hour.",
        ));
    };
    let letter = Letter {
        kind: "unlock",
        about: PURPOSE.into(),
        subject: "Your code for the server keys".into(),
        lines: vec![
            format!("Type this code on the page: {}", asked.code),
            "It opens the server keys in Tech for you. If you did not ask for it, somebody is signed in as you: sign out everywhere.".into(),
        ],
        ..Letter::default()
    };
    letter
        .send(records, org, &[(email.to_owned(), None)], email)
        .await?;
    Ok(json!({ "ask": asked.id, "minutes": codes::MINUTES }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    ask: String,
    code: String,
    /// Also switches the question on or off for every platform admin.
    #[serde(default)]
    on: Option<bool>,
}

async fn open(records: &Records, email: &str, p: &Proof) -> ApiResult<Value> {
    let proven = codes::redeem(records, PLACE, PURPOSE, &p.ask, &p.code).await?;
    if proven.is_none_or(|(who, _)| !who.eq_ignore_ascii_case(email)) {
        return Err(field_error(
            "code",
            "This code is wrong or no longer works. Check it, or ask for a new one.",
        ));
    }
    let until = DateTime::from_millis(now_ms() + OPEN_MINUTES * MINUTE_MS);
    let rows = table(records);
    let mine = doc! { "_id": hidden(PLACE, email) };
    rows.update_one(mine, doc! { "$set": { "until": until } })
        .upsert(true)
        .await?;
    let mut what = "Opened with a code";
    if let Some(on) = p.on {
        rows.update_one(doc! { "_id": SETTING }, doc! { "$set": { "on": on } })
            .upsert(true)
            .await?;
        what = if on {
            "A code is asked for from now on"
        } else {
            "No code is asked for any more"
        };
    }
    trail::note(records, PLACE, PURPOSE, what, email).await?;
    state(records, email).await
}

pub fn router() -> Router<AppState> {
    let t = "/o/{org}/tech/secrets/unlock";
    Router::new()
        .route(t, get(look).post(prove))
        .route(&format!("{t}/code"), post(ask))
}

type Answer = ApiResult<Json<Value>>;

async fn look(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let user = platform(&s, &h, &org).await?;
    let mut v = state(&s.records, &user.email).await?;
    v["history"] = json!(trail::of(&s.records, PLACE, PURPOSE).await?);
    Ok(Json(v))
}

async fn ask(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Answer {
    let user = platform(&s, &h, &org).await?;
    Ok(Json(send(&s.records, &org, &user.email).await?))
}

async fn prove(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(p): Json<Proof>,
) -> Answer {
    let user = platform(&s, &h, &org).await?;
    Ok(Json(open(&s.records, &user.email, &p).await?))
}
