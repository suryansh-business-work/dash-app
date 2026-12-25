//! At the door and in between: checking tickets in, who came, and the conversation on a booking.

use crate::bookings::{Booking, By, MODULE, figure};
use crate::change;
use crate::cx::{Cx, DAY, Read, Tx, bad, iso, new_id, now, taken, text};
use crate::notices::{self, about};
use crate::setup::Setup;
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use serde_json::{Value, json};

pub const TALK: &str = "_talk";

/// What somebody typed or scanned, without spaces and in capitals.
pub fn clean(code: &str) -> String {
    let kept = code.chars().filter(|c| c.is_ascii_alphanumeric());
    kept.collect::<String>().to_uppercase()
}

async fn mark(tx: &mut Tx<'_>, b: &Booking, i: usize, came: bool) -> ApiResult<()> {
    let at = if came { iso(now()) } else { String::new() };
    let filter = doc! { "_id": &b.rec.id, "orgId": tx.cx.org };
    let path = format!("detail.guests.{i}.came");
    tx.set(MODULE, filter, doc! { "$set": { path: at } }, false)
        .await?;
    let by = if came { 1 } else { -1 };
    figure(tx, MODULE, &b.rec.id, "attended", by).await?;
    match b.rec.v.s("event") {
        "" => Ok(()),
        event => figure(tx, crate::events::MODULE, event, "attended", by).await,
    }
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
        let v = &b.rec.v;
        let zone = setup.zone_of(v.s("place"));
        let when = Setup::when(&zone, v.at("startsAt"));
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
        let i = b
            .detail
            .guests
            .iter()
            .position(|g| g.code == code)
            .unwrap_or(0);
        let guest = &b.detail.guests[i];
        if !guest.came.is_empty() {
            let mut used = taken("This ticket was used already.");
            used.extra = Some(("cameAt", json!(guest.came)));
            return Err(used);
        }
        mark(tx, &b, i, true).await?;
        let came = b
            .detail
            .guests
            .iter()
            .filter(|g| !g.came.is_empty())
            .count()
            + 1;
        Ok(json!({
            "booking": b.rec.id, "number": v.s("number"), "what": v.s("what"), "ticketType": v.s("ticketType"), "guest": i, "of": b.detail.guests.len(), "came": came,
            "name": if guest.name.is_empty() { v.s("name") } else { &guest.name }, "startsAt": v.s("startsAt"),
            "timeZone": v.s("timeZone"), "unpaid": crate::cx::amount((v.cents("price") - b.kept()).max(0)),
        }))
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
            mark(tx, &b, guest, came).await?;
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
