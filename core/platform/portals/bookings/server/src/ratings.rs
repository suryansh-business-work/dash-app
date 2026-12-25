//! What people thought of a visit or an event: 1 to 5 stars and a few words, one for each booking. The clock asks for it
//! some hours after the end (`ratingHours`, 0 is off); the team sees each one and the average.

use crate::bookings::Booking;
use crate::change;
use crate::cx::{Cx, DAY, HOUR, Read, Rec, bad, iso, now, taken, text, values};
use crate::notices::about;
use crate::setup::Setup;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use serde_json::{Value, json};

pub const MODULE: &str = "ratings";
/// Nobody is asked about something longer ago than this.
const FRESH: i64 = 3 * DAY;

/// The rating of a booking, if there is one.
pub async fn of(cx: Cx<'_>, booking: &str) -> ApiResult<Option<Rec>> {
    let mine = doc! { "values.booking": booking };
    Ok(cx.find(MODULE, mine, doc! {}).await?.into_iter().next())
}

pub fn json(r: Option<&Rec>) -> Value {
    r.map_or(
        Value::Null,
        |r| json!({ "stars": r.v.n("stars"), "comment": r.v.s("comment"), "at": r.view().updated_at }),
    )
}

/// Can this visit be rated?
pub fn open(b: &Booking) -> bool {
    b.rec.v.s("status") == "completed"
}

/// Keeps what they thought. A second one takes the place of the first.
pub async fn rate(cx: Cx<'_>, b: &Booking, stars: i64, comment: &str) -> ApiResult<()> {
    if !open(b) {
        return Err(taken("You can rate it after your visit."));
    }
    if !(1..=5).contains(&stars) {
        return Err(bad("stars", "Give 1 to 5 stars."));
    }
    let comment = text("comment", comment, 2000)?;
    let of = |key: &str| b.rec.v.get(key).cloned().unwrap_or_default();
    let v = values(json!({
        "booking": b.rec.id, "what": of("what"), "service": of("service"), "event": of("event"), "resource": of("resource"),
        "name": of("name"), "stars": stars, "comment": Some(comment).filter(|c| !c.is_empty()),
    }));
    change!(cx, |tx| {
        tx.lock(&[format!("rating:{}", b.rec.id)]).await?;
        let mine = doc! { "values.booking": &b.rec.id };
        let old = tx.recs(MODULE, mine, doc! {}).await?.into_iter().next();
        if let Some(mut old) = old {
            old.v.extend(v.clone());
            return tx.save::<Value>(MODULE, &old, None).await.map(|_| ());
        }
        tx.new_rec(MODULE, &v, &json!({})).await.map(|_| ())
    })
}

/// The average with one digit and how many there are, of the ratings that match.
pub async fn average(cx: Cx<'_>, of: Document) -> ApiResult<Value> {
    let all = cx.find(MODULE, of, doc! {}).await?;
    Ok(mean(&all.iter().collect::<Vec<_>>()))
}

/// The same of ratings that were read already.
#[allow(clippy::cast_precision_loss)]
pub fn mean(all: &[&Rec]) -> Value {
    let sum: i64 = all.iter().map(|r| r.v.n("stars")).sum();
    let mean = sum as f64 / all.len().max(1) as f64;
    json!({ "average": (mean * 10.0).round() / 10.0, "count": all.len() })
}

/// The visits the clock may ask about.
pub fn due(hours: i64) -> Document {
    let over =
        doc! { "$lte": iso(now() - hours * HOUR), "$gte": iso(now() - hours * HOUR - FRESH) };
    doc! { "values.status": "completed", "values.endsAt": over, "detail.asked": { "$in": ["", null] } }
}

/// Asks once how it was. Who has said it already is not asked.
pub async fn ask(cx: Cx<'_>, setup: &Setup, id: &str) -> ApiResult<()> {
    let said = of(cx, id).await?.is_some();
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        if !open(&b) || !b.detail.asked.is_empty() {
            return Ok(());
        }
        b.detail.asked = iso(now());
        let line = "How was it? Give it 1 to 5 stars; it takes a moment.".to_owned();
        let letter = (!said).then(|| about(tx, setup, &mut b, "rating", vec![line]));
        b.save(tx).await?;
        match letter {
            Some(l) => {
                l.send(tx, setup, b.rec.v.s("email"), b.rec.v.s("phone"))
                    .await
            }
            None => Ok(()),
        }
    })
}
