//! What a customer does in the phone app, signed in at the Customers portal with their phone number. The number is
//! proven, so every booking that has it is theirs, also one they made on the page or by phone. Their email address is
//! not proven here: it only says where the confirmation goes, and nothing about other bookings with it is told.

use crate::bookings::{self, Ask, Booking, By, MODULE, Off, To};
use crate::cx::{Cx, Read, bad, iso, ms_of, now, taken};
use crate::events;
use crate::public::{Answer, KEY, LOOK, WRITE, enter, my_json, on_page, tickets_pdf, visitor};
use crate::setup::Setup;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::doc;
use portal_engine::customer::{Customer, signed_in};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/public/bookings/{{org}}/me{path}");
    Router::new()
        .route(&at(""), get(overview))
        .route(&at("/book"), post(book))
        .route(&at("/bookings/{id}"), get(one))
        .route(&at("/bookings/{id}/cancel"), post(cancel))
        .route(&at("/bookings/{id}/move"), post(move_mine))
        .route(&at("/bookings/{id}/tickets.pdf"), get(tickets))
}

fn digits(phone: &str) -> String {
    phone.chars().filter(char::is_ascii_digit).collect()
}

/// Are these the same number? With both country codes they have to be equal; a number typed without one has to be the
/// end of the other.
fn same_phone(a: &str, b: &str) -> bool {
    let whole = |p: &str| p.trim().starts_with('+');
    let (x, y) = (digits(a), digits(b));
    if x.len() < 7 || y.len() < 7 {
        return false;
    }
    if whole(a) && whole(b) {
        return x == y;
    }
    let (x, y) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
    x == y
        || (!whole(a) && x.len() >= 10 && y.ends_with(x))
        || (!whole(b) && y.len() >= 10 && x.ends_with(y))
}

/// Every booking of this customer, the latest first.
pub async fn all(cx: Cx<'_>, me: &Customer) -> ApiResult<Vec<Booking>> {
    let number: Vec<String> = digits(&me.phone).chars().map(String::from).collect();
    let tail = number[number.len().saturating_sub(7)..].join("[^0-9]*");
    if number.len() < 7 {
        return Ok(Vec::new());
    }
    let like = doc! { "values.phone": { "$regex": format!("{tail}[^0-9]*$") } };
    let found = cx
        .find(MODULE, like, doc! { "values.startsAt": -1 })
        .await?;
    found
        .into_iter()
        .filter(|b| same_phone(b.v.s("phone"), &me.phone))
        .map(Booking::new)
        .collect()
}

/// One of their bookings; somebody else's is not there.
pub async fn mine(cx: Cx<'_>, me: &Customer, id: &str) -> ApiResult<Booking> {
    let gone = || ApiError::not_found("No such booking.");
    let b = Booking::of(cx, id).await.map_err(|e| {
        if e.status == axum::http::StatusCode::NOT_FOUND {
            gone()
        } else {
            e
        }
    })?;
    if same_phone(b.rec.v.s("phone"), &me.phone) {
        Ok(b)
    } else {
        Err(gone())
    }
}

/// What else of theirs is at that time.
pub fn clash<'a>(all: &'a [Booking], start: i64, end: i64, but: &str) -> Option<&'a Booking> {
    all.iter().find(|b| {
        let v = &b.rec.v;
        b.live() && b.rec.id != but && v.at("startsAt") < end && v.at("endsAt") > start
    })
}

async fn overview(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let who = visitor();
    let (cx, _) = enter(&st, &h, &org, &who, LOOK).await?;
    let me = signed_in(&st, &h, &org).await?;
    let list: Vec<Value> = all(cx, &me)
        .await?
        .iter()
        .map(|b| {
            let v = &b.rec.v;
            let keep = [
                "number", "kind", "what", "startsAt", "endsAt", "timeZone", "status", "guests",
                "price",
            ];
            let mut out = json!({ "id": b.rec.id });
            for key in keep {
                out[key] = v.get(key).cloned().unwrap_or_default();
            }
            out
        })
        .collect();
    Ok(Json(
        json!({ "name": me.name, "phone": me.phone, "bookings": list }),
    ))
}

async fn one(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, LOOK).await?;
    let me = signed_in(&st, &h, &org).await?;
    let b = mine(cx, &me, &id).await?;
    told(cx, &setup, &b).await
}

/// A booking after a change, with the screen that shows it.
async fn told(cx: Cx<'_>, setup: &Setup, b: &Booking) -> Answer {
    let mut out = my_json(cx, setup, b).await?;
    out["id"] = json!(b.rec.id);
    out["route"] = json!(format!("booking/{}", b.rec.id));
    Ok(Json(out))
}

/// What the app sends to book.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Order {
    service: String,
    start: String,
    /// Id of the person they want.
    with: String,
    event: String,
    /// A number, or the text of a choice.
    guests: Value,
    name: String,
    email: String,
    note: String,
    answers: Vec<String>,
    accepted: bool,
    /// One attempt to book has one of these, however often it is sent.
    attempt: String,
}

fn people(given: &Value) -> ApiResult<i64> {
    let n = match given {
        Value::Null => Some(1),
        Value::String(s) if s.is_empty() => Some(1),
        Value::String(s) => s.trim().parse().ok(),
        other => other.as_i64(),
    };
    n.ok_or_else(|| bad("guests", "Enter a whole number."))
}

async fn book(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(o): Json<Order>,
) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, WRITE).await?;
    let me = signed_in(&st, &h, &org).await?;
    if !o.accepted {
        return Err(bad("accepted", "Please accept the rules to book."));
    }
    let (module, id) = match (o.service.as_str(), o.event.as_str()) {
        ("", "") => return Err(ApiError::bad_request("Choose what you want to book.")),
        ("", event) => (events::MODULE, event),
        (service, _) => ("services", service),
    };
    on_page(cx, module, id).await?;
    // The same attempt at another time is another booking, and nobody else's attempt is ever found.
    let idem = match o.attempt.as_str() {
        "" => String::new(),
        a => format!("{}:{a}:{id}:{}", me.id, o.start),
    };
    let ask = Ask {
        event: if module == events::MODULE {
            o.event.clone()
        } else {
            String::new()
        },
        start: ms_of(&o.start).unwrap_or(0),
        guests: people(&o.guests)?,
        name: if o.name.trim().is_empty() {
            me.name.clone()
        } else {
            o.name
        },
        email: o.email,
        phone: me.phone.clone(),
        note: o.note,
        answers: o.answers,
        with: o.with,
        service: o.service,
        channel: "online",
        idem,
        // Said on the screen from their own bookings: those of an address nobody proved are not told.
        overlap: true,
        ..Ask::default()
    };
    let (b, _) = bookings::make(cx, &setup, &ask).await?;
    told(cx, &setup, &b).await
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Change {
    reason: String,
    note: String,
    start: String,
    with: String,
    event: String,
}

async fn cancel(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
    Json(c): Json<Change>,
) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, WRITE).await?;
    let me = signed_in(&st, &h, &org).await?;
    mine(cx, &me, &id).await?;
    let off = Off {
        by: By::Visitor,
        reason: &c.reason,
        note: &c.note,
        back: None,
    };
    let b = bookings::cancel(cx, &setup, &id, off).await?;
    told(cx, &setup, &b).await
}

async fn move_mine(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
    Json(c): Json<Change>,
) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, WRITE).await?;
    let me = signed_in(&st, &h, &org).await?;
    let b = mine(cx, &me, &id).await?;
    let v = &b.rec.v;
    let (start, end) = if c.event.is_empty() {
        let start = ms_of(&c.start).ok_or_else(|| bad("start", "Choose a time."))?;
        (start, start + v.at("endsAt") - v.at("startsAt"))
    } else {
        let to = on_page(cx, events::MODULE, &c.event).await?;
        (to.v.at("startsAt"), to.v.at("endsAt"))
    };
    if let Some(other) = clash(&all(cx, &me).await?, start, end, &id) {
        let what = other.rec.v.s("what");
        return Err(taken(format!("You have {what} booked at that time.")));
    }
    let to = To {
        start,
        with: c.with,
        event: c.event,
        overlap: true,
    };
    let b = bookings::move_to(cx, &setup, &id, &to, By::Visitor).await?;
    told(cx, &setup, &b).await
}

async fn tickets(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, KEY).await?;
    let me = signed_in(&st, &h, &org).await?;
    tickets_pdf(&setup, &mine(cx, &me, &id).await?)
}

/// Still to come and not cancelled, the next one first.
pub fn ahead(all: &[Booking]) -> Vec<&Booking> {
    let mut next: Vec<&Booking> = all
        .iter()
        .filter(|b| b.live() && b.rec.v.s("endsAt") > iso(now()).as_str())
        .collect();
    next.reverse();
    next
}

#[cfg(test)]
mod tests {
    use super::same_phone;

    #[test]
    fn the_same_number_however_it_was_typed() {
        assert!(same_phone("+91 98000-00801", "+919800000801"));
        assert!(same_phone("98000 00801", "+919800000801"));
        assert!(same_phone("+919800000801", "09800000801"));
        assert!(!same_phone("+19800000801", "+919800000801"));
        assert!(!same_phone("0000801", "+919800000801"));
        assert!(!same_phone("", ""));
    }
}
