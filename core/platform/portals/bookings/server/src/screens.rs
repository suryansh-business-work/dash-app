//! Screens of the customers' phone app as server-driven UI (`sdui/README.md`), so a change here reaches Android, iOS and
//! the web without a release: `GET /api/public/bookings/{org}/me/screens/{route}` with `home`, `mine`,
//! `service/{id}[/{day}]` (free times), `hours/{service}/{minutes}[/{day}]` (free times for a length the visitor
//! chose), `book/{service}/{start}[/{minutes}]`, `event/{id}`,
//! `wait/{event}[/{ticket}]`, `follow/{event}[/{ticket}]`, `booking/{id}`, `pay/{booking}`, `upi/{booking}`,
//! `rate/{booking}`, `invite/{booking}` and `move/{id}[/{day}]`.
//! The profile is a screen of the Customers portal.
//!
//! Every screen is checked with `dashapp_sdui::check` before it is sent.

use crate::bookings::{self, Ask, Booking};
use crate::chat::label;
use crate::cx::{Cx, Read, Rec, Values, iso, new_id, now};
use crate::me::{ahead, all, clash, mine, offered, waits};
use crate::public::{Answer, Days, LOOK, enter, free, on_page, visitor};
use crate::questions::{self, Question};
use crate::setup::Setup;
use crate::slots::Crew;
use crate::types::{self, Room, TicketType};
use crate::{events, invites, lengths, notices, online, price, ratings, slots::Plan, upi, visits};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use dashapp_sdui::form::Form;
use dashapp_sdui::ui::{
    badge, banner, button, card, column, empty, grid, image, key_values, qr, row, section, select,
    submit, text, text_field, timeline,
};
use dashapp_sdui::{Action, Node, Screen, entry, pairs, signal, tone};
use mongodb::bson::doc;
use portal_engine::calendar::add_days;
use portal_engine::customer::{Customer, signed_in};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::values::is_date;
use serde_json::{Value, json};

/// How many days with free times one screen shows, and how far it looks for them.
const DAYS_SHOWN: usize = 4;
const LOOK_AHEAD: i64 = 28;
/// How many events and past bookings a screen lists.
const LISTED: usize = 30;

pub fn router() -> Router<AppState> {
    Router::new().route("/public/bookings/{org}/me/screens/{*route}", get(screen))
}

/// The code of everybody who has not come yet, which the team scans at the door.
fn tickets(b: &Booking) -> Option<Node> {
    let codes: Vec<Node> = (1..)
        .zip(&b.detail.guests)
        .filter(|(_, g)| b.live() && g.came.is_empty())
        .map(|(n, g)| match g.name.as_str() {
            "" => qr(&g.code, &format!("Ticket {n}")),
            name => qr(&g.code, name),
        })
        .collect();
    (!codes.is_empty()).then(|| section("Show this at the door", [grid(160, codes)]))
}

/// Whose screen it is.
struct View<'a> {
    cx: Cx<'a>,
    setup: Setup,
    me: Customer,
}

async fn screen(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, route)): Path<(String, String)>,
) -> Answer {
    let who = visitor();
    let (cx, setup) = enter(&st, &h, &org, &who, LOOK).await?;
    let me = signed_in(&st, &h, &org).await?;
    let v = View { cx, setup, me };
    let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
    let screen = match parts.as_slice() {
        ["home"] => v.home().await?,
        ["mine"] => v.mine().await?,
        ["service", id] => v.service(id, "", "").await?,
        ["service", id, day] => v.service(id, "", day).await?,
        ["hours", id, minutes] => v.service(id, minutes, "").await?,
        ["hours", id, minutes, day] => v.service(id, minutes, day).await?,
        ["book", service, start] => v.book(service, start, "").await?,
        ["book", service, start, minutes] => v.book(service, start, minutes).await?,
        ["event", id] => v.event(id).await?,
        [what @ ("wait" | "follow"), id] => v.by_mail(what, id, "").await?,
        [what @ ("wait" | "follow"), id, ticket] => v.by_mail(what, id, ticket).await?,
        ["booking", id] => v.booking(id).await?,
        ["pay", id] => v.pay(id).await?,
        ["upi", id] => v.upi(id).await?,
        ["rate", id] => v.rate(id).await?,
        ["invite", id] => v.invite(id).await?,
        ["move", id] => v.moving(id, "").await?,
        ["move", id, day] => v.moving(id, day).await?,
        _ => return Err(ApiError::not_found("No such screen.")),
    };
    let sent = screen.checked().map_err(|e| ApiError::internal(&e))?;
    Ok(Json(sent))
}

fn status(b: &Booking) -> (&'static str, &'static str) {
    match b.rec.v.s("status") {
        "pending" if b.detail.wait_team => ("Waiting for an answer", tone::INFO),
        "pending" if b.claim().is_some() => ("We check your payment", tone::INFO),
        "pending" if b.owed() > 0 => ("To pay", tone::WARNING),
        "pending" => ("Waiting for an answer", tone::INFO),
        "confirmed" => ("Confirmed", tone::SUCCESS),
        "completed" => ("Done", tone::NEUTRAL),
        "cancelled" => ("Cancelled", tone::ERROR),
        _ => ("Missed", tone::NEUTRAL),
    }
}

/// A text of the organization, when there is one.
fn said(t: &str, style: &str) -> Option<Node> {
    (!t.is_empty()).then(|| text(t, style))
}

/// What a form about to book needs to know.
struct Offer<'a> {
    of: &'a Rec,
    /// `service` or `event`.
    kind: &'a str,
    start: i64,
    end: i64,
    /// How long, for a service whose visitors choose; else 0.
    minutes: i64,
    /// The tickets to choose from, with what is left of each.
    types: Vec<(TicketType, i64)>,
    most: i64,
    with: Vec<(String, String)>,
}

impl View<'_> {
    fn url(&self, path: &str) -> String {
        format!("/api/public/bookings/{}/me/{path}", self.cx.org)
    }

    /// The picture of a service or an event, if it has one.
    fn picture(&self, v: &Values, name: &str) -> Option<Node> {
        let id = v.get("image")?["id"].as_str()?;
        let url = format!("/api/public/bookings/{}/pictures/{id}", self.cx.org);
        Some(image(url, name))
    }

    /// A moment on the clock of a place.
    fn at(&self, place: &str, ms: i64) -> String {
        let local = self.setup.zone_of(place).local(ms);
        label(&local[..10], &local[11..])
    }

    fn when(&self, b: &Booking) -> String {
        self.at(b.rec.v.s("place"), b.rec.v.at("startsAt"))
    }

    fn line(&self, b: &Booking) -> Value {
        let (word, colour) = status(b);
        let go = vec![Action::navigate(format!("booking/{}", b.rec.id))];
        entry(
            b.rec.v.s("what"),
            format!("{} · {word}", self.when(b)),
            colour,
            Some(("Open", go)),
        )
    }

    async fn home(&self) -> ApiResult<Screen> {
        let s = &self.setup.settings;
        let mut parts = vec![text(format!("Hello {}", self.me.name), "title")];
        parts.extend(said(&s.headline, "body"));
        let bookings = all(self.cx, &self.me).await?;
        if let Some(next) = ahead(&bookings).first() {
            parts.push(section("Your next booking", [timeline([self.line(next)])]));
        }
        let services = self.services().await?;
        let events = self
            .events(doc! { "values.unlisted": { "$ne": true } })
            .await?;
        if services.is_empty() && events.is_empty() {
            parts.push(empty("Nothing to book yet", "Please look again later."));
        }
        if !services.is_empty() {
            parts.push(section("Book a time", services));
        }
        if !events.is_empty() {
            let rows = events.iter().map(|(e, room)| {
                let v = &e.v;
                let price = self.price(v.cents("price"));
                let several = room.on().count() > 1;
                let about = [
                    self.at(v.s("place"), v.at("startsAt")),
                    if several {
                        format!("From {price}")
                    } else {
                        price
                    },
                    left_text(room.left, "places left", "Full"),
                ];
                let go = vec![Action::navigate(format!("event/{}", e.id))];
                entry(
                    v.s("title"),
                    about.join(" · "),
                    tone::ACCENT,
                    Some(("See it", go)),
                )
            });
            parts.push(section("Classes and events", [timeline(rows)]));
        }
        Ok(Screen::new(
            "bookings-home",
            &self.setup.name,
            column(parts),
        ))
    }

    /// A price of the list: with the word that tax comes on top.
    fn price(&self, cents: i64) -> String {
        if cents == 0 {
            return "Free".into();
        }
        let tax = self.setup.settings.tax.extra(&self.setup.currency);
        format!("{} {tax}", self.setup.money(cents))
            .trim_end()
            .to_owned()
    }

    /// The services on the page, each with the way to its free times.
    async fn services(&self) -> ApiResult<Vec<Node>> {
        let shown = doc! { "values.active": true, "values.public": true };
        let sort = doc! { "values.position": 1, "values.name": 1 };
        let found = self.cx.find("services", shown, sort).await?;
        let one = |s: &Rec| {
            let v = &s.v;
            let price = self.price(v.cents("price"));
            let facts = if lengths::chosen(v) {
                format!("From {} · {price} an hour", lengths::words(v.n("duration")))
            } else {
                format!("{} min · {price}", v.n("duration"))
            };
            let mut lines = Vec::from_iter(self.picture(v, v.s("name")));
            lines.extend(said(v.s("description"), "caption"));
            let go = vec![Action::navigate(format!("service/{}", s.id))];
            lines.push(row([
                text(facts, "body"),
                button("See times", "secondary", go),
            ]));
            card(Some(v.s("name")), lines)
        };
        Ok(found.iter().map(one).collect())
    }

    /// Events people can book now that also match, with how many places are left.
    async fn events(&self, more: mongodb::bson::Document) -> ApiResult<Vec<(Rec, Room)>> {
        let mut open = doc! { "values.public": true, "values.status": "published", "values.startsAt": { "$gt": iso(now()) } };
        open.extend(more);
        let sort = doc! { "values.startsAt": 1 };
        let found = self.cx.find(events::MODULE, open, sort).await?;
        let kept = events::kept(self.cx).await?;
        let open = |e: &Rec| events::takes(&e.v);
        let mut out = Vec::new();
        for e in found.into_iter().filter(open) {
            let room = events::room(&e, &kept)?;
            if room.sells() {
                out.push((e, room));
            }
        }
        out.truncate(LISTED);
        Ok(out)
    }

    async fn mine(&self) -> ApiResult<Screen> {
        let bookings = all(self.cx, &self.me).await?;
        let next = ahead(&bookings);
        let is_next = |b: &Booking| next.iter().any(|n| n.rec.id == b.rec.id);
        let over: Vec<Value> = bookings
            .iter()
            .filter(|b| !is_next(b))
            .take(LISTED)
            .map(|b| self.line(b))
            .collect();
        let mut parts = Vec::new();
        if next.is_empty() {
            let go = vec![Action::navigate("home")];
            parts.push(empty("Nothing booked", "What you book appears here."));
            parts.push(button("Book something", "primary", go));
        } else {
            let rows: Vec<Value> = next.iter().map(|b| self.line(b)).collect();
            parts.push(section("Coming up", [timeline(rows)]));
        }
        let mut lists = Vec::new();
        for w in waits(self.cx, &self.me, "").await? {
            let Ok(e) = self.cx.get(events::MODULE, w.v.s("event")).await else {
                continue;
            };
            let (word, colour) = if w.v.s("status") == "offered" {
                ("A place is kept for you", tone::SUCCESS)
            } else {
                ("You wait for a place", tone::INFO)
            };
            let when = self.at(e.v.s("place"), e.v.at("startsAt"));
            let go = vec![Action::navigate(format!("event/{}", e.id))];
            let about = format!("{when} · {word}");
            lists.push(entry(e.v.s("title"), about, colour, Some(("See it", go))));
        }
        if !lists.is_empty() {
            parts.push(section("Waiting lists", [timeline(lists)]));
        }
        if !over.is_empty() {
            parts.push(section("Before", [timeline(over)]));
        }
        Ok(Screen::new("bookings-mine", "My bookings", column(parts)))
    }

    /// The next days with free times of a service; `pick` makes the actions of a time from its start.
    async fn times(
        &self,
        asked: Days,
        more: &str,
        pick: impl Fn(&str, &str) -> Vec<Action>,
    ) -> ApiResult<Vec<Node>> {
        if !asked.from.is_empty() && !is_date(&asked.from) {
            return Err(ApiError::not_found("No such day."));
        }
        let found = {
            let asked = Days {
                days: LOOK_AHEAD,
                ..asked
            };
            free(self.cx, &self.setup, &asked).await?
        };
        let mut days: Vec<(&str, Vec<Node>)> = Vec::new();
        for s in found["slots"].as_array().into_iter().flatten() {
            let get = |key: &str| s[key].as_str().unwrap_or_default();
            let (day, time) = (get("day"), get("time"));
            if days.last().is_none_or(|d| d.0 != day) {
                if days.len() == DAYS_SHOWN {
                    break;
                }
                days.push((day, Vec::new()));
            }
            let go = button(time, "secondary", pick(get("start"), &label(day, time)));
            if let Some(d) = days.last_mut() {
                d.1.push(go);
            }
        }
        let last = match days.last() {
            Some((day, _)) => (*day).to_owned(),
            None => found["until"].as_str().unwrap_or_default().to_owned(),
        };
        let mut parts: Vec<Node> = if days.is_empty() {
            vec![empty(
                "No free times",
                "There is nothing free in these weeks.",
            )]
        } else {
            days.into_iter()
                .map(|(day, times)| {
                    section(label(day, "").trim_end_matches(", "), [grid(90, times)])
                })
                .collect()
        };
        let later = Action::navigate(format!("{more}/{}", add_days(&last, 1)));
        parts.push(button("Later days", "text", vec![later]));
        Ok(parts)
    }

    /// A service with its free times. Where visitors choose how long, `minutes` is their choice, empty for the shortest.
    async fn service(&self, id: &str, minutes: &str, from: &str) -> ApiResult<Screen> {
        let s = on_page(self.cx, "services", id).await?;
        if minutes.is_empty() && from.is_empty() {
            visits::seen(self.cx, &self.setup, "services", id).await?;
        }
        let v = &s.v;
        let choice = lengths::all(v);
        let minutes = length_of(v, minutes)?;
        let mut parts = Vec::from_iter(self.picture(v, v.s("name")));
        parts.extend(said(v.s("description"), "body"));
        let price = self.price(v.cents("price"));
        let chosen = if choice.is_empty() {
            parts.push(key_values(vec![
                ("Takes".to_owned(), format!("{} minutes", v.n("duration"))),
                ("Price from".to_owned(), price),
            ]));
            String::new()
        } else {
            parts.push(key_values([("Price for an hour".to_owned(), price)]));
            let one = |m: &i64| {
                let look = if *m == minutes {
                    "primary"
                } else {
                    "secondary"
                };
                let go = vec![Action::navigate(format!("hours/{id}/{m}"))];
                button(&lengths::words(*m), look, go)
            };
            parts.push(section("How long?", [grid(90, choice.iter().map(one))]));
            format!("/{minutes}")
        };
        let pick = |start: &str, _: &str| {
            let ms = crate::cx::ms_of(start).unwrap_or(0);
            vec![Action::navigate(format!("book/{id}/{ms}{chosen}"))]
        };
        let more = if chosen.is_empty() {
            format!("service/{id}")
        } else {
            format!("hours/{id}{chosen}")
        };
        let asked = Days {
            service: id.to_owned(),
            from: from.to_owned(),
            minutes,
            ..Days::default()
        };
        parts.extend(self.times(asked, &more, pick).await?);
        Ok(Screen::new("bookings-service", v.s("name"), column(parts)))
    }

    async fn book(&self, id: &str, start: &str, minutes: &str) -> ApiResult<Screen> {
        let s = on_page(self.cx, "services", id).await?;
        let minutes = length_of(&s.v, minutes)?;
        // Up to the year 9999, which is all a date can say.
        let start: i64 = start
            .parse()
            .ok()
            .filter(|ms| (0..253_402_300_800_000).contains(ms))
            .ok_or_else(|| ApiError::not_found("No such time."))?;
        let plan = Plan::new(&self.setup, &s, Crew::of(self.cx, id).await?).lasting(minutes);
        let person = |r: &&Rec| (r.id.clone(), r.v.s("name").to_owned());
        let offer = Offer {
            of: &s,
            kind: "service",
            start,
            end: start + plan.minutes() * crate::cx::MINUTE,
            minutes,
            types: Vec::new(),
            most: s.v.n("maxGuests").max(1),
            with: plan.people().iter().map(person).collect(),
        };
        let (parts, form) = self.form(&offer).await?;
        let root = column(parts);
        Ok(filled(
            Screen::new("bookings-book", s.v.s("name"), root),
            &form,
        ))
    }

    async fn event(&self, id: &str) -> ApiResult<Screen> {
        let e = on_page(self.cx, events::MODULE, &events::named(self.cx, id).await?).await?;
        let (v, id) = (&e.v, &e.id);
        visits::seen(self.cx, &self.setup, events::MODULE, id).await?;
        let found = self.events(doc! { "_id": id }).await?;
        let left = found.first().map(|(_, room)| room.left);
        let waits = waits(self.cx, &self.me, id).await?;
        let kept = offered(&waits).filter(|_| v.s("status") == "published");
        let mut parts = Vec::from_iter(self.picture(v, v.s("title")));
        parts.extend(said(v.s("description"), "body"));
        parts.extend(waits.iter().flat_map(|w| self.waiting(&e, w)));
        let mut sold: Vec<_> = found.iter().flat_map(|(_, r)| r.on().cloned()).collect();
        if !sold.is_empty() {
            parts.push(self.tickets_of(&sold));
        }
        let most = v.n("maxGuests").max(1);
        let room = match (kept, left) {
            (Some(w), _) => {
                // What is kept for them is one kind of ticket.
                let (all, guests) = (e.detail::<events::Detail>()?, w.v.n("guests"));
                let mine = types::wanted(w);
                let of = all.types().iter().filter(|t| t.id == mine);
                let of: Vec<_> = of.map(|t| (t.clone(), guests)).collect();
                if !of.is_empty() {
                    sold = of;
                }
                guests
            }
            (None, Some(n)) => {
                parts.push(if n == 0 {
                    banner("This event is full.", tone::WARNING)
                } else {
                    badge(format!("{n} places left"), tone::INFO)
                });
                most.min(n)
            }
            (None, None) => {
                parts.push(banner("Booking for this event has closed.", tone::WARNING));
                0
            }
        };
        let mut form = Vec::new();
        if room > 0 {
            let offer = Offer {
                of: &e,
                kind: "event",
                start: v.at("startsAt"),
                end: v.at("endsAt"),
                minutes: 0,
                types: sold.iter().filter(|t| t.1 > 0).cloned().collect(),
                most: room,
                with: Vec::new(),
            };
            let (more, fields) = self.form(&offer).await?;
            parts.extend(more);
            form = fields;
        }
        let go = |what: &str| vec![Action::navigate(format!("{what}/{id}"))];
        let short = sold.iter().any(|t| t.1 < most) || left.is_some_and(|n| n < most);
        if waits.is_empty() && left.is_some() && short {
            if room > 0 {
                parts.push(text("More people than places are left?", "caption"));
            }
            parts.push(button("Join the waiting list", "secondary", go("wait")));
        }
        parts.push(button("Tell me news of this event", "text", go("follow")));
        let screen = Screen::new("bookings-event", v.s("title"), column(parts));
        Ok(filled(screen, &form).form("change", &[]))
    }

    /// The kinds of tickets with their prices and what is left of each.
    fn tickets_of(&self, types: &[(TicketType, i64)]) -> Node {
        let one = |(t, left): &(TicketType, i64)| {
            let left = left_text(*left, "left", "Sold out");
            let about = [t.note.clone(), self.price(t.cents()), left];
            let about: Vec<String> = about.into_iter().filter(|a| !a.is_empty()).collect();
            (t.name.clone(), about.join(" · "))
        };
        section("Tickets", [key_values(types.iter().map(one))])
    }

    /// Their place on a waiting list: how it stands, and the way off it.
    fn waiting(&self, e: &Rec, w: &Rec) -> Vec<Node> {
        let v = &w.v;
        let word = if v.s("status") == "offered" {
            let until = self.at(e.v.s("place"), v.at("offeredUntil"));
            let text = format!("A place is kept for you until {until}. Book it here.");
            banner(text, tone::SUCCESS)
        } else {
            let of = match v.s("ticketType") {
                "" => String::new(),
                name => format!(" for {name}"),
            };
            let text = format!(
                "You are on the waiting list{of}. We write to {} when a place comes free.",
                v.s("email")
            );
            banner(text, tone::INFO)
        };
        let url = self.url(&format!("wait/{}/leave", w.id));
        let call = Action::send("POST", url, json!({}), "change", vec![Action::Reload]);
        let ask = Action::confirm("Leave the waiting list?", "", "Leave it", vec![call]);
        let off = button("Leave the waiting list", "text", vec![ask]).set("busy", "change.busy");
        vec![word, off]
    }

    /// The waiting list or the news of an event: first the address, then the code that was sent to it.
    async fn by_mail(&self, what: &str, id: &str, ticket: &str) -> ApiResult<Screen> {
        let e = on_page(self.cx, events::MODULE, id).await?;
        let waits = what == "wait";
        let (title, done) = if waits {
            ("Waiting list", "You are on the waiting list.")
        } else {
            ("News", "We write to you when there is news.")
        };
        let mut f = Form::new("mail");
        f.fixed("event", id);
        let mut parts = vec![text(e.v.s("title"), "title")];
        if ticket.is_empty() {
            let why = if waits {
                "We write to you when a place comes free. First we send a code to see that the address is yours."
            } else {
                "We write to you when there is news of this event. First we send a code to see that the address is yours."
            };
            parts.push(text(why, "body"));
            let last = all(self.cx, &self.me).await?;
            let email = last.first().map_or("", |b| b.rec.v.s("email"));
            f.fixed("what", what);
            f.text("email", "Email", email).typed("email");
            let then = vec![Action::navigate("$event.route")];
            let send = f.send("POST", self.url("code"), then);
            parts.extend(f.with_button("Send me a code", send));
        } else {
            parts.push(text("Enter the code from our email.", "body"));
            f.fixed("ticket", ticket);
            f.text("code", "Code", "");
            if waits {
                f.text("name", "Your name", &self.me.name);
                let all: events::Detail = e.detail()?;
                let on = all.types().iter().filter(|t| t.on);
                let on: Vec<(String, String)> =
                    on.map(|t| (t.id.clone(), t.name.clone())).collect();
                if let Some((first, _)) = on.first() {
                    f.pick("ticketType", "Ticket", &on, first);
                }
                let n: Vec<(String, String)> = (1..=e.v.n("maxGuests").max(1))
                    .map(|n| (n.to_string(), n.to_string()))
                    .collect();
                f.pick("guests", "People", &n, "1");
            }
            let then = vec![
                Action::toast(done, tone::SUCCESS),
                Action::navigate("$event.route"),
            ];
            let send = f.send("POST", self.url(what), then);
            parts.extend(f.with_button("Confirm", send));
        }
        Ok(f.on(Screen::new("bookings-mail", title, column(parts))))
    }

    /// What is booked, for how much and under which rules, and the form that books it with its first values.
    async fn form(&self, o: &Offer<'_>) -> ApiResult<(Vec<Node>, Vec<(String, Value)>)> {
        let v = &o.of.v;
        let id = |kind: &str| {
            if o.kind == kind {
                o.of.id.clone()
            } else {
                String::new()
            }
        };
        let ask = Ask {
            service: id("service"),
            event: id("event"),
            start: o.start,
            minutes: o.minutes,
            // The price of each one is told in the choice.
            ticket: o.types.first().map_or_else(String::new, |t| t.0.id.clone()),
            guests: 1,
            ..Ask::default()
        };
        let q = bookings::quote(self.cx, &self.setup, &ask).await?;
        let mut facts = vec![("When".to_owned(), self.at(v.s("place"), o.start))];
        if let Some(p) = self.setup.place(v.s("place")) {
            facts.push(("Where".to_owned(), address(p)));
        }
        if o.minutes > 0 {
            facts.push(("How long".to_owned(), lengths::words(o.minutes)));
        }
        let each = o.kind == "event" || v.on("perPerson");
        let word = if each && o.most > 1 {
            "Price per person"
        } else {
            "Price"
        };
        if o.types.is_empty() {
            facts.push((word.to_owned(), self.price(q.each)));
        }
        let tax = price::word(&self.setup.currency);
        if q.tax > 0 && q.included {
            facts.push((format!("{tax} in it"), self.setup.money(q.tax)));
        } else if q.tax > 0 {
            facts.push((format!("With {tax}"), self.setup.money(q.total)));
        }
        if q.now > 0 && q.now < q.total {
            facts.push(("To pay now".to_owned(), self.setup.money(q.now)));
        }
        let mut parts = vec![key_values(facts)];
        let bookings = all(self.cx, &self.me).await?;
        if let Some(other) = clash(&bookings, o.start, o.end, "") {
            let what = other.rec.v.s("what");
            parts.push(banner(
                format!("You have {what} booked at that time."),
                tone::WARNING,
            ));
        }
        let email = bookings.first().map_or("", |b| b.rec.v.s("email"));
        let mut state = vec![
            ("name".to_owned(), json!(self.me.name)),
            ("email".to_owned(), json!(email)),
            ("guests".to_owned(), json!("1")),
            ("with".to_owned(), json!("")),
            ("note".to_owned(), json!("")),
            ("invites".to_owned(), json!("")),
            ("ticketType".to_owned(), json!(ask.ticket)),
        ];
        let input =
            |key: &str, label: &str| text_field(&format!("book.{key}"), label, "book.errors", key);
        parts.push(input("name", "Your name"));
        parts.push(input("email", "Email for the confirmation"));
        if !o.types.is_empty() {
            let name = |(t, _): &(TicketType, i64)| {
                let text = format!("{} · {}", t.name, self.price(t.cents()));
                (t.id.clone(), text)
            };
            let all: Vec<(String, String)> = o.types.iter().map(name).collect();
            parts.push(select(
                "book.ticketType",
                "Ticket",
                &pairs(&all),
                "book.errors",
                "ticketType",
            ));
        }
        if o.most > 1 {
            let n: Vec<(String, String)> = (1..=o.most)
                .map(|n| (n.to_string(), n.to_string()))
                .collect();
            parts.push(select(
                "book.guests",
                "People",
                &pairs(&n),
                "book.errors",
                "guests",
            ));
        }
        if o.with.len() > 1 {
            let mut people = vec![(String::new(), "Anyone".to_owned())];
            people.extend(o.with.iter().cloned());
            parts.push(select(
                "book.with",
                "With",
                &pairs(&people),
                "book.errors",
                "with",
            ));
        }
        let mut answers = Vec::new();
        for (i, q) in questions::of(o.of)?.into_iter().enumerate() {
            let bind = format!("answer{i}");
            parts.push(question(
                &q,
                &format!("book.{bind}"),
                &format!("answers.{i}"),
            ));
            answers.push(signal(&format!("book.{bind}")));
            state.push((bind, json!("")));
        }
        if invites::alone(v) > 0 && o.kind == "service" || o.most > 1 {
            parts.push(input("invites", "Emails of others who come (optional)"));
        }
        parts.push(input("note", "Message (optional)"));
        let accepts = v.on("approval");
        if accepts {
            parts.push(banner(ACCEPTS, tone::INFO));
        }
        parts.push(self.rules(v.s("policy")));
        let body = json!({
            "service": ask.service, "event": ask.event, "start": iso(o.start), "minutes": o.minutes,
            "ticketType": signal("book.ticketType"), "accepted": true, "attempt": new_id(),
            "name": signal("book.name"), "email": signal("book.email"), "guests": signal("book.guests"),
            "with": signal("book.with"), "note": signal("book.note"), "invites": signal("book.invites"), "answers": answers,
        });
        let done = vec![Action::navigate("$event.route")];
        let go = Action::send("POST", self.url("book"), body, "book", done);
        parts.push(submit(
            if accepts {
                "Accept the rules and ask"
            } else {
                "Accept the rules and book"
            },
            "book.busy",
            None,
            vec![go],
        ));
        Ok((parts, state))
    }

    /// The rules of cancelling, and what else people accept.
    fn rules(&self, policy: &str) -> Node {
        let policy = self.setup.policy(policy);
        let s = &self.setup.settings;
        let mut lines: Vec<Node> = policy
            .lines()
            .into_iter()
            .map(|l| text(l, "caption"))
            .collect();
        lines.extend(said(&policy.text, "caption"));
        lines.extend(said(&s.terms, "caption"));
        if s.privacy_url.starts_with("https://") {
            let url = s.privacy_url.clone();
            lines.push(button(
                "Privacy notice",
                "text",
                vec![Action::OpenUrl { url }],
            ));
        }
        card(Some("The rules"), lines)
    }

    async fn booking(&self, id: &str) -> ApiResult<Screen> {
        let b = mine(self.cx, &self.me, id).await?;
        let v = &b.rec.v;
        let (word, colour) = status(&b);
        let mut parts = vec![row([text(v.s("what"), "title"), badge(word, colour)])];
        parts.extend(self.paying(&b).await?);
        if b.detail.wait_team {
            parts.push(banner(ACCEPTS, tone::INFO));
        }
        parts.extend(said(v.s("cancelNote"), "body"));
        parts.push(key_values(self.facts(&b)));
        parts.extend(self.rating(&b).await?);
        if matches!(v.s("status"), "confirmed" | "completed") {
            parts.extend(tickets(&b));
            let url = self.url(&format!("bookings/{id}/tickets.pdf"));
            parts.push(button(
                "Save as PDF",
                "secondary",
                vec![Action::OpenUrl { url }],
            ));
            if b.link().starts_with("https://") {
                let url = b.link().to_owned();
                parts.push(button(
                    "Join online",
                    "secondary",
                    vec![Action::OpenUrl { url }],
                ));
            }
            if let Some(how) = said(&b.detail.prepare, "body") {
                parts.push(section("How to prepare", [how]));
            }
        }
        if v.s("status") != "cancelled" {
            parts.push(self.on_the_way(&b));
        }
        if v.cents("refundDue") > 0 {
            let due = self.setup.money(v.cents("refundDue"));
            parts.push(banner(format!("You get {due} back."), tone::INFO));
        }
        if b.live() && invites::most(&b) > 0 {
            let go = vec![Action::navigate(format!("invite/{id}"))];
            parts.push(button("Invite others", "secondary", go));
        }
        parts.extend(self.changes(&b));
        Ok(Screen::new("bookings-booking", v.s("number"), column(parts)).form("change", &[]))
    }

    /// Into the phone's calendar, and to the place on a map.
    fn on_the_way(&self, b: &Booking) -> Node {
        let url = self.url(&format!("bookings/{}/calendar.ics", b.rec.id));
        let mut go = vec![button(
            "Add to calendar",
            "secondary",
            vec![Action::OpenUrl { url }],
        )];
        let place = self.setup.place(b.rec.v.s("place"));
        let map = place.map_or("", |p| p.v.s("map"));
        if map.starts_with("https://") {
            let url = map.to_owned();
            go.push(button(
                "Show on a map",
                "secondary",
                vec![Action::OpenUrl { url }],
            ));
        }
        row(go)
    }

    fn facts(&self, b: &Booking) -> Vec<(String, String)> {
        let v = &b.rec.v;
        let mut facts = vec![("When".to_owned(), self.when(b))];
        if let Some(p) = self.setup.place(v.s("place")) {
            facts.push(("Where".to_owned(), address(p)));
        }
        if let Some(r) = self.setup.resources.get(v.s("resource")) {
            facts.push(("With".to_owned(), r.v.s("name").to_owned()));
        }
        if !v.s("ticketType").is_empty() {
            facts.push(("Ticket".to_owned(), v.s("ticketType").to_owned()));
        }
        facts.push(("People".to_owned(), v.n("guests").to_string()));
        let total = match v.cents("price") {
            0 => "Free".to_owned(),
            n => self.setup.money(n),
        };
        facts.push(("Price".to_owned(), total));
        let tax = notices::taxed(&self.setup, b);
        if !tax.is_empty() {
            facts.push((price::word(&self.setup.currency).to_owned(), tax));
        }
        if v.cents("paid") > 0 {
            facts.push(("Paid".to_owned(), self.setup.money(v.cents("paid"))));
        }
        facts
    }

    /// How to pay what is still owed, while the place is held: on a page of the payment gateway, and by the
    /// organization's own link where there is no gateway or it did not answer.
    async fn paying(&self, b: &Booking) -> ApiResult<Vec<Node>> {
        let owed = b.owed();
        if !b.live() || owed == 0 || b.detail.wait_team {
            return Ok(Vec::new());
        }
        if let Some(c) = b.claim() {
            let text = format!(
                "We look for your UPI payment {}. Your place is kept until we answer.",
                c.reference
            );
            return Ok(vec![banner(text, tone::INFO)]);
        }
        let until = self.at(b.rec.v.s("place"), b.rec.v.at("holdUntil"));
        let due = self.setup.money(owed);
        let mut parts = vec![banner(
            format!("Pay {due} by {until} to keep your place."),
            tone::WARNING,
        )];
        if let Some(c) = b.detail.claims.last().filter(|c| c.status == "rejected") {
            let text = format!(
                "We did not find your UPI payment {}. {}",
                c.reference, c.note
            );
            parts.push(banner(text.trim_end(), tone::ERROR));
        }
        if !upi::code(&self.setup, b).is_empty() {
            let go = vec![Action::navigate(format!("upi/{}", b.rec.id))];
            parts.push(button("Pay by UPI", "primary", go));
        }
        let page = online::state(self.cx, &self.setup, b).await?;
        if page["on"] == json!(true) {
            let url = self.url(&format!("bookings/{}/pay", b.rec.id));
            let done = vec![Action::navigate("$event.route")];
            let go = Action::send("POST", url, json!({}), "change", done);
            parts.push(button("Pay online", "primary", vec![go]).set("busy", "change.busy"));
        }
        if page["on"] != json!(true) || page["status"] == "failed" {
            parts.extend(self.own_way(b));
        }
        Ok(parts)
    }

    /// What the organization says about paying, and its own link.
    fn own_way(&self, b: &Booking) -> Vec<Node> {
        let mut parts = Vec::from_iter(said(&self.setup.settings.pay_note, "body"));
        if let Some(url) = notices::pay_link(&self.setup, b) {
            parts.push(button("Pay now", "primary", vec![Action::OpenUrl { url }]));
            parts.push(button("I have paid", "text", vec![Action::Reload]));
        }
        parts
    }

    /// The page of the payment gateway, and what became of it.
    async fn pay(&self, id: &str) -> ApiResult<Screen> {
        let b = mine(self.cx, &self.me, id).await?;
        let page = online::state(self.cx, &self.setup, &b).await?;
        let mut parts = vec![text(b.rec.v.s("what"), "title")];
        let again = |label: &str| button(label, "secondary", vec![Action::Reload]);
        let go = |label: &str| {
            let there = vec![Action::navigate(format!("booking/{id}"))];
            button(label, "text", there)
        };
        if b.live() && b.owed() > 0 {
            parts.push(key_values([(
                "To pay".to_owned(),
                self.setup.money(b.owed()),
            )]));
        }
        match page["status"].as_str().unwrap_or_default() {
            _ if !b.live() => parts.push(banner("This booking is over or cancelled.", tone::ERROR)),
            _ if b.owed() == 0 => parts.push(banner("Paid. Thank you!", tone::SUCCESS)),
            "open" => {
                let url = page["url"].as_str().unwrap_or_default().to_owned();
                parts.push(button("Pay now", "primary", vec![Action::OpenUrl { url }]));
                parts.push(again("I have paid"));
            }
            "waiting" => {
                parts.push(banner("The payment page is being made.", tone::INFO));
                parts.push(again("Check again"));
            }
            _ => {
                let text = "The payment page did not open. Try again, or pay another way.";
                parts.push(banner(text, tone::WARNING));
                parts.extend(self.own_way(&b));
            }
        }
        parts.push(go("My booking"));
        Ok(Screen::new("bookings-pay", "Pay", column(parts)))
    }

    /// Paying by UPI: the code to scan, and the reference of the bank.
    async fn upi(&self, id: &str) -> ApiResult<Screen> {
        let b = mine(self.cx, &self.me, id).await?;
        let code = upi::code(&self.setup, &b);
        if code.is_empty() {
            return Err(ApiError::not_found(
                "This booking cannot be paid by UPI now.",
            ));
        }
        let mut parts = vec![
            text(
                "Scan the code with your UPI app, or pay to the UPI ID below. Then enter the reference of your bank.",
                "body",
            ),
            qr(code, "Pay by UPI"),
            key_values([
                ("To pay".to_owned(), self.setup.money(b.owed())),
                ("UPI ID".to_owned(), self.setup.settings.upi_id.clone()),
                ("Note".to_owned(), b.rec.v.s("number").to_owned()),
            ]),
        ];
        let mut f = Form::new("upi");
        f.text("reference", "Reference of your bank (UTR)", "");
        let then = vec![Action::navigate("$event.route")];
        let send = f.send("POST", self.url(&format!("bookings/{id}/upi")), then);
        parts.extend(f.with_button("I have paid", send));
        parts.push(text(
            "We look for the money and tell you. Your place is kept until then.",
            "caption",
        ));
        Ok(f.on(Screen::new("bookings-upi", "Pay by UPI", column(parts))))
    }

    /// What they thought of a visit that is over, or the way to say it.
    async fn rating(&self, b: &Booking) -> ApiResult<Option<Node>> {
        if !ratings::open(b) {
            return Ok(None);
        }
        let mut parts = Vec::new();
        let given = ratings::of(self.cx, &b.rec.id).await?;
        let label = if let Some(r) = &given {
            parts.push(text(stars(r.v.n("stars")), "body"));
            parts.extend(said(r.v.s("comment"), "body"));
            "Change it"
        } else {
            "Rate it"
        };
        let go = vec![Action::navigate(format!("rate/{}", b.rec.id))];
        parts.push(button(label, "secondary", go));
        Ok(Some(section("How was it?", parts)))
    }

    async fn rate(&self, id: &str) -> ApiResult<Screen> {
        let b = mine(self.cx, &self.me, id).await?;
        if !ratings::open(&b) {
            return Err(ApiError::not_found("You can rate it after your visit."));
        }
        let given = ratings::of(self.cx, id).await?;
        let (n, comment) = given
            .as_ref()
            .map_or((5, ""), |r| (r.v.n("stars"), r.v.s("comment")));
        let all: Vec<(String, String)> = (1..=5).rev().map(|n| (n.to_string(), stars(n))).collect();
        let mut f = Form::new("rate");
        f.pick("stars", "Stars", &all, &n.to_string());
        f.text("comment", "What should we know? (optional)", comment)
            .long();
        let then = vec![
            Action::toast("Thank you!", tone::SUCCESS),
            Action::navigate("$event.route"),
        ];
        let send = f.send("POST", self.url(&format!("bookings/{id}/rate")), then);
        let mut parts = vec![text(b.rec.v.s("what"), "title")];
        parts.extend(f.with_button("Send", send));
        Ok(f.on(Screen::new("bookings-rate", "How was it?", column(parts))))
    }

    /// Who else gets the invite.
    async fn invite(&self, id: &str) -> ApiResult<Screen> {
        let b = mine(self.cx, &self.me, id).await?;
        let most = invites::most(&b);
        if !b.live() || most <= 0 {
            return Err(ApiError::not_found("Nobody can be invited to this."));
        }
        let now: Vec<&str> = b.detail.invites.iter().map(|i| i.email.as_str()).collect();
        let mut f = Form::new("invite");
        f.text(
            "invites",
            "Emails, with commas between them",
            &now.join(", "),
        )
        .long();
        let then = vec![Action::navigate("$event.route")];
        let send = f.send("POST", self.url(&format!("bookings/{id}/invites")), then);
        let mut parts = vec![text(
            format!("They get the time, the place and the way to join by email. At most {most}."),
            "body",
        )];
        parts.extend(f.with_button("Save", send));
        Ok(f.on(Screen::new(
            "bookings-invite",
            "Invite others",
            column(parts),
        )))
    }

    /// Moving and cancelling, as long as the rules allow it.
    fn changes(&self, b: &Booking) -> Vec<Node> {
        let (v, d) = (&b.rec.v, &b.detail);
        let start = v.at("startsAt");
        if !b.live() || start <= now() {
            return Vec::new();
        }
        if !d.policy.open(start, now()) {
            let late = "It is too late to change this in the app. Please contact us.";
            return vec![text(late, "caption")];
        }
        let mut parts = Vec::new();
        if v.n("moves") < d.policy.moves {
            let go = vec![Action::navigate(format!("move/{}", b.rec.id))];
            parts.push(button("Move it", "secondary", go));
        }
        let back = if d.free {
            b.kept()
        } else {
            d.policy.back(b.kept(), start, now())
        };
        let money = match (b.kept(), back) {
            (0, _) => "Your place goes to somebody else.".to_owned(),
            (_, 0) => "Under the rules you get no money back.".to_owned(),
            _ => format!("You get {} back.", self.setup.money(back)),
        };
        let url = self.url(&format!("bookings/{}/cancel", b.rec.id));
        let call = Action::send("POST", url, json!({}), "change", vec![Action::Reload]);
        let sure = Action::confirm("Cancel this booking?", &money, "Cancel it", vec![call]);
        parts.push(button("Cancel booking", "danger", vec![sure]).set("busy", "change.busy"));
        parts
    }

    /// Another time for a service, or another date of a repeating event.
    async fn moving(&self, id: &str, from: &str) -> ApiResult<Screen> {
        let b = mine(self.cx, &self.me, id).await?;
        let v = &b.rec.v;
        let url = self.url(&format!("bookings/{id}/move"));
        let go = |body: Value, when: &str| {
            let then = vec![Action::navigate("$event.route")];
            let call = Action::send("POST", url.clone(), body, "change", then);
            vec![Action::confirm(
                "Move your booking?",
                when,
                "Move it",
                vec![call],
            )]
        };
        let mut parts = vec![text(format!("Now: {}", self.when(&b)), "body")];
        if v.s("event").is_empty() {
            let pick = |start: &str, when: &str| go(json!({ "start": start }), when);
            let more = format!("move/{id}");
            let asked = Days {
                service: v.s("service").to_owned(),
                from: from.to_owned(),
                guests: v.n("guests"),
                minutes: b.minutes(),
                ..Days::default()
            };
            parts.extend(self.times(asked, &more, pick).await?);
        } else {
            let rows = self.other_dates(&b).await?;
            let rows: Vec<Value> = rows
                .iter()
                .map(|(e, left)| {
                    let when = self.at(e.v.s("place"), e.v.at("startsAt"));
                    let act = go(json!({ "event": e.id }), &when);
                    entry(
                        when,
                        format!("{left} places left"),
                        tone::INFO,
                        Some(("Choose", act)),
                    )
                })
                .collect();
            parts.push(if rows.is_empty() {
                empty(
                    "No other date",
                    "There is no other date with places for you.",
                )
            } else {
                timeline(rows)
            });
        }
        Ok(Screen::new("bookings-move", v.s("what"), column(parts)).form("change", &[]))
    }

    async fn other_dates(&self, b: &Booking) -> ApiResult<Vec<(Rec, i64)>> {
        let now = self.cx.get(events::MODULE, b.rec.v.s("event")).await?;
        if now.v.s("series").is_empty() {
            return Ok(Vec::new());
        }
        let same = doc! { "values.series": now.v.s("series"), "values.unlisted": { "$ne": true }, "_id": { "$ne": &now.id } };
        let each = types::price(&now, &b.detail.ticket)?;
        let name = b.rec.v.s("ticketType");
        let mut out = Vec::new();
        for (e, room) in self.events(same).await? {
            let on: Vec<TicketType> = room.on().map(|t| t.0.clone()).collect();
            let ticket = types::like(&on, &b.detail.ticket, name, each);
            let (price, left) = match ticket {
                Some(t) => (t.cents(), room.left_of(&t.id)),
                None => (e.v.cents("price"), room.left),
            };
            // One with another price has to be booked anew.
            let known = ticket.is_some() || on.is_empty();
            if known && price == each && left >= b.rec.v.n("guests") {
                out.push((e, left));
            }
        }
        Ok(out)
    }
}

/// Said where the team accepts people one by one.
const ACCEPTS: &str =
    "The team accepts each person. Your place is sure once they say yes, and we tell you.";

/// `5 of 5 stars`.
fn stars(n: i64) -> String {
    format!("{n} of 5 stars")
}

/// The field for one question; `bind` is its signal and `field` what the server calls it.
fn question(q: &Question, bind: &str, field: &str) -> Node {
    let label = if q.needed {
        q.text.clone()
    } else {
        format!("{} (optional)", q.text)
    };
    let options = match q.kind.as_str() {
        "tick" => vec![questions::YES.to_owned()],
        "choice" => q.options.clone(),
        kind => {
            let field = text_field(bind, &label, "book.errors", field);
            return if kind == "long" {
                field.set("multiline", true)
            } else {
                field
            };
        }
    };
    let none = if q.kind == "tick" { "No" } else { "Choose" };
    let mut all = vec![(String::new(), none.to_owned())];
    all.extend(options.into_iter().map(|o| (o.clone(), o)));
    select(bind, &label, &pairs(&all), "book.errors", field)
}

/// `3 places left`, or that there are none.
fn left_text(left: i64, some: &str, none: &str) -> String {
    if left > 0 {
        format!("{left} {some}")
    } else {
        none.to_owned()
    }
}

/// The length in an address: one a visitor may choose, or the shortest when none is given. 0 for a fixed length.
fn length_of(service: &Values, given: &str) -> ApiResult<i64> {
    let all = lengths::all(service);
    let gone = || ApiError::not_found("No such length.");
    if given.is_empty() {
        return Ok(all.first().copied().unwrap_or(0));
    }
    let minutes = given.parse().map_err(|_| gone())?;
    all.contains(&minutes).then_some(minutes).ok_or_else(gone)
}

fn filled(screen: Screen, fields: &[(String, Value)]) -> Screen {
    let fields: Vec<(&str, Value)> = fields
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    screen.form("book", &fields)
}

fn address(place: &Rec) -> String {
    let parts = ["name", "address", "city"].map(|k| place.v.s(k));
    let there: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
    there.join(", ")
}
