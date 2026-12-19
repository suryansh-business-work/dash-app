//! How long people were at lunch, on a break, in a meeting or away, as they said it themselves (`people::STATES`). Kept
//! only where the organization turned it on, and only with the person's consent to a text that says so. Such a time is
//! never work and never counts for the target: a meeting that counts is claimed (`claims`). It has an end: a state
//! nobody ended on its own day says nothing about how long it took, and is dropped.

use crate::consent::{self, Consents};
use crate::people::Grant;
use crate::store::{BREAKS, coll, insert_once, int, key, now, text};
use crate::{settings, zone};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde::Serialize;
use std::collections::HashMap;
use std::ops::AddAssign;

/// Milliseconds in each state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Breaks {
    pub lunch: i64,
    #[serde(rename = "break")]
    pub pause: i64,
    pub meeting: i64,
    pub away: i64,
}

impl AddAssign for Breaks {
    fn add_assign(&mut self, other: Self) {
        self.lunch += other.lunch;
        self.pause += other.pause;
        self.meeting += other.meeting;
        self.away += other.away;
    }
}

impl Breaks {
    /// The states as a file writes them.
    pub const fn named(self) -> [(&'static str, i64); 4] {
        [
            ("Lunch", self.lunch),
            ("Break", self.pause),
            ("In a meeting", self.meeting),
            ("Away", self.away),
        ]
    }

    const fn add(&mut self, state: &str, ms: i64) {
        match state.as_bytes() {
            b"lunch" => self.lunch += ms,
            b"break" => self.pause += ms,
            b"meeting" => self.meeting += ms,
            _ => self.away += ms,
        }
    }
}

/// Ends what runs of those that match. What began on another day had no end anybody knows of.
pub async fn end(records: &Records, matching: Document) -> ApiResult<()> {
    let (rows, at) = (coll(&records.db, BREAKS), now());
    let mut open = matching;
    open.insert("until", Bson::Null);
    let mut today = open.clone();
    today.insert("dayEnds", doc! { "$gte": at });
    rows.update_many(today, doc! { "$set": { "until": at } })
        .await?;
    rows.delete_many(open).await?;
    Ok(())
}

/// The person is in another state now.
pub async fn change(records: &Records, org: &str, g: &Grant, state: &str) -> ApiResult<()> {
    let mine = doc! { "org": org, "email": &g.email };
    let mut same = mine.clone();
    same.extend(doc! { "until": Bson::Null, "state": state, "dayEnds": { "$gte": now() } });
    if coll(&records.db, BREAKS).find_one(same).await?.is_some() {
        return Ok(()); // another note
    }
    end(records, mine).await?;
    if state == "working" || !g.active || !settings::read(records, org).await?.0.breaks {
        return Ok(());
    }
    let in_force = consent::current(records, org).await?.version;
    let yes = Consents::load(records, org, &g.email).await?;
    if yes.accepted(&in_force).is_none() {
        return Ok(());
    }
    let at = now();
    let local = zone::local(&records.db, &g.zone, at).await?;
    let row = doc! {
        "_id": key(org, &g.email, &at.to_string()), "org": org, "email": &g.email, "state": state, "day": local.day,
        "from": at, "until": Bson::Null, "dayEnds": local.ends_at,
    };
    insert_once(&records.db, BREAKS, row).await?;
    Ok(())
}

/// `email|day` to the time in each state.
pub async fn between(
    records: &Records,
    org: &str,
    emails: &[&str],
    from: &str,
    to: &str,
) -> ApiResult<HashMap<String, Breaks>> {
    let ended = doc! {
        "org": org, "email": { "$in": emails }, "day": { "$gte": from, "$lte": to }, "until": { "$ne": Bson::Null },
    };
    let rows: Vec<Document> = coll(&records.db, BREAKS)
        .find(ended)
        .await?
        .try_collect()
        .await?;
    let mut out: HashMap<String, Breaks> = HashMap::new();
    for d in &rows {
        out.entry(format!("{}|{}", text(d, "email"), text(d, "day")))
            .or_default()
            .add(&text(d, "state"), int(d, "until") - int(d, "from"));
    }
    Ok(out)
}
