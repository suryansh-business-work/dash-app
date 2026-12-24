//! Messages to guests. The portal only writes them; Communications sends them (`dine.notices.*`).

use crate::kit::{Get, local_text, ms, must, notice, reach, vals};
use crate::settings;
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde_json::{Value, json};

async fn tell(
    records: &Records,
    org: &str,
    to: Value,
    kind: &str,
    text: (&str, &str),
    about: Value,
) -> ApiResult<()> {
    let Some((channel, address)) = reach(&vals(to)) else {
        return Ok(());
    };
    if settings::load(records, org).await?.notify_guests {
        notice(records, org, (channel, &address), kind, text, about).await?;
    }
    Ok(())
}

/// Tells the guest how their order stands.
pub async fn order(records: &Records, org: &str, o: &RecordView, kind: &str) -> ApiResult<()> {
    let place = must(records, org, "branches", o.s("branch")).await?;
    let (number, name) = (o.s("number"), place.s("name"));
    let (subject, body) = match kind {
        "accepted" => (
            "Order accepted",
            format!(
                "{name} is making your order {number}: {}.",
                o.s("items").replace('\n', ", ")
            ),
        ),
        "declined" => (
            "Order cancelled",
            format!(
                "{name} had to cancel your order {number}: {}.",
                o.s("cancelReason")
            ),
        ),
        "ready" if o.s("kind") == "takeaway" => (
            "Order ready",
            format!("Your order {number} is ready. Pick it up at {name}."),
        ),
        // At the table and on the way they see it themselves.
        "ready" => return Ok(()),
        "out" => (
            "On its way",
            match o.s("trackUrl") {
                "" => format!("Your order {number} from {name} is on its way."),
                url => format!("Your order {number} from {name} is on its way. Follow it: {url}"),
            },
        ),
        _ => (
            "Thank you",
            format!(
                "Thank you for eating with {name}. Order {number}, total {:.2}.",
                o.f("total")
            ),
        ),
    };
    let to = json!({ "phone": o.s("guestPhone"), "email": o.s("guestEmail") });
    tell(
        records,
        org,
        to,
        kind,
        (subject, &body),
        json!({ "order": o.id }),
    )
    .await
}

pub async fn reservation(
    records: &Records,
    org: &str,
    r: &RecordView,
    kind: &str,
) -> ApiResult<()> {
    let place = must(records, org, "branches", r.s("branch")).await?;
    let at = local_text(records, org, ms(r.s("startsAt")).unwrap_or(0)).await;
    let (name, guests) = (place.s("name"), r.f("guests"));
    let (kind, subject, body) = match kind {
        "cancelled" => (
            "reservation",
            "Reservation cancelled",
            format!("Your table at {name} on {at} is cancelled."),
        ),
        "reminder" => (
            "reminder",
            "See you soon",
            format!("We expect you at {name} on {at}, a table for {guests}."),
        ),
        _ => (
            "reservation",
            "Your table is booked",
            format!("Your table for {guests} at {name} is booked for {at}."),
        ),
    };
    let to = json!({ "phone": r.s("phone"), "email": r.s("email") });
    tell(
        records,
        org,
        to,
        kind,
        (subject, &body),
        json!({ "reservation": r.id }),
    )
    .await
}
