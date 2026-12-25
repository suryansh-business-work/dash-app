//! Bookings for other systems, `/api/v1/…` of this portal: the services, their free times, and booking, reading and
//! cancelling for a visitor of theirs. The caller sends an API key of the Developers portal, which makes, hashes, limits,
//! logs and ends the keys: it is asked about the key at every call, so a revoked key stops at once and no key is kept
//! here. The key says which organization it is. A key sees what is on the booking page and the bookings it made itself.
//!
//! An owner or admin has to switch it on first (`partner_api` in the settings).

use crate::bookings::{self, Ask, Booking, By, MODULE, Off};
use crate::cx::{Cx, Read, VISITOR, amount, bad, ms_of, now};
use crate::public::{self, Answer};
use crate::setup::Setup;
use axum::extract::{Extension, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::doc;
use portal_engine::config::Config;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::Actor;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

/// Calls from one address, whatever they send. The Developers portal counts the calls of each key.
const CALLS: Limit = Limit::per_minute(300, 6000);
/// Bookings and cancellations of one key.
const WRITES: Limit = Limit::per_minute(0, 30);
const PATIENCE: Duration = Duration::from_secs(10);

/// Where the Developers portal answers what a key is.
#[derive(Clone, Default)]
pub struct Keys {
    /// Its address in the tests.
    pub at: Option<String>,
}

/// The system a booking came from.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Partner {
    /// Id of the API key. Only this key opens the booking.
    pub key: String,
    /// What the organization called the key.
    pub name: String,
    /// A hash of what was asked for, to tell a repeated call from another one with the same `Idempotency-Key`.
    pub asked: String,
}

struct Caller {
    org: String,
    key: String,
    name: String,
    who: Actor,
}

impl Keys {
    /// Inside the network, as Nginx would count these calls as one visitor.
    fn address(&self, cfg: &Config) -> String {
        if let Some(at) = &self.at {
            return at.clone();
        }
        if cfg.dev_user.is_some() {
            return cfg.app_url("developers");
        }
        let set = std::env::var("PRIVATE_URL_PATTERN").unwrap_or_default();
        let pattern = match set.trim() {
            "" => "http://portal-{id}:8080",
            set => set,
        };
        pattern.replace("{id}", "developers")
    }

    /// What the Developers portal says about a key: its organization, name and scopes.
    async fn ask(&self, cfg: &Config, key: &HeaderValue) -> ApiResult<Value> {
        let away = |e: reqwest::Error| {
            tracing::warn!(error = %e.without_url(), "the Developers portal did not check a key");
            unavailable()
        };
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(PATIENCE)
            .build()
            .map_err(away)?;
        let address = format!("{}/api/v1/whoami", self.address(cfg));
        let res = http.get(address).header("x-api-key", key).send().await;
        let res = res.map_err(away)?;
        let status = res.status().as_u16();
        let said: Value = res.json().await.unwrap_or_default();
        let why = said["error"]
            .as_str()
            .unwrap_or("This API key does not work.");
        match status {
            200 => Ok(said),
            401 => Err(ApiError::new(StatusCode::UNAUTHORIZED, why)),
            403 => Err(ApiError::forbidden(why)),
            429 => Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, why)),
            _ => Err(unavailable()),
        }
    }
}

fn unavailable() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "API keys cannot be checked now. Try again in a minute.",
    )
}

/// The key as a header of its own or as a bearer token.
fn key_of(h: &HeaderMap) -> Option<HeaderValue> {
    let plain = h.get("x-api-key").and_then(|v| v.to_str().ok());
    let bearer = || {
        h.get("authorization")?
            .to_str()
            .ok()?
            .strip_prefix("Bearer ")
    };
    let key = plain.or_else(bearer)?.trim();
    let fits = (1..=200).contains(&key.len());
    HeaderValue::from_str(key).ok().filter(|_| fits)
}

/// Checks the key and that it may do this: `read` looks, `write` books and cancels.
async fn enter(st: &AppState, keys: &Keys, h: &HeaderMap, scope: &str) -> ApiResult<Caller> {
    st.limiter
        .check("bookings.partner", client_ip(h).as_deref(), "-", CALLS)?;
    let missing = || {
        ApiError::new(
            StatusCode::UNAUTHORIZED,
            "Send your API key in the x-api-key header.",
        )
    };
    let said = keys.ask(&st.cfg, &key_of(h).ok_or_else(missing)?).await?;
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let caller = Caller {
        org: text(&said["organization"]["slug"]),
        key: text(&said["key"]["id"]),
        name: text(&said["key"]["name"]),
        who: Actor::person(VISITOR),
    };
    if caller.org.is_empty() || caller.key.is_empty() {
        return Err(unavailable());
    }
    let scopes = said["key"]["scopes"].as_array();
    if !scopes.is_some_and(|all| all.iter().any(|s| s == scope)) {
        return Err(ApiError::forbidden(format!(
            "This call needs the scope \"{scope}\"."
        )));
    }
    if scope == "write" {
        st.limiter
            .check("bookings.partner-write", None, &caller.key, WRITES)?;
    }
    Ok(caller)
}

impl Caller {
    async fn setup<'a>(&'a self, st: &'a AppState) -> ApiResult<(Cx<'a>, Setup)> {
        let cx = Cx {
            r: &st.records,
            org: &self.org,
            who: &self.who,
        };
        let setup = Setup::load(cx).await?;
        if setup.settings.partner_api {
            return Ok((cx, setup));
        }
        Err(ApiError::forbidden(
            "Booking by other systems is off. An owner or admin can switch it on in Bookings, under Booking page and rules.",
        ))
    }

    /// A booking this key made. Any other one does not exist for it.
    async fn booking(&self, cx: Cx<'_>, id: &str) -> ApiResult<Booking> {
        let mine = doc! { "_id": id, "detail.partner.key": &self.key };
        let found = cx.find(MODULE, mine, doc! {}).await?.pop();
        Booking::new(found.ok_or_else(|| ApiError::not_found("This key made no such booking."))?)
    }
}

pub fn router(keys: Keys) -> Router<AppState> {
    Router::new()
        .route("/v1/services", get(services))
        .route("/v1/services/{id}/times", get(times))
        .route("/v1/bookings", post(book))
        .route("/v1/bookings/{id}", get(one))
        .route("/v1/bookings/{id}/cancel", post(cancel))
        .layer(Extension(keys))
}

async fn services(
    State(st): State<AppState>,
    Extension(keys): Extension<Keys>,
    h: HeaderMap,
) -> Answer {
    let who = enter(&st, &keys, &h, "read").await?;
    let (cx, setup) = who.setup(&st).await?;
    let items = public::services(cx, &setup).await?;
    Ok(Json(json!({ "currency": setup.currency, "items": items })))
}

async fn times(
    State(st): State<AppState>,
    Extension(keys): Extension<Keys>,
    Path(id): Path<String>,
    Query(q): Query<public::Days>,
    h: HeaderMap,
) -> Answer {
    let who = enter(&st, &keys, &h, "read").await?;
    let (cx, setup) = who.setup(&st).await?;
    public::slots_of(cx, &setup, &id, &q).await.map(Json)
}

/// What a system sends to book for a visitor of its own.
#[derive(Deserialize, Serialize, Default)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct Wish {
    service: String,
    start: String,
    guests: i64,
    /// How long, for a service booked by the hour.
    minutes: i64,
    names: Vec<String>,
    name: String,
    email: String,
    phone: String,
    note: String,
    answers: Vec<String>,
    with: String,
    /// The visitor accepted the cancellation rules and terms.
    accepted: bool,
}

/// One booking has one `Idempotency-Key`, however often it is sent.
fn attempt(h: &HeaderMap) -> ApiResult<&str> {
    let given = h.get("idempotency-key").and_then(|v| v.to_str().ok());
    given
        .map(str::trim)
        .filter(|k| (8..=100).contains(&k.len()))
        .ok_or_else(|| {
            ApiError::bad_request(
                "Send an Idempotency-Key header of 8 to 100 characters, a new one for each booking.",
            )
        })
}

async fn book(
    State(st): State<AppState>,
    Extension(keys): Extension<Keys>,
    h: HeaderMap,
    Json(w): Json<Wish>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = enter(&st, &keys, &h, "write").await?;
    let (cx, setup) = who.setup(&st).await?;
    let attempt = attempt(&h)?;
    if !w.accepted {
        return Err(bad(
            "accepted",
            "Send true once the visitor accepted the rules.",
        ));
    }
    let asked = token_hash(&serde_json::to_string(&w).map_err(|e| ApiError::internal(&e))?);
    let start = ms_of(&w.start)
        .ok_or_else(|| bad("start", "Use the start of a free time, as it was given."))?;
    let ask = Ask {
        service: w.service,
        start,
        guests: w.guests.max(1),
        minutes: w.minutes,
        names: w.names,
        name: w.name,
        email: w.email,
        phone: w.phone,
        note: w.note,
        answers: w.answers,
        with: w.with,
        channel: "api",
        idem: format!("api:{}:{attempt}", who.key),
        // Nothing is said about what else this address booked: that is not the caller's to know.
        overlap: true,
        partner: Some(Partner {
            key: who.key.clone(),
            name: who.name.clone(),
            asked: asked.clone(),
        }),
        ..Ask::default()
    };
    if ask.service.is_empty() {
        return Err(bad("service", "Choose one of the services."));
    }
    let (b, _) = bookings::make(cx, &setup, &ask).await?;
    if b.detail.partner.as_ref().is_none_or(|p| p.asked != asked) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "This Idempotency-Key was used for another booking.",
        ));
    }
    Ok((StatusCode::CREATED, Json(shown(&setup, &b))))
}

async fn one(
    State(st): State<AppState>,
    Extension(keys): Extension<Keys>,
    Path(id): Path<String>,
    h: HeaderMap,
) -> Answer {
    let who = enter(&st, &keys, &h, "read").await?;
    let (cx, setup) = who.setup(&st).await?;
    Ok(Json(shown(&setup, &who.booking(cx, &id).await?)))
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Why {
    note: String,
}

/// Cancels by the rules that count for the visitor.
async fn cancel(
    State(st): State<AppState>,
    Extension(keys): Extension<Keys>,
    Path(id): Path<String>,
    h: HeaderMap,
    why: Option<Json<Why>>,
) -> Answer {
    let who = enter(&st, &keys, &h, "write").await?;
    let (cx, setup) = who.setup(&st).await?;
    let b = who.booking(cx, &id).await?;
    let note = why.map_or_else(String::new, |Json(w)| w.note);
    let off = Off {
        by: By::Visitor,
        reason: "",
        note: &note,
        back: None,
    };
    let b = bookings::cancel(cx, &setup, &b.rec.id, off).await?;
    Ok(Json(shown(&setup, &b)))
}

/// A booking as the system that made it sees it: no ticket codes, no private link, nothing the team wrote.
fn shown(setup: &Setup, b: &Booking) -> Value {
    let v = &b.rec.v;
    let d = &b.detail;
    let waits = match (d.wait_team, d.wait_pay) {
        _ if !b.live() => Value::Null,
        (true, _) => json!("team"),
        (_, true) => json!("payment"),
        _ => Value::Null,
    };
    let open = b.live() && d.policy.open(v.at("startsAt"), now());
    json!({
        "id": b.rec.id, "number": v.s("number"), "service": v.s("service"), "what": v.s("what"), "startsAt": v.s("startsAt"),
        "endsAt": v.s("endsAt"), "timeZone": v.s("timeZone"), "place": v.get("place"), "with": v.get("resource"),
        "name": v.s("name"), "email": v.s("email"), "phone": v.get("phone"), "guests": v.n("guests"),
        "status": v.s("status"), "waitsFor": waits, "currency": setup.currency, "price": amount(v.cents("price")),
        "fee": amount(d.fee), "payment": v.s("payment"), "owed": amount(b.owed()), "holdUntil": v.get("holdUntil"),
        "payLink": crate::notices::pay_link(setup, b), "canCancel": open, "refundDue": amount(v.cents("refundDue")),
    })
}
