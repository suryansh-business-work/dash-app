//! Which times can be booked, and who and what each one takes.
//!
//! Everything that takes a person, a room or a piece of equipment leaves a row in [`BUSY`] for exactly as long as it
//! does (with the free time before and after). Two rows for the same thing never overlap, except when they are the same
//! start of the same class, which takes as many people as it has places.

use crate::cx::{Cx, DAY, MINUTE, Read, Rec, Tx, bad, bson_of, now, read};
use crate::hours;
use crate::lengths;
use crate::setup::Setup;
use crate::zone::Zone;
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::calendar::{add_days, weekday};
use portal_engine::error::ApiResult;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

pub const BUSY: &str = "_busy";
const CREWS: &str = "_crews";

/// Who and what a service needs: one of each list that is not empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Crew {
    /// Ids of people, one of whom does it.
    pub people: Vec<String>,
    /// Ids of rooms, one of which it happens in.
    pub rooms: Vec<String>,
    /// Ids of equipment, one of which it uses.
    pub equipment: Vec<String>,
}

impl Crew {
    fn groups(&self) -> impl Iterator<Item = &Vec<String>> {
        [&self.people, &self.rooms, &self.equipment]
            .into_iter()
            .filter(|g| !g.is_empty())
    }

    pub async fn of(cx: Cx<'_>, service: &str) -> ApiResult<Self> {
        let id = format!("{}/{service}", cx.org);
        let row = cx.coll(CREWS).find_one(doc! { "_id": id }).await?;
        row.map_or_else(
            || Ok(Self::default()),
            |r| read(r.get_document("crew").unwrap_or(&Document::new())),
        )
    }

    pub async fn all(cx: Cx<'_>) -> ApiResult<HashMap<String, Self>> {
        let rows: Vec<Document> = cx
            .coll(CREWS)
            .find(doc! { "orgId": cx.org })
            .await?
            .try_collect()
            .await?;
        let pairs = rows.iter().map(|r| {
            let service = r.get_str("service").unwrap_or_default().to_owned();
            Ok((
                service,
                read(r.get_document("crew").unwrap_or(&Document::new()))?,
            ))
        });
        pairs.collect()
    }

    pub async fn keep(&self, cx: Cx<'_>, service: &Rec) -> ApiResult<()> {
        let known = cx.find("resources", doc! {}, doc! {}).await?;
        for (field, ids, kind) in [
            ("people", &self.people, "person"),
            ("rooms", &self.rooms, "room"),
            ("equipment", &self.equipment, "equipment"),
        ] {
            let fits = |id: &String| known.iter().any(|r| r.id == *id && r.v.s("kind") == kind);
            if ids.len() > 100 || !ids.iter().all(fits) {
                return Err(bad(field, "Choose from your team, rooms and equipment."));
            }
        }
        let id = doc! { "_id": format!("{}/{}", cx.org, service.id) };
        let set = doc! { "orgId": cx.org, "service": &service.id, "crew": bson_of(self)? };
        let coll = cx.coll(CREWS);
        coll.update_one(id, doc! { "$set": set })
            .upsert(true)
            .await?;
        Ok(())
    }
}

/// Something taken: what, from and until when, and by which booking or event.
#[derive(Debug, Clone)]
pub struct Busy {
    pub thing: String,
    pub from: i64,
    pub until: i64,
    /// The same start of the same class: `service:start`.
    pub key: String,
    pub seats: i64,
    pub by: String,
}

impl Busy {
    fn from_doc(d: &Document) -> Self {
        let text = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
        let at = |k: &str| d.get_datetime(k).map_or(0, |t| t.timestamp_millis());
        Self {
            thing: text("thing"),
            from: at("from"),
            until: at("until"),
            key: text("key"),
            seats: d.get_i64("seats").unwrap_or(0),
            by: text("by"),
        }
    }

    pub async fn take(&self, tx: &mut Tx<'_>) -> ApiResult<()> {
        let at = DateTime::from_millis;
        let row = doc! {
            "_id": crate::cx::new_id(), "orgId": tx.cx.org, "thing": &self.thing, "from": at(self.from), "until": at(self.until),
            "key": &self.key, "seats": self.seats, "by": &self.by,
        };
        tx.add(BUSY, row).await
    }
}

fn during(org: &str, things: &[String], from: i64, until: i64) -> Document {
    let at = DateTime::from_millis;
    doc! { "orgId": org, "thing": { "$in": things }, "from": { "$lt": at(until) }, "until": { "$gt": at(from) } }
}

/// What is taken of these things between two moments.
pub async fn busy(cx: Cx<'_>, things: &[String], from: i64, until: i64) -> ApiResult<Vec<Busy>> {
    let rows = cx
        .coll(BUSY)
        .find(during(cx.org, things, from, until))
        .await?;
    let rows: Vec<Document> = rows.try_collect().await?;
    Ok(rows.iter().map(Busy::from_doc).collect())
}

pub async fn busy_in(
    tx: &mut Tx<'_>,
    things: &[String],
    from: i64,
    until: i64,
) -> ApiResult<Vec<Busy>> {
    let filter = during(tx.cx.org, things, from, until);
    let rows = tx.many(BUSY, filter, doc! {}).await?;
    Ok(rows.iter().map(Busy::from_doc).collect())
}

/// Gives back everything a booking or event took.
pub async fn release(tx: &mut Tx<'_>, by: &str) -> ApiResult<()> {
    let filter = doc! { "orgId": tx.cx.org, "by": by };
    tx.drop_all(BUSY, filter).await
}

/// A time that can be booked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub start: i64,
    pub end: i64,
    /// Places left.
    pub left: i64,
    /// Who and what it takes: the person first, then the room, then the equipment.
    pub crew: Vec<String>,
}

/// A service with everything needed to find its times.
pub struct Plan<'a> {
    pub setup: &'a Setup,
    pub service: &'a Rec,
    pub zone: Arc<Zone>,
    crew: Crew,
    /// The service itself, when it needs nobody and nothing: it still has its own hours and places.
    own: Vec<String>,
    /// How long a booking takes, in minutes.
    minutes: i64,
}

impl<'a> Plan<'a> {
    pub fn new(setup: &'a Setup, service: &'a Rec, mut crew: Crew) -> Self {
        let on = |id: &String| setup.resources.get(id).is_some_and(|r| r.v.on("active"));
        for list in [&mut crew.people, &mut crew.rooms, &mut crew.equipment] {
            list.retain(on);
        }
        Self {
            zone: setup.zone_of(service.v.s("place")),
            own: vec![format!("service:{}", service.id)],
            setup,
            service,
            crew,
            minutes: service.v.n("duration").max(5),
        }
    }

    /// The same service for a visit of so many minutes, when visitors choose how long. 0 is its shortest length.
    pub fn lasting(mut self, minutes: i64) -> Self {
        if lengths::chosen(&self.service.v) && (1..=lengths::LONGEST).contains(&minutes) {
            self.minutes = minutes;
        }
        self
    }

    pub fn minutes(&self) -> i64 {
        self.minutes
    }

    fn groups(&self) -> Vec<&Vec<String>> {
        let groups: Vec<_> = self.crew.groups().collect();
        if groups.is_empty() {
            vec![&self.own]
        } else {
            groups
        }
    }

    /// Everything this service may take.
    pub fn things(&self) -> Vec<String> {
        self.groups().into_iter().flatten().cloned().collect()
    }

    /// The people a visitor may choose from.
    pub fn people(&self) -> Vec<&'a Rec> {
        let found = self
            .crew
            .people
            .iter()
            .filter_map(|id| self.setup.resources.get(id));
        found.filter(|r| r.v.on("public")).collect()
    }

    pub fn length(&self) -> i64 {
        self.minutes * MINUTE
    }

    /// The same start of this service on everything it takes.
    pub fn key(&self, start: i64) -> String {
        format!("{}:{start}", self.service.id)
    }

    /// From and until when a start takes its people and rooms, with the free time before and after.
    pub fn around(&self, start: i64) -> (i64, i64) {
        let free = |k: &str| self.service.v.n(k).max(0) * MINUTE;
        (
            start - free("before"),
            start + self.length() + free("after"),
        )
    }

    fn seats(&self, thing: &str) -> i64 {
        let seats = self.service.v.n("seats").max(1);
        match self
            .setup
            .resources
            .get(thing)
            .map_or(0, |r| r.v.n("seats"))
        {
            0 => seats,
            room => seats.min(room),
        }
    }

    /// The hours of everything this service may take, between two days.
    pub fn opens(&self, from: &str, until: &str) -> HashMap<String, Vec<(i64, i64)>> {
        let place = self.service.v.s("place");
        let open = |id: String| {
            let hours = self.setup.open(&id, place, from, until);
            (id, hours)
        };
        self.things().into_iter().map(open).collect()
    }

    /// Whether `guests` more people fit in at `start`, and who takes them. `opens` is `None` for the team, which may
    /// book outside the opening hours; nobody books over something else.
    pub fn fits(
        &self,
        opens: Option<&HashMap<String, Vec<(i64, i64)>>>,
        busy: &[Busy],
        start: i64,
        guests: i64,
        wanted: &str,
    ) -> Option<Offer> {
        let end = start + self.length();
        let (from, until) = self.around(start);
        let key = self.key(start);
        // Who books a hall for three hours has it alone, however many people fit in.
        let alone = lengths::chosen(&self.service.v);
        let mut offer = Offer {
            start,
            end,
            left: i64::MAX,
            crew: Vec::new(),
        };
        for group in self.groups() {
            let mut best: Option<(bool, usize, i64, &String)> = None;
            for thing in group {
                if !wanted.is_empty() && thing != wanted && group.iter().any(|t| t == wanted) {
                    continue;
                }
                let open = |o: &HashMap<String, Vec<(i64, i64)>>| {
                    let shut = self.setup.shut(thing);
                    !shut.iter().any(|(a, b)| *a < end && start < *b)
                        && o.get(thing)
                            .is_some_and(|w| w.iter().any(|(a, b)| *a <= start && end <= *b))
                };
                let mine = busy.iter().filter(|b| b.thing == *thing);
                let meets: Vec<&Busy> = mine
                    .clone()
                    .filter(|b| b.from < until && b.until > from)
                    .collect();
                let left = self.seats(thing) - meets.iter().map(|b| b.seats).sum::<i64>();
                if opens.is_some_and(|o| !open(o))
                    || meets.iter().any(|b| alone || b.key != key)
                    || left < guests
                {
                    continue;
                }
                // A class that already has people goes on with them; else whoever has the least to do.
                let rank = (meets.is_empty(), mine.count(), left, thing);
                if best.is_none_or(|b| (rank.0, rank.1) < (b.0, b.1)) {
                    best = Some(rank);
                }
            }
            let (_, _, left, thing) = best?;
            offer.left = offer.left.min(left);
            offer.crew.push(thing.clone());
        }
        Some(offer)
    }

    /// The starts of one day: every step from each opening, as long as it ends while still open.
    fn starts(&self, opens: &HashMap<String, Vec<(i64, i64)>>, day: &str) -> BTreeSet<i64> {
        let (from, until) = (self.zone.at(day, 0), self.zone.at(&add_days(day, 1), 0));
        let step = match self.service.v.n("step") {
            0 if lengths::chosen(&self.service.v) => {
                self.service.v.n("stepMinutes").max(15) * MINUTE
            }
            0 => self.length(),
            n => n.max(5) * MINUTE,
        };
        let first = self
            .groups()
            .first()
            .map(|g| g.iter())
            .into_iter()
            .flatten();
        let mut out = BTreeSet::new();
        for (a, b) in first.filter_map(|t| opens.get(t)).flatten() {
            // What opened the day before goes on from midnight, so a list of any length shows the same starts.
            let mut at = (*a).max(from);
            while at + self.length() <= *b && at < until {
                out.insert(at);
                at += step;
            }
        }
        out
    }

    /// From and until which moments visitors may book.
    pub fn window(&self) -> (i64, i64) {
        let v = &self.service.v;
        let ahead = match v.n("daysAhead") {
            0 => 365,
            n => n.clamp(1, 365),
        };
        let last = add_days(&self.zone.day(now()), ahead + 1);
        (
            now() + v.n("noticeHours").max(0) * 60 * MINUTE,
            self.zone.at(&last, 0),
        )
    }

    /// Every time from day `from` to day `until` that takes `guests` people.
    pub async fn offers(
        &self,
        cx: Cx<'_>,
        from: &str,
        until: &str,
        guests: i64,
        wanted: &str,
    ) -> ApiResult<Vec<Offer>> {
        let opens = self.opens(from, until);
        let (start, end) = (
            self.zone.at(from, 0) - DAY,
            self.zone.at(until, 0) + 3 * DAY,
        );
        let busy = busy(cx, &self.things(), start, end).await?;
        let (soonest, latest) = self.window();
        let mut out = Vec::new();
        let mut day = from.to_owned();
        while *day <= *until {
            for at in self.starts(&opens, &day) {
                if at >= soonest && at < latest {
                    out.extend(self.fits(Some(&opens), &busy, at, guests, wanted));
                }
            }
            day = add_days(&day, 1);
        }
        Ok(out)
    }

    /// Is this one of the starts visitors are shown?
    pub fn offered(&self, opens: &HashMap<String, Vec<(i64, i64)>>, start: i64) -> bool {
        let (soonest, latest) = self.window();
        start >= soonest
            && start < latest
            && self.starts(opens, &self.zone.day(start)).contains(&start)
    }
}

/// `mon` for a day, as price rules and repeating events name weekdays.
pub fn weekday_key(day: &str) -> &'static str {
    const KEYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
    weekday(day).map_or("", |d| KEYS[d as usize])
}

/// How many hours of work each person or room had and could have had between two days.
pub async fn load(
    cx: Cx<'_>,
    setup: &Setup,
    from: &str,
    until: &str,
) -> ApiResult<Vec<(String, f64, f64)>> {
    let zone = &setup.zone;
    let (a, b) = (zone.at(from, 0), zone.at(&add_days(until, 1), 0));
    let ids: Vec<String> = setup
        .resources
        .values()
        .filter(|r| r.v.on("active"))
        .map(|r| r.id.clone())
        .collect();
    let taken = busy(cx, &ids, a, b).await?;
    let rows = ids.into_iter().map(|id| {
        let place = setup.resources[&id].v.s("place").to_owned();
        let open = hours::both(&setup.open(&id, &place, from, until), &[(a, b)]);
        let mut seen = BTreeSet::new();
        let mine = taken
            .iter()
            .filter(|t| t.thing == id && seen.insert(t.key.clone()));
        let used: Vec<(i64, i64)> = mine.map(|t| (t.from.max(a), t.until.min(b))).collect();
        (id, hours::length(&used), hours::length(&open))
    });
    Ok(rows.collect())
}
