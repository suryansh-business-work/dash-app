//! The numbers of a partner's bookings: what is coming, done and called off. The Bookings portal has the calendar; this
//! portal keeps small copies of what its events say, and never who booked: no name, address, phone or note.
//!
//! A booking belongs to a partner when the person or room it is with, or the leader of its event, has the email of one
//! of the partner's people. Copies go away [`KEPT`] days after the booking.

use super::area::Partner;
use super::money::months;
use super::{DAY, coll};
use crate::fmt::today;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use portal_engine::values::stamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const BOOKINGS: &str = "_partner_bookings";
/// The email of a person or room, and the leader of an event.
pub const HOLDERS: &str = "_partner_booking_holders";
pub const MODULES: [&str; 3] = ["bookings", "resources", "events"];
const KEPT: i64 = 400;
const NEXT: i64 = 5;

fn word<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default().trim()
}

/// What to keep of an event of the Bookings portal: the collection, the id and the row.
pub(super) fn row(ev: &Envelope, module: &str) -> Option<(&'static str, String, Document)> {
    let (id, v) = (ev.data["id"].as_str()?, &ev.data["values"]);
    let org = &ev.org_id;
    let key = format!("{org}:{module}:{id}");
    let gone = ev.kind.ends_with(".deleted");
    if module != "bookings" {
        // Somebody who left keeps the bookings they had.
        if gone {
            return None;
        }
        let row = doc! {
            "orgId": org, "kind": module, "of": id, "email": word(v, "email").to_lowercase(), "leader": word(v, "leader"),
        };
        return Some((HOLDERS, key, row));
    }
    let starts = DateTime::parse_rfc3339_str(word(v, "startsAt")).ok()?;
    let row = doc! {
        "orgId": org, "resource": word(v, "resource"), "event": word(v, "event"), "what": word(v, "what"),
        "startsAt": starts, "status": if gone { "deleted" } else { word(v, "status") },
        "guests": v["guests"].as_i64().unwrap_or(1).max(1),
        "until": DateTime::from_millis(starts.timestamp_millis() + KEPT * DAY),
    };
    Some((BOOKINGS, key, row))
}

/// The ids of what matches, as the bookings name them.
async fn held(records: &Records, mut of: Document, org: &str, kind: &str) -> ApiResult<Vec<Bson>> {
    of.insert("orgId", org);
    of.insert("kind", kind);
    Ok(coll(records, HOLDERS).distinct("of", of).await?)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Count {
    month: String,
    status: String,
    past: bool,
    bookings: i64,
    guests: i64,
}

impl Count {
    fn state(&self) -> &'static str {
        match (self.status.as_str(), self.past) {
            ("completed", _) | ("confirmed", true) => "done",
            ("pending" | "confirmed", false) => "coming",
            ("cancelled", _) => "cancelled",
            ("no-show", _) => "missed",
            _ => "",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Next {
    what: String,
    #[serde(skip_serializing)]
    starts_at: DateTime,
    guests: i64,
    status: String,
}

/// The partner's bookings over the last twelve months and those to come. None: nobody of the partner takes bookings.
pub async fn figures(records: &Records, me: &Partner) -> ApiResult<Option<Value>> {
    let people = doc! { "email": { "$in": &me.emails } };
    let people = held(records, people, &me.org, "resources").await?;
    if people.is_empty() {
        return Ok(None);
    }
    let led = doc! { "leader": { "$in": &people } };
    let led = held(records, led, &me.org, "events").await?;
    let mine = doc! {
        "orgId": &me.org, "$or": [{ "resource": { "$in": people } }, { "event": { "$in": led } }],
    };
    let months = months(today());
    let first = months.first().map_or("", String::as_str);
    let since = DateTime::parse_rfc3339_str(format!("{first}T00:00:00Z"));
    let now = DateTime::now();
    let mut lately = mine.clone();
    lately.insert("startsAt", doc! { "$gte": since.unwrap_or(now) });
    let group = doc! {
        "month": { "$dateToString": { "date": "$startsAt", "format": "%Y-%m" } }, "status": "$status",
        "past": { "$lt": ["$startsAt", now] },
    };
    let kept = coll(records, BOOKINGS);
    let found = kept.aggregate([
        doc! { "$match": lately },
        doc! { "$group": { "_id": group, "bookings": { "$sum": 1_i64 }, "guests": { "$sum": "$guests" } } },
        doc! { "$replaceWith": { "$mergeObjects": ["$_id", { "bookings": "$bookings", "guests": "$guests" }] } },
    ]);
    let all: Vec<Count> = found.with_type::<Count>().await?.try_collect().await?;
    let total = |state: &str| {
        let of = all.iter().filter(|c| c.state() == state);
        of.map(|c| c.bookings).sum::<i64>()
    };
    let trend = |state: &str| -> Vec<i64> {
        let of = |m: &String| {
            let there = |c: &&Count| c.state() == state && m.get(..7) == Some(&c.month);
            all.iter().filter(there).map(|c| c.bookings).sum()
        };
        months.iter().map(of).collect()
    };
    let guests = all.iter().filter(|c| c.state() == "done");
    let mut soon = mine;
    soon.insert("startsAt", doc! { "$gte": now });
    soon.insert("status", doc! { "$in": ["pending", "confirmed"] });
    let next: Vec<Next> = records
        .db
        .collection(BOOKINGS)
        .find(soon)
        .sort(doc! { "startsAt": 1 })
        .limit(NEXT)
        .await?
        .try_collect()
        .await?;
    let next = next.iter().map(|n| {
        let mut one = json!(n);
        one["at"] = json!(stamp(n.starts_at));
        one
    });
    Ok(Some(json!({
        "coming": total("coming"), "done": total("done"), "cancelled": total("cancelled"), "missed": total("missed"),
        "guests": guests.map(|c| c.guests).sum::<i64>(), "next": next.collect::<Vec<_>>(),
        "trend": { "months": months, "done": trend("done"), "cancelled": trend("cancelled") },
    })))
}
