//! Screens of the customers' phone app as server-driven UI (`sdui/README.md`), so a change here reaches Android, iOS and
//! the web without a release: `GET /api/public/bookings/{org}/me/screens/{route}` with `home`, `mine`,
//! `service/{id}[/{day}]` (free times), `book/{service}/{start}`, `event/{id}`, `booking/{id}` and `move/{id}[/{day}]`.
//! The profile is a screen of the Customers portal.
//!
//! Every screen is checked with `dashapp_sdui::check` before it is sent.

use crate::bookings::{self, Ask, Booking};
use crate::chat::label;
use crate::cx::{Cx, Read, Rec, Values, amount, iso, new_id, now};
use crate::me::{ahead, all, clash, mine};
use crate::public::{Answer, LOOK, enter, free, on_page, visitor};
use crate::setup::{Setup, questions};
use crate::slots::Crew;
use crate::{events, notices, slots::Plan};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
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
        ["service", id] => v.service(id, "").await?,
        ["service", id, day] => v.service(id, day).await?,
        ["book", service, start] => v.book(service, start).await?,
        ["event", id] => v.event(id).await?,
        ["booking", id] => v.booking(id).await?,
        ["move", id] => v.moving(id, "").await?,
        ["move", id, day] => v.moving(id, day).await?,
        _ => return Err(ApiError::not_found("No such screen.")),
    };
    let sent = screen.checked().map_err(|e| ApiError::internal(&e))?;
    Ok(Json(sent))
}

fn status(b: &Booking) -> (&'static str, &'static str) {
    match b.rec.v.s("status") {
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
        let events = self.events(doc! {}).await?;
        if services.is_empty() && events.is_empty() {
            parts.push(empty("Nothing to book yet", "Please look again later."));
        }
        if !services.is_empty() {
            parts.push(section("Book a time", services));
        }
        if !events.is_empty() {
            let rows = events.iter().map(|(e, left)| {
                let v = &e.v;
                let seats = if *left > 0 {
                    format!("{left} places left")
                } else {
                    "Full".into()
                };
                let about = [
                    self.at(v.s("place"), v.at("startsAt")),
                    self.price(v.cents("price")),
                    seats,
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

    fn price(&self, cents: i64) -> String {
        if cents == 0 {
            "Free".into()
        } else {
            self.setup.money(cents)
        }
    }

    /// The services on the page, each with the way to its free times.
    async fn services(&self) -> ApiResult<Vec<Node>> {
        let shown = doc! { "values.active": true, "values.public": true };
        let sort = doc! { "values.position": 1, "values.name": 1 };
        let found = self.cx.find("services", shown, sort).await?;
        let one = |s: &Rec| {
            let v = &s.v;
            let facts = format!("{} min · {}", v.n("duration"), self.price(v.cents("price")));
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
    async fn events(&self, more: mongodb::bson::Document) -> ApiResult<Vec<(Rec, i64)>> {
        let mut open = doc! { "values.public": true, "values.status": "published", "values.startsAt": { "$gt": iso(now()) } };
        open.extend(more);
        let sort = doc! { "values.startsAt": 1 };
        let found = self.cx.find(events::MODULE, open, sort).await?;
        let kept = events::kept(self.cx).await?;
        let left = |e: &Rec| {
            let kept = kept.get(&e.id).copied().unwrap_or(0);
            (e.v.n("seats") - e.v.n("booked") - kept).max(0)
        };
        let open = |e: &Rec| now() < e.v.at("closesAt").max(1);
        let all = found.into_iter().filter(open).take(LISTED);
        Ok(all
            .map(|e| {
                let n = left(&e);
                (e, n)
            })
            .collect())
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
        if !over.is_empty() {
            parts.push(section("Before", [timeline(over)]));
        }
        Ok(Screen::new("bookings-mine", "My bookings", column(parts)))
    }

    /// The next days with free times of a service; `pick` makes the actions of a time from its start.
    async fn times(
        &self,
        service: &str,
        from: &str,
        guests: i64,
        more: &str,
        pick: impl Fn(&str, &str) -> Vec<Action>,
    ) -> ApiResult<Vec<Node>> {
        if !from.is_empty() && !is_date(from) {
            return Err(ApiError::not_found("No such day."));
        }
        let found = free(self.cx, &self.setup, service, from, LOOK_AHEAD, guests, "").await?;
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

    async fn service(&self, id: &str, from: &str) -> ApiResult<Screen> {
        let s = on_page(self.cx, "services", id).await?;
        let v = &s.v;
        let mut parts = Vec::from_iter(self.picture(v, v.s("name")));
        parts.extend(said(v.s("description"), "body"));
        parts.push(key_values(vec![
            ("Takes".to_owned(), format!("{} minutes", v.n("duration"))),
            ("Price from".to_owned(), self.price(v.cents("price"))),
        ]));
        let pick = |start: &str, _: &str| {
            let ms = crate::cx::ms_of(start).unwrap_or(0);
            vec![Action::navigate(format!("book/{id}/{ms}"))]
        };
        let more = format!("service/{id}");
        parts.extend(self.times(id, from, 1, &more, pick).await?);
        Ok(Screen::new("bookings-service", v.s("name"), column(parts)))
    }

    async fn book(&self, id: &str, start: &str) -> ApiResult<Screen> {
        let s = on_page(self.cx, "services", id).await?;
        // Up to the year 9999, which is all a date can say.
        let start: i64 = start
            .parse()
            .ok()
            .filter(|ms| (0..253_402_300_800_000).contains(ms))
            .ok_or_else(|| ApiError::not_found("No such time."))?;
        let plan = Plan::new(&self.setup, &s, Crew::of(self.cx, id).await?);
        let person = |r: &&Rec| (r.id.clone(), r.v.s("name").to_owned());
        let offer = Offer {
            of: &s,
            kind: "service",
            start,
            end: start + s.v.n("duration") * crate::cx::MINUTE,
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
        let e = on_page(self.cx, events::MODULE, id).await?;
        let v = &e.v;
        let found = self.events(doc! { "_id": id }).await?;
        let left = found.first().map(|(_, left)| *left);
        let mut parts = Vec::from_iter(self.picture(v, v.s("title")));
        parts.extend(said(v.s("description"), "body"));
        let mut form = Vec::new();
        match left {
            None => parts.push(banner("Booking for this event has closed.", tone::WARNING)),
            Some(0) => parts.push(banner("This event is full.", tone::WARNING)),
            Some(n) => {
                parts.push(badge(format!("{n} places left"), tone::INFO));
                let offer = Offer {
                    of: &e,
                    kind: "event",
                    start: v.at("startsAt"),
                    end: v.at("endsAt"),
                    most: v.n("maxGuests").max(1).min(n),
                    with: Vec::new(),
                };
                let (more, fields) = self.form(&offer).await?;
                parts.extend(more);
                form = fields;
            }
        }
        let screen = Screen::new("bookings-event", v.s("title"), column(parts));
        Ok(filled(screen, &form))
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
            guests: 1,
            ..Ask::default()
        };
        let q = bookings::quote(self.cx, &self.setup, &ask).await?;
        let mut facts = vec![("When".to_owned(), self.at(v.s("place"), o.start))];
        if let Some(p) = self.setup.place(v.s("place")) {
            facts.push(("Where".to_owned(), address(p)));
        }
        let each = o.kind == "event" || v.on("perPerson");
        let word = if each && o.most > 1 {
            "Price per person"
        } else {
            "Price"
        };
        facts.push((word.to_owned(), self.price(q.each)));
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
        ];
        let input =
            |key: &str, label: &str| text_field(&format!("book.{key}"), label, "book.errors", key);
        parts.push(input("name", "Your name"));
        parts.push(input("email", "Email for the confirmation"));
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
        for (i, (question, needed)) in questions(v).into_iter().enumerate() {
            let label = if needed {
                question
            } else {
                format!("{question} (optional)")
            };
            let bind = format!("answer{i}");
            parts.push(text_field(
                &format!("book.{bind}"),
                &label,
                "book.errors",
                &format!("answers.{i}"),
            ));
            answers.push(signal(&format!("book.{bind}")));
            state.push((bind, json!("")));
        }
        parts.push(input("note", "Message (optional)"));
        parts.push(self.rules(v.s("policy")));
        let body = json!({
            "service": ask.service, "event": ask.event, "start": iso(o.start), "accepted": true, "attempt": new_id(),
            "name": signal("book.name"), "email": signal("book.email"), "guests": signal("book.guests"),
            "with": signal("book.with"), "note": signal("book.note"), "answers": answers,
        });
        let done = vec![Action::navigate("$event.route")];
        let go = Action::send("POST", self.url("book"), body, "book", done);
        parts.push(submit(
            "Accept the rules and book",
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
        parts.extend(self.paying(&b));
        parts.push(key_values(self.facts(&b)));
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
        if v.cents("refundDue") > 0 {
            let due = self.setup.money(v.cents("refundDue"));
            parts.push(banner(format!("You get {due} back."), tone::INFO));
        }
        parts.extend(self.changes(&b));
        Ok(Screen::new("bookings-booking", v.s("number"), column(parts)).form("change", &[]))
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
        facts.push(("People".to_owned(), v.n("guests").to_string()));
        facts.push(("Price".to_owned(), self.price(v.cents("price"))));
        if v.cents("paid") > 0 {
            facts.push(("Paid".to_owned(), self.setup.money(v.cents("paid"))));
        }
        facts
    }

    /// How to pay what is still owed, while the place is held.
    fn paying(&self, b: &Booking) -> Vec<Node> {
        let owed = b.owed();
        if !b.live() || owed == 0 {
            return Vec::new();
        }
        let until = self.at(b.rec.v.s("place"), b.rec.v.at("holdUntil"));
        let due = self.setup.money(owed);
        let mut parts = vec![banner(
            format!("Pay {due} by {until} to keep your place."),
            tone::WARNING,
        )];
        parts.extend(said(&self.setup.settings.pay_note, "body"));
        if let Some(url) = notices::pay_link(&self.setup, b) {
            parts.push(button("Pay now", "primary", vec![Action::OpenUrl { url }]));
            parts.push(button("I have paid", "text", vec![Action::Reload]));
        }
        parts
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
            parts.extend(
                self.times(v.s("service"), from, v.n("guests"), &more, pick)
                    .await?,
            );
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
        let same = doc! { "values.series": now.v.s("series"), "_id": { "$ne": &now.id } };
        let mut all = self.events(same).await?;
        // One with another price has to be booked anew.
        all.retain(|(e, left)| {
            *left >= b.rec.v.n("guests")
                && amount(e.v.cents("price")) == amount(now.v.cents("price"))
        });
        Ok(all)
    }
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
