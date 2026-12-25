//! Ticket types of an event: early bird, regular, VIP, free. Each has its own price, its own number and a switch. The
//! number of places of the event stays the limit for all of them together. An event without types has one price.
//!
//! How many of each are booked is counted on the event (`detail.sold`), changed with its guard held like the figure
//! `booked`, so the last ticket of a type is never sold twice.

use crate::cx::{Read, Rec, bad, cents_of, new_id, text};
use crate::events::Detail;
use portal_engine::error::ApiResult;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How many types one event may have.
const MOST: usize = 20;

fn yes() -> bool {
    true
}

/// One kind of ticket of an event.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TicketType {
    /// Keep it when you change a type; leave it out for a new one.
    #[serde(default)]
    pub id: String,
    pub name: String,
    /// What is in it.
    #[serde(default)]
    pub note: String,
    /// Price for one person.
    pub price: f64,
    /// How many of them there are.
    pub seats: i64,
    /// Whether visitors can book it.
    #[serde(default = "yes")]
    pub on: bool,
}

impl TicketType {
    pub fn cents(&self) -> i64 {
        cents_of(self.price)
    }

    fn named(&self, name: &str) -> bool {
        self.name.to_lowercase() == name.trim().to_lowercase()
    }
}

/// The types as they are kept: checked, each with an id. One without an id that has the name of an `old` one is it.
pub fn ready(given: &[TicketType], seats: i64, old: &[TicketType]) -> ApiResult<Vec<TicketType>> {
    if given.len() > MOST {
        return Err(bad("types", format!("Use at most {MOST} ticket types.")));
    }
    let mut out: Vec<TicketType> = Vec::new();
    for (i, t) in given.iter().enumerate() {
        let at = |key: &str| format!("types.{i}.{key}");
        let name = text(&at("name"), &t.name, 100)?;
        if name.is_empty() {
            return Err(bad(&at("name"), "Give it a name."));
        }
        if out.iter().any(|o| o.named(&name)) {
            return Err(bad(&at("name"), "Another ticket has this name."));
        }
        if !(0.0..1e9).contains(&t.price) {
            return Err(bad(&at("price"), "Enter a price of 0 or more."));
        }
        if !(1..=seats).contains(&t.seats) {
            let why = format!("Use a whole number from 1 to {seats}, the places of the event.");
            return Err(bad(&at("seats"), why));
        }
        let known = old.iter().find(|o| o.named(&name));
        let id = match (t.id.as_str(), known) {
            ("", Some(o)) => o.id.clone(),
            ("", None) => new_id(),
            (id, _) => id.to_owned(),
        };
        // It is part of the path of its counter.
        let plain = id.len() <= 40 && id.bytes().all(|b| b.is_ascii_alphanumeric());
        if !plain || out.iter().any(|o| o.id == id) {
            return Err(bad(&at("id"), "Leave the id out for a new ticket type."));
        }
        out.push(TicketType {
            id,
            name,
            note: text(&at("note"), &t.note, 500)?,
            ..t.clone()
        });
    }
    Ok(out)
}

/// The lowest price of the types that can be booked, for lists that show one price.
pub fn from_price(types: &[TicketType]) -> Option<f64> {
    let on = types.iter().filter(|t| t.on).map(|t| t.price);
    on.chain(types.iter().map(|t| t.price).take(1))
        .reduce(f64::min)
        .filter(|_| !types.is_empty())
}

/// Refuses a change that takes away tickets people have, or wait for (`waiting` holds the ids of those).
pub fn may_change(old: &Detail, new: &[TicketType], waiting: &[String]) -> ApiResult<()> {
    for t in old.types() {
        let sold = old.sold(&t.id);
        match new.iter().position(|n| n.id == t.id) {
            None if sold > 0 || waiting.contains(&t.id) => {
                let why = format!(
                    "People have a {} ticket or wait for one. Switch it off instead.",
                    t.name
                );
                return Err(bad("types", why));
            }
            Some(i) if new[i].seats < sold => {
                let why = format!("{sold} are booked already.");
                return Err(bad(&format!("types.{i}.seats"), why));
            }
            _ => {}
        }
    }
    Ok(())
}

/// The type somebody asks for. Nobody has to choose where there is only one; `None` for an event without types.
pub fn pick<'a>(types: &'a [TicketType], given: &str) -> ApiResult<Option<&'a TicketType>> {
    let field = "ticketType";
    match (types, given) {
        ([], "") => Ok(None),
        ([only], "") => Ok(Some(only)),
        (_, "") => Err(bad(field, "Choose a ticket.")),
        _ => types.iter().find(|t| t.id == given).map_or_else(
            || {
                Err(bad(
                    field,
                    "This ticket is not there any more. Choose again.",
                ))
            },
            |t| Ok(Some(t)),
        ),
    }
}

/// What the same ticket is at another event: by its id (dates of one series), by its name, or by its price.
pub fn like<'a>(
    types: &'a [TicketType],
    id: &str,
    name: &str,
    cents: i64,
) -> Option<&'a TicketType> {
    let by_id = types.iter().find(|t| t.id == id);
    by_id
        .or_else(|| types.iter().find(|t| t.named(name)))
        .or_else(|| types.iter().find(|t| t.on && t.cents() == cents))
}

/// What one person pays at an event with this ticket (`""` for none).
pub fn price(event: &Rec, ticket: &str) -> ApiResult<i64> {
    let detail: Detail = event.detail()?;
    let t = detail.types().iter().find(|t| t.id == ticket);
    Ok(t.map_or(event.v.cents("price"), TicketType::cents))
}

/// The ticket somebody on the waiting list wants.
pub fn wanted(w: &Rec) -> String {
    let detail: Waits = w.detail().unwrap_or_default();
    detail.ticket
}

/// What an entry of the waiting list holds besides its fields.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Waits {
    /// Hashes of the private links that open an offer.
    pub keys: Vec<String>,
    /// Id of the ticket type.
    pub ticket: String,
}

/// How many places are left at an event, and of each type.
#[derive(Debug, Clone, Default)]
pub struct Room {
    /// What visitors can still book, whatever the type.
    pub left: i64,
    pub types: Vec<(TicketType, i64)>,
}

fn people<'a>(kept: impl Iterator<Item = &'a Rec>) -> i64 {
    kept.map(|w| w.v.n("guests")).sum()
}

impl Room {
    /// `kept` are the places offered to people on the waiting list.
    pub fn of(event: &Rec, kept: &[Rec]) -> ApiResult<Self> {
        let detail: Detail = event.detail()?;
        let v = &event.v;
        let all = (v.n("seats") - v.n("booked") - people(kept.iter())).max(0);
        let left = |t: &TicketType| {
            let held = people(kept.iter().filter(|w| wanted(w) == t.id));
            (t.seats - detail.sold(&t.id) - held).clamp(0, all)
        };
        let types: Vec<_> = detail
            .types()
            .iter()
            .map(|t| (t.clone(), left(t)))
            .collect();
        let on = types.iter().filter(|t| t.0.on).map(|t| t.1).sum();
        Ok(Self {
            left: if types.is_empty() { all } else { all.min(on) },
            types,
        })
    }

    /// Places left for one type, or for the event when it has none or none was chosen.
    pub fn left_of(&self, ticket: &str) -> i64 {
        let t = self.types.iter().find(|t| t.0.id == ticket);
        t.map_or(self.left, |t| t.1)
    }

    /// Is there anything visitors can choose?
    pub fn sells(&self) -> bool {
        self.types.is_empty() || self.on().next().is_some()
    }

    /// The types visitors can choose, with what is left of each.
    pub fn on(&self) -> impl Iterator<Item = &(TicketType, i64)> {
        self.types.iter().filter(|t| t.0.on)
    }

    /// The types as the booking page shows them.
    pub fn json(&self) -> Value {
        self.on()
            .map(|(t, left)| {
                json!({ "id": t.id, "name": t.name, "note": t.note, "price": t.price, "left": left })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(id: &str, name: &str, price: f64) -> TicketType {
        TicketType {
            id: id.into(),
            name: name.into(),
            price,
            seats: 2,
            on: true,
            ..TicketType::default()
        }
    }

    #[test]
    fn types_are_checked_and_keep_their_ids() {
        let old = [kind("a1", "Early bird", 10.0)];
        let given = [kind("", " early BIRD ", 12.5), kind("", "VIP", 50.0)];
        let made = ready(&given, 5, &old).unwrap();
        assert_eq!((made[0].id.as_str(), made[0].cents()), ("a1", 1250));
        assert_eq!(made[1].id.len(), 32);
        assert_eq!(from_price(&made), Some(12.5));
        assert_eq!(from_price(&[]), None);
        let wrong = |t: Vec<TicketType>| ready(&t, 5, &[]).unwrap_err().extra.unwrap().1;
        assert!(wrong(vec![kind("", " ", 1.0)])["types.0.name"].is_string());
        let twice = wrong(vec![kind("", "A", 1.0), kind("", "a", 1.0)]);
        assert!(twice["types.1.name"].is_string());
        assert!(wrong(vec![kind("", "A", -1.0)])["types.0.price"].is_string());
        let many = TicketType {
            seats: 6,
            ..kind("", "A", 1.0)
        };
        assert!(wrong(vec![many])["types.0.seats"].is_string());
        assert!(wrong(vec![kind("a.b", "A", 1.0)])["types.0.id"].is_string());
        assert!(wrong(vec![kind("", "A", 1.0); 21])["types"].is_string());
    }

    #[test]
    fn finds_the_ticket_somebody_means() {
        let all = [kind("a", "Regular", 20.0), kind("b", "VIP", 50.0)];
        assert_eq!(pick(&[], "").unwrap(), None);
        assert_eq!(pick(&all[..1], "").unwrap(), Some(&all[0]));
        assert!(pick(&all, "").is_err() && pick(&all, "c").is_err() && pick(&[], "a").is_err());
        assert_eq!(pick(&all, "b").unwrap(), Some(&all[1]));
        assert_eq!(like(&all, "b", "Regular", 2000), Some(&all[1]));
        assert_eq!(like(&all, "x", "vip", 2000), Some(&all[1]));
        assert_eq!(like(&all, "x", "Other", 2000), Some(&all[0]));
        assert_eq!(like(&all, "x", "Other", 1), None);
    }
}
