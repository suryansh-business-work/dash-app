//! Bookings: made by a visitor, by the team or by an AI assistant, then paid, confirmed, moved, cancelled and done.
//! Whoever acts, the same rules count, and each change is one transaction with its messages and events.

use crate::asks::Request;
use crate::change;
use crate::cx::{
    Cx, DAY, HOUR, MINUTE, Read, Rec, Tx, amount, bad, bson_of, code, iso, now, taken, text, values,
};
use crate::events;
use crate::invites::{self, Invite};
use crate::lengths;
use crate::notices::{self, about, note};
use crate::online;
use crate::partner::Partner;
use crate::price::{self, Quote};
use crate::questions;
use crate::setup::{Policy, Setup};
use crate::slots::{self, Busy, Crew, Plan};
use crate::types::{self, TicketType};
use crate::upi::Claim;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::token_hash;
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MODULE: &str = "bookings";

/// One person of a booking, with the code on their ticket.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Guest {
    pub name: String,
    pub code: String,
    /// When they came; empty when they did not (yet).
    pub came: String,
    /// They were counted when they opened the link to join.
    pub online: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub at: String,
    pub by: String,
    pub what: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub question: String,
    pub answer: String,
}

/// What a booking holds besides its fields.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Detail {
    pub guests: Vec<Guest>,
    /// They get no messages about notices in the group chat of the event.
    pub muted: bool,
    /// Id of the ticket type of the event, when it has several.
    pub ticket: String,
    pub answers: Vec<Answer>,
    /// The rules as they were when it was made.
    pub policy: Policy,
    /// Hashes of the private links that open it.
    pub keys: Vec<String>,
    /// Sent by the page with one attempt, so that a second click books nothing twice.
    pub idem: String,
    /// The system that booked it over the API.
    pub partner: Option<Partner>,
    /// The person, room and equipment it takes.
    pub crew: Vec<String>,
    /// For how many hours before the start a reminder has gone out.
    pub reminded: Vec<i64>,
    /// The team moved it, so it can be cancelled for free.
    pub free: bool,
    /// What has to be paid before it is sure, in hundredths.
    pub due: i64,
    /// The part of the price that is the cleaning fee, in hundredths, as it was when it was booked.
    pub fee: i64,
    pub wait_pay: bool,
    pub wait_team: bool,
    /// When the visitor accepted the rules.
    pub accepted: String,
    pub prepare: String,
    /// Where older bookings kept the link to join; now it is a field.
    pub link: String,
    pub rule: String,
    /// The latest request to give money back.
    pub ask: Request,
    /// What was paid on a page of the payment gateway, and what goes back the same way.
    pub online: Vec<online::Paid>,
    pub backs: Vec<online::Back>,
    /// Payments by UPI the guest says they made.
    pub claims: Vec<Claim>,
    /// Others who get the invite, and how many of them may whatever the number of people.
    pub invites: Vec<Invite>,
    pub alone: i64,
    /// How many were invited since it was booked.
    pub invited: i64,
    /// Since when its place is held for the money, and when they were asked whether they still want to pay.
    pub held: String,
    pub nudged: String,
    /// When they were asked how it was.
    pub asked: String,
    pub log: Vec<Entry>,
}

#[derive(Debug, Clone)]
pub struct Booking {
    pub rec: Rec,
    pub detail: Detail,
}

impl Booking {
    pub fn new(rec: Rec) -> ApiResult<Self> {
        let detail = rec.detail()?;
        Ok(Self { rec, detail })
    }
    pub async fn of(cx: Cx<'_>, id: &str) -> ApiResult<Self> {
        Self::new(cx.get(MODULE, id).await?)
    }
    pub async fn within(tx: &mut Tx<'_>, id: &str) -> ApiResult<Self> {
        Self::new(tx.rec(MODULE, id).await?)
    }
    /// Pending or confirmed: it holds its place.
    pub fn live(&self) -> bool {
        matches!(self.rec.v.s("status"), "pending" | "confirmed")
    }
    /// Where to join it online; empty when people come in person.
    pub fn link(&self) -> &str {
        match self.rec.v.s("link") {
            "" => &self.detail.link,
            link => link,
        }
    }
    /// How long it is.
    pub fn minutes(&self) -> i64 {
        (self.rec.v.at("endsAt") - self.rec.v.at("startsAt")) / MINUTE
    }
    /// Money in minus money out, and minus what is on its way out.
    pub fn kept(&self) -> i64 {
        self.rec.v.cents("paid") - self.rec.v.cents("refunded") - self.flying()
    }
    /// What the payment gateway is giving back right now.
    pub fn flying(&self) -> i64 {
        let backs = self.detail.backs.iter().filter(|b| b.flies());
        backs.map(|b| b.cents).sum()
    }
    /// What is still missing before it is sure.
    pub fn owed(&self) -> i64 {
        if self.detail.wait_pay {
            (self.detail.due - self.kept()).max(0)
        } else {
            0
        }
    }
    pub fn set(&mut self, key: &str, v: impl Into<Value>) {
        self.rec.v.insert(key.into(), v.into());
    }
    /// The tax in the money that is in: its part of the price, and none in what goes beyond.
    fn taxed(&self) -> i64 {
        let v = &self.rec.v;
        let price = v.cents("price").max(1);
        let money = (v.cents("paid") - v.cents("refunded")).clamp(0, price);
        (v.cents("tax") * money + price / 2) / price
    }
    /// The payment state its sums say.
    fn settle(&mut self) {
        let (price, paid, back) = (
            self.rec.v.cents("price"),
            self.rec.v.cents("paid"),
            self.rec.v.cents("refunded"),
        );
        let state = match paid - back {
            0 if paid > 0 => "refunded",
            0 if price == 0 => "free",
            0 => "unpaid",
            kept if kept < price => "part",
            _ => "paid",
        };
        self.set("payment", state);
    }
    pub async fn save(&mut self, tx: &mut Tx<'_>) -> ApiResult<()> {
        self.rec = tx.save(MODULE, &self.rec, Some(&self.detail)).await?;
        Ok(())
    }
    /// Keeps its place for the usual time from now, for the money it waits for.
    pub fn hold(&mut self, setup: &Setup) {
        let waits = self.rec.v.s("status") == "pending" && self.detail.wait_pay;
        // While a payment by UPI is looked for, the place is kept.
        if !waits || self.claim().is_some() {
            return;
        }
        let until = now() + setup.settings.hold_minutes * MINUTE;
        self.set("holdUntil", iso(until.min(self.rec.v.at("startsAt"))));
        self.detail.held = iso(now());
    }
    /// Its event wants the team to accept each person, or not: `yes` they did already.
    fn accept(&mut self, setup: &Setup, approval: bool, yes: bool) {
        let waited = self.detail.wait_team;
        self.detail.wait_team = approval && !yes;
        if self.detail.wait_team {
            self.set("status", "pending");
        } else if !self.sure() && waited {
            self.hold(setup);
        }
    }
    /// Confirms it once neither money nor the team is waited for. Answers whether it just became sure.
    fn sure(&mut self) -> bool {
        if self.owed() == 0 {
            self.detail.wait_pay = false;
        }
        let now_sure =
            self.rec.v.s("status") == "pending" && !self.detail.wait_pay && !self.detail.wait_team;
        if now_sure {
            self.set("status", "confirmed");
            self.set("holdUntil", Value::Null);
        }
        now_sure
    }
}

/// What somebody wants to book.
#[derive(Debug, Clone, Default)]
pub struct Ask {
    /// Id of the service and the start, or id of the event.
    pub service: String,
    pub start: i64,
    /// How long, for a service whose visitors choose; 0 for its usual length.
    pub minutes: i64,
    pub event: String,
    /// Id of the ticket type, for an event that has some.
    pub ticket: String,
    pub guests: i64,
    pub names: Vec<String>,
    pub name: String,
    pub email: String,
    pub phone: String,
    pub note: String,
    pub answers: Vec<String>,
    /// Addresses of others who get the invite.
    pub invites: Vec<String>,
    pub coupon: String,
    /// Id of the person they want.
    pub with: String,
    pub channel: &'static str,
    pub idem: String,
    /// They know that they have something else at that time.
    pub overlap: bool,
    /// By the team: outside the opening hours is fine, and it is sure at once.
    pub team: bool,
    /// Id of the waiting list entry whose offer this takes up.
    pub offer: String,
    /// The system that books over the API, not on the page.
    pub partner: Option<Partner>,
}

/// What is booked, the same for a service and an event.
struct Thing {
    of: Rec,
    each: i64,
    rule: String,
    start: i64,
    end: i64,
    crew: Vec<String>,
    ticket: Option<TicketType>,
}

/// Finds the place: checks and takes the guards, so that of two who want the same only one gets it.
async fn thing(
    tx: &mut Tx<'_>,
    setup: &Setup,
    ask: &Ask,
    plan: Option<&Plan<'_>>,
) -> ApiResult<Thing> {
    let Some(plan) = plan else {
        let seat = events::seat(tx, ask).await?;
        let price = seat.event.v.cents("price");
        return Ok(Thing {
            crew: events::crew(&seat.event),
            of: seat.event,
            each: seat.ticket.as_ref().map_or(price, TicketType::cents),
            rule: String::new(),
            start: seat.start,
            end: seat.end,
            ticket: seat.ticket,
        });
    };
    let offer = reserve(tx, plan, ask.start, ask.guests, &ask.with, ask.team).await?;
    let (each, rule) = price::of_start(setup, plan.service, &plan.zone, ask.start, plan.minutes());
    Ok(Thing {
        of: plan.service.clone(),
        each,
        rule,
        start: offer.start,
        end: offer.end,
        crew: offer.crew,
        ticket: None,
    })
}

/// Locks everything the service may take and looks whether the start still fits.
async fn reserve(
    tx: &mut Tx<'_>,
    plan: &Plan<'_>,
    start: i64,
    guests: i64,
    with: &str,
    team: bool,
) -> ApiResult<slots::Offer> {
    let things = plan.things();
    let day = plan.zone.day(start);
    let opens = plan.opens(&day, &day);
    if !team && !plan.offered(&opens, start) {
        return Err(bad(
            "start",
            "This time cannot be booked. Choose another one.",
        ));
    }
    tx.lock(&things).await?;
    let (from, until) = plan.around(start);
    let busy = slots::busy_in(tx, &things, from - DAY, until + DAY).await?;
    let fits = plan.fits((!team).then_some(&opens), &busy, start, guests, with);
    fits.ok_or_else(|| {
        taken("This time was just taken, or it has too few places. Choose another one.")
    })
}

async fn occupy(
    tx: &mut Tx<'_>,
    plan: &Plan<'_>,
    crew: &[String],
    start: i64,
    guests: i64,
    by: &str,
) -> ApiResult<()> {
    let (from, until) = plan.around(start);
    for thing in crew {
        let row = Busy {
            thing: thing.clone(),
            from,
            until,
            key: plan.key(start),
            seats: guests,
            by: by.to_owned(),
        };
        row.take(tx).await?;
    }
    Ok(())
}

/// Does the same person have something else at that time? Only said to the person themself.
async fn no_overlap(
    tx: &mut Tx<'_>,
    email: &str,
    start: i64,
    end: i64,
    but: &str,
) -> ApiResult<()> {
    let clash = doc! {
        "_id": { "$ne": but }, "values.email": email, "values.status": { "$in": ["pending", "confirmed"] },
        "values.startsAt": { "$lt": iso(end) }, "values.endsAt": { "$gt": iso(start) },
    };
    let Some(b) = tx.recs(MODULE, clash, doc! {}).await?.into_iter().next() else {
        return Ok(());
    };
    let other = json!({ "what": b.v.s("what"), "startsAt": b.v.s("startsAt") });
    Err(ApiError {
        extra: Some(("overlap", other)),
        ..taken("You have something else booked at that time.")
    })
}

/// The coupon `given`, checked for this booking, and what it takes off.
async fn discount(
    tx: &mut Tx<'_>,
    setup: &Setup,
    given: &str,
    email: &str,
    of: (&str, &str),
    sum: i64,
) -> ApiResult<Option<(Rec, i64)>> {
    let given = given.trim().to_uppercase();
    if given.is_empty() {
        return Ok(None);
    }
    let found = tx
        .recs("coupons", doc! { "values.code": &given }, doc! {})
        .await?;
    let Some(c) = found.into_iter().next() else {
        return Err(bad("coupon", "This code does not work."));
    };
    let mine = doc! { "values.coupon": &given, "values.email": email, "values.status": { "$ne": "cancelled" } };
    let uses = if email.is_empty() {
        0
    } else {
        tx.recs(MODULE, mine, doc! {}).await?.len()
    };
    let off = price::coupon(setup, &c, sum, of.0, of.1, i64::try_from(uses).unwrap_or(0))?;
    Ok(Some((c, off)))
}

/// Adds `by` to a figure of a record without a new version: whoever has it open can still save it.
pub async fn figure(tx: &mut Tx<'_>, module: &str, id: &str, key: &str, by: i64) -> ApiResult<()> {
    let filter = doc! { "_id": id, "orgId": tx.cx.org };
    let path = format!("values.{key}");
    tx.set(module, filter, doc! { "$inc": { path: by } }, false)
        .await?;
    Ok(())
}

/// What it would cost, before anybody books.
pub async fn quote(cx: Cx<'_>, setup: &Setup, ask: &Ask) -> ApiResult<Quote> {
    let people = ask.guests.max(1);
    let (of, each, rule) = if ask.event.is_empty() {
        let service = cx.get("services", &ask.service).await?;
        lengths::asked(&service.v, ask.minutes)?;
        let plan = Plan::new(setup, &service, Crew::default()).lasting(ask.minutes);
        let (each, rule) = price::of_start(setup, &service, &plan.zone, ask.start, plan.minutes());
        (service, each, rule)
    } else {
        let event = cx.get(events::MODULE, &ask.event).await?;
        let detail: events::Detail = event.detail()?;
        let ticket = types::pick(detail.types(), &ask.ticket)?;
        let each = ticket.map_or(event.v.cents("price"), TicketType::cents);
        (event, each, String::new())
    };
    let sum = price::sum(&of.v, each, people);
    let off = change!(cx, |tx| discount(
        tx,
        setup,
        &ask.coupon,
        &ask.email,
        (&ask.service, &ask.event),
        sum
    )
    .await)?;
    let off = off.as_ref().map(|(c, off)| (*off, c.v.s("code")));
    Ok(price::quote(
        &setup.settings.tax,
        &of.v,
        each,
        rule,
        people,
        off,
    ))
}

impl Ask {
    /// The words in it, trimmed and checked.
    fn cleaned(&self) -> ApiResult<Self> {
        let mut ask = self.clone();
        ask.name = text("name", &self.name, 200)?;
        ask.email = self.email.trim().to_lowercase();
        ask.phone = text("phone", &self.phone, 40)?;
        ask.note = text("note", &self.note, 2000)?;
        if ask.name.is_empty() {
            return Err(bad("name", "Tell us your name."));
        }
        if !is_email(&ask.email) {
            return Err(bad(
                "email",
                "Enter an email address like name@example.com.",
            ));
        }
        if ask.guests < 1 {
            return Err(bad("guests", "Book for at least one person."));
        }
        for n in &mut ask.names {
            *n = text("names", n, 200)?;
        }
        Ok(ask)
    }
}

/// Books. Answers the booking and the key of its private link.
pub async fn make(cx: Cx<'_>, setup: &Setup, ask: &Ask) -> ApiResult<(Booking, String)> {
    let ask = ask.cleaned()?;
    let service = if ask.event.is_empty() {
        Some(cx.get("services", &ask.service).await?)
    } else {
        None
    };
    let crew = match &service {
        Some(s) => Crew::of(cx, &s.id).await?,
        None => Crew::default(),
    };
    if let Some(s) = &service {
        let most = s.v.n("maxGuests").max(1);
        if !s.v.on("active") || !(ask.team || s.v.on("public")) {
            return Err(ApiError::not_found("No such service."));
        }
        if !ask.team && ask.guests > most {
            return Err(bad("guests", format!("Book for at most {most}.")));
        }
        lengths::asked(&s.v, ask.minutes)?;
    }
    let plan = service.as_ref();
    let plan = plan.map(|s| Plan::new(setup, s, crew).lasting(ask.minutes));
    change!(cx, |tx| booked(tx, setup, &ask, plan.as_ref()).await)
}

async fn booked(
    tx: &mut Tx<'_>,
    setup: &Setup,
    ask: &Ask,
    plan: Option<&Plan<'_>>,
) -> ApiResult<(Booking, String)> {
    if !ask.idem.is_empty() {
        let mut same = doc! { "detail.idem": &ask.idem };
        if ask.partner.is_none() {
            same.insert("values.email", &ask.email);
        }
        if let Some(rec) = tx.recs(MODULE, same, doc! {}).await?.pop() {
            let mut b = Booking::new(rec)?;
            let key = notices::new_key(&mut b.detail.keys);
            b.save(tx).await?;
            return Ok((b, key));
        }
    }
    let got = thing(tx, setup, ask, plan).await?;
    if !ask.overlap {
        no_overlap(tx, &ask.email, got.start, got.end, "").await?;
    }
    let of = &got.of.v;
    let sum = price::sum(of, got.each, ask.guests);
    let off = discount(
        tx,
        setup,
        &ask.coupon,
        &ask.email,
        (&ask.service, &ask.event),
        sum,
    )
    .await?;
    let cut = off.as_ref().map(|(c, off)| (*off, c.v.s("code")));
    let q = price::quote(&setup.settings.tax, of, got.each, got.rule, ask.guests, cut);
    let event = plan.is_none();
    let wait_pay = q.now > 0 && !ask.team;
    let wait_team = of.on("approval") && !ask.team;
    let hold = (now() + setup.settings.hold_minutes * MINUTE).min(got.start);
    let guests = (0..ask.guests).map(|i| {
        let given = usize::try_from(i)
            .ok()
            .and_then(|i| ask.names.get(i))
            .filter(|n| !n.is_empty());
        let name = if i == 0 {
            &ask.name
        } else {
            given.map_or("", |n| n.as_str())
        };
        Guest {
            name: name.to_owned(),
            code: code(16),
            came: String::new(),
            online: false,
        }
    });
    let ticket = got.ticket.unwrap_or_default();
    let alone = plan.map_or(0, |p| invites::alone(&p.service.v));
    let invited = invites::clean(&ask.invites, &ask.email, alone.max(ask.guests - 1))?;
    let invited = invited.into_iter().map(|email| Invite {
        email,
        ..Invite::default()
    });
    let mut detail = Detail {
        guests: guests.collect(),
        ticket: ticket.id.clone(),
        answers: questions::answers(questions::of(&got.of)?, &ask.answers, ask.team)?,
        policy: setup.policy(of.s("policy")),
        idem: ask.idem.clone(),
        partner: ask.partner.clone(),
        crew: got.crew.clone(),
        due: q.now,
        fee: q.fee,
        wait_pay,
        wait_team,
        accepted: if ask.team { String::new() } else { iso(now()) },
        prepare: of.s("prepare").to_owned(),
        rule: q.rule.clone(),
        invites: invited.collect(),
        alone,
        held: if wait_pay { iso(now()) } else { String::new() },
        ..Detail::default()
    };
    let who = if ask.team {
        tx.cx.who.email.clone()
    } else {
        ask.name.clone()
    };
    let how = ask
        .partner
        .as_ref()
        .map_or_else(|| "Booked".to_owned(), |p| format!("Booked by {}", p.name));
    note(&mut detail, &who, how);
    let place = of.s("place");
    let zone = plan.map_or_else(|| of.s("timeZone").to_owned(), |p| p.zone.name.clone());
    let what = if event { of.s("title") } else { of.s("name") };
    let some = |id: &str| Some(id.to_owned()).filter(|x| !x.is_empty());
    let mut v = values(json!({
        "number": format!("BK-{}", code(7)), "kind": if event { "event" } else { "service" },
        "service": some(&ask.service), "event": some(&ask.event), "ticketType": some(&ticket.name), "what": what,
        "startsAt": iso(got.start), "endsAt": iso(got.end), "timeZone": zone,
        "resource": got.crew.first().filter(|id| !id.starts_with("service:")), "place": some(place),
        "name": ask.name, "email": ask.email, "phone": some(&ask.phone), "guests": ask.guests,
        "status": if wait_pay || wait_team { "pending" } else { "confirmed" },
        "price": amount(q.total), "discount": amount(q.discount), "coupon": some(&q.coupon), "tax": amount(q.tax), "taxRate": q.rate, "paid": 0, "refunded": 0,
        "payment": if q.total == 0 { "free" } else { "unpaid" }, "channel": ask.channel, "note": some(&ask.note), "link": some(of.s("link")),
    }));
    if wait_pay {
        v.insert("holdUntil".into(), iso(hold).into());
    }
    if let Some((c, _)) = off {
        figure(tx, "coupons", &c.id, "used", 1).await?;
    }
    let rec = tx.new_rec(MODULE, &v, &detail).await?;
    let mut b = Booking { rec, detail };
    if let Some(plan) = plan {
        occupy(tx, plan, &got.crew, got.start, ask.guests, &b.rec.id).await?;
    } else {
        events::count(tx, &ask.event, &ticket.id, ask.guests).await?;
        events::took_offer(tx, &ask.offer).await?;
    }
    let kind = if b.rec.v.s("status") == "confirmed" {
        "booked"
    } else {
        "pending"
    };
    let letter = about(tx, setup, &mut b, kind, Vec::new());
    let key = letter
        .link
        .as_ref()
        .and_then(|(_, url)| url.split_once('#'))
        .map_or("", |(_, k)| k)
        .to_owned();
    invites::tell(tx, setup, &mut b, false).await?;
    keep_keys(tx, &b).await?;
    letter.send(tx, setup, &ask.email, &ask.phone).await?;
    let news = if wait_team {
        "Please confirm"
    } else {
        "New booking"
    };
    notices::team(tx, setup, &b, news, Vec::new()).await?;
    Ok((b, key))
}

/// Keeps new private links of a booking without a new version of it.
async fn keep_keys(tx: &mut Tx<'_>, b: &Booking) -> ApiResult<()> {
    let filter = doc! { "_id": &b.rec.id, "orgId": tx.cx.org };
    let invites = bson_of(&b.detail.invites)?;
    let set: Document =
        doc! { "$set": { "detail.keys": &b.detail.keys, "detail.invites": invites } };
    tx.set(MODULE, filter, set, false).await?;
    Ok(())
}

/// Who changes a booking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Visitor,
    Team,
    Clock,
}

impl By {
    fn key(self) -> &'static str {
        match self {
            Self::Visitor => "visitor",
            Self::Team => "team",
            Self::Clock => "system",
        }
    }
}

fn over() -> ApiError {
    taken("This booking is over or cancelled.")
}

fn who(tx: &Tx<'_>, b: &Booking, by: By) -> String {
    match by {
        By::Visitor => b.rec.v.s("name").to_owned(),
        By::Team => tx.cx.who.email.clone(),
        By::Clock => "By itself".into(),
    }
}

/// Why and how a booking is cancelled.
#[derive(Debug, Clone, Copy)]
pub struct Off<'a> {
    pub by: By,
    pub reason: &'a str,
    pub note: &'a str,
    /// What the team gives back instead of what the rules say, in hundredths.
    pub back: Option<i64>,
}

pub async fn cancel(cx: Cx<'_>, setup: &Setup, id: &str, off: Off<'_>) -> ApiResult<Booking> {
    call_off(cx, setup, id, off, false).await
}

/// The team says no to a request: its place is free again, and all money goes back.
pub async fn decline(cx: Cx<'_>, setup: &Setup, id: &str, why: &str) -> ApiResult<Booking> {
    let off = Off {
        by: By::Team,
        reason: "",
        note: why,
        back: None,
    };
    call_off(cx, setup, id, off, true).await
}

async fn call_off(
    cx: Cx<'_>,
    setup: &Setup,
    id: &str,
    off: Off<'_>,
    declined: bool,
) -> ApiResult<Booking> {
    let reasons = cx.r.choices(cx.org, MODULE, "cancelReason");
    if !off.reason.is_empty() && !reasons.iter().any(|(v, _)| v == off.reason) {
        return Err(bad("reason", "Choose one of the options."));
    }
    let said = text("note", off.note, 1000)?;
    let event = change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        if !b.live() {
            return Err(over());
        }
        if declined && !b.detail.wait_team {
            return Err(taken("This booking does not wait for your answer."));
        }
        let (start, kept) = (b.rec.v.at("startsAt"), b.kept());
        if off.by == By::Visitor && !b.detail.policy.open(start, now()) {
            return Err(taken("It is too late to cancel online. Please contact us."));
        }
        let due = match off.back {
            Some(n) if n > kept => return Err(bad("refund", "That is more than was paid.")),
            Some(n) => n,
            None if off.by == By::Visitor && !b.detail.free => {
                b.detail.policy.back(kept, start, now())
            }
            None => kept,
        };
        b.set("status", "cancelled");
        b.set("cancelledBy", off.by.key());
        b.set("cancelReason", Some(off.reason).filter(|r| !r.is_empty()));
        b.set("cancelNote", Some(&*said).filter(|n| !n.is_empty()));
        b.set("refundDue", amount(due + b.flying()));
        b.set("holdUntil", Value::Null);
        let by = who(tx, &b, off.by);
        let what = if declined {
            "Not accepted"
        } else {
            "Cancelled"
        };
        note(&mut b.detail, &by, what);
        online::send_back(tx, setup, &mut b, due).await?;
        let mut lines = vec![said.clone()];
        if declined {
            lines.insert(0, "We cannot accept your request.".into());
        } else if off.by != By::Visitor {
            let why = reasons
                .iter()
                .find(|(v, _)| v == off.reason)
                .map(|(_, l)| format!("Reason: {l}."));
            lines.insert(0, "We had to cancel this booking.".into());
            lines.extend(why);
        }
        if due > 0 {
            lines.push(format!("You get {} back.", setup.money(due)));
        } else if kept > 0 {
            lines.push("Under the cancellation rules nothing is given back.".into());
        }
        if b.claim().is_some() {
            lines.push("If your UPI payment reached us, we give it back.".into());
        }
        let mut letter = about(tx, setup, &mut b, "cancelled", lines);
        if declined {
            letter.subject = format!("Not accepted: {}", b.rec.v.s("what"));
        }
        invites::tell(tx, setup, &mut b, false).await?;
        b.save(tx).await?;
        letter
            .send(tx, setup, b.rec.v.s("email"), b.rec.v.s("phone"))
            .await?;
        if off.by != By::Team {
            notices::team(tx, setup, &b, "Cancelled", vec![said.clone()]).await?;
        }
        slots::release(tx, &b.rec.id).await?;
        let coupon = b.rec.v.s("coupon").to_owned();
        let used = tx
            .recs("coupons", doc! { "values.code": &coupon }, doc! {})
            .await?;
        if let Some(c) = used.first().filter(|_| !coupon.is_empty()) {
            figure(tx, "coupons", &c.id, "used", -1).await?;
        }
        let event = b.rec.v.s("event").to_owned();
        if !event.is_empty() {
            tx.lock(&[format!("event:{event}")]).await?;
            events::count(tx, &event, &b.detail.ticket, -b.rec.v.n("guests")).await?;
            events::offer(tx, setup, &event).await?;
        }
        Ok(b)
    })?;
    Ok(event)
}

/// Where a booking goes: another start (and person) of its service, or another event.
#[derive(Debug, Clone, Default)]
pub struct To {
    pub start: i64,
    pub with: String,
    pub event: String,
    /// Id of the ticket type there; empty for the same one as before.
    pub ticket: String,
    /// Whether they have something else at that time was looked at already.
    pub overlap: bool,
}

pub async fn move_to(cx: Cx<'_>, setup: &Setup, id: &str, to: &To, by: By) -> ApiResult<Booking> {
    let was = Booking::of(cx, id).await?;
    let service = match was.rec.v.s("service") {
        "" => None,
        s => Some(cx.get("services", s).await?),
    };
    let crew = match &service {
        Some(s) => Crew::of(cx, &s.id).await?,
        None => Crew::default(),
    };
    let plan = service.as_ref();
    let plan = plan.map(|s| Plan::new(setup, s, crew).lasting(was.minutes()));
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        if !b.live() {
            return Err(over());
        }
        let rules = b.detail.policy.clone();
        if by == By::Visitor {
            if !rules.open(b.rec.v.at("startsAt"), now()) {
                return Err(taken(
                    "It is too late to move this online. Please contact us.",
                ));
            }
            if b.rec.v.n("moves") >= rules.moves {
                return Err(taken(
                    "This booking cannot be moved again. Please contact us.",
                ));
            }
        }
        let guests = b.rec.v.n("guests");
        let from = Setup::when(&setup.zone_of(b.rec.v.s("place")), b.rec.v.at("startsAt"));
        let (start, end) = if let Some(plan) = &plan {
            slots::release(tx, id).await?;
            let got = reserve(tx, plan, to.start, guests, &to.with, by == By::Team).await?;
            occupy(tx, plan, &got.crew, got.start, guests, id).await?;
            b.set(
                "resource",
                got.crew
                    .first()
                    .filter(|id| !id.starts_with("service:"))
                    .cloned(),
            );
            b.detail.crew = got.crew;
            (got.start, got.end)
        } else {
            to_event(tx, setup, &mut b, to, by).await?
        };
        if by == By::Visitor && !to.overlap {
            no_overlap(tx, b.rec.v.s("email"), start, end, id).await?;
        }
        let moves = b.rec.v.n("moves") + i64::from(by == By::Visitor);
        b.set("moves", moves);
        again(&mut b, start, end, by == By::Team);
        let name = who(tx, &b, by);
        note(&mut b.detail, &name, format!("Moved from {from}"));
        let letter = about(tx, setup, &mut b, "moved", vec![format!("It was: {from}.")]);
        invites::tell(tx, setup, &mut b, true).await?;
        b.save(tx).await?;
        letter
            .send(tx, setup, b.rec.v.s("email"), b.rec.v.s("phone"))
            .await?;
        if by == By::Visitor {
            let news = if b.detail.wait_team {
                "Please confirm"
            } else {
                "Moved"
            };
            notices::team(tx, setup, &b, news, vec![format!("It was: {from}.")]).await?;
        }
        Ok(b)
    })
}

/// The other event a booking goes to, with the ticket it gets there. Its price stays, so a visitor needs a ticket that
/// costs the same.
async fn new_seat(tx: &mut Tx<'_>, b: &Booking, to: &To, by: By) -> ApiResult<events::Seat> {
    let old = b.rec.v.s("event");
    if to.event.is_empty() || to.event == old {
        return Err(bad("event", "Choose another event."));
    }
    let each = types::price(&tx.rec(events::MODULE, old).await?, &b.detail.ticket)?;
    let there = tx.rec(events::MODULE, &to.event).await?;
    let detail: events::Detail = there.detail()?;
    let mut sold = detail.types().to_vec();
    sold.retain(|t| t.on || by == By::Team);
    let ticket = if to.ticket.is_empty() {
        let name = b.rec.v.s("ticketType");
        types::like(&sold, &b.detail.ticket, name, each).map_or("", |t| &t.id)
    } else {
        &to.ticket
    };
    let none = ticket.is_empty() && !detail.types().is_empty();
    if by == By::Visitor && (none || types::price(&there, ticket)? != each) {
        return Err(bad(
            "event",
            "This event has another price. Cancel this booking and book that one.",
        ));
    }
    let ask = Ask {
        event: to.event.clone(),
        ticket: ticket.to_owned(),
        guests: b.rec.v.n("guests"),
        team: by == By::Team,
        ..Ask::default()
    };
    tx.lock(&[format!("event:{old}")]).await?;
    events::seat(tx, &ask).await
}

/// Moves a booking to another event. Answers when it is now.
async fn to_event(
    tx: &mut Tx<'_>,
    setup: &Setup,
    b: &mut Booking,
    to: &To,
    by: By,
) -> ApiResult<(i64, i64)> {
    let seat = new_seat(tx, b, to, by).await?;
    let (of, ticket) = (seat.event, seat.ticket.unwrap_or_default());
    let (old, guests) = (b.rec.v.s("event").to_owned(), b.rec.v.n("guests"));
    events::count(tx, &old, &b.detail.ticket, -guests).await?;
    events::count(tx, &of.id, &ticket.id, guests).await?;
    events::offer(tx, setup, &old).await?;
    for (key, from) in [
        ("what", "title"),
        ("link", "link"),
        ("place", "place"),
        ("timeZone", "timeZone"),
    ] {
        b.set(key, of.v.get(from).cloned().unwrap_or_default());
    }
    // Who was accepted for one date of a series is for the others too.
    let series = tx.rec(events::MODULE, &old).await?.v.s("series").to_owned();
    let same = !series.is_empty() && series == of.v.s("series");
    let yes = !b.detail.wait_team && (same || by == By::Team);
    b.set("startsAt", iso(seat.start));
    b.accept(setup, of.v.on("approval"), yes);
    b.set("event", of.id.clone());
    b.set("ticketType", Some(ticket.name).filter(|n| !n.is_empty()));
    b.detail.ticket = ticket.id;
    b.detail.crew = events::crew(&of);
    Ok((seat.start, seat.end))
}

/// A new time: reminders start again, and somebody the team moved may cancel for free.
fn again(b: &mut Booking, start: i64, end: i64, free: bool) {
    b.set("startsAt", iso(start));
    b.set("endsAt", iso(end));
    b.detail.reminded.clear();
    b.detail.free |= free;
}

/// Its event got another time or place: the booking goes with it, and the visitor hears of it.
pub async fn follow(cx: Cx<'_>, setup: &Setup, id: &str, event: &Rec) -> ApiResult<()> {
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        if !b.live() {
            return Ok(());
        }
        let from = Setup::when(&setup.zone_of(b.rec.v.s("place")), b.rec.v.at("startsAt"));
        for (key, from) in [
            ("what", "title"),
            ("link", "link"),
            ("place", "place"),
            ("timeZone", "timeZone"),
        ] {
            b.set(key, event.v.get(from).cloned().unwrap_or_default());
        }
        again(&mut b, event.v.at("startsAt"), event.v.at("endsAt"), true);
        let by = tx.cx.who.email.clone();
        note(
            &mut b.detail,
            &by,
            format!("The event was moved from {from}"),
        );
        let lines = vec![
            format!("The time or place changed. It was: {from}."),
            "If that does not suit you, cancel and get all your money back.".into(),
        ];
        let letter = about(tx, setup, &mut b, "moved", lines);
        invites::tell(tx, setup, &mut b, true).await?;
        b.save(tx).await?;
        letter
            .send(tx, setup, b.rec.v.s("email"), b.rec.v.s("phone"))
            .await
    })
}

/// The team says yes to a request, or that the money question is settled.
pub async fn confirm(cx: Cx<'_>, setup: &Setup, id: &str) -> ApiResult<Booking> {
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        if b.rec.v.s("status") != "pending" {
            return Err(taken("This booking does not wait for anything."));
        }
        let waited = b.detail.wait_team;
        b.detail.wait_team = false;
        if !waited {
            b.detail.wait_pay = false;
        } else {
            // From now on it waits for the money only.
            b.hold(setup);
        }
        let by = tx.cx.who.email.clone();
        note(&mut b.detail, &by, "Confirmed by the team");
        let kind = if b.sure() { "booked" } else { "pending" };
        let letter = about(tx, setup, &mut b, kind, Vec::new());
        invites::tell(tx, setup, &mut b, false).await?;
        b.save(tx).await?;
        letter
            .send(tx, setup, b.rec.v.s("email"), b.rec.v.s("phone"))
            .await?;
        Ok(b)
    })
}

/// Money received or given back.
#[derive(Debug, Clone, Default)]
pub struct Money {
    pub refund: bool,
    /// Whoever writes it down runs the organization; others need a yes first.
    pub boss: bool,
    pub cents: i64,
    pub method: String,
    pub reference: String,
    pub note: String,
    /// It went through the payment gateway, on a page of this portal.
    pub online: bool,
}

pub async fn money(cx: Cx<'_>, setup: &Setup, id: &str, m: &Money) -> ApiResult<Booking> {
    let methods = cx.r.choices(cx.org, "payments", "method");
    if m.cents <= 0 {
        return Err(bad("amount", "Enter an amount above 0."));
    }
    if !m.method.is_empty() && !methods.iter().any(|(v, _)| *v == m.method) {
        return Err(bad("method", "Choose one of the options."));
    }
    let m = Money {
        reference: text("reference", &m.reference, 200)?,
        note: text("note", &m.note, 1000)?,
        ..m.clone()
    };
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        count(tx, setup, &mut b, &m).await?;
        Ok(b)
    })
}

/// May this much be given back?
fn refundable(setup: &Setup, b: &Booking, m: &Money) -> ApiResult<()> {
    if !m.boss && !b.detail.ask.allows(m.cents) {
        return Err(ApiError::forbidden(
            "Only owners and admins can give money back. Ask them for it first.",
        ));
    }
    // What the gateway gave back was looked at by whoever heard of it.
    if m.online || m.cents <= b.kept() {
        return Ok(());
    }
    let most = setup.money(b.kept());
    let flying = b.flying();
    let why = if flying > 0 {
        let sum = setup.money(flying);
        format!(
            "{sum} is on its way back through the payment gateway. At most {most} more can be given back."
        )
    } else {
        format!("At most {most} can be given back.")
    };
    Err(bad("amount", why))
}

/// Is this payment or refund written down already?
pub async fn told(tx: &mut Tx<'_>, id: &str, m: &Money) -> ApiResult<bool> {
    let kind = if m.refund { "refund" } else { "payment" };
    let of = doc! { "values.booking": id, "values.reference": &m.reference, "values.kind": kind };
    Ok(!m.reference.is_empty() && !tx.recs("payments", of, doc! {}).await?.is_empty())
}

/// Puts money into a booking, or takes it out, and saves it. Money the booking does not need is marked to give back,
/// and sent back at once when it came through the gateway. False when this was told before.
pub async fn count(tx: &mut Tx<'_>, setup: &Setup, b: &mut Booking, m: &Money) -> ApiResult<bool> {
    let id = b.rec.id.clone();
    if told(tx, &id, m).await? {
        return Ok(false);
    }
    let was = b.rec.v.cents("refundDue");
    let (key, word, line) = if m.refund {
        ("refunded", "Gave back", "We gave you back")
    } else {
        ("paid", "Received", "We received")
    };
    let sum = setup.money(m.cents);
    let mut lines = vec![format!("{line} {sum}."), m.note.clone()];
    let by = tx.cx.who.email.clone();
    if m.refund {
        refundable(setup, b, m)?;
    }
    note(&mut b.detail, &by, format!("{word} {sum}"));
    let before = b.rec.v.cents(key);
    let taxed = b.taxed();
    b.set(key, amount(before + m.cents));
    let tax = (b.taxed() - taxed).abs();
    if m.refund {
        b.set("refundDue", amount((was - m.cents).max(0)));
        b.detail.ask.close(tx).await?;
        b.detail.ask.cents = (b.detail.ask.cents - m.cents).max(0);
    } else {
        if m.online {
            b.detail.online.push(online::Paid {
                id: m.reference.clone(),
                cents: m.cents,
                back: 0,
            });
        }
        let extra = online::extra(b, before, m);
        if extra > 0 {
            b.set("refundDue", amount(was + extra));
            let part = setup.money(extra);
            lines.push(format!(
                "Your booking does not need {part}, so you get it back."
            ));
            if m.online {
                online::send_back(tx, setup, b, extra).await?;
            }
        }
    }
    b.settle();
    let kind = if b.sure() { "booked" } else { "payment" };
    let letter = about(tx, setup, b, kind, lines);
    invites::tell(tx, setup, b, false).await?;
    b.save(tx).await?;
    let v = &b.rec.v;
    let row = values(json!({
        "number": format!("{}-{}", if m.refund { "RF" } else { "PY" }, code(7)), "kind": if m.refund { "refund" } else { "payment" },
        "booking": id, "bookingNumber": v.s("number"), "customerName": v.s("name"), "email": v.s("email"),
        "method": Some(&m.method).filter(|x| !x.is_empty()), "amount": amount(m.cents), "tax": amount(tax), "reference": m.reference, "note": m.note,
    }));
    tx.new_rec("payments", &row, &json!({})).await?;
    letter.send(tx, setup, v.s("email"), v.s("phone")).await?;
    Ok(true)
}

/// What the team may change without moving it.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Edit {
    pub name: Option<String>,
    pub phone: Option<String>,
    /// Where they join online. They get a message with the new one.
    pub link: Option<String>,
    /// Only the team sees it.
    pub team_note: Option<String>,
    /// Names of the people who come, the first is whoever booked.
    pub names: Option<Vec<String>>,
    /// Addresses of others who get the invite.
    pub invites: Option<Vec<String>>,
}

pub async fn edit(cx: Cx<'_>, setup: &Setup, id: &str, e: &Edit) -> ApiResult<Booking> {
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        let joined = b.link().to_owned();
        for (key, given, max) in [
            ("name", &e.name, 200),
            ("phone", &e.phone, 40),
            ("link", &e.link, 500),
            ("teamNote", &e.team_note, 4000),
        ] {
            if let Some(t) = given {
                let t = text(key, t, max)?;
                if key == "link" {
                    b.detail.link.clear();
                }
                b.set(key, Some(t).filter(|t| !t.is_empty()));
            }
        }
        for (i, n) in e.names.iter().flatten().enumerate() {
            let n = text("names", n, 200)?;
            let Some(g) = b.detail.guests.get_mut(i) else {
                return Err(bad("names", "There are more names than people."));
            };
            g.name = n;
        }
        if let Some(given) = &e.invites {
            invites::change(tx, setup, &mut b, given).await?;
        }
        // Only people whose place is sure have a link to lose.
        let told = b.link() != joined && !b.link().is_empty() && b.rec.v.s("status") == "confirmed";
        let lines = vec![
            "There is a new link to join.".into(),
            format!("Join here: {}", b.link()),
        ];
        let letter = told.then(|| about(tx, setup, &mut b, "message", lines));
        invites::tell(tx, setup, &mut b, told).await?;
        b.save(tx).await?;
        if let Some(l) = letter {
            l.send(tx, setup, b.rec.v.s("email"), b.rec.v.s("phone"))
                .await?;
        }
        Ok(b)
    })
}

/// The booking a private link opens.
pub async fn by_key(cx: Cx<'_>, key: &str) -> ApiResult<Booking> {
    let wrong = || ApiError::not_found("This link does not work any more. Ask for a new one.");
    if key.len() != 48 {
        return Err(wrong());
    }
    let found = cx
        .find(MODULE, doc! { "detail.keys": token_hash(key) }, doc! {})
        .await?;
    found
        .into_iter()
        .next()
        .map_or_else(|| Err(wrong()), Booking::new)
}

/// Sends a new private link to the visitor (they lost the message).
pub async fn resend(cx: Cx<'_>, setup: &Setup, id: &str) -> ApiResult<()> {
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        let kind = match b.rec.v.s("status") {
            "confirmed" => "booked",
            "pending" => "pending",
            _ => "message",
        };
        let letter = about(tx, setup, &mut b, kind, Vec::new());
        keep_keys(tx, &b).await?;
        letter
            .send(tx, setup, b.rec.v.s("email"), b.rec.v.s("phone"))
            .await
    })
}

/// What happens by itself to one booking: a hold that ran out, a reminder, the end.
pub async fn tick(cx: Cx<'_>, setup: &Setup, rec: Rec) -> ApiResult<()> {
    let b = Booking::new(rec)?;
    let (v, id) = (&b.rec.v, b.rec.id.clone());
    let (start, end, hold) = (v.at("startsAt"), v.at("endsAt"), v.at("holdUntil"));
    let late = now();
    let drop = |reason| Off {
        by: By::Clock,
        reason,
        note: "",
        back: None,
    };
    if b.detail.wait_pay && !b.detail.wait_team && hold > 0 && hold <= late {
        return cancel(cx, setup, &id, drop("not-paid")).await.map(|_| ());
    }
    if v.s("status") == "pending" {
        if start <= late {
            return cancel(cx, setup, &id, drop("team-unavailable"))
                .await
                .map(|_| ());
        }
        return Ok(());
    }
    if end + 2 * HOUR <= late {
        // A booking whose people were checked in is done; one of an event where others were, but not these, is not.
        return finish(cx, &id, None).await.map(|_| ());
    }
    let due: Vec<i64> = setup
        .settings
        .reminders
        .iter()
        .copied()
        .filter(|h| start - late <= h * HOUR)
        .collect();
    let fresh = due.iter().any(|h| !b.detail.reminded.contains(h));
    if start <= late || !fresh {
        return Ok(());
    }
    change!(cx, |tx| {
        let mut b = Booking::within(tx, &id).await?;
        let next = due.iter().min().copied().unwrap_or(0);
        // Somebody who booked an hour ago needs no reminder for tomorrow.
        let told = b.rec.made_at() <= start - next * HOUR && !b.detail.reminded.contains(&next);
        b.detail.reminded.clone_from(&due);
        let letter = told.then(|| about(tx, setup, &mut b, "reminder", Vec::new()));
        let filter = doc! { "_id": &id, "orgId": cx.org };
        let set = doc! { "$set": { "detail.reminded": &b.detail.reminded, "detail.keys": &b.detail.keys } };
        tx.set(MODULE, filter, set, false).await?;
        match letter {
            Some(l) => {
                l.send(tx, setup, b.rec.v.s("email"), b.rec.v.s("phone"))
                    .await
            }
            None => Ok(()),
        }
    })
}

/// The visit is over. `came`: they were there, or not; `None` works it out from the check-in.
pub async fn finish(cx: Cx<'_>, id: &str, came: Option<bool>) -> ApiResult<Booking> {
    change!(cx, |tx| {
        let mut b = Booking::within(tx, id).await?;
        if !matches!(b.rec.v.s("status"), "confirmed" | "completed" | "no-show") {
            return Err(over());
        }
        let event = b.rec.v.s("event").to_owned();
        let counted = !event.is_empty() && events::counted(&tx.rec(events::MODULE, &event).await?)?;
        let came = came.unwrap_or(!counted || b.rec.v.n("attended") > 0);
        b.set("status", if came { "completed" } else { "no-show" });
        let by = tx.cx.who.email.clone();
        note(
            &mut b.detail,
            &by,
            if came { "Done" } else { "Did not come" },
        );
        b.save(tx).await?;
        Ok(b)
    })
}
