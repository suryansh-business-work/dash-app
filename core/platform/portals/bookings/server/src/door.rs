//! At the door and in between: checking tickets in, who came, and the conversation on a booking.

use crate::bookings::{Booking, By, MODULE};
use crate::change;
use crate::cx::{Cx, DAY, MINUTE, Read, Rec, Tx, bad, iso, new_id, now, taken, text};
use crate::notices::{self, Letter, about};
use crate::proof;
use crate::setup::Setup;
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::values::is_email;
use serde::Deserialize;
use serde_json::{Value, json};

pub const TALK: &str = "_talk";

/// What somebody typed or scanned, without spaces and in capitals.
pub fn clean(code: &str) -> String {
    let kept = code.chars().filter(|c| c.is_ascii_alphanumeric());
    kept.collect::<String>().to_uppercase()
}

/// Counts one person as there or not there; `online`: because they opened the link to join.
async fn mark(tx: &mut Tx<'_>, b: &Booking, i: usize, came: bool, online: bool) -> ApiResult<()> {
    let was = &b.detail.guests[i];
    let by = i64::from(came) - i64::from(!was.came.is_empty());
    let joined = i64::from(online) - i64::from(was.online);
    let at = if came { iso(now()) } else { String::new() };
    let path = |key: &str| format!("detail.guests.{i}.{key}");
    let set = doc! { path("came"): at, path("online"): online };
    let of = |id: &str| doc! { "_id": id, "orgId": tx.cx.org };
    let (one, event) = (of(&b.rec.id), of(b.rec.v.s("event")));
    let change = doc! { "$set": set, "$inc": { "values.attended": by } };
    tx.set(MODULE, one, change, false).await?;
    let change = doc! { "$inc": { "values.attended": by, "detail.joined": joined } };
    // A booking of a service has no event, and then nothing matches.
    tx.set(crate::events::MODULE, event, change, false).await?;
    Ok(())
}

/// May the people of this booking go in now, at the door of `event` if it is one?
fn admits(setup: &Setup, b: &Booking, event: &str) -> ApiResult<()> {
    let v = &b.rec.v;
    let when = Setup::when(&setup.zone_of(v.s("place")), v.at("startsAt"));
    let no = |why: String| Err(taken(why));
    if !event.is_empty() && v.s("event") != event {
        return no(format!("This ticket is for {} on {when}.", v.s("what")));
    }
    match v.s("status") {
        "cancelled" => return no("This booking was cancelled.".into()),
        "pending" if b.owed() > 0 => {
            return no(format!("{} is still to be paid.", setup.money(b.owed())));
        }
        "pending" => return no("This booking is not confirmed yet.".into()),
        _ => {}
    }
    if v.at("startsAt") > now() + DAY || v.at("endsAt") + DAY < now() {
        return no(format!("This ticket is for {when}."));
    }
    Ok(())
}

/// Who went in: these people of a booking.
fn went_in(b: &Booking, go: &[usize]) -> Value {
    let i = go.first().copied().unwrap_or(0);
    let (v, guest) = (&b.rec.v, &b.detail.guests[i]);
    let people = (0..).zip(&b.detail.guests);
    let here = people.filter(|(n, g)| !g.came.is_empty() || go.contains(n));
    json!({
        "booking": b.rec.id, "number": v.s("number"), "what": v.s("what"), "ticketType": v.s("ticketType"), "guest": i, "of": b.detail.guests.len(), "came": here.count(),
        "name": if guest.name.is_empty() { v.s("name") } else { &guest.name }, "startsAt": v.s("startsAt"),
        "timeZone": v.s("timeZone"), "unpaid": crate::cx::amount((v.cents("price") - b.kept()).max(0)),
    })
}

/// Lets in whoever shows `code`. `event` is the event at this door, if it is one.
pub async fn check_in(cx: Cx<'_>, setup: &Setup, code: &str, event: &str) -> ApiResult<Value> {
    let code = clean(code);
    if code.len() != 16 {
        return Err(bad("code", "A ticket has 16 letters and digits."));
    }
    change!(cx, |tx| {
        let found = tx
            .recs(MODULE, doc! { "detail.guests.code": &code }, doc! {})
            .await?;
        let Some(rec) = found.into_iter().next() else {
            return Err(ApiError::not_found("No ticket has this code."));
        };
        let b = Booking::new(rec)?;
        admits(setup, &b, event)?;
        let i = b
            .detail
            .guests
            .iter()
            .position(|g| g.code == code)
            .unwrap_or(0);
        let guest = &b.detail.guests[i];
        // Who only opened the link to join may still come in person.
        if !guest.came.is_empty() && !guest.online {
            let mut used = taken("This ticket was used already.");
            used.extra = Some(("cameAt", json!(guest.came)));
            return Err(used);
        }
        mark(tx, &b, i, true, false).await?;
        Ok(went_in(&b, &[i]))
    })
}

/// How long before the start opening the link to join counts as being there.
const EARLY: i64 = 30 * MINUTE;

/// Person `i` of a booking opened the link to join from their private page. It counts from half an hour before the start
/// until the end; earlier they only look whether it works. Whether they are counted now.
pub async fn joined(cx: Cx<'_>, id: &str, i: usize) -> ApiResult<bool> {
    change!(cx, |tx| {
        let b = Booking::new(tx.rec(MODULE, id).await?)?;
        let v = &b.rec.v;
        let near = now() >= v.at("startsAt") - EARLY && now() <= v.at("endsAt");
        let Some(g) = b.detail.guests.get(i) else {
            return Ok(false);
        };
        if !near || v.s("status") != "confirmed" || b.link().is_empty() {
            return Ok(false);
        }
        if g.came.is_empty() {
            mark(tx, &b, i, true, true).await?;
        }
        Ok(true)
    })
}

/// Hides most of an address or number, so that it can be said aloud at the door.
fn masked(to: &str) -> String {
    match to.split_once('@') {
        Some((name, site)) => {
            let first: String = name.chars().take(1).collect();
            format!("{first}…@{site}")
        }
        None => {
            let from = to.char_indices().rev().nth(2).map_or(0, |(i, _)| i);
            format!("…{}", &to[from..])
        }
    }
}

/// Where the code of a booking can go: its email, and its phone when messages go on WhatsApp too.
fn reach(setup: &Setup, b: &Booking) -> Vec<String> {
    let (email, phone) = (b.rec.v.s("email"), b.rec.v.s("phone"));
    let phone = setup.settings.whatsapp && phone.starts_with('+');
    let mut out = Vec::new();
    if is_email(email) {
        out.push(masked(email));
    }
    if phone {
        out.push(format!("WhatsApp {}", masked(b.rec.v.s("phone"))));
    }
    out
}

/// The bookings around now whose name, email, phone or number has these words, for somebody without a ticket.
pub async fn look_up(cx: Cx<'_>, setup: &Setup, words: &str, event: &str) -> ApiResult<Vec<Value>> {
    let words = words.trim().to_lowercase();
    if words.chars().count() < 2 {
        return Err(bad("q", "Write at least 2 letters or digits."));
    }
    let mut near = doc! {
        "values.status": "confirmed", "values.startsAt": { "$lt": iso(now() + DAY) }, "values.endsAt": { "$gt": iso(now() - DAY) },
    };
    if !event.is_empty() {
        near.insert("values.event", event);
    }
    let all = cx.find(MODULE, near, doc! { "values.startsAt": 1 }).await?;
    let says = |b: &Rec| {
        let said = ["name", "email", "phone", "number"].map(|k| b.v.s(k).to_lowercase());
        said.iter().any(|t| t.contains(&words))
    };
    let found = all.into_iter().filter(says).take(10).map(|rec| {
        let b = Booking::new(rec)?;
        let v = &b.rec.v;
        let came = b.detail.guests.iter().filter(|g| !g.came.is_empty()).count();
        Ok(json!({
            "id": b.rec.id, "number": v.s("number"), "name": v.s("name"), "what": v.s("what"), "startsAt": v.s("startsAt"), "timeZone": v.s("timeZone"),
            "of": b.detail.guests.len(), "came": came, "to": reach(setup, &b),
        }))
    });
    found.collect()
}

/// Sends a code to whoever booked, which they read out at the door. Answers the ticket it is checked with, and where it
/// went.
pub async fn send_code(cx: Cx<'_>, setup: &Setup, id: &str) -> ApiResult<Value> {
    let b = Booking::of(cx, id).await?;
    admits(setup, &b, "")?;
    let to = reach(setup, &b);
    if to.is_empty() {
        return Err(taken(
            "This booking has no address for a code. Let them in on the page of the booking.",
        ));
    }
    let new = proof::fresh(cx, id).await?;
    change!(cx, |tx| {
        new.keep(tx, id, true).await?;
        let letter = Letter {
            kind: "door",
            subject: format!("{} is your code to go in", new.secret),
            name: b.rec.v.s("name").to_owned(),
            lines: vec![
                format!(
                    "Tell our team at the door this code: {}. It works for 10 minutes.",
                    new.secret
                ),
                "If you are not at the door now, tell nobody.".into(),
            ],
            rows: vec![("What", b.rec.v.s("what").to_owned())],
            booking: id.to_owned(),
            secret: true,
            ..Letter::default()
        };
        letter
            .send(tx, setup, b.rec.v.s("email"), b.rec.v.s("phone"))
            .await
    })?;
    Ok(json!({ "ticket": new.ticket, "to": to }))
}

/// The code somebody reads out at the door.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Told {
    pub ticket: String,
    pub code: String,
    /// How many people of the booking go in.
    pub people: usize,
    /// The event at this door, if it is one.
    pub event: String,
}

/// Lets in who told the code, and as many people of their booking as they are.
pub async fn code_in(cx: Cx<'_>, setup: &Setup, t: &Told) -> ApiResult<Value> {
    let id = proof::spend(cx, &t.ticket, &t.code).await?;
    let id = id.as_str();
    change!(cx, |tx| {
        let b = Booking::new(tx.rec(MODULE, id).await?)?;
        admits(setup, &b, &t.event)?;
        let away = (0..)
            .zip(&b.detail.guests)
            .filter(|(_, g)| g.came.is_empty());
        let go: Vec<usize> = away.map(|(i, _)| i).take(t.people.max(1)).collect();
        if go.is_empty() {
            return Err(taken("Everybody of this booking is here already."));
        }
        for i in &go {
            mark(tx, &b, *i, true, false).await?;
        }
        Ok(went_in(&b, &go))
    })
}

/// Ticks one person of a booking as there or not there.
pub async fn attend(cx: Cx<'_>, id: &str, guest: usize, came: bool) -> ApiResult<Booking> {
    change!(cx, |tx| {
        let b = Booking::new(tx.rec(MODULE, id).await?)?;
        let Some(g) = b.detail.guests.get(guest) else {
            return Err(ApiError::not_found("No such person in this booking."));
        };
        if matches!(b.rec.v.s("status"), "cancelled" | "pending") {
            return Err(taken("This booking is not confirmed."));
        }
        if g.came.is_empty() == came {
            mark(tx, &b, guest, came, false).await?;
        }
        Booking::new(tx.rec(MODULE, id).await?)
    })
}

/// The conversation on a booking, oldest first.
pub async fn talk(cx: Cx<'_>, booking: &str) -> ApiResult<Vec<Value>> {
    let coll = cx.coll(TALK);
    let rows: Vec<Document> = coll
        .find(doc! { "orgId": cx.org, "booking": booking })
        .sort(doc! { "at": 1 })
        .limit(500)
        .await?
        .try_collect()
        .await?;
    let line = |r: &Document| {
        let t = |k: &str| r.get_str(k).unwrap_or_default().to_owned();
        let at = r.get_datetime("at").map_or(0, |d| d.timestamp_millis());
        json!({ "from": t("from"), "name": t("name"), "text": t("text"), "at": iso(at) })
    };
    Ok(rows.iter().map(line).collect())
}

/// Says something on a booking; the other side gets a message.
pub async fn say(
    cx: Cx<'_>,
    setup: &Setup,
    id: &str,
    by: By,
    name: &str,
    said: &str,
) -> ApiResult<()> {
    let said = text("text", said, 2000)?;
    if said.is_empty() {
        return Err(bad("text", "Write a message."));
    }
    let so_far = cx
        .coll(TALK)
        .count_documents(doc! { "orgId": cx.org, "booking": id })
        .await?;
    if so_far >= 500 {
        return Err(taken(
            "This conversation is full. Please call or write an email.",
        ));
    }
    change!(cx, |tx| {
        let mut b = Booking::new(tx.rec(MODULE, id).await?)?;
        let visitor = by == By::Visitor;
        let row = doc! {
            "_id": new_id(), "orgId": cx.org, "booking": id, "from": if visitor { "visitor" } else { "team" }, "name": name,
            "text": &said, "at": DateTime::now(),
        };
        tx.add(TALK, row).await?;
        if visitor {
            return notices::team(
                tx,
                setup,
                &b,
                "Message",
                vec![format!("{name} writes: {said}")],
            )
            .await;
        }
        let letter = about(tx, setup, &mut b, "message", vec![said.clone()]);
        let keys = doc! { "$set": { "detail.keys": &b.detail.keys } };
        tx.set(MODULE, doc! { "_id": id, "orgId": cx.org }, keys, false)
            .await?;
        letter
            .send(tx, setup, b.rec.v.s("email"), b.rec.v.s("phone"))
            .await
    })
}
