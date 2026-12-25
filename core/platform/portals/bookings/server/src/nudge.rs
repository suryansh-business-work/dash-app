//! One friendly message to somebody who booked, still has to pay and stopped. The organization says after how many
//! minutes (`nudgeMinutes`, 0 is off); it comes while the place is still held, and once for each person and event or
//! service, however often they start again.

use crate::bookings::{Booking, MODULE};
use crate::change;
use crate::cx::{Cx, MINUTE, Read, iso, ms_of, now};
use crate::notices::{about, note};
use crate::online;
use crate::setup::Setup;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;

/// The bookings somebody may still pay.
pub fn open() -> Document {
    doc! { "values.status": "pending", "values.holdUntil": { "$type": "string", "$gt": iso(now()) }, "detail.nudged": { "$in": ["", null] } }
}

/// Is it time to ask about this booking?
fn due(setup: &Setup, b: &Booking) -> bool {
    let after = setup.settings.nudge_minutes;
    let since = ms_of(&b.detail.held).unwrap_or_else(|| b.rec.made_at());
    after > 0 && b.detail.nudged.is_empty() && online::payable(b) && since + after * MINUTE <= now()
}

/// Asks once whether they still want to pay.
pub async fn tick(cx: Cx<'_>, setup: &Setup, id: &str) -> ApiResult<()> {
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        if !due(setup, &b) {
            return Ok(());
        }
        let v = &b.rec.v;
        let kind = v.s("kind").to_owned();
        let same = doc! {
            "values.email": v.s("email"), format!("values.{kind}"): v.s(&kind), "detail.nudged": { "$gt": "" },
        };
        let before = !tx.recs(MODULE, same, doc! {}).await?.is_empty();
        b.detail.nudged = iso(now());
        if before {
            return b.save(tx).await;
        }
        note(&mut b.detail, "By itself", "Reminded to pay");
        let hello = "You have not paid yet, and your place is still kept for you.".to_owned();
        let letter = about(tx, setup, &mut b, "nudge", vec![hello]);
        b.save(tx).await?;
        letter
            .send(tx, setup, b.rec.v.s("email"), b.rec.v.s("phone"))
            .await
    })
}
