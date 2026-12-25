//! The Bookings portal (bookings.dashapp.cloud): classes, events and appointments of an organization. The definition
//! (`../portal.json`) holds the records. Services, people, rooms, places and rules are edited through the engine's API
//! with the checks of [`guard`]; bookings, events, waiting lists and payments change only through this crate, in
//! transactions, so that nothing is ever given away twice.

mod asks;
mod bookings;
mod chat;
mod clock;
mod cx;
mod days;
mod door;
mod events;
mod group;
mod guard;
mod hours;
mod invites;
mod lengths;
mod me;
mod meetings;
mod notices;
mod nudge;
mod online;
mod outcome;
mod partner;
mod price;
mod proof;
mod public;
mod questions;
mod ratings;
mod salon;
mod screens;
mod series;
mod setup;
mod slots;
mod staff;
mod stock;
#[cfg(test)]
mod tests;
mod ticket;
mod tools;
mod types;
mod upi;
mod visits;
mod zone;

use mongodb::IndexModel;
use mongodb::bson::{Bson, Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::checkout;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension};
use portal_engine::http::AppState;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

#[derive(Default)]
pub struct Bookings {
    /// Where the API keys of other systems are checked.
    keys: partner::Keys,
}

async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let add = async |coll: &str, keys: Document, options: IndexOptions| {
        let index = IndexModel::builder().keys(keys).options(options).build();
        records
            .db
            .collection::<Document>(coll)
            .create_index(index)
            .await
            .map(|_| ())
    };
    let plain = IndexOptions::default;
    let only_one = |key: &str| {
        let there = doc! { "deletedAt": Bson::Null, key: { "$type": "string" } };
        IndexOptions::builder()
            .unique(true)
            .partial_filter_expression(there)
            .build()
    };
    let gone = |seconds: u64| {
        IndexOptions::builder()
            .expire_after(Duration::from_secs(seconds))
            .build()
    };
    add(
        bookings::MODULE,
        doc! { "orgId": 1, "values.number": 1 },
        only_one("values.number"),
    )
    .await?;
    for key in [
        "detail.guests.code",
        "detail.keys",
        "values.startsAt",
        "values.email",
        "values.phone",
        "values.event",
        "values.refundDue",
        "detail.ask.id",
        "detail.online.id",
        "detail.backs.requests",
        "detail.backs.status",
        "detail.idem",
        "detail.invites.keys",
        "detail.claims.reference",
        "values.upiReference",
    ] {
        add(bookings::MODULE, doc! { "orgId": 1, key: 1 }, plain()).await?;
    }
    add(
        events::MODULE,
        doc! { "orgId": 1, "values.startsAt": 1 },
        plain(),
    )
    .await?;
    add(
        "payments",
        doc! { "orgId": 1, "values.booking": 1 },
        plain(),
    )
    .await?;
    add("waitlist", doc! { "orgId": 1, "values.event": 1 }, plain()).await?;
    add(
        ratings::MODULE,
        doc! { "orgId": 1, "values.booking": 1 },
        plain(),
    )
    .await?;
    add(visits::COLL, doc! { "orgId": 1, "day": 1 }, plain()).await?;
    // A little more than a year, to compare a month with the same one before.
    add(visits::COLL, doc! { "at": 1 }, gone(400 * 86_400)).await?;
    add(
        outcome::MODULE,
        doc! { "orgId": 1, "values.booking": 1 },
        plain(),
    )
    .await?;
    add(
        slots::BUSY,
        doc! { "orgId": 1, "thing": 1, "until": 1 },
        plain(),
    )
    .await?;
    add(slots::BUSY, doc! { "orgId": 1, "by": 1 }, plain()).await?;
    add(
        door::TALK,
        doc! { "orgId": 1, "booking": 1, "at": 1 },
        plain(),
    )
    .await?;
    add(days::COLL, doc! { "orgId": 1, "until": 1 }, plain()).await?;
    add(days::COLL, doc! { "until": 1 }, gone(400 * 86_400)).await?;
    add(
        group::COLL,
        doc! { "orgId": 1, "event": 1, "at": -1 },
        plain(),
    )
    .await?;
    add(group::COLL, doc! { "at": 1 }, gone(400 * 86_400)).await?;
    meetings::indexes(&records.db).await?;
    add(proof::COLL, doc! { "orgId": 1, "proof": 1 }, plain()).await?;
    add(proof::COLL, doc! { "orgId": 1, "email": 1 }, plain()).await?;
    // Kept a little longer than they work, to count how many an address got.
    add(proof::COLL, doc! { "until": 1 }, gone(3600)).await
}

impl Extension for Bookings {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            {
                let made = indexes(records).await.and(checkout::indexes(records).await);
                made.map_err(|e| e.to_string())
            }
        })
    }

    fn bindings(&self) -> Vec<String> {
        vec![
            clock::PAID.to_owned(),
            online::PAGES.to_owned(),
            online::REFUNDS.to_owned(),
            asks::ANSWERED.to_owned(),
            chat::ASKED.to_owned(),
            salon::VISITS[0].to_owned(),
            salon::VISITS[1].to_owned(),
            meetings::HEARD[0].to_owned(),
            meetings::HEARD[1].to_owned(),
            meetings::HEARD[2].to_owned(),
            meetings::HEARD[3].to_owned(),
            meetings::HEARD[4].to_owned(),
        ]
    }

    /// The people who book sign in to the phone app at the Customers portal.
    fn customers(&self) -> bool {
        true
    }

    /// Photos for events are looked for through Integrations.
    fn lookups(&self) -> bool {
        true
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(guard::check(records, draft))
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(clock::heard(records, ev))
    }

    fn routes(self: Arc<Self>) -> axum::Router<AppState> {
        staff::router()
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<AppState> {
        public::router().merge(partner::router(self.keys.clone()))
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        tools::tools()
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![Schedule::every(
            "bookings.clock",
            Duration::from_secs(300),
            clock::round,
        )]
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Bookings::default())))
}
