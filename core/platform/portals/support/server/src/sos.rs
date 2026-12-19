//! Urgent alerts: someone is in trouble right now. An alert comes from the help page or the organization's own app
//! (a public route, open while Settings offers it), or an agent logs it from a call. It rings on every open Support
//! page until a colleague takes it; the person hears that someone has it, and how it ended is written down.

use crate::help::{self, Form, thanks};
use crate::routes::{
    self, address, alert, check, create, field_error, file_ids, live, obj, open_ticket, person,
    queue, refuse, save,
};
use crate::rules::{self, TicketInput, iso, now_ms, number, text};
use crate::uploads::{self, Purpose};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::live::Audience;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::{FieldErrors, is_email};
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// The most pictures of one alert.
const MOST_PHOTOS: usize = 5;
const DONE: &str = "We got your alert. Someone will contact you right away.";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SosInput {
    pub name: String,
    pub phone: String,
    pub email: String,
    pub message: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub place: String,
    /// Pictures an agent adds. What the public sends are keys (`uploads.rs`).
    pub photos: Vec<Value>,
    /// The organization's own app says so; everything else public came from the help page.
    pub app: bool,
}

/// What is wrong with an alert. Only a way to reach the person is asked: nobody in trouble fills in a long form.
fn wrong(input: &SosInput) -> FieldErrors {
    let mut e = FieldErrors::new();
    let (phone, email) = (input.phone.trim(), input.email.trim());
    if phone.is_empty() && email.is_empty() {
        e.insert(
            "phone".into(),
            "Enter a phone number, so we can reach you".into(),
        );
    } else if !phone.is_empty() && phone.chars().filter(char::is_ascii_digit).count() < 6 {
        e.insert("phone".into(), "Enter a valid phone number".into());
    }
    if !email.is_empty() && !is_email(email) {
        e.insert("email".into(), "Enter a valid email".into());
    }
    for (key, value, most) in [
        ("name", &input.name, 120),
        ("message", &input.message, 1000),
        ("place", &input.place, 300),
    ] {
        if value.trim().chars().count() > most {
            e.insert(key.into(), format!("Use at most {most} characters"));
        }
    }
    let inside = |n: Option<f64>, most: f64| n.is_none_or(|n| n.is_finite() && n.abs() <= most);
    if !inside(input.latitude, 90.0)
        || !inside(input.longitude, 180.0)
        || input.latitude.is_some() != input.longitude.is_some()
    {
        e.insert("latitude".into(), "This location is not valid".into());
    }
    if input.photos.len() > MOST_PHOTOS {
        e.insert(
            "photos".into(),
            format!("Add at most {MOST_PHOTOS} pictures"),
        );
    }
    e
}

fn no_of(a: &RecordView) -> String {
    text(&a.values, "alertNo").unwrap_or_else(|| rules::ticket_no("SOS", &a.id))
}

/// Where the person is, as a line with a map link when the device told us.
fn where_is(v: &Map<String, Value>) -> String {
    let map = number(v, "latitude")
        .zip(number(v, "longitude"))
        .map(|(lat, lng)| {
            format!("https://www.openstreetmap.org/?mlat={lat}&mlon={lng}#map=17/{lat}/{lng}")
        });
    let parts: Vec<String> = [text(v, "place"), map].into_iter().flatten().collect();
    if parts.is_empty() {
        "not known".into()
    } else {
        parts.join(" ")
    }
}

/// Tells every open Support page; they ring while an alert waits.
async fn push(records: &Records, org: &str, a: &RecordView) {
    let v = &a.values;
    let data = json!({ "id": a.id, "alertNo": no_of(a), "name": text(v, "name"), "status": text(v, "status") });
    records
        .live()
        .publish(org, "sos", data, Audience::everyone())
        .await;
}

/// Takes an alert: numbered, on everyone's screen, and out to whoever an alert rule names.
pub async fn raise(
    records: &Records,
    org: &str,
    input: &SosInput,
    from: &str,
    by: &str,
) -> ApiResult<RecordView> {
    check(wrong(input))?;
    let name = input.name.trim();
    let mut v = obj(json!({
        "name": if name.is_empty() { "Someone" } else { name }, "status": "open", "cameFrom": from,
        "photos": file_ids(&input.photos),
    }));
    for (k, val) in [
        ("phone", &input.phone),
        ("email", &input.email),
        ("message", &input.message),
        ("place", &input.place),
    ] {
        if !val.trim().is_empty() {
            v.insert(k.into(), json!(val.trim()));
        }
    }
    if let Some((lat, lng)) = input.latitude.zip(input.longitude) {
        v.insert("latitude".into(), json!(lat));
        v.insert("longitude".into(), json!(lng));
    }
    let made = create(records, org, "sos-alerts", v, by).await?;
    let no = rules::ticket_no("SOS", &made.id);
    let set = obj(json!({ "alertNo": no }));
    let made = save(records, org, "sos-alerts", &made, set, by).await?;
    push(records, org, &made).await;
    let v = &made.values;
    let reach = [text(v, "phone"), text(v, "email")]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
    let said = text(v, "message").map_or_else(String::new, |m| format!("\n{m}"));
    let photos = match input.photos.len() {
        0 => String::new(),
        1 => "\n1 picture is with it.".into(),
        n => format!("\n{n} pictures are with it."),
    };
    let detail = format!("Reach them: {reach}\nWhere: {}{said}{photos}", where_is(v));
    let title = format!("{no} {}", text(v, "name").unwrap_or_default());
    alert(records, org, "sos-raised", &title, &detail, ("", ""), by).await?;
    Ok(made)
}

/// Takes an alert: the person hears that someone is on it (a text message, or an email without a phone number), and
/// the ringing stops.
pub async fn acknowledge(
    records: &Records,
    org: &str,
    id: &str,
    by: &str,
) -> ApiResult<RecordView> {
    let a = live(records, org, "sos-alerts", id).await?;
    match text(&a.values, "status").as_deref() {
        Some("resolved") => return Err(refuse("This alert is already resolved.")),
        Some("acknowledged") => {
            let who = text(&a.values, "acknowledgedBy").unwrap_or_else(|| "Someone".into());
            if who.eq_ignore_ascii_case(by) {
                return Ok(a);
            }
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                format!("{who} already has this alert."),
            ));
        }
        _ => {}
    }
    let set = obj(
        json!({ "status": "acknowledged", "acknowledgedBy": address(by), "acknowledgedAt": iso(now_ms()) }),
    );
    let saved = save(records, org, "sos-alerts", &a, set, by).await?;
    push(records, org, &saved).await;
    let no = no_of(&saved);
    let phone = text(&saved.values, "phone").map(|p| ("sms", p));
    let email = text(&saved.values, "email").map(|e| ("email", e));
    if let Some((channel, to)) = phone.or(email) {
        let message = json!({
            "subject": "We have your alert", "kind": "update", "channel": channel, "to": to, "ticketNo": no,
            "body": format!("Someone from our team has your alert {no} and will contact you now. If you are in danger, call your local emergency number."),
        });
        queue(records, org, message, by).await?;
    }
    Ok(saved)
}

/// Ends an alert with what happened.
pub async fn resolve(
    records: &Records,
    org: &str,
    id: &str,
    how: &str,
    by: &str,
) -> ApiResult<RecordView> {
    let how = how.trim();
    if how.is_empty() {
        return Err(field_error("resolution", "Write how it ended"));
    }
    if how.chars().count() > 2000 {
        return Err(field_error("resolution", "Use at most 2000 characters"));
    }
    let a = live(records, org, "sos-alerts", id).await?;
    if text(&a.values, "status").as_deref() == Some("resolved") {
        return Err(refuse("This alert is already resolved."));
    }
    let now = iso(now_ms());
    let mut set = obj(
        json!({ "status": "resolved", "resolvedBy": address(by), "resolvedAt": now, "resolution": how }),
    );
    if text(&a.values, "acknowledgedAt").is_none() {
        set.insert("acknowledgedBy".into(), address(by));
        set.insert("acknowledgedAt".into(), json!(now));
    }
    let saved = save(records, org, "sos-alerts", &a, set, by).await?;
    push(records, org, &saved).await;
    Ok(saved)
}

/// Opens an urgent ticket about an alert, for what is left to do after the danger is over.
pub async fn to_ticket(
    records: &Records,
    org: &str,
    id: &str,
    by: &str,
) -> ApiResult<(RecordView, RecordView)> {
    let a = live(records, org, "sos-alerts", id).await?;
    let v = &a.values;
    if text(v, "ticket").is_some() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "This alert already has a ticket.",
        ));
    }
    let name = text(v, "name").unwrap_or_default();
    let said = text(v, "message").unwrap_or_else(|| "No message.".into());
    let input = TicketInput {
        subject: format!("Urgent alert {} from {name}", no_of(&a)),
        customer: name,
        email: text(v, "email").unwrap_or_default(),
        phone: text(v, "phone").unwrap_or_default(),
        priority: Some("urgent".into()),
        description: format!("{said}\n\nWhere: {}", where_is(v)),
        assignee: text(v, "acknowledgedBy").unwrap_or_default(),
        attachments: v
            .get("photos")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        ..TicketInput::default()
    };
    let ticket = open_ticket(records, org, &input, by).await?;
    let set = obj(json!({ "ticket": ticket.id }));
    let a = save(records, org, "sos-alerts", &a, set, by).await?;
    Ok((a, ticket))
}

// ---------- routes ----------

async fn log_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<SosInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = person(&state, &headers, &org).await?;
    let made = raise(&state.records, &org, &input, "agent", &email).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "alert": routes::view(&made) })),
    ))
}

async fn acknowledge_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let saved = acknowledge(&state.records, &org, &id, &email).await?;
    Ok(Json(json!({ "alert": routes::view(&saved) })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ResolveInput {
    resolution: String,
}

async fn resolve_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ResolveInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let saved = resolve(&state.records, &org, &id, &input.resolution, &email).await?;
    Ok(Json(json!({ "alert": routes::view(&saved) })))
}

async fn ticket_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = person(&state, &headers, &org).await?;
    let (a, ticket) = to_ticket(&state.records, &org, &id, &email).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "alert": routes::view(&a), "ticket": routes::view(&ticket) })),
    ))
}

async fn public_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(form): Json<Form<SosInput>>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    help::offered(&state, &headers, &org, "sos", "help-sos", help::FORMS).await?;
    if !form.website.trim().is_empty() {
        return Ok(thanks(DONE, None));
    }
    let by = help::sender(&form.input.email)?;
    let from = if form.input.app { "app" } else { "web" };
    let records = &state.records;
    // A picture that got lost on the way never holds up a call for help.
    let mut photos = Vec::new();
    for key in form.files.iter().take(MOST_PHOTOS) {
        let one = std::slice::from_ref(key);
        photos.extend(
            uploads::claim(records, &org, Purpose::Sos, one, 1)
                .await
                .unwrap_or_default(),
        );
    }
    let input = SosInput {
        photos,
        ..form.input
    };
    let made = raise(records, &org, &input, from, &by).await?;
    Ok(thanks(DONE, text(&made.values, "alertNo")))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/support/sos", post(log_route))
        .route(
            "/o/{org}/support/sos/{id}/acknowledge",
            post(acknowledge_route),
        )
        .route("/o/{org}/support/sos/{id}/resolve", post(resolve_route))
        .route("/o/{org}/support/sos/{id}/ticket", post(ticket_route))
}

pub fn public_router() -> Router<AppState> {
    Router::new().route("/public/o/{org}/support/sos", post(public_route))
}
