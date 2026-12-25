//! Events on a fixed date: written by the team, opened for booking, filled, moved, cancelled, held. Who leads one and
//! its room are taken for as long as it is open for booking, like any appointment.

use crate::bookings::{self, Ask, By, Edit, Off, figure};
use crate::change;
use crate::cx::{Cx, DAY, HOUR, MINUTE, Read, Rec, Tx, amount, bad, iso, now, taken, values};
use crate::door;
use crate::notices::{Letter, new_key, page};
use crate::questions::{self, Question};
use crate::setup::Setup;
use crate::slots::{self, Busy};
use crate::types::{self, Room, TicketType, Waits};
use futures::{StreamExt, stream};
use mongodb::bson::{Bson, doc};
use portal_engine::brand::{contrast, is_hex_color};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::token_hash;
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

pub const MODULE: &str = "events";
pub const WAIT: &str = "waitlist";
const FANS: &str = "interests";

fn yes() -> bool {
    true
}
fn four() -> i64 {
    4
}
fn at_visit() -> String {
    "at-visit".into()
}

/// An event as the team writes it: times as the clock shows them where it happens.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Plan {
    pub title: String,
    /// A value of the organization's event categories.
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub description: String,
    /// Id of an uploaded picture.
    #[serde(default)]
    pub image: String,
    /// Who made the picture, as it is said under it.
    #[serde(default)]
    pub image_credit: String,
    /// When it starts there, such as 2027-03-28T18:30.
    pub start: String,
    /// How long it takes.
    pub minutes: i64,
    /// Id of the place.
    #[serde(default)]
    pub place: String,
    /// Id of the person who leads it.
    #[serde(default)]
    pub leader: String,
    /// Id of the room.
    #[serde(default)]
    pub room: String,
    /// Link to join online, only sent to people who booked.
    #[serde(default)]
    pub link: String,
    /// How many people fit.
    pub seats: i64,
    /// With fewer people when booking closes it is cancelled by itself; 0 for no such rule.
    #[serde(default)]
    pub min_guests: i64,
    /// Most people in one booking.
    #[serde(default = "four")]
    pub max_guests: i64,
    /// Price for one person.
    #[serde(default)]
    pub price: f64,
    /// What the event costs the organization. Only the team sees it.
    #[serde(default)]
    pub cost: f64,
    /// none, at-visit or before.
    #[serde(default = "at_visit")]
    pub payment: String,
    /// Booking closes this many hours before the start.
    #[serde(default)]
    pub closes_hours: i64,
    /// Id of the cancellation rules.
    #[serde(default)]
    pub policy: String,
    /// One question on each line; a * at its end asks for an answer.
    #[serde(default)]
    pub questions: String,
    /// Questions of a kind, after the lines above.
    #[serde(default)]
    pub asks: Vec<Question>,
    /// The team accepts each person before their place is sure.
    #[serde(default)]
    pub approval: bool,
    /// Good to know before it.
    #[serde(default)]
    pub prepare: String,
    /// Shown on the booking page.
    #[serde(default = "yes")]
    pub public: bool,
    /// On the booking page only for people who have its link: no list shows it.
    #[serde(default)]
    pub unlisted: bool,
    /// The last part of its address on the booking page, such as launch-party; empty for the usual one.
    #[serde(default, rename = "linkName")]
    pub link_name: String,
    /// Kinds of tickets, each with its own price and number. None: everybody pays the price above.
    #[serde(default)]
    pub types: Vec<TicketType>,
    /// The colour of its page, such as #0b63ce; empty: the organization's. It must be seen well on the background.
    #[serde(default)]
    pub colour: String,
    /// The background of its page: auto (as the visitor's device), light or dark; empty: the organization's.
    #[serde(default)]
    pub look: String,
    /// People who booked can write to each other, and see each other's first names.
    #[serde(default)]
    pub chat: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Detail {
    pub plan: Option<Plan>,
    /// People who wanted to hear of events like it have heard.
    pub told: bool,
    /// Whether enough people booked was looked at when booking closed.
    pub checked: bool,
    /// The bookings that calling the event off cancelled: they are told when it is opened again.
    pub off: Vec<String>,
    /// What the team wrote to everybody who booked, the newest last.
    pub said: Vec<Said>,
    /// How many people have booked each ticket type.
    pub sold: BTreeMap<String, i64>,
    /// How many of those who came were counted by opening the link to join, not by the team.
    pub joined: i64,
}

impl Detail {
    pub fn types(&self) -> &[TicketType] {
        self.plan.as_ref().map_or(&[], |p| &p.types)
    }
    pub fn sold(&self, ticket: &str) -> i64 {
        self.sold.get(ticket).copied().unwrap_or(0)
    }
}

/// One message to everybody who booked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Said {
    pub at: String,
    pub by: String,
    pub text: String,
    /// How many bookings got it.
    pub to: i64,
}

impl Plan {
    /// The plan as it is kept, with an id for each ticket type; `old` is what it was before.
    pub fn ready(&self, old: &[TicketType]) -> ApiResult<Self> {
        Ok(Self {
            types: types::ready(&self.types, self.seats, old)?,
            asks: questions::ready(&self.asks)?,
            ..self.clone()
        })
    }

    fn values(&self, setup: &Setup) -> ApiResult<crate::cx::Values> {
        let zone = setup.zone_of(&self.place);
        let start = zone.parse(&self.start);
        let start =
            start.ok_or_else(|| bad("start", "Use a date and time like 2027-03-28T18:30."))?;
        for (field, n, least, most) in [
            ("minutes", self.minutes, 5, 20_160),
            ("seats", self.seats, 1, 100_000),
            ("minGuests", self.min_guests, 0, self.seats),
            ("maxGuests", self.max_guests, 1, 100),
            ("closesHours", self.closes_hours, 0, 720),
        ] {
            if !(least..=most).contains(&n) {
                return Err(bad(
                    field,
                    format!("Use a whole number from {least} to {most}."),
                ));
            }
        }
        if self.cost < 0.0 {
            return Err(bad("cost", "Use an amount from 0."));
        }
        for (field, id, kinds) in [
            ("leader", &self.leader, "person"),
            ("room", &self.room, "room"),
        ] {
            let fits = setup
                .resources
                .get(id)
                .is_some_and(|r| r.v.s("kind") == kinds);
            if !id.is_empty() && !fits {
                return Err(bad(field, "Choose from your team and rooms."));
            }
        }
        if !(self.link_name.is_empty() || names_page(&self.link_name)) {
            return Err(bad(
                "linkName",
                "Use 3 to 60 small letters, digits and hyphens, such as launch-party.",
            ));
        }
        if !self.place.is_empty() && setup.place(&self.place).is_none() {
            return Err(bad("place", "Choose one of your places."));
        }
        let room = setup
            .resources
            .get(&self.room)
            .map_or(0, |r| r.v.n("seats"));
        if room > 0 && self.seats > room {
            return Err(bad("seats", format!("This room is for {room} people.")));
        }
        dress(&self.colour, &self.look)?;
        crate::cx::text("imageCredit", &self.image_credit, 200)?;
        let some = |t: &str| Some(t.trim().to_owned()).filter(|t| !t.is_empty());
        Ok(values(json!({
            "title": self.title, "category": some(&self.category), "description": some(&self.description),
            "image": some(&self.image).map(|id| json!({ "id": id })), "imageCredit": some(&self.image_credit).filter(|_| !self.image.is_empty()), "startsAt": iso(start),
            "endsAt": iso(start + self.minutes * MINUTE), "timeZone": zone.name, "place": some(&self.place),
            "leader": some(&self.leader), "room": some(&self.room), "link": some(&self.link), "seats": self.seats,
            "minGuests": Some(self.min_guests).filter(|n| *n > 0), "maxGuests": self.max_guests, "price": types::from_price(&self.types).unwrap_or(self.price), "cost": Some(self.cost).filter(|n| *n > 0.0),
            "payment": self.payment, "closesAt": iso(start - self.closes_hours * HOUR), "policy": some(&self.policy),
            "questions": some(&self.questions), "prepare": some(&self.prepare), "public": self.public,
            "unlisted": self.unlisted, "approval": self.approval, "linkName": some(&self.link_name),
            "colour": some(&self.colour), "look": some(&self.look), "chat": self.chat,
        })))
    }
}

/// The backgrounds of a page: light and dark.
const PAPER: [&str; 2] = ["#ffffff", "#121212"];
/// How much a button must stand out from the background (WCAG 1.4.11).
const SEEN: f64 = 3.0;

/// Checks the colours of an event's page. With no background of its own the page may be light or dark, so the colour has
/// to be seen on both. The text on it is black or white, whichever is easier to read.
fn dress(colour: &str, look: &str) -> ApiResult<()> {
    let paper = match look {
        "" | "auto" => &PAPER[..],
        "light" => &PAPER[..1],
        "dark" => &PAPER[1..],
        _ => return Err(bad("look", "Choose one of the options.")),
    };
    if colour.is_empty() {
        return Ok(());
    }
    if colour.len() != 7 || !is_hex_color(colour) {
        return Err(bad("colour", "Use a colour like #0b63ce."));
    }
    if paper.iter().any(|p| contrast(colour, p) < SEEN) {
        return Err(bad(
            "colour",
            "This colour is hard to see on the background. Use a stronger one, or choose a light or dark background.",
        ));
    }
    Ok(())
}

/// Can this be the name of a page? An id of an event is never one.
fn names_page(name: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    let id = name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit());
    (3..=60).contains(&name.len())
        && name.bytes().all(plain)
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !id
}

/// Keeps the name of a page for one event, whoever else wants it at the same time.
async fn name_page(tx: &mut Tx<'_>, name: &str, event: &str) -> ApiResult<()> {
    if name.is_empty() {
        return Ok(());
    }
    tx.lock(&[format!("page:{name}")]).await?;
    let others = doc! { "values.linkName": name, "_id": { "$ne": event } };
    if tx.recs(MODULE, others, doc! {}).await?.is_empty() {
        return Ok(());
    }
    Err(bad(
        "linkName",
        "Another event has this name. Choose another one.",
    ))
}

/// The address of its page: its own name, or its id.
pub fn address(event: &Rec) -> &str {
    match event.v.s("linkName") {
        "" => &event.id,
        name => name,
    }
}

/// The id of the event whose page has this name; what is no name of a page is an id already.
pub async fn named(cx: Cx<'_>, name: &str) -> ApiResult<String> {
    if !names_page(name) {
        return Ok(name.to_owned());
    }
    let found = cx
        .find(MODULE, doc! { "values.linkName": name }, doc! {})
        .await?;
    Ok(found.first().map_or(name, |e| &e.id).to_owned())
}

/// Stops new bookings and lets the page stay, or takes them again. Who waits hears of free places once it is open.
pub async fn close(cx: Cx<'_>, setup: &Setup, id: &str, closed: bool) -> ApiResult<Rec> {
    change!(cx, |tx| {
        tx.lock(&[guard(id)]).await?;
        let mut rec = tx.rec(MODULE, id).await?;
        if rec.v.s("status") != "published" {
            return Err(taken("This event is not open for booking."));
        }
        rec.v.insert("closed".into(), closed.into());
        let rec = tx.save::<Value>(MODULE, &rec, None).await?;
        offer(tx, setup, id).await?;
        Ok(rec)
    })
}

/// Who leads it and its room.
pub fn crew(event: &Rec) -> Vec<String> {
    let ids = ["leader", "room"].map(|k| event.v.s(k).to_owned());
    ids.into_iter().filter(|id| !id.is_empty()).collect()
}

fn guard(id: &str) -> String {
    format!("event:{id}")
}

/// Takes the leader and the room for the time of the event.
async fn occupy(tx: &mut Tx<'_>, setup: &Setup, event: &Rec) -> ApiResult<()> {
    let things = crew(event);
    tx.lock(&things).await?;
    slots::release(tx, &event.id).await?;
    let (from, until) = (event.v.at("startsAt"), event.v.at("endsAt"));
    if let Some(b) = slots::busy_in(tx, &things, from, until).await?.first() {
        let name = setup.resources.get(&b.thing).map_or("", |r| r.v.s("name"));
        return Err(taken(format!("{name} is already booked at that time.")));
    }
    for thing in things {
        let row = Busy {
            thing,
            from,
            until,
            key: guard(&event.id),
            seats: event.v.n("seats"),
            by: event.id.clone(),
        };
        row.take(tx).await?;
    }
    Ok(())
}

pub async fn create(cx: Cx<'_>, setup: &Setup, plan: &Plan, series: &str) -> ApiResult<Rec> {
    let mut v = plan.values(setup)?;
    let plan = plan.ready(&[])?;
    v.insert("status".into(), "draft".into());
    if !series.is_empty() {
        v.insert("series".into(), series.into());
    }
    let detail = Detail {
        plan: Some(plan),
        ..Detail::default()
    };
    change!(cx, |tx| {
        name_page(tx, v.s("linkName"), "").await?;
        tx.new_rec(MODULE, &v, &detail).await
    })
}

/// The bookings of an event that hold a place.
async fn booked(cx: Cx<'_>, event: &str) -> ApiResult<Vec<Rec>> {
    let live = doc! { "values.event": event, "values.status": { "$in": ["pending", "confirmed"] } };
    cx.find(bookings::MODULE, live, doc! { "createdAt": 1 })
        .await
}

/// Writes to everybody who booked: each one finds it on their booking and can answer there. People who cancelled are left
/// out. The same words again within ten minutes are a second click, not a second message.
pub async fn say(cx: Cx<'_>, setup: &Setup, id: &str, text: &str) -> ApiResult<Rec> {
    let text = crate::cx::text("text", text, 2000)?;
    if text.is_empty() {
        return Err(bad("text", "Write a message."));
    }
    let of = doc! { "values.event": id, "values.status": { "$in": ["pending", "confirmed", "completed"] } };
    let all = cx
        .find(bookings::MODULE, of, doc! { "createdAt": 1 })
        .await?;
    let to = i64::try_from(all.len()).unwrap_or(0);
    change!(cx, |tx| {
        let rec = tx.rec(MODULE, id).await?;
        let mut detail: Detail = rec.detail()?;
        if all.is_empty() {
            return Err(taken("Nobody has booked this event yet."));
        }
        let soon = iso(now() - 10 * MINUTE);
        if detail.said.iter().any(|s| s.text == text && s.at > soon) {
            return Err(taken("This message was sent a moment ago."));
        }
        let over = detail.said.len().saturating_sub(49);
        detail.said.drain(..over);
        detail.said.push(Said {
            at: iso(now()),
            by: cx.who.email.clone(),
            text: text.clone(),
            to,
        });
        tx.save(MODULE, &rec, Some(&detail)).await
    })?;
    let text = &text;
    let told = each(all, |b| async move {
        door::say(cx, setup, &b.id, By::Team, &cx.who.email, text).await
    });
    if let Err(e) = told.await {
        tracing::warn!(error = %e.message, event = id, "a message did not reach everybody");
        return Err(taken(
            "Not everybody could be told. Look at the bookings, and write to those who miss the message.",
        ));
    }
    cx.get(MODULE, id).await
}

/// Runs `act` for many records, a few at a time. The first problem is the answer; the others still happen.
pub async fn each<T, F, Fut>(all: Vec<T>, act: F) -> ApiResult<usize>
where
    F: Fn(T) -> Fut,
    Fut: Future<Output = ApiResult<()>>,
{
    let n = all.len();
    let done: Vec<ApiResult<()>> = stream::iter(all)
        .map(act)
        .buffer_unordered(4)
        .collect()
        .await;
    done.into_iter().collect::<ApiResult<Vec<()>>>()?;
    Ok(n)
}

/// Saves what the team changed. A new time or place moves everybody who booked and tells them.
pub async fn update(
    cx: Cx<'_>,
    setup: &Setup,
    id: &str,
    version: i64,
    plan: &Plan,
) -> ApiResult<Rec> {
    let old: Detail = cx.get(MODULE, id).await?.detail()?;
    let new = plan.values(setup)?;
    let plan = &plan.ready(old.types())?;
    let (rec, moved, joins) = change!(cx, |tx| {
        tx.lock(&[guard(id)]).await?;
        let mut rec = tx.rec(MODULE, id).await?;
        if rec.version != version {
            return Err(ApiError::conflict(rec.view().json()));
        }
        if !matches!(rec.v.s("status"), "draft" | "published") {
            return Err(taken("This event is over or cancelled."));
        }
        name_page(tx, &plan.link_name, id).await?;
        if plan.seats < rec.v.n("booked") {
            return Err(bad(
                "seats",
                format!("{} people have booked already.", rec.v.n("booked")),
            ));
        }
        let was = rec.v.clone();
        let other = |keys: &[&str]| {
            keys.iter()
                .any(|k| was.get(*k) != new.get(*k).filter(|x| !x.is_null()).or(Some(&Value::Null)))
        };
        rec.v.extend(new.clone());
        let mut detail: Detail = rec.detail()?;
        types::may_change(&detail, &plan.types, &wished(tx, id).await?)?;
        detail.plan = Some(plan.clone());
        let open = rec.v.s("status") == "published";
        if open && other(&["startsAt", "endsAt", "leader", "room", "seats"]) {
            occupy(tx, setup, &rec).await?;
        }
        let moved = open && other(&["startsAt", "place"]);
        let joins = open && !moved && other(&["link"]);
        let rec = tx.save(MODULE, &rec, Some(&detail)).await?;
        if open {
            offer(tx, setup, id).await?;
        }
        Ok((rec, moved, joins))
    })?;
    if moved {
        let all = booked(cx, id).await?;
        let rec = &rec;
        each(all, |b| async move {
            bookings::follow(cx, setup, &b.id, rec).await
        })
        .await?;
    }
    if joins {
        let new = Edit {
            link: Some(rec.v.s("link").to_owned()),
            ..Edit::default()
        };
        let new = &new;
        each(booked(cx, id).await?, |b| async move {
            bookings::edit(cx, setup, &b.id, new).await.map(|_| ())
        })
        .await?;
    }
    Ok(rec)
}

/// Opens an event for booking: a draft, or one that was cancelled. People who wanted to hear of it do.
pub async fn publish(cx: Cx<'_>, setup: &Setup, id: &str) -> ApiResult<Rec> {
    let rec = change!(cx, |tx| {
        let mut rec = tx.rec(MODULE, id).await?;
        if !matches!(rec.v.s("status"), "draft" | "cancelled") {
            return Err(taken("This event is open already, or over."));
        }
        if rec.v.at("startsAt") <= now() {
            return Err(bad("start", "Choose a time that is still to come."));
        }
        occupy(tx, setup, &rec).await?;
        rec.v.insert("status".into(), "published".into());
        rec.v.insert("closed".into(), Value::Bool(false));
        rec.v.insert("cancelReason".into(), Value::Null);
        rec.v.insert("cancelNote".into(), Value::Null);
        tx.save::<Value>(MODULE, &rec, None).await
    })?;
    tell_fans(cx, setup, &rec).await?;
    tell_back(cx, setup, &rec).await?;
    Ok(rec)
}

/// An event that is open again tells the people whose bookings its call-off cancelled, once. They book again.
async fn tell_back(cx: Cx<'_>, setup: &Setup, event: &Rec) -> ApiResult<()> {
    let off = event.detail::<Detail>()?.off;
    if off.is_empty() {
        return Ok(());
    }
    let mark = doc! { "_id": &event.id, "orgId": cx.org };
    let none = doc! { "$set": { "detail.off": Vec::<String>::new() } };
    cx.coll(MODULE).update_one(mark, none).await?;
    let link = page(cx.org, &format!("/e/{}", event.id));
    let when = Setup::when(&setup.zone_of(event.v.s("place")), event.v.at("startsAt"));
    let (link, when) = (&link, &when);
    each(off, |id| async move {
        let Ok(b) = cx.get(bookings::MODULE, &id).await else {
            return Ok(());
        };
        if b.v.s("status") != "cancelled" || b.v.s("event") != event.id {
            return Ok(());
        }
        let letter = Letter {
            kind: "interest",
            subject: format!("Back on: {}", event.v.s("title")),
            name: b.v.s("name").to_owned(),
            lines: vec!["The event takes place after all. Your booking was cancelled when it was called off, so please book again if you still want to come.".into()],
            rows: vec![("When", when.clone())],
            link: Some(("Book again", link.clone())),
            secret: true,
            ..Letter::default()
        };
        change!(cx, |tx| letter.send(tx, setup, b.v.s("email"), b.v.s("phone")).await)
    })
    .await
    .map(|_| ())
}

/// Calls an event off: everyone who booked gets all their money back and hears why.
pub async fn cancel(
    cx: Cx<'_>,
    setup: &Setup,
    id: &str,
    by: By,
    reason: &str,
    note: &str,
) -> ApiResult<Rec> {
    let rec = change!(cx, |tx| {
        let mut rec = tx.rec(MODULE, id).await?;
        if !matches!(rec.v.s("status"), "draft" | "published") {
            return Err(taken("This event is over or cancelled."));
        }
        rec.v.insert("status".into(), "cancelled".into());
        rec.v.insert(
            "cancelReason".into(),
            Some(reason).filter(|r| !r.is_empty()).into(),
        );
        rec.v.insert(
            "cancelNote".into(),
            Some(note.trim()).filter(|r| !r.is_empty()).into(),
        );
        slots::release(tx, id).await?;
        tx.save::<Value>(MODULE, &rec, None).await
    })?;
    let off = Off {
        by,
        reason,
        note,
        back: None,
    };
    let all = booked(cx, id).await?;
    let ids: Vec<&str> = all.iter().map(|b| b.id.as_str()).collect();
    let mark = doc! { "_id": id, "orgId": cx.org };
    cx.coll(MODULE)
        .update_one(mark, doc! { "$set": { "detail.off": ids } })
        .await?;
    each(all, |b| async move {
        bookings::cancel(cx, setup, &b.id, off).await.map(|_| ())
    })
    .await?;
    let on_list = doc! { "values.event": id, "values.status": { "$in": ["waiting", "offered"] } };
    let waiting = cx.find(WAIT, on_list, doc! {}).await?;
    let title = rec.v.s("title");
    each(waiting, |w| async move {
        change!(cx, |tx| {
            let mut w = tx.rec(WAIT, &w.id).await?;
            w.v.insert("status".into(), "left".into());
            tx.save::<Value>(WAIT, &w, None).await?;
            let letter = Letter {
                kind: "waitlist",
                subject: format!("Cancelled: {title}"),
                name: w.v.s("name").to_owned(),
                lines: vec!["The event you were waiting for does not take place.".into()],
                ..Letter::default()
            };
            letter.send(tx, setup, w.v.s("email"), w.v.s("phone")).await
        })
    })
    .await?;
    // Nobody waits any more, whatever the figures said while all this happened.
    let filter = doc! { "_id": id, "orgId": cx.org };
    let none = doc! { "$set": { "values.waiting": 0_i64 } };
    cx.coll(MODULE).update_one(filter, none).await?;
    cx.get(MODULE, id).await
}

/// The event took place: every booking is done, or its people did not come.
pub async fn complete(cx: Cx<'_>, id: &str) -> ApiResult<Rec> {
    let rec = cx.get(MODULE, id).await?;
    if rec.v.s("status") != "published" || rec.v.at("startsAt") > now() {
        return Err(taken("Only an event that has started can be closed."));
    }
    let sure = doc! { "values.event": id, "values.status": "confirmed" };
    let all = cx.find(bookings::MODULE, sure, doc! {}).await?;
    each(all, |b| async move {
        bookings::finish(cx, &b.id, None).await.map(|_| ())
    })
    .await?;
    change!(cx, |tx| {
        let mut rec = tx.rec(MODULE, id).await?;
        rec.v.insert("status".into(), "completed".into());
        tx.save::<Value>(MODULE, &rec, None).await
    })
}

/// The same event again on another date, as a draft.
pub async fn copy(cx: Cx<'_>, setup: &Setup, id: &str, start: &str) -> ApiResult<Rec> {
    let detail: Detail = cx.get(MODULE, id).await?.detail()?;
    let plan = detail
        .plan
        .ok_or_else(|| ApiError::not_found("No such event."))?;
    create(
        cx,
        setup,
        &Plan {
            start: start.to_owned(),
            // The first one keeps its name.
            link_name: String::new(),
            ..plan
        },
        "",
    )
    .await
}

/// Places that are offered to people on the waiting list and still kept for them.
async fn offered(tx: &mut Tx<'_>, event: &str) -> ApiResult<Vec<Rec>> {
    let open = doc! { "values.event": event, "values.status": "offered", "values.offeredUntil": { "$gt": iso(now()) } };
    tx.recs(WAIT, open, doc! {}).await
}

/// The ticket types people on the waiting list want, those with an offer too.
async fn wished(tx: &mut Tx<'_>, event: &str) -> ApiResult<Vec<String>> {
    let open = doc! { "values.event": event, "values.status": { "$in": ["waiting", "offered"] } };
    let all = tx.recs(WAIT, open, doc! {}).await?;
    Ok(all.iter().map(types::wanted).collect())
}

/// Adds `by` people to what is booked of an event and of the ticket they have. The event's guard is held.
pub async fn count(tx: &mut Tx<'_>, event: &str, ticket: &str, by: i64) -> ApiResult<()> {
    figure(tx, MODULE, event, "booked", by).await?;
    if ticket.is_empty() {
        return Ok(());
    }
    let of = doc! { "_id": event, "orgId": tx.cx.org };
    let path = format!("detail.sold.{ticket}");
    tx.set(MODULE, of, doc! { "$inc": { path: by } }, false)
        .await
        .map(|_| ())
}

/// A place somebody can have at an event.
pub struct Seat {
    pub event: Rec,
    pub start: i64,
    pub end: i64,
    /// The ticket they get, when the event has several types.
    pub ticket: Option<TicketType>,
}

/// Checks that an event takes these people, with its guard held.
pub async fn seat(tx: &mut Tx<'_>, ask: &Ask) -> ApiResult<Seat> {
    tx.lock(&[guard(&ask.event)]).await?;
    let event = tx.rec(MODULE, &ask.event).await?;
    let v = &event.v;
    let (start, end, closes) = (v.at("startsAt"), v.at("endsAt"), v.at("closesAt"));
    if v.s("status") != "published" {
        return Err(taken("This event cannot be booked."));
    }
    let shut = v.on("closed") || (closes > 0 && now() >= closes);
    if now() >= start || (!ask.team && ask.offer.is_empty() && shut) {
        return Err(taken("Booking for this event has closed."));
    }
    if !ask.team && ask.guests > v.n("maxGuests") {
        return Err(bad(
            "guests",
            format!("Book for at most {}.", v.n("maxGuests")),
        ));
    }
    let mut kept = offered(tx, &event.id).await?;
    let mine = kept.iter().find(|w| w.id == ask.offer);
    let mine = mine.map(types::wanted).unwrap_or_default();
    kept.retain(|w| w.id != ask.offer);
    let room = Room::of(&event, &kept)?;
    let all = event.detail::<Detail>()?;
    let given = if ask.ticket.is_empty() {
        &mine
    } else {
        &ask.ticket
    };
    let ticket = types::pick(all.types(), given)?.cloned();
    if let Some(t) = &ticket
        && !(t.on || ask.team || mine == t.id)
    {
        return Err(bad("ticketType", "This ticket is not on sale."));
    }
    let left = room.left_of(ticket.as_ref().map_or("", |t| &t.id));
    if left < ask.guests {
        let mut full = taken(full(left, ticket.as_ref()));
        full.extra = Some(("left", json!(left)));
        return Err(full);
    }
    Ok(Seat {
        event,
        start,
        end,
        ticket,
    })
}

/// Says how many places are left when they are too few.
fn full(left: i64, ticket: Option<&TicketType>) -> String {
    match (left, ticket) {
        (0, None) => "This event is full.".into(),
        (_, None) => format!("Only {left} places are left."),
        (0, Some(t)) => format!("There are no {} tickets left.", t.name),
        (_, Some(t)) => format!("Only {left} {} tickets are left.", t.name),
    }
}

/// An offer was taken up.
pub async fn took_offer(tx: &mut Tx<'_>, id: &str) -> ApiResult<()> {
    if id.is_empty() {
        return Ok(());
    }
    leave(tx, id, "booked").await
}

async fn leave(tx: &mut Tx<'_>, id: &str, status: &str) -> ApiResult<()> {
    let mut w = tx.rec(WAIT, id).await?;
    if !matches!(w.v.s("status"), "waiting" | "offered") {
        return Err(taken("This place in the list is gone."));
    }
    w.v.insert("status".into(), status.into());
    tx.save::<Value>(WAIT, &w, None).await?;
    figure(tx, MODULE, w.v.s("event"), "waiting", -1).await
}

/// Offers free places to whoever waits longest and fits in. The event's guard is held.
pub async fn offer(tx: &mut Tx<'_>, setup: &Setup, event: &str) -> ApiResult<()> {
    let rec = tx.rec(MODULE, event).await?;
    let shut = rec.v.s("status") != "published" || rec.v.on("closed");
    if shut || rec.v.at("startsAt") <= now() {
        return Ok(());
    }
    let mut kept = offered(tx, event).await?;
    let all: Detail = rec.detail()?;
    let on = |id: &str| id.is_empty() || all.types().iter().any(|t| t.id == id && t.on);
    let waiting = doc! { "values.event": event, "values.status": "waiting" };
    for mut w in tx
        .recs(WAIT, waiting, doc! { "createdAt": 1, "_id": 1 })
        .await?
    {
        let guests = w.v.n("guests");
        let ticket = types::wanted(&w);
        if !on(&ticket) || guests > Room::of(&rec, &kept)?.left_of(&ticket) {
            continue;
        }
        let until = (now() + setup.settings.offer_hours * HOUR).min(rec.v.at("startsAt"));
        w.v.insert("status".into(), "offered".into());
        w.v.insert("offeredUntil".into(), iso(until).into());
        let mut keys = Vec::new();
        let key = new_key(&mut keys);
        let w = tx.save(WAIT, &w, Some(&Waits { keys, ticket })).await?;
        kept.push(w.clone());
        let zone = setup.zone_of(rec.v.s("place"));
        let letter = Letter {
            kind: "waitlist",
            subject: format!("A place is free: {}", rec.v.s("title")),
            name: w.v.s("name").to_owned(),
            lines: vec![format!(
                "It is kept for you until {}. After that the next one gets it.",
                Setup::when(&zone, until)
            )],
            rows: vec![
                ("When", Setup::when(&zone, rec.v.at("startsAt"))),
                ("Ticket", w.v.s("ticketType").to_owned()),
                ("People", guests.to_string()),
            ],
            link: Some((
                "Book this place",
                page(tx.cx.org, &format!("/e/{event}#{key}")),
            )),
            secret: true,
            ..Letter::default()
        };
        letter
            .send(tx, setup, w.v.s("email"), w.v.s("phone"))
            .await?;
    }
    Ok(())
}

/// The waiting list entry whose offer `key` opens.
pub async fn offer_of(cx: Cx<'_>, key: &str) -> ApiResult<Rec> {
    let open = doc! { "detail.keys": token_hash(key), "values.status": "offered", "values.offeredUntil": { "$gt": iso(now()) } };
    let found = cx.find(WAIT, open, doc! {}).await?;
    found
        .into_iter()
        .next()
        .ok_or_else(|| taken("This offer has run out. You can join the waiting list again."))
}

/// Puts somebody on the waiting list of a full event. Answers their place in it.
pub async fn wait(cx: Cx<'_>, setup: &Setup, ask: &Ask) -> ApiResult<(Rec, usize)> {
    let name = crate::cx::text("name", &ask.name, 200)?;
    if name.is_empty() {
        return Err(bad("name", "Tell us your name."));
    }
    change!(cx, |tx| {
        match seat(tx, ask).await {
            Ok(_) => return Err(taken("There is a place for you. Book it now.")),
            Err(e) if matches!(&e.extra, Some(("left", _))) => {}
            Err(e) => return Err(e),
        }
        let event = tx.rec(MODULE, &ask.event).await?;
        let all: Detail = event.detail()?;
        let ticket = types::pick(all.types(), &ask.ticket)?;
        if let Some(t) = ticket.filter(|t| t.seats < ask.guests) {
            return Err(bad(
                "guests",
                format!("There are only {} of them.", t.seats),
            ));
        }
        let of = ticket.map_or("", |t| &t.id);
        let list =
            doc! { "values.event": &ask.event, "values.status": { "$in": ["waiting", "offered"] } };
        let mut list = tx
            .recs(WAIT, list, doc! { "createdAt": 1, "_id": 1 })
            .await?;
        // There is one line for each ticket type.
        list.retain(|w| types::wanted(w) == of);
        if let Some(i) = list.iter().position(|w| w.v.s("email") == ask.email) {
            return Ok((list[i].clone(), i + 1));
        }
        if list.len() >= 500 {
            return Err(taken("The waiting list is full."));
        }
        let v = values(json!({
            "name": name, "email": ask.email, "phone": ask.phone, "event": ask.event, "guests": ask.guests, "status": "waiting",
            "ticketType": ticket.map(|t| t.name.as_str()),
        }));
        let detail = Waits {
            ticket: of.to_owned(),
            ..Waits::default()
        };
        let rec = tx.new_rec(WAIT, &v, &detail).await?;
        figure(tx, MODULE, &ask.event, "waiting", 1).await?;
        let letter = Letter {
            kind: "waitlist",
            subject: format!("You are on the waiting list: {}", event.v.s("title")),
            name: name.clone(),
            lines: vec![format!(
                "You are number {}. We write to you when a place comes free.",
                list.len() + 1
            )],
            rows: vec![
                (
                    "When",
                    Setup::when(&setup.zone_of(event.v.s("place")), event.v.at("startsAt")),
                ),
                ("Ticket", ticket.map(|t| t.name.clone()).unwrap_or_default()),
            ],
            ..Letter::default()
        };
        letter.send(tx, setup, &ask.email, &ask.phone).await?;
        Ok((rec, list.len() + 1))
    })
}

/// Takes somebody off the waiting list; what was kept for them goes to the next one.
pub async fn unwait(cx: Cx<'_>, setup: &Setup, id: &str) -> ApiResult<()> {
    change!(cx, |tx| {
        let event = tx.rec(WAIT, id).await?.v.s("event").to_owned();
        tx.lock(&[guard(&event)]).await?;
        leave(tx, id, "left").await?;
        offer(tx, setup, &event).await
    })
}

/// Somebody wants to hear about one event, or about every new one of a category (or of all).
pub async fn follow(
    cx: Cx<'_>,
    name: &str,
    email: &str,
    event: &str,
    category: &str,
) -> ApiResult<()> {
    if !is_email(email) {
        return Err(bad(
            "email",
            "Enter an email address like name@example.com.",
        ));
    }
    let known = cx.r.offered(cx.org, FANS, "category");
    if !category.is_empty() && !known.iter().any(|(v, _)| v == category) {
        return Err(bad("category", "Choose one of the options."));
    }
    change!(cx, |tx| {
        tx.lock(&[format!("fan:{email}")]).await?;
        let of = |id: &str| {
            if id.is_empty() {
                Bson::Null
            } else {
                Bson::from(id)
            }
        };
        let same = doc! { "values.email": email, "values.active": true, "values.event": of(event), "values.category": of(category) };
        if !tx.recs(FANS, same, doc! {}).await?.is_empty() {
            return Ok(());
        }
        if !event.is_empty() {
            tx.rec(MODULE, event).await?;
            figure(tx, MODULE, event, "interested", 1).await?;
        }
        let v = values(
            json!({ "name": name, "email": email, "event": event, "category": category, "active": true }),
        );
        tx.new_rec(FANS, &v, &json!({ "keys": [] }))
            .await
            .map(|_| ())
    })
}

/// Their link in a message: no more news.
pub async fn unfollow(cx: Cx<'_>, key: &str) -> ApiResult<()> {
    let mine = cx
        .find(FANS, doc! { "detail.keys": token_hash(key) }, doc! {})
        .await?;
    let Some(one) = mine.first() else {
        return Err(ApiError::not_found("This link does not work any more."));
    };
    let all = cx
        .find(
            FANS,
            doc! { "values.email": one.v.s("email"), "values.active": true },
            doc! {},
        )
        .await?;
    each(all, |f| async move {
        change!(cx, |tx| {
            let mut f = tx.rec(FANS, &f.id).await?;
            f.v.insert("active".into(), Value::Bool(false));
            tx.save::<Value>(FANS, &f, None).await.map(|_| ())
        })
    })
    .await
    .map(|_| ())
}

/// Tells everybody who wanted to hear of an event like this one, once for each event.
async fn tell_fans(cx: Cx<'_>, setup: &Setup, event: &Rec) -> ApiResult<()> {
    if !event.v.on("public") || event.detail::<Detail>()?.told {
        return Ok(());
    }
    let mark = doc! { "_id": &event.id, "orgId": cx.org };
    cx.coll(MODULE)
        .update_one(mark, doc! { "$set": { "detail.told": true } })
        .await?;
    let kind = event.v.s("category");
    let mut any = vec![
        doc! { "values.event": &event.id },
        doc! { "values.event": Bson::Null, "values.category": Bson::Null },
        doc! { "values.event": Bson::Null, "values.category": kind },
    ];
    if event.v.on("unlisted") {
        // Only who follows this very event has its link.
        any.truncate(1);
    }
    let mut fans = cx
        .find(
            FANS,
            doc! { "values.active": true, "$or": any },
            doc! { "createdAt": 1 },
        )
        .await?;
    let mut seen = std::collections::HashSet::new();
    fans.retain(|f| seen.insert(f.v.s("email").to_owned()));
    let when = Setup::when(&setup.zone_of(event.v.s("place")), event.v.at("startsAt"));
    let when = &when;
    each(fans, |f| async move {
        change!(cx, |tx| {
            let mut f = tx.rec(FANS, &f.id).await?;
            let mut detail: Value = f.detail()?;
            let mut keys: Vec<String> =
                serde_json::from_value(detail["keys"].take()).unwrap_or_default();
            let key = new_key(&mut keys);
            let told = f.v.n("told") + 1;
            f.v.insert("told".into(), told.into());
            f.v.insert("toldAt".into(), iso(now()).into());
            tx.save(FANS, &f, Some(&json!({ "keys": keys }))).await?;
            let stop = page(cx.org, &format!("/stop#{key}"));
            let letter = Letter {
                kind: "interest",
                subject: format!("New: {}", event.v.s("title")),
                name: f.v.s("name").to_owned(),
                lines: vec![
                    event.v.s("description").chars().take(400).collect(),
                    format!("No more news like this: {stop}"),
                ],
                rows: vec![("When", when.clone())],
                link: Some(("See it and book", page(cx.org, &format!("/e/{}", event.id)))),
                secret: true,
                ..Letter::default()
            };
            letter.send(tx, setup, f.v.s("email"), "").await
        })
    })
    .await
    .map(|_| ())
}

/// What happens by itself to one open event: too few people, offers that ran out, the end.
pub async fn tick(cx: Cx<'_>, setup: &Setup, event: &Rec) -> ApiResult<()> {
    let v = &event.v;
    let (start, end, late) = (v.at("startsAt"), v.at("endsAt"), now());
    if end + 2 * HOUR <= late {
        return complete(cx, &event.id).await.map(|_| ());
    }
    if start <= late {
        return Ok(());
    }
    // Without a closing time it is looked at a day before.
    let closes = if v.at("closesAt") >= start {
        start - DAY
    } else {
        v.at("closesAt")
    };
    if v.n("minGuests") > 0 && closes <= late && !event.detail::<Detail>()?.checked {
        if v.n("booked") < v.n("minGuests") {
            let why = "Too few people booked.";
            return cancel(cx, setup, &event.id, By::Clock, "too-few", why)
                .await
                .map(|_| ());
        }
        let mark = doc! { "_id": &event.id, "orgId": cx.org };
        cx.coll(MODULE)
            .update_one(mark, doc! { "$set": { "detail.checked": true } })
            .await?;
    }
    if v.n("waiting") == 0 {
        return Ok(());
    }
    change!(cx, |tx| {
        tx.lock(&[guard(&event.id)]).await?;
        let over = doc! { "values.event": &event.id, "values.status": "offered", "values.offeredUntil": { "$lte": iso(late) } };
        for w in tx.recs(WAIT, over, doc! {}).await? {
            leave(tx, &w.id, "expired").await?;
        }
        offer(tx, setup, &event.id).await
    })
}

/// The places of each event that are kept for people from its waiting list.
pub async fn kept(cx: Cx<'_>) -> ApiResult<HashMap<String, Vec<Rec>>> {
    let open = doc! { "values.status": "offered", "values.offeredUntil": { "$gt": iso(now()) } };
    let mut out: HashMap<String, Vec<Rec>> = HashMap::new();
    for w in cx.find(WAIT, open, doc! {}).await? {
        out.entry(w.v.s("event").to_owned()).or_default().push(w);
    }
    Ok(out)
}

/// How many places an event has left; `kept` is what [`kept`] answers.
pub fn room(e: &Rec, kept: &HashMap<String, Vec<Rec>>) -> ApiResult<Room> {
    Room::of(e, kept.get(&e.id).map_or(&[], Vec::as_slice))
}

/// Did the team count who came? Then who was not counted did not come. Opening the link to join tells nothing about the
/// others, who may have used the one in their email.
pub fn counted(e: &Rec) -> ApiResult<bool> {
    Ok(e.v.n("attended") > e.detail::<Detail>()?.joined)
}

/// Does it take bookings of visitors now, if there is room?
pub fn takes(v: &crate::cx::Values) -> bool {
    v.s("status") == "published" && !v.on("closed") && now() < v.at("closesAt").max(1)
}

/// What a list or calendar shows of an event.
pub fn card(setup: &Setup, e: &Rec, room: &Room) -> Value {
    let v = &e.v;
    let name = |key: &str| {
        setup
            .resources
            .get(v.s(key))
            .map(|r| r.v.s("name").to_owned())
    };
    let open = takes(v) && room.sells();
    json!({
        "id": e.id, "title": v.s("title"), "category": v.s("category"), "description": v.s("description"),
        "image": v.get("image").map_or(&Value::Null, |i| &i["id"]), "startsAt": v.s("startsAt"), "endsAt": v.s("endsAt"),
        "closesAt": v.s("closesAt"), "timeZone": v.s("timeZone"), "place": v.s("place"), "leader": name("leader"),
        "room": name("room"), "left": room.left, "types": room.json(), "maxGuests": v.n("maxGuests"), "price": amount(v.cents("price")),
        "payment": v.s("payment"), "open": open, "interested": v.n("interested"),
    })
}
