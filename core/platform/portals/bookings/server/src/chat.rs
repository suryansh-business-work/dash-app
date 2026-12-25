//! Booking from a chat. A WhatsApp flow of the AI portal asks for free times of a service and then books the one the
//! contact picked (`ai.booking-asks.created`); this portal answers with `bookings.booking-answers.created`. The times
//! are the ones the booking page offers, and a booking is made by the same rules as one made there: only a service on
//! the page, inside its hours, never a place twice. The contact proved their number by writing from it; the email they
//! gave gets the usual confirmation with the private link, which never goes back through the chat.

use crate::bookings::{self, Ask};
use crate::cx::{Cx, Read, Rec, VISITOR, ms_of};
use crate::public;
use crate::setup::Setup;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{Actor, Records};
use serde_json::{Value, json};

pub const ASKED: &str = "ai.booking-asks.created";
const ANSWER: &str = "bookings.booking-answers.created";
/// Days and times one ask may offer.
const DAYS: i64 = 30;
const TIMES: usize = 9;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `Mon 30 Dec, 11:00` for a day and a time of the booking page.
pub fn label(day: &str, time: &str) -> String {
    let weekday = crate::slots::weekday_key(day);
    let mut w = weekday.chars();
    let weekday: String = w
        .next()
        .map(|c| c.to_ascii_uppercase().to_string() + w.as_str())
        .unwrap_or_default();
    let month = day
        .get(5..7)
        .and_then(|m| m.parse::<usize>().ok())
        .and_then(|m| MONTHS.get(m.wrapping_sub(1)));
    let date = day.get(8..10).map(|d| d.trim_start_matches('0'));
    match (month, date) {
        (Some(m), Some(d)) => format!("{weekday} {d} {m}, {time}"),
        _ => format!("{day} {time}"),
    }
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().trim().to_owned()
}

/// The service on the booking page the flow names, by id or by its name in any letter case.
async fn service_of(cx: Cx<'_>, named: &str) -> ApiResult<Rec> {
    let open = mongodb::bson::doc! { "values.public": true, "values.active": true };
    let all = cx.find("services", open, mongodb::bson::doc! {}).await?;
    let wanted = named.trim().to_lowercase();
    all.into_iter()
        .find(|s| s.id == named.trim() || s.v.s("name").trim().to_lowercase() == wanted)
        .ok_or_else(|| {
            ApiError::not_found(format!(
                "No service called \"{}\" is on the booking page.",
                named.trim()
            ))
        })
}

/// The free times: at most `count` of the next `days` days.
async fn times(
    cx: Cx<'_>,
    setup: &Setup,
    service: &Rec,
    days: i64,
    count: usize,
) -> ApiResult<Value> {
    let asked = public::Days {
        service: service.id.clone(),
        days: days.clamp(1, DAYS),
        ..public::Days::default()
    };
    let free = public::free(cx, setup, &asked).await?;
    let slots: Vec<Value> = free["slots"]
        .as_array()
        .into_iter()
        .flatten()
        .take(count.clamp(1, TIMES))
        .map(|s| json!({ "start": s["start"], "label": label(&text(s, "day"), &text(s, "time")) }))
        .collect();
    Ok(json!({ "slots": slots, "service": service.v.s("name"), "timeZone": free["timeZone"] }))
}

/// Books the time the contact picked, as a visitor of the page would.
async fn book(cx: Cx<'_>, setup: &Setup, service: &Rec, ask: &Value) -> ApiResult<Value> {
    let start = ms_of(&text(ask, "start"))
        .ok_or_else(|| ApiError::bad_request("The time to book is missing."))?;
    let phone = text(ask, "phone");
    let name = Some(text(ask, "name"))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| phone.clone());
    let wanted = Ask {
        service: service.id.clone(),
        start,
        guests: 1,
        name,
        email: text(ask, "email"),
        phone,
        channel: "ai",
        idem: text(ask, "ask"),
        ..Ask::default()
    };
    let (b, _key) = bookings::make(cx, setup, &wanted).await?;
    let when = label(&setup.zone.day(start), &setup.zone.local(start)[11..]);
    Ok(
        json!({ "booking": b.rec.id, "when": when, "status": b.rec.v.s("status"), "service": service.v.s("name") }),
    )
}

/// Answers one ask of a flow. A refusal is an answer too: the flow takes its other way and says why.
/// What a chat can say back: the first field that was wrong, or else the message.
fn reason(e: ApiError) -> String {
    match e.extra {
        Some(("fields", Value::Object(f))) => f
            .values()
            .find_map(|v| v.as_str().map(str::to_string))
            .unwrap_or(e.message),
        _ => e.message,
    }
}

pub async fn asked(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let who = Actor {
        email: VISITOR.into(),
        hops: ev.hops + 1,
    };
    let cx = Cx {
        r: records,
        org: &ev.org_id,
        who: &who,
    };
    let d = &ev.data;
    let kind = text(d, "kind");
    let done = async {
        let setup = Setup::load(cx).await?;
        let service = service_of(cx, &text(d, "service")).await?;
        match kind.as_str() {
            "slots" => {
                let count = usize::try_from(d["count"].as_i64().unwrap_or(5)).unwrap_or(5);
                times(cx, &setup, &service, d["days"].as_i64().unwrap_or(7), count).await
            }
            "book" => book(cx, &setup, &service, d).await,
            _ => Err(ApiError::bad_request("Ask for slots or for a booking.")),
        }
    }
    .await;
    let mut data = json!({ "ask": text(d, "ask"), "run": text(d, "run"), "kind": kind });
    match done {
        Ok(Value::Object(found)) => data
            .as_object_mut()
            .into_iter()
            .for_each(|o| o.extend(found.clone())),
        Ok(_) => {}
        Err(e) => data["error"] = json!(reason(e)),
    }
    if !cx.r.events {
        return Ok(());
    }
    let answer = Envelope::new(ANSWER, "bookings", cx.org, &cx.who.email, cx.who.hops, data);
    cx.coll(OUTBOX).insert_one(answer.outbox_doc()).await?;
    cx.r.outbox_ready.notify_one();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_read_like_a_calendar() {
        assert_eq!(label("2026-12-30", "11:00"), "Wed 30 Dec, 11:00");
        assert_eq!(label("2027-01-04", "09:30"), "Mon 4 Jan, 09:30");
        assert_eq!(label("soon", "09:30"), "soon 09:30");
    }
}
