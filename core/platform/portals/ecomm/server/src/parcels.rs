//! Parcels a courier fetches. This portal never talks to a courier: it asks with an event
//! (`ecomm.shipping-requests.created`) and the Integrations portal, which has the courier's account, answers with one and
//! sends news until the parcel is delivered.
//!
//! An order has a parcel for every warehouse its products lie in (see [`packs`]), each under an id of its own, so two
//! clicks or two people cannot book it twice. News takes an order only forward, once all its parcels are that far:
//! booked is packed, on its way is shipped, delivered is delivered. A return can be fetched the same way (see [`back`]),
//! and gift cards on paper can be sent (see [`gift`]).

pub mod back;
pub mod desk;
pub mod gift;
pub mod line;
pub mod packs;
mod shape;

use crate::in_tx;
use crate::money;
use crate::notices;
use crate::orders::steps::Cancel;
use crate::orders::{Address, Detail, Line, MISSING, MODULE, steps};
use crate::own;
use crate::settings::Settings;
use crate::tx::{self, Save, Stored, Tx};
use crate::util::{Values, conflict, millis, new_id, now_iso, now_ms, s, yes};
use crate::vendors::news;
use crate::vendors::sending::{Stage, follow};
use crate::warehouses;
use mongodb::bson::{DateTime, Document, doc};
use packs::{Pack, pack, packs, share};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use shape::{After, Dealt, Parcel, Rates, Size, Then, Waiting, chosen, rank, size_of};
pub use shape::{Measure, Parcel as Kept, Tell, title};
use std::collections::HashMap;

pub const COLL: &str = "_shop_parcels";
pub const ANSWERS: &str = "integrations.shipping-answers.created";
pub const NEWS: [&str; 2] = [
    "integrations.shipments.created",
    "integrations.shipments.updated",
];
/// What this portal's own event is called, and how an answer names it.
const ASK: &str = "shipping-requests";
/// Who writes the courier's news on an order.
const COURIER: &str = "courier@ecomm";
/// How long an answer can take. Integrations refuses what waited longer than 15 minutes.
const PATIENCE: i64 = 20 * 60_000;
/// Until the same thing can be asked again.
const SOON: i64 = 2 * 60_000;
/// An order that is not at its end, as far as a delivery can fail.
const WAYS: [&str; 4] = ["pending", "paid", "packed", "shipped"];
const NOT_YET: &str = "The courier has not answered yet. Wait a moment.";
const NO_ANSWER: &str =
    "No answer came. Check that Integrations has a courier that works, and try again.";

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Book {
    /// The `courier` of one of the prices; left out, the one that is recommended.
    pub courier: Option<String>,
}

/// What can be asked about a parcel that is booked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Label,
    Track,
    Cancel,
    /// Another try for a parcel that could not be delivered.
    Retry,
    /// Nobody is there: it comes back to the shop.
    Return,
}

impl Act {
    /// As Integrations is asked for it.
    fn kind(self) -> &'static str {
        match self {
            Self::Label => "label",
            Self::Track => "track",
            Self::Cancel => "cancel",
            Self::Retry => "retry",
            Self::Return => "return",
        }
    }
}

impl Parcel {
    /// A kept one. The first parcels were kept before an order could have more of them.
    fn read(d: Document) -> ApiResult<Self> {
        let mut p: Self = own::read(d)?;
        if p.n == 0 {
            (p.n, p.order_id) = (1, p.id.clone());
        }
        Ok(p)
    }

    /// One parcel of an order, or a new one that nobody asked anything about.
    async fn of(tx: &mut Tx<'_>, o: &Stored, pack: &Pack) -> ApiResult<Self> {
        let id = pack.id(o.id());
        let filter = doc! { "_id": &id, "orgId": tx.org };
        match tx.find_one(COLL, filter).await? {
            Some(d) => Self::read(d),
            None => Ok(Self {
                id,
                org_id: tx.org.to_owned(),
                order_id: o.id().to_owned(),
                n: pack.n,
                number: pack.number(o),
                ..Self::default()
            }),
        }
    }

    /// All parcels of an order that somebody asked something about.
    async fn all(tx: &mut Tx<'_>, order: &str) -> ApiResult<Vec<Self>> {
        let filter = of_order(tx.org, order);
        let found = tx
            .find(COLL, filter, doc! { "n": 1, "_id": 1 }, 100)
            .await?;
        found.into_iter().map(Self::read).collect()
    }

    async fn save(&self, tx: &mut Tx<'_>) -> ApiResult<()> {
        let mut d = own::write(self)?;
        d.insert("updatedAt", DateTime::now());
        let filter = doc! { "_id": &self.id, "orgId": &self.org_id };
        let mut set = d.clone();
        set.remove("_id");
        if tx.update(COLL, filter, doc! { "$set": set }).await? {
            Ok(())
        } else {
            tx.insert(COLL, d).await
        }
    }

    /// `text`, with the parcel's number when the order has several.
    fn named(&self, text: &str) -> String {
        match (self.n > 1, text.is_empty()) {
            (false, _) => text.to_owned(),
            (true, true) => self.number.clone(),
            (true, false) => format!("{}: {text}", self.number),
        }
    }

    /// With a courier, or just being booked there.
    fn live(&self) -> bool {
        let asked = self.status == "asked" && self.waits(PATIENCE).is_some();
        asked || (1..9).contains(&rank(&self.status))
    }

    /// The parcel may be booked: it is not yet, or no longer.
    fn free(&self) -> ApiResult<()> {
        if self.live() || rank(&self.status) == 9 {
            Err(conflict("This order already has a parcel at the courier."))
        } else {
            Ok(())
        }
    }

    /// The couriers' prices for the record as it is (`version`), when they count in the shop's currency.
    fn offer(&self, version: i64, ours: &str) -> ApiResult<&Rates> {
        let Some(prices) = self.prices(version) else {
            return Err(conflict(
                "Ask for the couriers' prices first. Old ones do not count, or ones from before something changed.",
            ));
        };
        if prices.currency.eq_ignore_ascii_case(ours) {
            return Ok(prices);
        }
        Err(conflict(format!(
            "The courier counts in {}, but the shop sells in {ours}.",
            prices.currency
        )))
    }

    /// Refuses while the courier still thinks about what it was asked last.
    fn answered_last(&self) -> ApiResult<()> {
        if self.waits(SOON).is_some() {
            Err(conflict(NOT_YET))
        } else {
            Ok(())
        }
    }

    /// The order waits for the courier to give the parcel back, to be cancelled.
    fn cancelling(&self) -> bool {
        let wanted = matches!(&self.then, Some(t) if matches!(t.after, After::Cancel(_)));
        wanted && self.waits(PATIENCE).is_some()
    }

    /// What follows now that the courier answered, and whether it said yes.
    fn next(&self) -> Option<(Then, bool)> {
        let then = self.then.clone()?;
        let silent = self.waiting.is_none();
        match &then.after {
            After::Cancel(_) if self.status == "cancelled" => Some((then, true)),
            After::Book if silent && self.error.is_empty() => Some((then, true)),
            _ => silent.then_some((then, false)),
        }
    }

    /// Asks Integrations for `kind`, with what it needs.
    async fn ask(&mut self, tx: &mut Tx<'_>, kind: &str, mut with: Value) -> ApiResult<()> {
        for (k, v) in [
            ("status", "queued"),
            ("kind", kind),
            ("order", self.number.as_str()),
        ] {
            with[k] = json!(v);
        }
        let id = new_id();
        self.error.clear();
        tx.ask(ASK, &id, &with).await?;
        self.waiting = Some(Waiting {
            id,
            kind: kind.to_owned(),
            at: now_ms(),
        });
        self.save(tx).await
    }
}

/// Finds the parcels of an order.
fn of_order(org: &str, order: &str) -> Document {
    doc! { "orgId": org, "$or": [{ "_id": order }, { "orderId": order }] }
}

/* ------------------------------ what is sent ------------------------------- */

/// Whether an order can be given to a courier now, or why not.
fn ready(o: &Stored, d: &Detail, settings: &Settings) -> ApiResult<()> {
    let v = o.values();
    let why = if !settings.shipping.on {
        "Turn on booking couriers in the shop settings first."
    } else if d.test {
        "A test order is not sent."
    } else if !["pending", "paid", "packed"].contains(&s(v, "status")) {
        "The order was already sent or cancelled."
    } else if d.due(false) > 0 && !yes(v, "payOnDelivery") {
        "The order is not paid yet."
    } else {
        return Ok(());
    };
    Err(conflict(why))
}

fn first<'a>(a: &'a str, b: &'a str) -> &'a str {
    if a.is_empty() { b } else { a }
}

/// Whom the courier visits for an order (`v`), at `a`; or what is missing.
fn receiver(v: &Values, a: &Address) -> ApiResult<Value> {
    let name = first(&a.name, s(v, "customerName"));
    let phone = first(&a.phone, s(v, "phone"));
    let digits = phone.chars().filter(char::is_ascii_digit).count();
    let code = a.postal_code.trim();
    let missing: Vec<&str> = [
        ("a name", name.is_empty()),
        ("a phone number with at least 10 digits", digits < 10),
        ("the address", a.line1.is_empty()),
        ("the city", a.city.is_empty()),
        ("the state", a.region.is_empty()),
        ("the postal code", !(3..=10).contains(&code.len())),
    ]
    .into_iter()
    .filter(|(_, no)| *no)
    .map(|(what, _)| what)
    .collect();
    if !missing.is_empty() {
        let missing = missing.join(", ");
        return Err(conflict(format!(
            "The courier needs {missing}. Change the customer's details first."
        )));
    }
    Ok(json!({
        "name": name, "phone": phone, "email": s(v, "email"), "line1": a.line1, "line2": a.line2, "city": a.city,
        "state": a.region, "postcode": code, "country": a.country,
    }))
}

/// A product in a parcel, as Integrations wants it.
fn item(l: &Line) -> Value {
    json!({
        "name": l.title(), "sku": l.sku, "hsn": l.tax_code, "quantity": l.quantity, "price": money::major(l.price),
        "tax": money::major(l.tax_rate),
    })
}

/// What the courier collects at the door, minor units.
fn to_collect(o: &Stored, d: &Detail) -> i64 {
    if yes(o.values(), "payOnDelivery") {
        d.due(false)
    } else {
        0
    }
}

/* ------------------------------ what staff do ------------------------------ */

/// Asks the couriers what they want for an order's parcel. The answer comes a moment later.
pub async fn rates(
    records: &Records,
    org: &str,
    id: &str,
    n: usize,
    input: &Measure,
    actor: &Actor,
) -> ApiResult<Stored> {
    ask_prices(records, org, (id, n), input, None, actor).await
}

/// [`rates`], and what follows by itself.
async fn ask_prices(
    records: &Records,
    org: &str,
    (id, n): (&str, usize),
    input: &Measure,
    after: Option<After>,
    actor: &Actor,
) -> ApiResult<Stored> {
    let settings = Settings::of(records, org).await?;
    let o = tx::read(records, org, MODULE, id, MISSING).await?;
    let one = pack(&o.detail()?, n)?;
    let usual = size_of(records, org, &one.lines, &settings.shipping).await?;
    let size = input.over(usual)?;
    let (pickup, from) = warehouses::pickup(records, org, &one.warehouse, &settings).await?;
    in_tx!(records, org, actor, |tx| {
        let o = tx.live(MODULE, id, MISSING).await?;
        let d: Detail = o.detail()?;
        ready(&o, &d, &settings)?;
        let to = receiver(o.values(), &d.delivery)?;
        let mut p = Parcel::of(tx, &o, &pack(&d, n)?).await?;
        p.free()?;
        (p.rates, p.size, p.version) = (None, size, o.view.version);
        p.then = after.clone().map(|after| Then {
            after,
            by: actor.email.clone(),
        });
        let mut with = size.asked();
        with["toPostcode"] = to["postcode"].clone();
        with["fromPostcode"] = json!(from);
        with["pickup"] = json!(pickup);
        with["cod"] = money::major(share(&d, n, to_collect(&o, &d)));
        with["value"] = money::major(share(&d, n, d.total));
        p.ask(tx, "rates", with).await?;
        Ok(o)
    })
}

/// Books the parcel with the size its prices were asked for. Once: until it is cancelled, the order cannot be booked again.
pub async fn book(
    records: &Records,
    org: &str,
    id: &str,
    n: usize,
    input: &Book,
    actor: &Actor,
) -> ApiResult<Stored> {
    let settings = Settings::of(records, org).await?;
    let ours = records.currency(org);
    let o = tx::read(records, org, MODULE, id, MISSING).await?;
    let from = pack(&o.detail()?, n)?.warehouse;
    let (pickup, _) = warehouses::pickup(records, org, &from, &settings).await?;
    in_tx!(records, org, actor, |tx| {
        let o = tx.live(MODULE, id, MISSING).await?;
        let mut d: Detail = o.detail()?;
        ready(&o, &d, &settings)?;
        let to = receiver(o.values(), &d.delivery)?;
        let one = pack(&d, n)?;
        let mut p = Parcel::of(tx, &o, &one).await?;
        p.free()?;
        let prices = p.offer(o.view.version, &ours)?;
        let cod = share(&d, n, to_collect(&o, &d));
        let rate = chosen(prices, input.courier.as_deref(), cod > 0)?.clone();
        let mut with = p.size.asked();
        for (k, v) in [
            ("to", to),
            ("items", one.lines.iter().map(item).collect()),
            ("cod", money::major(cod)),
            ("value", money::major(share(&d, n, d.total))),
            ("orderDate", json!(o.view.created_at)),
            ("courier", json!(rate.courier)),
            ("pickup", json!(pickup)),
        ] {
            with[k] = v;
        }
        p.forget("asked");
        p.then = None;
        p.courier.clone_from(&rate.name);
        (p.price, p.currency) = (Some(rate.price), ours.clone());
        p.ask(tx, "book", with).await?;
        // The order is written too: somebody who cancels it in this moment has to look again.
        let note = p.named(&rate.name);
        d.event(tx, "parcel", "Asked a courier", &note);
        tx.save(MODULE, &o, o.values(), Some(&d), Save::Figure)
            .await
    })
}

/// Refuses what cannot be asked about a parcel as it is now; `whose` is the order or return.
fn open_to(p: &Parcel, what: Act, whose: &str) -> ApiResult<()> {
    let answers = matches!(what, Act::Retry | Act::Return);
    let why = match rank(&p.status) {
        0 => &format!("{whose} has no parcel at a courier."),
        9 => "This parcel has come to its end.",
        n if n > 1 && what == Act::Cancel => {
            "The courier already has the parcel: it cannot be called back here."
        }
        _ if answers && p.status != "failed-delivery" => {
            "The courier only asks this about a parcel that could not be delivered."
        }
        _ => return Ok(()),
    };
    Err(conflict(why))
}

/// Asks for a new label, where the parcel is, to call it back, or what to do with one that could not be delivered.
pub async fn act(
    records: &Records,
    org: &str,
    (id, n): (&str, usize),
    what: Act,
    tell: &Tell,
    actor: &Actor,
) -> ApiResult<Stored> {
    let tell = tell.checked()?;
    let answers = matches!(what, Act::Retry | Act::Return);
    in_tx!(records, org, actor, |tx| {
        let o = tx.live(MODULE, id, MISSING).await?;
        let mut p = Parcel::of(tx, &o, &pack(&o.detail()?, n)?).await?;
        open_to(&p, what, "This order")?;
        p.answered_last()?;
        p.then = None;
        if !answers {
            p.ask(tx, what.kind(), json!({})).await?;
            return Ok(o);
        }
        p.dealt = Some(Dealt {
            how: what.kind().to_owned(),
            note: tell.note.clone(),
            by: actor.email.clone(),
            at: now_ms(),
        });
        let with = json!({ "awb": p.awb, "note": tell.note, "date": tell.date });
        p.ask(tx, what.kind(), with).await?;
        let text = if what == Act::Retry {
            "Asked the courier to try again"
        } else {
            "Asked the courier to bring it back"
        };
        said(tx, &o, text, &p.named(&tell.note)).await
    })
}

/// Writes about its parcel on an order's timeline.
async fn said(tx: &mut Tx<'_>, o: &Stored, text: &str, note: &str) -> ApiResult<Stored> {
    let mut d: Detail = o.detail()?;
    d.event(tx, "parcel", text, note);
    tx.save(MODULE, o, o.values(), Some(&d), Save::Figure).await
}

/// Takes a parcel off the list of those that need somebody: the shop did what was to do.
pub async fn settle(
    records: &Records,
    org: &str,
    (id, n): (&str, usize),
    tell: &Tell,
    actor: &Actor,
) -> ApiResult<Stored> {
    let tell = tell.checked()?;
    in_tx!(records, org, actor, |tx| {
        let o = tx.live(MODULE, id, MISSING).await?;
        let mut p = Parcel::of(tx, &o, &pack(&o.detail()?, n)?).await?;
        if p.status.is_empty() {
            return Err(conflict("This order has no parcel at a courier."));
        }
        p.dealt = Some(Dealt {
            how: "done".into(),
            note: tell.note.clone(),
            by: actor.email.clone(),
            at: now_ms(),
        });
        p.save(tx).await?;
        said(tx, &o, "The parcel was dealt with", &p.named(&tell.note)).await
    })
}

/// What becomes of an order somebody wants to cancel, as far as its parcels go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallBack {
    /// No courier has anything of it: it can be cancelled.
    Free,
    /// The couriers were asked to give the parcels back.
    Asked,
    /// One gave its parcel back, another still has to answer.
    Waits,
}

/// Before an order is cancelled: asks the couriers to give its parcels back, when some wait for their courier.
pub async fn call_back(tx: &mut Tx<'_>, o: &Stored, input: &Cancel) -> ApiResult<CallBack> {
    let (mut given, mut waits, mut live) = (false, false, Vec::new());
    for mut p in Parcel::all(tx, o.id()).await? {
        if !p.live() {
            if p.then.take().is_some() {
                given = true;
                p.save(tx).await?;
            }
        } else if p.status == "asked" {
            return Err(conflict(
                "A courier is being booked at this moment. Wait for the answer, then cancel.",
            ));
        } else if rank(&p.status) > 1 {
            return Err(conflict(
                "The courier already has the parcel. Make a return when it is back.",
            ));
        } else if p.cancelling() {
            waits = true;
        } else {
            p.answered_last()?;
            live.push(p);
        }
    }
    if live.is_empty() && waits && !given {
        return Err(conflict(NOT_YET));
    }
    let asked = !live.is_empty();
    let input = Cancel {
        version: None,
        ..input.clone()
    };
    for mut p in live {
        p.then = Some(Then {
            after: After::Cancel(input.clone()),
            by: tx.actor.email.clone(),
        });
        p.ask(tx, Act::Cancel.kind(), json!({})).await?;
    }
    Ok(match (asked, waits) {
        (true, _) => CallBack::Asked,
        (false, true) => CallBack::Waits,
        (false, false) => CallBack::Free,
    })
}

/// What was asked for an order that changed counts no more: it may have other parcels now. Only for an order without a
/// parcel at a courier.
pub async fn forget_prices(tx: &mut Tx<'_>, order: &str) -> ApiResult<()> {
    let filter = doc! { "orgId": tx.org, "orderId": order, "n": { "$gt": 1_i64 } };
    tx.remove(COLL, filter).await
}

/// Refuses when a parcel of an order is with a courier, or is being booked there.
pub async fn none_on_its_way(tx: &mut Tx<'_>, order: &str) -> ApiResult<()> {
    if Parcel::all(tx, order).await?.iter().any(Parcel::live) {
        let why = "The order has a parcel at the courier. Cancel the parcel first.";
        return Err(conflict(why));
    }
    Ok(())
}

/* ------------------------------- what is heard ----------------------------- */

/// Answers and news from Integrations. Each may come more than once, late or in another order.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let Some(v) = ev.data.get("values").and_then(Value::as_object) else {
        return Ok(());
    };
    let portal = &records.def.id;
    let request = if ev.kind == ANSWERS {
        let source = ev.data.get("source").and_then(Value::as_str);
        let id = source.and_then(|s| s.strip_prefix(&format!("{portal}.{ASK}:")));
        if id.is_none() {
            return Ok(());
        }
        id
    } else if NEWS.contains(&ev.kind.as_str()) && s(v, "portal") == portal {
        None
    } else {
        return Ok(());
    };
    let heard = match request {
        Some(id) if s(v, "kind") == warehouses::KIND => {
            warehouses::answered(records, &ev.org_id, id, v).await
        }
        _ => hear(records, ev, request, v).await,
    };
    heard.map_err(|e| e.message)
}

async fn hear(
    records: &Records,
    ev: &Envelope,
    request: Option<&str>,
    v: &Values,
) -> ApiResult<()> {
    let org = ev.org_id.as_str();
    let settings = Settings::of(records, org).await?;
    let at = millis(&ev.occurred_at).unwrap_or_else(now_ms);
    let by = Actor {
        email: COURIER.into(),
        hops: ev.hops + 1,
    };
    let next: ApiResult<Option<(Parcel, Then)>> = in_tx!(records, org, &by, |tx| {
        let filter = doc! { "orgId": org, "number": s(v, "order") };
        let Some(d) = tx.find_one(COLL, filter).await? else {
            return Ok(None);
        };
        let old = Parcel::read(d)?;
        let mut p = old.clone();
        match request {
            Some(id) => p.answered(id, v, at),
            None => p.take(v, at),
        }
        let next = p.next();
        if let Some((then, false)) = &next {
            p.then = None;
            if then.after == After::Book {
                p.turn("failed", now_ms());
            } else {
                stays(tx, &p.order_id, &p.error, &settings).await?;
            }
        }
        if p != old {
            p.save(tx).await?;
        }
        if p.status != old.status {
            if p.back {
                back::tell(tx, &p, &settings).await?;
            } else if p.to.is_some() {
                gift::tell(tx, &p, &old, &settings).await?;
            } else {
                tell(tx, &p, &old, &settings).await?;
            }
        }
        Ok(next.filter(|n| n.1).map(|n| (p, n.0)))
    });
    let Some((heard, then)) = next? else {
        return Ok(());
    };
    let (id, n) = (heard.order_id.as_str(), heard.n);
    let who = Actor {
        email: then.by,
        hops: ev.hops + 1,
    };
    let done = match &then.after {
        After::Cancel(input) => steps::cancel(records, org, id, input, &who).await,
        After::Book => book(records, org, id, n, &Book::default(), &who).await,
    };
    match done {
        // Heard again later: what follows is still written on the parcel.
        Err(e) if e.status.is_server_error() => Err(e),
        Err(e) => in_tx!(records, org, &by, |tx| {
            let filter = doc! { "_id": &heard.id, "orgId": org };
            let Some(d) = tx.find_one(COLL, filter).await? else {
                return Ok(());
            };
            let mut p = Parcel::read(d)?;
            if p.then.take().is_none() {
                // The answer about another parcel of the order did it in this moment.
                return Ok(());
            }
            p.error.clone_from(&e.message);
            if then.after == After::Book {
                p.turn("failed", now_ms());
            } else {
                stays(tx, id, &e.message, &settings).await?;
            }
            p.save(tx).await
        }),
        Ok(_) => Ok(()),
    }
}

/// The order somebody wanted to cancel goes on: says why on its timeline, and to the team.
async fn stays(tx: &mut Tx<'_>, id: &str, why: &str, settings: &Settings) -> ApiResult<()> {
    let Some(o) = tx.maybe(MODULE, id).await? else {
        return Ok(());
    };
    let saved = said(tx, &o, "The order could not be cancelled", why).await?;
    let number = s(saved.values(), "number");
    let subject = format!("Order {number} could not be cancelled");
    notices::team(tx, settings, subject, vec![why.to_owned()], &saved).await
}

/// The order's own courier and tracking, as its parcel has them now.
fn track(tx: &Tx<'_>, values: &mut Values, p: &Parcel, old: &Parcel) {
    let gone = rank(&p.status) == 0;
    if gone && (old.awb.is_empty() || s(values, "trackingNumber") != old.awb) {
        return;
    }
    let known = tx.records.choices(tx.org, MODULE, "courier");
    let same = known
        .iter()
        .find(|(_, label)| label.eq_ignore_ascii_case(&p.courier));
    for (k, t) in [
        ("courier", same.map_or("", |(value, _)| value.as_str())),
        ("trackingNumber", p.awb.as_str()),
        ("trackingUrl", p.tracking_url.as_str()),
    ] {
        let t = Some(t).filter(|t| !t.is_empty());
        values.insert(k.into(), json!(t));
    }
}

/// How far each parcel of an order is.
fn stages(d: &Detail, p: &Parcel, others: &[Parcel]) -> Vec<Stage> {
    let far = |status: &str| match status {
        "booked" => 1,
        "delivered" => 3,
        other if rank(other) > 0 => 2,
        _ => 0,
    };
    let of = |pack: Pack| {
        let other = others.iter().find(|x| x.n == pack.n);
        let kept = if pack.n == p.n { Some(p) } else { other };
        let text = |f: fn(&Parcel) -> &String| kept.map(f).cloned().unwrap_or_default();
        Stage {
            far: kept.map_or(0, |x| far(&x.status)),
            courier: text(|x| &x.courier),
            awb: text(|x| &x.awb),
            url: text(|x| &x.tracking_url),
            pack,
        }
    };
    packs(d).into_iter().map(of).collect()
}

/// How far an order is with its parcels: as far as the one that is least far.
fn reached(stages: &[Stage]) -> &'static str {
    let least = stages.iter().map(|x| x.far).min();
    ["", "packed", "shipped", "delivered"][least.unwrap_or(0)]
}

/// Did every parcel of an order come back to the shop?
fn all_back(d: &Detail, p: &Parcel, others: &[Parcel]) -> bool {
    p.status == "returned"
        && packs(d).iter().all(|one| {
            let back = |x: &Parcel| x.n == one.n && x.status == "returned";
            back(p) || others.iter().any(back)
        })
}

/// Brings an order up to date with its parcel: its tracking, its status when that is a step forward, and its timeline.
async fn tell(tx: &mut Tx<'_>, p: &Parcel, old: &Parcel, settings: &Settings) -> ApiResult<()> {
    let Some(o) = tx.maybe(MODULE, &p.order_id).await? else {
        return Ok(());
    };
    let mut d: Detail = o.detail()?;
    let mut values = o.values().clone();
    let status = s(o.values(), "status").to_owned();
    if status != "cancelled" && p.n == 1 {
        track(tx, &mut values, p, old);
    }
    let mut others = Parcel::all(tx, &p.order_id).await?;
    others.retain(|x| x.id != p.id);
    let stages = stages(&d, p, &others);
    let to = reached(&stages);
    if status != "cancelled" {
        follow(tx, o.id(), COURIER, &stages).await?;
    }
    let owed = d.due(false) > 0 && !yes(&values, "payOnDelivery");
    let words = p.named(&p.words());
    let missed = p.status == "failed-delivery" && WAYS.contains(&status.as_str());
    let leaves = p.status == "out-for-delivery" && old.status != p.status && status != "delivered";
    // Communications can start a WhatsApp message with these two.
    if leaves {
        values.insert("outForDeliveryAt".into(), json!(now_iso()));
    }
    if missed {
        values.insert("deliveryFailedAt".into(), json!(now_iso()));
    }
    let back = steps::ahead(&status, "delivered") && all_back(&d, p, &others);
    let saved = if steps::ahead(&status, to) && !owed {
        steps::forward(tx, &o, values, to, &words, settings).await?
    } else {
        d.event(tx, "parcel", title(&p.status), &words);
        let how = if &values == o.values() {
            Save::Figure
        } else {
            Save::Change
        };
        tx.save(MODULE, &o, &values, Some(&d), how).await?
    };
    // The prices of the order's other parcels still count: only its tracking or status changed.
    for mut x in others {
        if x.version == o.view.version && saved.view.version != x.version {
            x.version = saved.view.version;
            x.save(tx).await?;
        }
    }
    if leaves {
        notices::arriving(tx, settings, &saved, d.due(false)).await?;
    }
    if missed {
        notices::not_delivered(tx, settings, &saved, d.due(false)).await?;
    }
    if ["failed-delivery", "returning", "returned", "lost"].contains(&p.status.as_str()) {
        let subject = format!("Parcel of order {}: {}", p.number, title(&p.status));
        let lines = pack(&d, p.n).map(|one| one.lines).unwrap_or_default();
        let text = format!("The courier says: {}.", title(&p.status));
        news::tell(tx, settings, (&saved, &d), &lines, &subject, &text).await?;
        let mut told = vec![words.clone()];
        if back {
            let closed = steps::came_back(tx, &saved, &words, settings).await?;
            told.push("The order was closed.".into());
            let d: Detail = closed.detail()?;
            if d.paid > d.refunded {
                told.push("It was paid: give the money back on the order's page.".into());
            }
        }
        notices::team(tx, settings, subject, told, &saved).await?;
    }
    Ok(())
}

/* ------------------------------- what is shown ----------------------------- */

/// Every parcel of an order with what is kept of it.
async fn kept(
    records: &Records,
    org: &str,
    order: &str,
    d: &Detail,
) -> ApiResult<Vec<(Pack, Parcel)>> {
    let found = own::some(records, COLL, of_order(org, order), 100).await?;
    let mut found: Vec<Parcel> = found
        .into_iter()
        .map(Parcel::read)
        .collect::<ApiResult<_>>()?;
    let mut of = |one: &Pack| {
        let at = found.iter().position(|p| p.n == one.n);
        at.map(|i| found.swap_remove(i)).unwrap_or_default()
    };
    Ok(packs(d)
        .into_iter()
        .map(|one| (one.clone(), of(&one)))
        .collect())
}

/// The parcels as the order's page and the tools show them, with what can be done now. Never none.
pub async fn view(
    records: &Records,
    org: &str,
    o: &Stored,
    d: &Detail,
    settings: &Settings,
) -> ApiResult<Vec<Value>> {
    let all = kept(records, org, o.id(), d).await?;
    let names = if all.iter().any(|(one, _)| !one.warehouse.is_empty()) {
        warehouses::names(records, org).await?
    } else {
        HashMap::new()
    };
    let mut out = Vec::new();
    for (one, p) in &all {
        let mut v = view_of(records, org, (o, d), (one, p), settings).await?;
        v["n"] = json!(one.n);
        v["number"] = json!(one.number(o));
        v["warehouse"] = json!(names.get(&one.warehouse));
        v["lines"] = one.lines.iter().map(line).collect();
        out.push(v);
    }
    Ok(out)
}

fn line(l: &Line) -> Value {
    json!({ "title": l.title(), "sku": l.sku, "quantity": l.quantity })
}

async fn view_of(
    records: &Records,
    org: &str,
    (o, d): (&Stored, &Detail),
    (one, p): (&Pack, &Parcel),
    settings: &Settings,
) -> ApiResult<Value> {
    let may = p.free().is_ok() && ready(o, d, settings).is_ok();
    let size = if may && p.version != o.view.version {
        size_of(records, org, &one.lines, &settings.shipping).await?
    } else {
        p.size
    };
    let mut v = shown(p, settings, o.view.version, may, size);
    v["collect"] = money::major(share(d, one.n, to_collect(o, d)));
    v["cancelling"] = json!(p.cancelling());
    v["can"]["answer"] = json!(p.status == "failed-delivery");
    Ok(v)
}

/// What a parcel of an order and one of a return show alike. `may`: it can be booked now.
fn shown(p: &Parcel, settings: &Settings, version: i64, may: bool, size: Size) -> Value {
    let waiting = p.waits(PATIENCE);
    let late = p.waiting.is_some() && waiting.is_none();
    let error = if late { NO_ANSWER } else { p.error.as_str() };
    let status = if late && p.status == "asked" {
        "failed"
    } else {
        p.status.as_str()
    };
    let prices = p.prices(version).filter(|_| may);
    let on = rank(status);
    let open = (1..9).contains(&on);
    json!({
        "on": settings.shipping.on, "status": status, "text": p.text, "courier": p.courier, "awb": p.awb,
        "trackingUrl": p.tracking_url, "labelUrl": p.label_url, "pickupAt": p.pickup_at, "eta": p.eta, "price": p.price,
        "currency": p.currency, "steps": p.steps, "error": error, "waiting": waiting, "size": size,
        "collect": 0, "prices": prices, "cancelling": false, "dealt": p.dealt,
        "can": {
            "rates": may, "book": prices.is_some_and(|r| !r.rates.is_empty()), "label": open, "track": open,
            "cancel": on == 1, "answer": false,
        },
    })
}

/// What a shopper sees of the parcels of an order.
pub struct Shown {
    /// The first parcel, nothing before it is booked.
    pub first: Value,
    /// All of them with what is in each, only when there are more than one.
    pub all: Vec<Value>,
    /// The order may still be cancelled.
    pub free: bool,
}

pub async fn for_shopper(records: &Records, org: &str, o: &Stored) -> ApiResult<Shown> {
    let all = kept(records, org, o.id(), &o.detail()?).await?;
    let cancelling = all.iter().any(|(_, p)| p.cancelling());
    let of = |p: &Parcel| {
        json!({
            "status": p.status, "courier": p.courier, "eta": p.eta, "steps": p.steps, "cancelling": cancelling,
        })
    };
    let called = |p: &Parcel| rank(&p.status) == 1 && p.waits(SOON).is_none();
    let may = match s(o.values(), "status") {
        "pending" | "paid" => all.iter().all(|(_, p)| called(p) || !p.live()),
        // Booking packs it; what the shop packed itself only the shop cancels.
        "packed" => all.iter().all(|(_, p)| called(p)),
        _ => false,
    };
    let first = all.first().map(|(_, p)| p);
    let first = first.filter(|p| rank(&p.status) > 0);
    let several = all.iter().filter(|_| all.len() > 1);
    let several = several.map(|(one, p)| {
        let mut v = of(p);
        if rank(&p.status) == 0 {
            v["status"] = json!("");
        }
        v["number"] = json!(one.number(o));
        v["lines"] = one.lines.iter().map(line).collect();
        v["trackingNumber"] = json!(p.awb);
        v["trackingUrl"] = json!(p.tracking_url);
        v
    });
    Ok(Shown {
        first: first.map_or(Value::Null, of),
        all: several.collect(),
        free: may && !cancelling,
    })
}
