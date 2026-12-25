//! What happens by itself, every five minutes: holds that ran out, reminders to pay and to come,
//! questions how it was, offers to the waiting list, events with too
//! few people, refunds the gateway did not make, visits that are over, and repeating events that need new dates.

use crate::asks;
use crate::bookings;
use crate::cx::{CLOCK, Cx, DAY, HOUR, Read, Rec, iso, now};
use crate::events;
use crate::nudge;
use crate::online;
use crate::ratings;
use crate::series;
use crate::setup::Setup;
use mongodb::bson::{Bson, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Records};
use portal_engine::schedule::orgs;

/// The payment news Integrations has for every portal.
pub const PAID: &str = "integrations.payments.updated";

/// One thing that went wrong must not stop the others; the next round tries it again.
fn done(what: &str, id: &str, out: ApiResult<()>) {
    if let Err(e) = out {
        tracing::warn!(error = %e.message, what, id, "this will be tried again");
    }
}

async fn of_org(cx: Cx<'_>) -> ApiResult<()> {
    let setup = Setup::load(cx).await?;
    let soon = setup.settings.reminders.iter().max().copied().unwrap_or(0);
    let near = iso(now() + soon.max(1) * HOUR);
    let due = doc! { "$or": [
        { "values.status": "confirmed", "values.startsAt": { "$lte": &near } },
        { "values.status": "pending", "values.startsAt": { "$lte": iso(now()) } },
        { "values.status": "pending", "values.holdUntil": { "$type": "string", "$lte": iso(now()) } },
    ] };
    for b in cx
        .find(bookings::MODULE, due, doc! { "values.startsAt": 1 })
        .await?
    {
        let id = b.id.clone();
        done("booking", &id, bookings::tick(cx, &setup, b).await);
    }
    for b in cx.find(bookings::MODULE, online::open(), doc! {}).await? {
        done("refund", &b.id, online::tick(cx, &setup, &b.id).await);
    }
    if setup.settings.nudge_minutes > 0 {
        for b in cx.find(bookings::MODULE, nudge::open(), doc! {}).await? {
            done("nudge", &b.id, nudge::tick(cx, &setup, &b.id).await);
        }
    }
    let hours = setup.settings.rating_hours;
    if hours > 0 {
        let over = ratings::due(hours);
        for b in cx.find(bookings::MODULE, over, doc! {}).await? {
            done("rating", &b.id, ratings::ask(cx, &setup, &b.id).await);
        }
    }
    let open = doc! { "values.status": "published", "$or": [
        { "values.startsAt": { "$lte": iso(now() + DAY) } },
        { "values.closesAt": { "$lte": iso(now()) } },
        { "values.waiting": { "$gt": 0 } },
    ] };
    for e in cx
        .find(events::MODULE, open, doc! { "values.startsAt": 1 })
        .await?
    {
        done("event", &e.id, events::tick(cx, &setup, &e).await);
    }
    // Once a day is enough to look ahead.
    let ahead =
        portal_engine::calendar::add_days(&setup.zone.day(now()), setup.settings.series_days);
    let behind = doc! { "values.active": true, "$or": [{ "values.next": Bson::Null }, { "values.next": { "$lt": &ahead } }] };
    for s in cx.find(series::MODULE, behind, doc! {}).await? {
        if goes_on(&s, &ahead) {
            done("series", &s.id, series::extend(cx, &setup, &s).await);
        }
    }
    Ok(())
}

/// A series that starts far ahead has its first events already.
fn goes_on(s: &Rec, ahead: &str) -> bool {
    s.v.s("next") < ahead && (s.v.s("next").is_empty() || s.v.s("from") <= ahead)
}

pub async fn round(records: Records) -> Result<(), String> {
    let who = Actor::person(CLOCK);
    for org in orgs(&records).await? {
        let cx = Cx {
            r: &records,
            org: &org,
            who: &who,
        };
        done("organization", &org, of_org(cx).await);
    }
    Ok(())
}

/// News from other portals that needs more than a record: money that arrived for a booking, an answer to a request.
pub async fn heard(records: &Records, ev: &Envelope) -> Result<(), String> {
    let who = Actor {
        email: CLOCK.into(),
        hops: ev.hops + 1,
    };
    let cx = Cx {
        r: records,
        org: &ev.org_id,
        who: &who,
    };
    let done = match ev.kind.as_str() {
        PAID | online::PAGES | online::REFUNDS => online::heard(cx, ev).await,
        asks::ANSWERED => asks::answered(cx, ev).await,
        k if crate::salon::VISITS.contains(&k) => crate::salon::heard(records, ev).await,
        crate::chat::ASKED => crate::chat::asked(records, ev).await,
        k if crate::meetings::HEARD.contains(&k) => crate::meetings::heard(cx, ev).await,
        _ => Ok(()),
    };
    done.map_err(|e| e.message)
}
