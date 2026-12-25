//! The rental desk: the things for rent with how many there are, what is out, what is late and what is still free.
//!
//! A rental of a thing takes its pieces from the first day until it is closed, not only until its last day: a late one
//! is not back yet. Booking and changing the stock hold one lock per thing, and the free pieces are counted inside it,
//! so two people who rent at the same moment never get more than there is. Closing (`rentals.rs`) gives pieces back.

use crate::locks::hold;
use crate::money::round2;
use crate::routes::{check, every, obj, one, one_error, opt_text, save, view};
use crate::rules::{self, is_day, number, text};
use axum::http::StatusCode;
use portal_engine::calendar::calendar_days;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::FieldErrors;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

type Values = Map<String, Value>;

pub const THINGS: &str = "rental-items";
/// The most pieces of one thing, and the most one rental takes.
const MOST: i64 = 100_000;

fn lock(id: &str) -> String {
    format!("rental-item:{id}")
}

#[allow(clippy::cast_possible_truncation)]
fn pieces(v: &Values, key: &str) -> i64 {
    number(v, key) as i64
}

// ---- Counting ----

/// Pieces that are taken from a day to a day; without a last day nobody knows until when.
struct Taken {
    from: String,
    to: Option<String>,
    pieces: i64,
}

impl Taken {
    fn on(&self, day: &str) -> bool {
        self.from.as_str() <= day && self.to.as_deref().is_none_or(|to| day <= to)
    }
}

/// What a booked rental takes. One that should have been back before `today` is out until somebody closes it.
fn taken(v: &Values, today: &str) -> Taken {
    Taken {
        from: text(v, "startDate").unwrap_or_default(),
        to: text(v, "endDate").filter(|d| d.as_str() >= today),
        // Rentals from before the desk have no number of pieces.
        pieces: pieces(v, "quantity").max(1),
    }
}

/// The most pieces taken on one day between two days. It only grows on a day something starts.
fn peak(all: &[Taken], from: &str, to: Option<&str>) -> i64 {
    let starts = all.iter().map(|t| t.from.as_str());
    let days = starts.filter(|d| *d > from && to.is_none_or(|to| *d <= to));
    std::iter::once(from)
        .chain(days)
        .map(|day| all.iter().filter(|t| t.on(day)).map(|t| t.pieces).sum())
        .max()
        .unwrap_or(0)
}

async fn booked(records: &Records, org: &str, thing: Option<&str>) -> ApiResult<Vec<RecordView>> {
    let mut only = obj(json!({ "status": "booked" }));
    if let Some(id) = thing {
        only.insert("thing".into(), json!(id));
    }
    records.all(org, "rentals", &only).await
}

async fn taken_of(records: &Records, org: &str, thing: &str, today: &str) -> ApiResult<Vec<Taken>> {
    let all = booked(records, org, Some(thing)).await?;
    Ok(all.iter().map(|r| taken(&r.values, today)).collect())
}

// ---- Booking ----

/// Fills in what a thing says about itself: its name, its owner, and the rent and deposit nobody typed.
fn filled(mut v: Values, thing: &Values, quantity: i64) -> Values {
    v.insert("item".into(), json!(text(thing, "name")));
    for key in ["owner", "ownerEmail"] {
        if text(&v, key).is_none() {
            v.insert(key.into(), thing.get(key).cloned().unwrap_or(Value::Null));
        }
    }
    let first = text(&v, "startDate").unwrap_or_default();
    let last = text(&v, "endDate").unwrap_or_else(|| first.clone());
    #[allow(clippy::cast_precision_loss)]
    let (days, count) = (calendar_days(&first, &last).max(1) as f64, quantity as f64);
    for (key, each) in [
        ("rentAmount", number(thing, "rentPerDay") * days),
        ("depositAmount", number(thing, "deposit")),
    ] {
        if v.get(key).is_none_or(Value::is_null) {
            v.insert(key.into(), json!(round2(each * count)));
        }
    }
    v
}

/// How many pieces a rental asks for: one when it does not say.
fn asked_for(v: &Values) -> ApiResult<i64> {
    let n = match v.get("quantity") {
        None | Some(Value::Null) => 1.0,
        Some(n) => n.as_f64().unwrap_or(0.0),
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    if n.fract() == 0.0 && (1.0..=MOST as f64).contains(&n) {
        return Ok(n as i64);
    }
    Err(one_error("quantity", "Enter a whole number of 1 or more."))
}

/// Saves a rental whose own rules were checked. One of a thing gets its pieces only when they are free on every day it
/// has them; the count and the save happen under the thing's lock.
pub async fn take(records: &Records, org: &str, by: &str, mut v: Values) -> ApiResult<RecordView> {
    let quantity = asked_for(&v)?;
    v.insert("quantity".into(), json!(quantity));
    let make = |v: Values| async move {
        let v = rules::stamped("rentals", v, None);
        records
            .create(org, "rentals", &v, None, &Actor::person(by))
            .await
    };
    let Some(id) = text(&v, "thing") else {
        return make(v).await;
    };
    hold(records, org, &lock(&id), async {
        let thing = records.get(org, THINGS, &id).await?;
        let thing = thing
            .filter(|t| t.deleted_at.is_none())
            .ok_or_else(|| one_error("thing", "Choose a thing from the list."))?;
        if rules::flag(&thing.values, "active") == Some(false) {
            return Err(one_error("thing", "This is not for rent at the moment."));
        }
        let today = rules::today();
        let mine = taken(&v, &today);
        let others = taken_of(records, org, &id, &today).await?;
        let free = pieces(&thing.values, "stock") - peak(&others, &mine.from, mine.to.as_deref());
        if quantity > free {
            let why = match free.max(0) {
                0 => "None is free on these days.".to_owned(),
                n => format!("Only {n} free on these days."),
            };
            return Err(one_error("quantity", &why));
        }
        make(filled(v, &thing.values, quantity)).await
    })
    .await
}

// ---- The things ----

/// A thing for rent, new or changed.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Thing {
    /// Empty for a new one.
    pub id: String,
    /// The version you read, when changing one.
    pub version: i64,
    pub name: String,
    /// How many there are, also those that are out.
    pub stock: i64,
    pub rent_per_day: f64,
    /// The deposit for one piece.
    pub deposit: f64,
    /// The supplier it belongs to; empty for the company's own.
    pub owner: String,
    pub owner_email: String,
    pub notes: String,
    /// True takes it off the desk's offer; what is out stays out.
    pub paused: bool,
}

fn thing_values(t: &Thing) -> ApiResult<Values> {
    let mut e = FieldErrors::new();
    if t.name.trim().is_empty() {
        e.insert("name".into(), "Enter a name.".into());
    }
    if !(0..=MOST).contains(&t.stock) {
        e.insert("stock".into(), "Enter a whole number of 0 or more.".into());
    }
    for (key, n) in [("rentPerDay", t.rent_per_day), ("deposit", t.deposit)] {
        if !n.is_finite() || n < 0.0 {
            e.insert(key.into(), "Enter an amount of 0 or more.".into());
        }
    }
    check(e)?;
    Ok(obj(json!({
        "name": t.name.trim(), "stock": t.stock, "rentPerDay": round2(t.rent_per_day), "deposit": round2(t.deposit),
        "owner": opt_text(&t.owner), "ownerEmail": opt_text(&t.owner_email), "notes": opt_text(&t.notes),
        "active": !t.paused,
    })))
}

/// Adds a thing or changes one. The stock cannot go below what is out or promised already.
pub async fn save_thing(records: &Records, org: &str, by: &str, t: &Thing) -> ApiResult<Value> {
    let values = thing_values(t)?;
    // One lock for the names, so the same one is not added twice; then the thing's own, like a booking.
    let saved = hold(records, org, "rental-items", async {
        let name = t.name.trim().to_lowercase();
        let same = |r: &RecordView| {
            r.id != t.id && text(&r.values, "name").is_some_and(|n| n.to_lowercase() == name)
        };
        if every(records, org, THINGS).await?.iter().any(same) {
            return Err(one_error("name", "There is one with this name already."));
        }
        if t.id.is_empty() {
            let who = Actor::person(by);
            return records.create(org, THINGS, &values, None, &who).await;
        }
        hold(records, org, &lock(&t.id), async {
            let current = one(records, org, THINGS, &t.id).await?;
            if current.version != t.version {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "This was changed a moment ago. Reload it and try again.",
                ));
            }
            let today = rules::today();
            let need = peak(&taken_of(records, org, &t.id, &today).await?, &today, None);
            if t.stock < need && t.stock < pieces(&current.values, "stock") {
                let why = format!("{need} are out or booked already, so there cannot be fewer.");
                return Err(one_error("stock", &why));
            }
            save(records, org, THINGS, &current, values, by).await
        })
        .await
    })
    .await?;
    Ok(json!({ "record": view(&saved) }))
}

// ---- The desk ----

fn row(r: &RecordView, day: &str) -> Value {
    let v = &r.values;
    let late = text(v, "endDate")
        .filter(|end| is_day(end) && end.as_str() < day)
        .map_or(0, |end| calendar_days(&end, day) - 1);
    json!({ "record": view(r), "quantity": pieces(v, "quantity").max(1), "daysLate": late })
}

/// The desk on `day`: every thing with its pieces out, booked ahead and free, the rentals that are out, and those of
/// them that should have been back.
pub async fn desk(records: &Records, org: &str, day: &str) -> ApiResult<Value> {
    let mut rentals = booked(records, org, None).await?;
    rentals.sort_by_key(|r| {
        (
            text(&r.values, "endDate").is_none(),
            text(&r.values, "endDate"),
        )
    });
    let mut things = every(records, org, THINGS).await?;
    things.sort_by_key(|t| text(&t.values, "name").unwrap_or_default().to_lowercase());
    let things: Vec<Value> = things
        .iter()
        .map(|t| {
            let mine = rentals
                .iter()
                .filter(|r| text(&r.values, "thing").as_deref() == Some(&t.id));
            let (mut out, mut ahead) = (0, 0);
            for r in mine {
                let n = taken(&r.values, day);
                *(if n.from.as_str() <= day { &mut out } else { &mut ahead }) += n.pieces;
            }
            let left = pieces(&t.values, "stock") - out;
            // A late one can make the next booking wait: then more is promised than there is.
            json!({ "record": view(t), "out": out, "ahead": ahead, "free": left.max(0), "short": (-left).max(0) })
        })
        .collect();
    let started = |r: &&RecordView| text(&r.values, "startDate").is_none_or(|d| d.as_str() <= day);
    let out: Vec<Value> = rentals
        .iter()
        .filter(started)
        .map(|r| row(r, day))
        .collect();
    let (late, out): (Vec<Value>, Vec<Value>) = out
        .into_iter()
        .partition(|r| r["daysLate"].as_i64().unwrap_or(0) > 0);
    Ok(json!({ "day": day, "things": things, "out": out, "overdue": late }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rental(from: &str, to: Option<&str>, n: i64) -> Taken {
        let v = obj(json!({ "startDate": from, "endDate": to, "quantity": n }));
        taken(&v, "2026-12-10")
    }

    #[test]
    fn a_late_rental_keeps_its_pieces() {
        let all = [
            rental("2026-12-01", Some("2026-12-05"), 1),
            rental("2026-12-12", Some("2026-12-14"), 2),
            rental("2026-12-14", Some("2026-12-20"), 4),
        ];
        // The first is late, so it counts on every day from now on.
        assert_eq!(peak(&all, "2026-12-10", Some("2026-12-11")), 1);
        assert_eq!(peak(&all, "2026-12-10", Some("2026-12-13")), 3);
        assert_eq!(peak(&all, "2026-12-10", None), 7);
        assert_eq!(peak(&all, "2026-12-15", None), 5);
        assert_eq!(peak(&[], "2026-12-15", None), 0);
        assert_eq!(
            peak(&[rental("2026-12-01", None, 0)], "2027-01-01", None),
            1
        );
    }

    #[test]
    fn a_thing_fills_in_what_nobody_typed() {
        let thing =
            obj(json!({ "name": "Tent", "rentPerDay": 99.99, "deposit": 500, "owner": "Asha" }));
        let v =
            obj(json!({ "startDate": "2026-12-01", "endDate": "2026-12-03", "depositAmount": 0 }));
        let v = filled(v, &thing, 2);
        assert_eq!((&v["item"], &v["owner"]), (&json!("Tent"), &json!("Asha")));
        // Three days of two pieces; a deposit of nothing was typed and stays.
        assert_eq!(
            (&v["rentAmount"], &v["depositAmount"]),
            (&json!(599.94), &json!(0))
        );
        for bad in [json!(0), json!(1.5), json!("two"), json!(-1)] {
            assert!(asked_for(&obj(json!({ "quantity": bad }))).is_err());
        }
        assert_eq!(asked_for(&Values::new()).ok(), Some(1));
    }
}
