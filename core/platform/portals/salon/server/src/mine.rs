//! The salon's customer app (`/api/public/salon/{org}/me/…`): people signed in with their phone (the Customers portal signs
//! them in) book, move and cancel their own appointments and see their visits, packages and memberships. The pages are
//! server-driven UI: `screens/{route}` with `home`, `book[/branch[/service[/day[/person]]]]`, `visits`, `visit/{id}` and
//! `visit/{id}/move[/day]`.

use crate::diary::{self, Ask, Book, Move, NewClient, OPEN, Status, Wish};
use crate::kit::{Get, by_phone, conflict, find, local_text, missing, ms, must, now_ms};
use crate::plans::{self, MEMBERSHIP, PACKAGE};
use crate::shop::{Shop, on};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use dashapp_sdui::ui::{
    badge, banner, button, card, column, empty, key_values, link, progress, row, section, text,
    text_field,
};
use dashapp_sdui::{Action, Node, Screen, signal, tone};
use portal_engine::calendar::{add_days, day_label};
use portal_engine::customer::{Customer, open, signed_in};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::money::money;
use portal_engine::ratelimit::Limit;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_date;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const LOOK: (&str, Limit) = ("salon.look", Limit::per_minute(120, 6000));
const WRITE: (&str, Limit) = ("salon.write", Limit::per_minute(20, 1200));
/// How far ahead people book in the app.
const DAYS: i64 = 21;
const ANYONE: &str = "anyone";

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;
type One = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/public/salon/{{org}}/me/{path}");
    Router::new()
        .route(&at("screens/{*route}"), get(screen))
        .route(&at("appointments"), post(book))
        .route(&at("appointments/{id}/move"), post(shift))
        .route(&at("appointments/{id}/cancel"), post(cancel))
}

fn app() -> Actor {
    Actor::person("customer@salon")
}

/// "Fri 25 Dec, 10:30" in the organization's time zone.
pub async fn when(records: &Records, org: &str, at: &str) -> String {
    let text = local_text(records, org, ms(at).unwrap_or(0)).await;
    let (day, time) = text.split_once(' ').unwrap_or((&text, ""));
    format!("{}, {time}", day_label(day))
}

/// How an appointment stands, in words and colour.
pub fn state(a: &RecordView) -> Node {
    let (word, colour) = match a.s("status") {
        "booked" => ("Booked", tone::INFO),
        "confirmed" => ("Confirmed", tone::SUCCESS),
        "arrived" => ("Arrived", tone::WARNING),
        "in-service" => ("In service", tone::ACCENT),
        "done" => ("Done", tone::NEUTRAL),
        "no-show" => ("Missed", tone::ERROR),
        _ => ("Cancelled", tone::NEUTRAL),
    };
    badge(word, colour)
}

/// May the customer still move or cancel it themselves?
fn changeable(a: &RecordView) -> bool {
    matches!(a.s("status"), "booked" | "confirmed")
        && ms(a.s("startsAt")).is_some_and(|t| t > now_ms())
}

/// Is it still to come or going on? One that nobody closed is over when its time is.
fn ahead(a: &RecordView) -> bool {
    match a.s("status") {
        "booked" | "confirmed" => ms(a.s("endsAt")).is_some_and(|t| t > now_ms()),
        status => OPEN.contains(&status),
    }
}

/// Somebody using the app: their sign-in, and their record at this salon once they have one.
struct Me<'a> {
    records: &'a Records,
    org: &'a str,
    person: Customer,
    client: Option<RecordView>,
}

impl<'a> Me<'a> {
    async fn of(
        st: &'a AppState,
        h: &HeaderMap,
        org: &'a str,
        limit: (&str, Limit),
    ) -> ApiResult<Self> {
        open(st, h, org, limit).await?;
        let person = signed_in(st, h, org).await?;
        let client = by_phone(&st.records, org, "clients", &person.phone).await?;
        Ok(Self {
            records: &st.records,
            org,
            person,
            client,
        })
    }

    fn at(&self, path: &str) -> String {
        format!("/api/public/salon/{}/me/{path}", self.org)
    }

    /// Their appointments, newest first.
    async fn visits(&self) -> ApiResult<Vec<RecordView>> {
        let Some(c) = &self.client else {
            return Ok(vec![]);
        };
        let mine = json!({ "client": c.id });
        let mut all = find(self.records, self.org, "appointments", mine).await?;
        all.sort_by(|a, b| b.s("startsAt").cmp(a.s("startsAt")));
        Ok(all)
    }

    async fn visit(&self, id: &str) -> ApiResult<RecordView> {
        let a = must(self.records, self.org, "appointments", id).await?;
        let mine = self.client.as_ref().is_some_and(|c| c.id == a.s("client"));
        if mine {
            Ok(a)
        } else {
            Err(missing("The appointment"))
        }
    }

    fn money(&self, amount: f64) -> String {
        money(amount, &self.records.currency(self.org))
    }

    async fn line(&self, a: &RecordView) -> Node {
        let at = when(self.records, self.org, a.s("startsAt")).await;
        card(
            None,
            [
                row([text(a.s("what"), "heading"), state(a)]),
                text(at, "body"),
                link("Open", vec![Action::navigate(format!("visit/{}", a.id))]),
            ],
        )
    }

    async fn home(&self) -> ApiResult<Screen> {
        let first = self.person.name.split_whitespace().next().unwrap_or("");
        let mut parts = vec![
            text(format!("Hello {first}").trim().to_owned(), "title"),
            button(
                "Book an appointment",
                "primary",
                vec![Action::navigate("book")],
            ),
        ];
        let mut next = self.visits().await?;
        next.retain(ahead);
        next.reverse();
        let mut cards = vec![];
        for a in next.iter().take(5) {
            cards.push(self.line(a).await);
        }
        parts.push(if cards.is_empty() {
            empty(
                "No appointment yet",
                "Choose a service and a time that suits you.",
            )
        } else {
            section("Coming up", cards)
        });
        parts.extend(self.plans().await?);
        Ok(Screen::new("salon-home", "Home", column(parts)))
    }

    /// What they bought and can still use.
    async fn plans(&self) -> ApiResult<Option<Node>> {
        let Some(c) = &self.client else {
            return Ok(None);
        };
        let today = self.records.today(self.org).await;
        let mut cards = vec![];
        for p in plans::active(self.records, self.org, PACKAGE, &c.id, &today).await? {
            let (left, all) = (p.f("left"), p.f("sessions").max(1.0));
            cards.push(card(
                Some(name_of(&p)),
                [
                    progress(left / all, Some(format!("{left} of {all} sessions left"))),
                    text(format!("Until {}", day_label(p.s("until"))), "caption"),
                ],
            ));
        }
        for p in plans::active(self.records, self.org, MEMBERSHIP, &c.id, &today).await? {
            cards.push(card(
                Some(name_of(&p)),
                [text(
                    format!(
                        "{} % off until {}",
                        p.f("discountPercent"),
                        day_label(p.s("until"))
                    ),
                    "body",
                )],
            ));
        }
        Ok((!cards.is_empty()).then(|| section("Your packages and memberships", cards)))
    }

    async fn past(&self) -> ApiResult<Screen> {
        let all = self.visits().await?;
        let mut cards = vec![];
        for a in all.iter().take(30) {
            cards.push(self.line(a).await);
        }
        let root = if cards.is_empty() {
            empty("No visits yet", "Your appointments show here.")
        } else {
            column(cards)
        };
        Ok(Screen::new("salon-visits", "Visits", root))
    }

    async fn one(&self, id: &str) -> ApiResult<Screen> {
        let a = self.visit(id).await?;
        let shop = Shop::load(self.records, self.org).await?;
        let mut facts = vec![(
            "When".to_owned(),
            when(self.records, self.org, a.s("startsAt")).await,
        )];
        if let Some(b) = shop.branches.iter().find(|b| b.id == a.s("branch")) {
            facts.push((
                "Where".into(),
                format!("{} {}", b.s("name"), b.s("address"))
                    .trim()
                    .to_owned(),
            ));
        }
        for l in diary::lines(self.records, self.org, id).await? {
            let by = shop.person(l.s("staff")).map_or("", |p| p.s("name"));
            facts.push((format!("{} · {by}", l.s("what")), self.money(l.f("price"))));
        }
        facts.push(("Total".into(), self.money(a.f("total"))));
        if a.f("due") > 0.0 {
            facts.push(("To pay at the salon".into(), self.money(a.f("due"))));
        }
        let mut parts = vec![
            row([text(a.s("number"), "title"), state(&a)]),
            key_values(facts),
        ];
        if changeable(&a) {
            let gone = Action::send(
                "POST",
                self.at(&format!("appointments/{id}/cancel")),
                json!({}),
                "visit",
                vec![
                    Action::toast("Cancelled", tone::SUCCESS),
                    Action::navigate("visits"),
                ],
            );
            parts.push(row([
                button(
                    "Another time",
                    "secondary",
                    vec![Action::navigate(format!("visit/{id}/move"))],
                ),
                button(
                    "Cancel it",
                    "danger",
                    vec![Action::confirm(
                        "Cancel this appointment?",
                        "The time is given to someone else.",
                        "Cancel it",
                        vec![gone],
                    )],
                )
                .set("busy", "visit.busy"),
            ]));
        } else if a.s("status") == "done" {
            parts.push(button(
                "Book again",
                "primary",
                vec![Action::navigate("book")],
            ));
        }
        Ok(Screen::new("salon-visit", "Appointment", column(parts)).form("visit", &[]))
    }

    /// Choosing where, then what.
    async fn book(&self, branch: Option<&str>) -> ApiResult<Screen> {
        let shop = Shop::load(self.records, self.org).await?;
        let open: Vec<&RecordView> = shop.branches.iter().filter(|b| on(b)).collect();
        let branch = match (branch, &open[..]) {
            (Some(id), _) => {
                diary::branch_open(&shop, id)?;
                id
            }
            (None, [only]) => &only.id,
            (None, []) => {
                let root = empty(
                    "Not open yet",
                    "This salon takes no bookings in the app yet.",
                );
                return Ok(Screen::new("salon-book", "Book", root));
            }
            (None, all) => {
                let cards = all.iter().map(|b| {
                    let to = vec![Action::navigate(format!("book/{}", b.id))];
                    let address = text(b.s("address"), "caption");
                    card(
                        Some(b.s("name")),
                        [address, button("Choose", "primary", to)],
                    )
                });
                return Ok(Screen::new("salon-book", "Book", section("Where?", cards)));
            }
        };
        // What it costs with whoever asks the least; none when nobody here does it.
        let least = |s: &RecordView| {
            let able = shop.staff.iter().filter(|p| shop.does(p, s, branch));
            able.map(|p| shop.price(s, p).0).min_by(f64::total_cmp)
        };
        let mut by_kind: BTreeMap<&str, Vec<(&RecordView, f64)>> = BTreeMap::new();
        for s in shop.services.values().filter(|s| on(s)) {
            if let Some(price) = least(s) {
                by_kind.entry(s.s("category")).or_default().push((s, price));
            }
        }
        let def = self.records.def_for(self.org);
        let kinds = def.module("services").and_then(|m| m.field("category"));
        let sections = by_kind.into_iter().map(|(kind, mut all)| {
            all.sort_by(|(a, _), (b, _)| a.s("name").cmp(b.s("name")));
            let cards = all.into_iter().map(|(s, price)| {
                let about = format!("{} min · from {}", s.f("minutes"), self.money(price));
                let to = vec![Action::navigate(format!("book/{branch}/{}", s.id))];
                let mut parts = vec![text(about, "body")];
                if !s.s("description").is_empty() {
                    parts.push(text(s.s("description"), "caption"));
                }
                parts.push(button("Choose a time", "secondary", to));
                card(Some(s.s("name")), parts)
            });
            section(kinds.map_or(kind, |f| f.option_label(kind)), cards)
        });
        let sections: Vec<Node> = sections.collect();
        let root = if sections.is_empty() {
            empty(
                "Nothing to book here yet",
                "Call the salon to make an appointment.",
            )
        } else {
            column(sections)
        };
        Ok(Screen::new("salon-book", "Book", root))
    }

    /// Choosing with whom and when.
    async fn times(
        &self,
        branch: &str,
        service: &str,
        day: Option<&str>,
        staff: &str,
    ) -> ApiResult<Screen> {
        let shop = Shop::load(self.records, self.org).await?;
        diary::branch_open(&shop, branch)?;
        let s = shop.service(service)?;
        let day = self.day(day).await?;
        let here = format!("book/{branch}/{service}");
        let mut who = vec![choice(
            "Anyone",
            staff == ANYONE,
            format!("{here}/{day}/{ANYONE}"),
        )];
        for p in shop.staff.iter().filter(|p| shop.does(p, s, branch)) {
            let (price, _) = shop.price(s, p);
            who.push(choice(
                &format!("{} · {}", p.s("name"), self.money(price)),
                staff == p.id,
                format!("{here}/{day}/{}", p.id),
            ));
        }
        let ask = Ask {
            branch: branch.into(),
            day: day.clone(),
            services: vec![Wish {
                service: service.into(),
                staff: if staff == ANYONE { "" } else { staff }.into(),
                together: false,
            }],
        };
        let body = json!({ "branch": branch, "service": service, "staff": ask.services[0].staff, "notes": signal("book.notes") });
        let slots = self
            .slots(&ask, "", &self.at("appointments"), &body, "Book it")
            .await?;
        let root = column([
            text(s.s("name"), "title"),
            section("With", [row(who).set("wrap", true)]),
            self.days(&day, |d| format!("{here}/{d}/{staff}")).await,
            section("Free times", slots),
            text_field(
                "book.notes",
                "Anything we should know?",
                "book.errors",
                "notes",
            )
            .set("multiline", true),
        ]);
        Ok(Screen::new("salon-times", "Book", root).form("book", &[("notes", json!(""))]))
    }

    async fn another(&self, id: &str, day: Option<&str>) -> ApiResult<Screen> {
        let a = self.visit(id).await?;
        if !changeable(&a) {
            return Err(conflict("This appointment can no longer be moved here."));
        }
        let day = self.day(day).await?;
        let lines = diary::lines(self.records, self.org, id).await?;
        let ask = Ask {
            branch: a.s("branch").into(),
            day: day.clone(),
            services: diary::wishes(&lines, &BTreeMap::new()),
        };
        let to = self.at(&format!("appointments/{id}/move"));
        let slots = self.slots(&ask, id, &to, &json!({}), "Move it").await?;
        let root = column([
            text(a.s("what"), "title"),
            text(
                format!(
                    "Now on {}",
                    when(self.records, self.org, a.s("startsAt")).await
                ),
                "body",
            ),
            self.days(&day, |d| format!("visit/{id}/move/{d}")).await,
            section("Free times", slots),
        ]);
        Ok(Screen::new("salon-move", "Another time", root).form("book", &[]))
    }

    async fn day(&self, day: Option<&str>) -> ApiResult<String> {
        match day {
            Some(d) if is_date(d) => Ok(d.to_owned()),
            Some(_) => Err(ApiError::not_found("No such day.")),
            None => Ok(self.records.today(self.org).await),
        }
    }

    async fn days(&self, chosen: &str, to: impl Fn(&str) -> String) -> Node {
        let today = self.records.today(self.org).await;
        let days = (0..DAYS).map(|n| {
            let d = add_days(&today, n);
            choice(&day_label(&d), d == chosen, to(&d))
        });
        section("Day", [row(days).set("wrap", true)])
    }

    /// The free times of a day, each a button that sends `body` with that time to `url`. The appointment `except` is
    /// moving, so its own time is free.
    async fn slots(
        &self,
        ask: &Ask,
        except: &str,
        url: &str,
        body: &Value,
        label: &str,
    ) -> ApiResult<Vec<Node>> {
        let found = diary::slots_without(self.records, self.org, ask, except).await?;
        let all = found["times"].as_array().cloned().unwrap_or_default();
        let mut buttons = vec![];
        for t in &all {
            let at = t["startsAt"].as_str().unwrap_or("");
            let shown = when(self.records, self.org, at).await;
            let time = shown.rsplit(' ').next().unwrap_or("");
            let mut body = body.clone();
            body["startsAt"] = json!(at);
            let send = Action::send(
                "POST",
                url,
                body,
                "book",
                vec![
                    Action::toast("See you then!", tone::SUCCESS),
                    Action::navigate("visits"),
                ],
            );
            let price = self.money(t["total"].as_f64().unwrap_or(0.0));
            let with = t["staff"][0].as_str().unwrap_or("");
            let ask = Action::confirm(&shown, &format!("{with} · {price}"), label, vec![send]);
            buttons.push(button(time, "secondary", vec![ask]).set("busy", "book.busy"));
        }
        Ok(if buttons.is_empty() {
            vec![banner(
                "No free time on this day. Try another one.",
                tone::INFO,
            )]
        } else {
            vec![row(buttons).set("wrap", true)]
        })
    }
}

/// A button that is filled when it is the one chosen.
fn choice(label: &str, chosen: bool, to: String) -> Node {
    button(
        label,
        if chosen { "primary" } else { "secondary" },
        vec![Action::navigate(to)],
    )
}

/// The plan's own name: a sold one is labelled "client · plan".
fn name_of(p: &RecordView) -> &str {
    let label = p.s("label");
    label.split_once(" · ").map_or(label, |(_, name)| name)
}

async fn screen(State(st): St, h: HeaderMap, Path((org, route)): One) -> Answer {
    let me = Me::of(&st, &h, &org, LOOK).await?;
    let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
    let shown = match parts[..] {
        ["home"] => me.home().await?,
        ["visits"] => me.past().await?,
        ["visit", id] => me.one(id).await?,
        ["visit", id, "move"] => me.another(id, None).await?,
        ["visit", id, "move", day] => me.another(id, Some(day)).await?,
        ["book"] => me.book(None).await?,
        ["book", branch] => me.book(Some(branch)).await?,
        ["book", branch, service] => me.times(branch, service, None, ANYONE).await?,
        ["book", branch, service, day] => me.times(branch, service, Some(day), ANYONE).await?,
        ["book", branch, service, day, staff] => {
            me.times(branch, service, Some(day), staff).await?
        }
        _ => return Err(ApiError::not_found("No such screen.")),
    };
    sent(&shown)
}

/// A screen, checked before it leaves.
pub fn sent(screen: &Screen) -> Answer {
    screen
        .checked()
        .map(Json)
        .map_err(|e| ApiError::internal(&e))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Wanted {
    branch: String,
    service: String,
    #[serde(default)]
    staff: String,
    starts_at: String,
    #[serde(default)]
    notes: String,
}

async fn book(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(w): Json<Wanted>,
) -> Answer {
    let me = Me::of(&st, &h, &org, WRITE).await?;
    let waiting = me.visits().await?;
    let waiting = waiting.iter().filter(|a| changeable(a)).count();
    if waiting >= 5 {
        return Err(conflict(
            "You have five appointments ahead. Call the salon for more.",
        ));
    }
    let new = NewClient {
        name: me.person.name.clone(),
        phone: me.person.phone.clone(),
        email: String::new(),
    };
    let b = Book {
        client: me.client.map(|c| c.id).unwrap_or_default(),
        new_client: Some(new),
        branch: w.branch,
        starts_at: w.starts_at,
        services: vec![Wish {
            service: w.service,
            staff: w.staff,
            together: false,
        }],
        walk_in: false,
        notes: w.notes.chars().take(500).collect(),
    };
    let made = diary::book_by(&st.records, &org, &b, "online", &app()).await?;
    Ok(Json(json!({ "id": made["appointment"]["id"] })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct To {
    starts_at: String,
}

async fn shift(State(st): St, h: HeaderMap, Path((org, id)): One, Json(to): Json<To>) -> Answer {
    let me = Me::of(&st, &h, &org, WRITE).await?;
    mine(&me, &id).await?;
    let m = Move {
        starts_at: to.starts_at,
        staff: BTreeMap::new(),
    };
    diary::shift(&st.records, &org, &id, &m, &app()).await?;
    Ok(Json(json!({ "id": id })))
}

async fn cancel(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let me = Me::of(&st, &h, &org, WRITE).await?;
    mine(&me, &id).await?;
    let gone = Status {
        status: "cancelled".into(),
        reason: "Cancelled in the app".into(),
    };
    diary::status(&st.records, &org, &id, &gone, &app()).await?;
    Ok(Json(json!({ "id": id })))
}

/// Their own appointment, while they may still change it.
async fn mine(me: &Me<'_>, id: &str) -> ApiResult<()> {
    if changeable(&me.visit(id).await?) {
        Ok(())
    } else {
        Err(conflict("Call the salon to change this appointment."))
    }
}
