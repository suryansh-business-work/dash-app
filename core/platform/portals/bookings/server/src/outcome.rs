//! What came out of a visit. After a meeting somebody says yes or no to the person who came (a new partner, a patient, a
//! member), and the record of it tells the other portals: `bookings.outcomes.created`, or `.updated` after a second look.

use crate::bookings::Booking;
use crate::change;
use crate::cx::{Cx, Read, Rec, bad, iso, now, taken, text, values};
use crate::notices::note;
use crate::setup::Setup;
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use serde_json::{Value, json};

pub const MODULE: &str = "outcomes";

/// The result of a booking, if there is one.
pub async fn of(cx: Cx<'_>, booking: &str) -> ApiResult<Option<Rec>> {
    let found = cx
        .find(MODULE, doc! { "values.booking": booking }, doc! {})
        .await?;
    Ok(found.into_iter().next())
}

pub fn json(rec: Option<&Rec>) -> Value {
    rec.map_or(Value::Null, |r| {
        let v = &r.v;
        json!({ "result": v.s("result"), "note": v.s("note"), "by": v.s("decidedBy"), "at": v.s("decidedAt") })
    })
}

/// Owners and admins decide, and whoever the booking was with.
pub async fn decide(
    cx: Cx<'_>,
    setup: &Setup,
    boss: bool,
    id: &str,
    result: &str,
    why: &str,
) -> ApiResult<Booking> {
    let why = text("note", why, 2000)?;
    let Some((_, label)) =
        cx.r.choices(cx.org, MODULE, "result")
            .into_iter()
            .find(|(v, _)| v == result)
    else {
        return Err(bad("reason", "Choose one of the options."));
    };
    if result == "denied" && why.is_empty() {
        return Err(bad("note", "Say why."));
    }
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        let mine = b.detail.crew.iter().any(|r| {
            setup
                .resources
                .get(r)
                .is_some_and(|r| r.v.s("email").eq_ignore_ascii_case(&cx.who.email))
        });
        if !boss && !mine {
            return Err(ApiError::forbidden(
                "Only owners, admins and the person it was with can decide.",
            ));
        }
        if b.rec.v.at("startsAt") > now() {
            return Err(taken("It has not started yet."));
        }
        if !matches!(b.rec.v.s("status"), "confirmed" | "completed") {
            return Err(taken(
                "Nobody came to this one, so there is nothing to decide.",
            ));
        }
        b.set("status", "completed");
        note(&mut b.detail, &cx.who.email, format!("Result: {label}"));
        b.save(tx).await?;
        let v = &b.rec.v;
        let row = values(json!({
            "bookingNumber": v.s("number"), "booking": id, "what": v.s("what"), "name": v.s("name"), "email": v.s("email"), "phone": v.s("phone"),
            "metAt": v.s("startsAt"), "result": result, "note": why, "decidedBy": cx.who.email, "decidedAt": iso(now()),
        }));
        // One result for each booking, also when two people press at once.
        tx.lock(&[format!("outcome:{id}")]).await?;
        let there = tx
            .recs(MODULE, doc! { "values.booking": id }, doc! {})
            .await?;
        match there.into_iter().next() {
            Some(mut rec) => {
                rec.v.extend(row);
                tx.save::<()>(MODULE, &rec, None).await?;
            }
            None => {
                tx.new_rec(MODULE, &row, &json!({})).await?;
            }
        }
        Ok(b)
    })
}
