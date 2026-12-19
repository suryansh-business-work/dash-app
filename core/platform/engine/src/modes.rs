//! A portal that is closed for a while (README "Portals that are closed"): maintenance, or not open yet. Platform
//! admins say so in the Tech portal, which tells every portal who is closed now with `tech.portal-modes.snapshot`. Each
//! portal keeps what it heard about itself in its own database, so a restart changes nothing, and asks its own memory
//! on every request.
//!
//! While it is closed the API and `/mcp` answer 503 with the message; platform admins and the operator go on, and so do
//! background jobs and events. Signing in and the Tech portal are never closed, or nobody could open anything again.

use crate::error::ApiError;
use crate::events::Envelope;
use crate::http::AppState;
use crate::records::Records;
use crate::tenancy::is_duplicate;
use crate::values::stamp;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use mongodb::bson::{DateTime, Document, doc};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{PoisonError, RwLock};
use std::time::Duration;

/// Which portals are closed now.
pub const EVENT: &str = "tech.portal-modes.snapshot";
/// The organization of events about DashApp itself.
const PLATFORM: &str = "platform";
/// Who closes the others stays open.
const KEEPER: &str = "tech";
/// Where a person signs in to this portal (while nobody is signed in), and where an AI app does for every portal.
const SESSION: &str = "/api/session";
const AI_SIGN_IN: &str = "/api/oauth/";
const STORE: &str = "_portal_mode";
const ROW: &str = "now";
const RELOAD: Duration = Duration::from_secs(15);

/// Why this portal is closed, until when and what people read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Closed {
    /// `maintenance` or `coming-soon`.
    pub mode: String,
    pub message: String,
    /// Epoch milliseconds; None: until somebody opens it.
    pub until: Option<i64>,
}

impl Closed {
    /// What the web app shows.
    pub fn json(&self) -> Value {
        let until = self.until.map(|t| stamp(DateTime::from_millis(t)));
        json!({ "mode": self.mode, "message": self.message, "endsAt": until })
    }

    fn answer(&self, portal: &str) -> Response {
        let said = match self.message.trim() {
            "" if self.mode == "coming-soon" => format!("{portal} is not open yet."),
            "" => format!("{portal} is closed for maintenance. Please come back later."),
            message => message.to_owned(),
        };
        let error = ApiError {
            extra: Some(("closed", self.json())),
            ..ApiError::new(StatusCode::SERVICE_UNAVAILABLE, said)
        };
        let mut res = error.into_response();
        let h = res.headers_mut();
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        // Public routes answer other websites; without this their page could not read why.
        let anyone = HeaderValue::from_static("*");
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, anyone);
        if let Some(until) = self.until {
            let wait = (until - DateTime::now().timestamp_millis()).div_euclid(1000) + 1;
            h.insert(header::RETRY_AFTER, HeaderValue::from(wait.max(1)));
        }
        res
    }
}

/// What this process knows about its own portal.
#[derive(Debug, Default)]
pub struct Mode(RwLock<Option<Closed>>);

impl Mode {
    pub(crate) fn set(&self, closed: Option<Closed>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = closed;
    }

    /// Why the portal is closed at this moment: an end that passed opens it.
    pub fn closed(&self) -> Option<Closed> {
        let now = DateTime::now().timestamp_millis();
        let kept = self.0.read().unwrap_or_else(PoisonError::into_inner);
        kept.as_ref()
            .filter(|c| c.until.is_none_or(|until| now < until))
            .cloned()
    }

    /// `live`, or the mode it is closed in.
    pub fn name(&self) -> String {
        self.closed().map_or_else(|| "live".into(), |c| c.mode)
    }
}

#[derive(Deserialize)]
struct Told {
    closed: Vec<One>,
    at: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct One {
    portal: String,
    mode: String,
    #[serde(default)]
    message: String,
    ends_at: Option<String>,
}

fn millis(at: &str) -> Result<i64, String> {
    DateTime::parse_rfc3339_str(at)
        .map(|d| d.timestamp_millis())
        .map_err(|e| format!("{EVENT}: {e}"))
}

pub(crate) fn bindings(records: &Records) -> Option<String> {
    (records.def.id != KEEPER).then(|| EVENT.to_owned())
}

/// Keeps what Tech said about this portal, unless something newer is known, and goes by it at once.
pub(crate) async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let me = &records.def.id;
    if ev.kind != EVENT || ev.source != KEEPER || ev.org_id != PLATFORM || me == KEEPER {
        return Ok(());
    }
    let told: Told =
        serde_json::from_value(ev.data.clone()).map_err(|e| format!("{EVENT}: {e}"))?;
    let mine = told.closed.iter().find(|c| c.portal == *me);
    let until = mine.and_then(|c| c.ends_at.as_deref()).map(millis);
    // A clock that runs ahead must not keep later news out.
    let at = millis(&told.at)?.min(DateTime::now().timestamp_millis());
    let row = doc! {
        "at": at, "mode": mine.map_or("live", |c| c.mode.as_str()),
        "message": mine.map_or("", |c| c.message.as_str()), "until": until.transpose()?,
    };
    let written = records
        .db
        .collection::<Document>(STORE)
        .update_one(
            doc! { "_id": ROW, "at": { "$lte": at } },
            doc! { "$set": row },
        )
        .upsert(true)
        .await;
    match written {
        Ok(_) => {}
        // Something newer is there.
        Err(e) if is_duplicate(&e) => {}
        Err(e) => return Err(e.to_string()),
    }
    load(records).await.map_err(|e| e.to_string())
}

/// Reads the mode from the database: at start, when Tech said something, and for what another replica heard.
pub(crate) async fn load(records: &Records) -> mongodb::error::Result<()> {
    let store = records.db.collection::<Document>(STORE);
    let row = store.find_one(doc! { "_id": ROW }).await?;
    let word = |d: &Document, k: &str| d.get_str(k).unwrap_or_default().to_owned();
    let closed = row
        .filter(|d| !matches!(word(d, "mode").as_str(), "" | "live"))
        .map(|d| Closed {
            mode: word(&d, "mode"),
            message: word(&d, "message"),
            until: d.get_i64("until").ok(),
        });
    records.mode.set(closed);
    Ok(())
}

pub(crate) async fn watch(records: Records) {
    let mut every = tokio::time::interval(RELOAD);
    loop {
        every.tick().await;
        if let Err(e) = load(&records).await {
            tracing::warn!(error = %e, "reading whether the portal is closed failed");
        }
    }
}

/// The answer to a caller of a closed portal; None when it is open or `admin`.
pub(crate) fn refusal(records: &Records, admin: bool) -> Option<Response> {
    let closed = records.mode.closed().filter(|_| !admin)?;
    Some(closed.answer(&records.def.name))
}

/// Around the API: answers for a closed portal. Pages, `/health` and pictures stay, so people can read why.
pub(crate) async fn guard(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let ours = path.starts_with("/api/") && !path.starts_with(AI_SIGN_IN);
    if ours && req.method() != Method::OPTIONS && state.records.mode.closed().is_some() {
        let user = state.auth.user(req.headers());
        let goes_on = user.map_or(path == SESSION, |u| u.admin);
        if let Some(no) = refusal(&state.records, goes_on) {
            return no;
        }
    }
    next.run(req).await
}
