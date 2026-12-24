//! The app of the restaurant's team (`GET /api/o/{org}/dine/screens/{route}`, DashApp sign-in): `home` (today), `order/{id}`,
//! `kitchen`, `tables`, `table/{id}`, `take/{table or counter}[/{dish}]` (choosing dishes for guests), `cart`, `menu` (what is
//! out), `bookings`, `book` and `place` (the restaurant they work in). Buttons use the team's API ([`crate::desk`]).

use crate::cart::{self, Cart, Put};
use crate::kit::{Desk, Get, find, missing, ms, must, now_ms, stamp};
use crate::orders::{self, From, NewOrder};
use crate::screens::{self, Free, Shelf, ago, call, go, line, many, opens, sent, wrapped};
use crate::{app::Many, floor, menu};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use dashapp_sdui::ui::{
    badge, banner, button, card, column, empty, grid, kpi, section, select, submit, tabs, text,
    text_field, timeline,
};
use dashapp_sdui::{Action, Condition, Node, Screen, signal, tone};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::money::money;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;
type One = Path<(String, String)>;

/// `take/counter` is an order to take away; every other `take/…` names a table.
const COUNTER: &str = "counter";

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/dine/{path}");
    Router::new()
        .route(&at("screens/{*route}"), get(screen))
        .route(&at("place"), post(place))
        .route(&at("times"), get(times))
        .route(&at("cart/lines"), post(put))
        .route(&at("cart/lines/{id}"), post(quantity))
        .route(&at("cart/order"), post(order))
}

fn api(org: &str) -> String {
    format!("/api/o/{org}/dine")
}

fn owner(d: &Desk) -> String {
    format!("team:{}", d.email)
}

#[derive(Deserialize)]
struct Place {
    branch: String,
}

/// The restaurant they work in now; what they were choosing for another one is dropped.
async fn place(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(p): Json<Place>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let b = must(&st.records, &org, "branches", &p.branch).await?;
    cart::change(&st.records, &org, &owner(&d), async |cart| {
        if cart.branch != b.id {
            cart.lines.clear();
        }
        cart.place.clone_from(&b.id);
        Ok(Json(json!({ "place": b.id })))
    })
    .await
}

async fn put(State(st): St, h: HeaderMap, Path(org): Path<String>, Json(p): Json<Put>) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let cart = cart::put(&st.records, &org, &owner(&d), p).await?;
    Ok(Json(json!({ "count": cart.count() })))
}

async fn quantity(
    State(st): St,
    h: HeaderMap,
    Path((org, id)): One,
    Json(m): Json<Many>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let cart = cart::quantity(&st.records, &org, &owner(&d), &id, m.quantity).await?;
    Ok(Json(json!({ "count": cart.count() })))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Guests {
    guest_name: String,
    guest_phone: String,
    note: String,
}

/// The order of a table that takes more dishes.
async fn running(records: &Records, org: &str, table: &str) -> ApiResult<Option<RecordView>> {
    let f = json!({ "table": table, "status": { "$in": ["accepted", "preparing", "ready", "served"] } });
    Ok(find(records, org, "orders", f).await?.into_iter().next())
}

/// Sends the chosen dishes to the kitchen: on the order the table has, or as a new one.
async fn order(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(g): Json<Guests>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let made = cart::change(&st.records, &org, &owner(&d), async |cart| {
        let open = match cart.table.as_str() {
            "" => None,
            t => running(&st.records, &org, t).await?,
        };
        let made = if let Some(o) = open {
            orders::add(&st.records, &org, &o.id, &cart.picks(), &d.who).await
        } else {
            let n = NewOrder {
                branch: cart.branch.clone(),
                kind: cart.kind.clone(),
                table: cart.table.clone(),
                guest_name: g.guest_name,
                guest_phone: g.guest_phone,
                note: g.note,
                lines: cart.picks(),
                ..NewOrder::default()
            };
            orders::open(&st.records, &org, &n, From::Team, &d.who).await
        };
        let made = made.map_err(cart::aloud)?;
        cart.lines.clear();
        Ok(made)
    })
    .await?;
    let route = format!("order/{}", made.id);
    Ok(Json(json!({ "id": made.id, "route": route })))
}

/// The fields of a guest who has no app.
const WHO: [(&str, &str); 2] = [("name", "Name"), ("phone", "Phone")];

async fn times(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Free>,
) -> Answer {
    Desk::of(&st, &h, &org).await?;
    let who = WHO.map(|w| w.0);
    let list = screens::times(&st.records, &org, &api(&org), &q, &who, "bookings").await?;
    Ok(Json(list))
}

/// Where somebody works, and what they need to draw a page.
struct Shift<'a> {
    records: &'a Records,
    org: &'a str,
    boss: bool,
    cart: Cart,
    place: RecordView,
    places: usize,
    currency: String,
}

async fn screen(State(st): St, h: HeaderMap, Path((org, route)): One) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    let (r, org) = (&st.records, org.as_str());
    let cart = cart::load(r, org, &owner(&d)).await?;
    let mut places = screens::branches(r, org).await?;
    let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
    if places.is_empty() {
        let none = empty(
            "No restaurant yet",
            "An owner adds the first one in the Dine portal.",
        );
        return sent(&Screen::new("dine-team", "Today", column([none])));
    }
    if parts == ["place"] {
        return sent(&places_screen(org, &places));
    }
    let count = places.len();
    let here = places.iter().position(|b| b.id == cart.place).unwrap_or(0);
    let shift = Shift {
        records: r,
        org,
        boss: d.boss,
        cart,
        place: places.swap_remove(here),
        places: count,
        currency: r.currency(org),
    };
    let screen = match parts.as_slice() {
        ["home"] => shift.home().await?,
        ["order", id] => shift.order(id).await?,
        ["kitchen"] => shift.kitchen().await?,
        ["tables"] => shift.tables().await?,
        ["table", id] => shift.table(id).await?,
        ["take", at] => shift.take(at).await?,
        ["take", at, dish] => shift.dish(at, dish).await?,
        ["cart"] => shift.basket().await?,
        ["menu"] => shift.menu().await?,
        ["bookings"] => shift.bookings().await?,
        ["book"] => {
            let places = [shift.place];
            screens::booking(r, org, &api(org), &places, 50, &WHO).await
        }
        _ => return Err(missing("This page")),
    };
    sent(&screen)
}

fn places_screen(org: &str, places: &[RecordView]) -> Screen {
    let one = |b: &RecordView| {
        let body = json!({ "branch": b.id });
        let then = vec![Action::navigate("home")];
        let to = Action::send("POST", format!("{}/place", api(org)), body, "place", then);
        button(b.s("name"), "secondary", vec![to])
    };
    let mut parts = vec![text("Where do you work today?", "body")];
    parts.extend(places.iter().map(one));
    Screen::new("dine-place", "Restaurant", column(parts)).form("place", &[])
}

/// Seconds between two looks at what waits: new orders, tickets and calls of tables.
const LOOKS: u32 = 15;

fn ticket_step(status: &str) -> (&'static str, &'static str) {
    match status {
        "new" => ("New", "Start"),
        "preparing" => ("Being made", "Ready"),
        _ => ("Ready", "Handed over"),
    }
}

fn table_word(status: &str) -> (&'static str, &'static str) {
    match status {
        "busy" => ("Busy", tone::ACCENT),
        "cleaning" => ("To clean", tone::WARNING),
        _ => ("Free", tone::SUCCESS),
    }
}

fn asks(what: &str) -> &'static str {
    match what {
        "bill" => "asks for the bill",
        "water" => "asks for water",
        _ => "asks for the waiter",
    }
}

fn text_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

impl Shift<'_> {
    /// A button that asks the team's API and draws the page again.
    fn work(&self, path: &str, body: Value) -> Action {
        let url = format!("{}/{path}", api(self.org));
        Action::send("POST", url, body, "work", vec![Action::Reload])
    }

    fn does(&self, label: &str, variant: &str, path: &str, body: Value) -> Node {
        button(label, variant, vec![self.work(path, body)])
    }

    fn money(&self, amount: f64) -> String {
        money(amount, &self.currency)
    }

    /// Where they are, and the way to another restaurant when there is one.
    fn head(&self) -> Node {
        let more = (self.places > 1).then(|| go("Change", "text", "place"));
        line(self.place.s("name"), "title", more.into_iter().collect())
    }

    async fn names(&self) -> ApiResult<HashMap<String, String>> {
        let here = json!({ "branch": self.place.id });
        let all = find(self.records, self.org, "tables", here).await?;
        let all = all
            .into_iter()
            .map(|t| (t.id.clone(), t.s("name").to_owned()));
        Ok(all.collect())
    }

    async fn home(&self) -> ApiResult<Screen> {
        let (records, org) = (self.records, self.org);
        let open = json!({ "branch": self.place.id, "status": { "$in": orders::LIVE } });
        let open = find(records, org, "orders", open).await?;
        let board = orders::board(records, org, &self.place.id).await?;
        let floor = floor::floor(records, org, &self.place.id).await?;
        let tables = self.names().await?;
        let of = |o: &RecordView| match tables.get(o.s("table")) {
            Some(t) => t.clone(),
            None => screens::kind_word(o.s("kind")).to_owned(),
        };
        let (new, making): (Vec<_>, Vec<_>) = open.iter().partition(|o| o.s("status") == "placed");
        let taken = self.money(board["taken"].as_f64().unwrap_or(0.0));
        let mut parts = vec![
            self.head(),
            grid(
                140,
                [
                    kpi("Open orders", open.len().to_string(), None),
                    kpi("Taken", taken, Some("In the last 12 hours".into())),
                ],
            ),
        ];
        let calls = floor["tables"].as_array().into_iter().flatten();
        for t in calls.filter(|t| !text_of(t, "call").is_empty()) {
            let what = format!("{} {}", text_of(t, "name"), asks(text_of(t, "call")));
            let path = format!("tables/{}", text_of(t, "id"));
            let done = self.does("Done", "primary", &path, json!({ "set": "answered" }));
            let since = text(ago(text_of(t, "calledAt")), "caption");
            parts.push(card(None, [line(what, "heading", vec![done]), since]));
        }
        if !new.is_empty() {
            let cards = new.iter().map(|o| {
                let who = [of(o), o.s("guestName").to_owned(), ago(&o.created_at)];
                let who: Vec<String> = who.into_iter().filter(|t| !t.is_empty()).collect();
                let mut about = vec![
                    line(
                        o.s("number"),
                        "heading",
                        vec![text(self.money(o.f("total")), "heading")],
                    ),
                    text(who.join(" · "), "caption"),
                    text(o.s("items"), "body"),
                ];
                if !o.s("note").is_empty() {
                    about.push(banner(o.s("note"), tone::WARNING));
                }
                let accept = format!("orders/{}/accept", o.id);
                about.push(wrapped([
                    self.does("Accept", "primary", &accept, json!({})),
                    go("Open", "secondary", format!("order/{}", o.id)),
                ]));
                card(None, about)
            });
            parts.push(section("New orders", cards));
        }
        if making.is_empty() {
            if new.is_empty() {
                parts.push(empty("All quiet", "New orders appear here."));
            }
        } else {
            let rows = making.iter().map(|o| {
                let status = o.s("status");
                let title = format!("{} · {}", o.s("number"), of(o));
                let left = if o.f("due") > 0.0 {
                    format!("{} to pay", self.money(o.f("due")))
                } else {
                    "Paid".to_owned()
                };
                let about = format!(
                    "{} · {left} · {}",
                    screens::status_word(status),
                    ago(&o.created_at)
                );
                opens(
                    &title,
                    &about,
                    screens::status_tone(status),
                    format!("order/{}", o.id),
                )
            });
            parts.push(section("Open orders", [timeline(rows)]));
        }
        parts.push(wrapped([
            go("New takeaway order", "secondary", format!("take/{COUNTER}")),
            go("Bookings", "secondary", "bookings"),
            button("Look again", "text", vec![Action::Reload]),
        ]));
        Ok(Screen::new("dine-team-home", "Today", column(parts))
            .every(LOOKS)
            .form("work", &[]))
    }

    async fn order(&self, id: &str) -> ApiResult<Screen> {
        let (records, org) = (self.records, self.org);
        let o = must(records, org, "orders", id).await?;
        let lines = orders::lines(records, org, id).await?;
        let status = o.s("status");
        let (live, kind) = (orders::LIVE.contains(&status), o.s("kind"));
        let path = |work: &str| format!("orders/{id}/{work}");
        let state = badge(screens::status_word(status), screens::status_tone(status));
        let place = match o.s("table") {
            "" => screens::kind_word(kind).to_owned(),
            t => records
                .get(org, "tables", t)
                .await?
                .map_or(String::new(), |t| t.s("name").to_owned()),
        };
        let mut parts = vec![
            line(o.s("number"), "title", vec![state]),
            text(format!("{place} · {}", ago(&o.created_at)), "caption"),
        ];
        if !o.s("cancelReason").is_empty() {
            parts.push(banner(o.s("cancelReason"), tone::ERROR));
        }
        if !o.s("note").is_empty() {
            parts.push(banner(o.s("note"), tone::WARNING));
        }
        parts.extend(guest_card(&o));
        let step = |label: &str, to: &str| {
            self.does(label, "primary", &path("status"), json!({ "status": to }))
        };
        let mut next = vec![];
        match (kind, status) {
            (_, "placed") => next.push(self.does("Accept", "primary", &path("accept"), json!({}))),
            ("dine-in", "preparing" | "ready") => next.push(step("Served", "served")),
            ("delivery", "ready") => next.push(step("Left with the rider", "out")),
            _ => {}
        }
        if ["ready", "out", "served"].contains(&status) && kind != "dine-in" && o.f("due") <= 0.0 {
            next.push(step(
                if kind == "delivery" {
                    "Delivered"
                } else {
                    "Picked up"
                },
                "completed",
            ));
        }
        let more = kind == "dine-in" && live && status != "placed" && !o.s("table").is_empty();
        if more {
            next.push(go(
                "Add dishes",
                "secondary",
                format!("take/{}", o.s("table")),
            ));
        }
        if !next.is_empty() {
            parts.push(wrapped(next));
        }
        let several = live && lines.len() > 1;
        let dishes = screens::dishes(&lines, &self.currency, |l| {
            let off = self.work(&path("take-off"), json!({ "line": l.id }));
            let ask = Action::confirm("Take this dish off?", l.s("what"), "Take off", vec![off]);
            let off = several.then(|| button("Take off", "text", vec![ask]));
            off.into_iter().collect()
        });
        parts.push(section("Dishes", dishes));
        parts.push(card(None, [screens::sums(&o.values, &self.currency)]));
        if live && o.f("due") > 0.0 {
            parts.push(self.payment(&path("pay"), o.f("due")));
        }
        if self.boss && !live && o.s("payment") == "refund" {
            parts.push(self.give_back(&path("give-back"), o.f("paid")));
        }
        if more {
            parts.extend(self.other_table(&path("move"), o.s("table")).await?);
        }
        if live && self.boss {
            let cut = Action::send(
                "POST",
                format!("{}/{}", api(org), path("discount")),
                json!({ "amount": signal("cut.amount") }),
                "cut",
                vec![Action::toast("Saved", tone::SUCCESS), Action::Reload],
            );
            let amount = text_field(
                "cut.amount",
                "Amount off the dishes",
                "cut.errors",
                "amount",
            )
            .set("inputType", "number");
            let ready = Some(Condition::not_empty("cut.amount"));
            parts.push(card(
                Some("Discount"),
                [
                    amount,
                    submit("Give the discount", "cut.busy", ready, vec![cut]),
                ],
            ));
        }
        if live {
            parts.push(self.stop(&path("status"), status == "placed"));
        }
        let amount = |v: &str| [("amount", json!(v)), ("method", json!("cash"))];
        let screen = Screen::new(
            &format!("dine-team-order-{id}"),
            o.s("number"),
            column(parts),
        );
        Ok(screen
            .form("work", &[])
            .form("part", &amount(""))
            .form("cut", &[("amount", json!(""))])
            .form("stop", &[("reason", json!(""))])
            .form("move", &[("table", json!(""))]))
    }

    /// All that is due with one tap, or a part of it.
    fn payment(&self, path: &str, due: f64) -> Node {
        let ways = [("Cash", "cash"), ("UPI", "upi"), ("Card", "card")];
        let whole = ways.map(|(label, method)| {
            let ask = Action::confirm(
                &format!("{} by {label}?", self.money(due)),
                "It is written down as received.",
                "Received",
                vec![self.work(path, json!({ "amount": due, "method": method }))],
            );
            button(label, "primary", vec![ask])
        });
        let methods = [
            ("cash", "Cash"),
            ("upi", "UPI"),
            ("card", "Card"),
            ("other", "Other"),
        ];
        let body = json!({ "amount": signal("part.amount"), "method": signal("part.method") });
        let then = vec![
            Action::toast("Received", tone::SUCCESS),
            Action::set("part.amount", ""),
            Action::Reload,
        ];
        let part = Action::send(
            "POST",
            format!("{}/{path}", api(self.org)),
            body,
            "part",
            then,
        );
        let ready = Some(Condition::not_empty("part.amount"));
        card(
            Some(&format!("To pay: {}", self.money(due))),
            [
                wrapped(whole),
                text("Someone pays a part", "caption"),
                text_field("part.amount", "Amount", "part.errors", "amount")
                    .set("inputType", "number"),
                select("part.method", "How", &methods, "part.errors", "method"),
                submit("Receive this part", "part.busy", ready, vec![part])
                    .set("variant", "secondary"),
            ],
        )
    }

    fn give_back(&self, path: &str, paid: f64) -> Node {
        let all = self.money(paid);
        let ways = [
            ("In cash", "cash"),
            ("By UPI", "upi"),
            ("On the card", "card"),
        ];
        let ways = ways.map(|(label, method)| {
            let body = json!({ "amount": paid, "method": method });
            let why = "It is written down as given back.";
            let ask = Action::confirm(
                &format!("Give {all} back?"),
                why,
                "Given back",
                vec![self.work(path, body)],
            );
            button(label, "secondary", vec![ask])
        });
        card(Some(&format!("Give {all} back")), [wrapped(ways)])
    }

    async fn other_table(&self, path: &str, now: &str) -> ApiResult<Option<Node>> {
        let free = json!({ "branch": self.place.id, "status": "free", "active": { "$ne": false } });
        let mut free = find(self.records, self.org, "tables", free).await?;
        free.retain(|t| t.id != now);
        if free.is_empty() {
            return Ok(None);
        }
        let options: Vec<(&str, &str)> =
            free.iter().map(|t| (t.id.as_str(), t.s("name"))).collect();
        let body = json!({ "table": signal("move.table") });
        let then = vec![Action::set("move.table", ""), Action::Reload];
        let to = Action::send(
            "POST",
            format!("{}/{path}", api(self.org)),
            body,
            "move",
            then,
        );
        let ready = Some(Condition::not_empty("move.table"));
        Ok(Some(card(
            Some("Another table"),
            [
                select(
                    "move.table",
                    "Free tables",
                    &options,
                    "move.errors",
                    "table",
                ),
                submit("Move the guests", "move.busy", ready, vec![to]).set("variant", "secondary"),
            ],
        )))
    }

    fn stop(&self, path: &str, new: bool) -> Node {
        let body = json!({ "status": "cancelled", "reason": signal("stop.reason") });
        let url = format!("{}/{path}", api(self.org));
        let stop = Action::send("POST", url, body, "stop", vec![Action::Reload]);
        let label = if new {
            "Say no to this order"
        } else {
            "Cancel this order"
        };
        let why = "The kitchen stops, and a guest who ordered in the app is told.";
        let ask = Action::confirm(&format!("{label}?"), why, label, vec![stop]);
        let ready = Some(Condition::not_empty("stop.reason"));
        card(
            Some(label),
            [
                text_field("stop.reason", "Why", "stop.errors", "reason"),
                submit(label, "stop.busy", ready, vec![ask]).set("variant", "danger"),
            ],
        )
    }

    async fn kitchen(&self) -> ApiResult<Screen> {
        let f =
            json!({ "branch": self.place.id, "status": { "$in": ["new", "preparing", "ready"] } });
        let tickets = find(self.records, self.org, "tickets", f).await?;
        let stations = self.records.offered(self.org, "tickets", "station");
        let mut names: Vec<(&str, &str)> = vec![("all", "All")];
        let used = stations
            .iter()
            .filter(|(s, _)| tickets.iter().any(|t| t.s("station") == s));
        names.extend(used.map(|(s, l)| (s.as_str(), l.as_str())));
        let mut parts = vec![self.head()];
        if names.len() > 2 {
            parts.push(tabs("kitchen.station", &names));
        }
        if tickets.is_empty() {
            parts.push(empty(
                "Nothing to make",
                "New tickets appear here, the oldest first.",
            ));
        }
        for t in &tickets {
            let (word, next) = ticket_step(t.s("status"));
            let tone = match t.s("status") {
                "new" => tone::WARNING,
                "preparing" => tone::INFO,
                _ => tone::SUCCESS,
            };
            let place = match screens::kind_word(t.s("place")) {
                // The place of a ticket is the name of a table, or the kind of an order without one.
                word if ["takeaway", "delivery"].contains(&t.s("place")) => word,
                _ => t.s("place"),
            };
            let mut about = vec![
                line(
                    format!("{} · {place}", t.s("number")),
                    "heading",
                    vec![badge(word, tone)],
                ),
                text(t.s("items"), "body"),
            ];
            if !t.s("note").is_empty() {
                about.push(banner(t.s("note"), tone::WARNING));
            }
            let station = stations.iter().find(|s| s.0 == t.s("station"));
            let station = station.map_or("", |s| s.1.as_str());
            about.push(text(
                format!("{station} · {}", ago(t.s("sentAt"))),
                "caption",
            ));
            let mut ways = vec![self.does(
                next,
                "primary",
                &format!("tickets/{}/bump", t.id),
                json!({}),
            )];
            if t.s("status") == "ready" {
                ways.push(self.does(
                    "Back to the stove",
                    "text",
                    &format!("tickets/{}/recall", t.id),
                    json!({}),
                ));
            }
            about.push(wrapped(ways));
            let mine = Condition {
                any: Some(vec![
                    Condition::eq("kitchen.station", "all"),
                    Condition::eq("kitchen.station", t.s("station")),
                ]),
                ..Condition::default()
            };
            parts.push(card(None, about).visible_when(mine));
        }
        parts.push(button("Look again", "text", vec![Action::Reload]));
        let screen = Screen::new("dine-team-kitchen", "Kitchen", column(parts));
        let screen = screen.every(LOOKS).form("work", &[]);
        Ok(screen.state("kitchen.station", "all"))
    }

    async fn tables(&self) -> ApiResult<Screen> {
        let floor = floor::floor(self.records, self.org, &self.place.id).await?;
        let all: Vec<&Value> = floor["tables"].as_array().into_iter().flatten().collect();
        let mut parts = vec![self.head()];
        if all.is_empty() {
            parts.push(empty(
                "No tables yet",
                "An owner adds them in the Dine portal.",
            ));
        }
        let mut areas = self.records.offered(self.org, "tables", "area");
        areas.push((String::new(), "Other tables".into()));
        let known = |a: &str| areas.iter().any(|(id, _)| id == a);
        for (area, label) in &areas {
            let here = all.iter().filter(|t| {
                let a = text_of(t, "area");
                a == area || (area.is_empty() && !known(a))
            });
            let mut tiles = vec![];
            for t in here {
                tiles.push(self.tile(t).await);
            }
            if tiles.is_empty() {
                continue;
            }
            let tiles = grid(140, tiles);
            if area.is_empty() && parts.len() == 1 {
                parts.push(tiles);
            } else {
                parts.push(section(label, [tiles]));
            }
        }
        parts.push(go("Bookings", "secondary", "bookings"));
        Ok(Screen::new("dine-team-tables", "Tables", column(parts)).every(LOOKS))
    }

    async fn tile(&self, t: &Value) -> Node {
        let (word, mut tone) = table_word(text_of(t, "status"));
        let due: f64 = t["orders"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|o| o["due"].as_f64())
            .sum();
        let hint = if !text_of(t, "call").is_empty() {
            tone = tone::ERROR;
            asks(text_of(t, "call")).to_owned()
        } else if due > 0.0 {
            format!("{} to pay", self.money(due))
        } else if let Some(at) = t["next"]["startsAt"].as_str() {
            let at = screens::when(self.records, self.org, at).await;
            format!("Booked, {at}")
        } else {
            many(t["seats"].as_f64().unwrap_or(0.0), "seat", "seats")
        };
        let to = vec![Action::navigate(format!("table/{}", text_of(t, "id")))];
        kpi(text_of(t, "name"), word, Some(hint))
            .set("tone", tone)
            .on("onClick", to)
    }

    async fn table(&self, id: &str) -> ApiResult<Screen> {
        let t = must(self.records, self.org, "tables", id).await?;
        let floor = floor::floor(self.records, self.org, t.s("branch")).await?;
        let known = floor["tables"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|x| x["id"] == id);
        let row = known.ok_or_else(|| missing("This table"))?;
        let path = format!("tables/{id}");
        let (word, tone) = table_word(t.s("status"));
        let seats = many(t.f("seats"), "seat", "seats");
        let mut parts = vec![
            line(t.s("name"), "title", vec![badge(word, tone)]),
            text(seats, "caption"),
        ];
        if !t.s("call").is_empty() {
            let done = self.does("Done", "primary", &path, json!({ "set": "answered" }));
            let what = format!("{} {}", t.s("name"), asks(t.s("call")));
            parts.push(card(None, [line(what, "heading", vec![done])]));
        }
        let open: Vec<Value> = row["orders"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|o| {
                let status = text_of(o, "status");
                let title = format!(
                    "{} · {}",
                    text_of(o, "number"),
                    screens::status_word(status)
                );
                let total = self.money(o["total"].as_f64().unwrap_or(0.0));
                let left = self.money(o["due"].as_f64().unwrap_or(0.0));
                let route = format!("order/{}", text_of(o, "id"));
                opens(
                    &title,
                    &format!("{total}, {left} to pay"),
                    screens::status_tone(status),
                    route,
                )
            })
            .collect();
        let label = if running(self.records, self.org, id).await?.is_some() {
            "Add dishes"
        } else {
            "Take an order"
        };
        if !open.is_empty() {
            parts.push(section("Orders", [timeline(open)]));
        }
        parts.push(go(label, "primary", format!("take/{id}")));
        if let Some(r) = row["next"]["id"].as_str() {
            let r = must(self.records, self.org, "reservations", r).await?;
            parts.push(section("Next booking", [self.booked(&r, "").await]));
        }
        let ways = [("Free", "free"), ("Busy", "busy"), ("To clean", "cleaning")];
        let ways = ways.iter().filter(|(_, s)| *s != t.s("status"));
        let ways = ways.map(|(l, s)| self.does(l, "secondary", &path, json!({ "set": s })));
        parts.push(section("The table is", [wrapped(ways)]));
        let screen = Screen::new(&format!("dine-team-table-{id}"), t.s("name"), column(parts));
        Ok(screen.form("work", &[]))
    }

    /// Where the dishes that are chosen go: a table, or the counter.
    async fn shelf(&self, at: &str) -> ApiResult<(Shelf, String)> {
        let counter = at == COUNTER;
        let (branch, name) = if counter {
            (self.place.clone(), "Takeaway".to_owned())
        } else {
            let t = must(self.records, self.org, "tables", at).await?;
            let b = must(self.records, self.org, "branches", t.s("branch")).await?;
            (b, t.s("name").to_owned())
        };
        let shelf = Shelf {
            api: api(self.org),
            branch,
            kind: if counter { "takeaway" } else { "dine-in" }.to_owned(),
            table: if counter {
                String::new()
            } else {
                at.to_owned()
            },
            route: format!("take/{at}"),
            org: self.org.to_owned(),
            photos: false,
            currency: self.currency.clone(),
        };
        Ok((shelf, name))
    }

    async fn take(&self, at: &str) -> ApiResult<Screen> {
        let (shelf, name) = self.shelf(at).await?;
        let all = screens::categories(self.records, self.org, &shelf.branch, &shelf.kind).await?;
        let mut head = vec![text(format!("Order for {name}"), "title")];
        if !self.cart.lines.is_empty() && !self.cart.elsewhere(&shelf.branch.id, &shelf.table) {
            let n = many(self.cart.count(), "dish", "dishes");
            head.push(go(&format!("Chosen: {n}"), "primary", "cart"));
        }
        let screen = Screen::new(&format!("dine-team-take-{at}"), "Take an order", column([]));
        Ok(screens::menu(screen, head, &all, &shelf, &self.cart, true))
    }

    async fn dish(&self, at: &str, id: &str) -> ApiResult<Screen> {
        let (shelf, _) = self.shelf(at).await?;
        let all = screens::categories(self.records, self.org, &shelf.branch, &shelf.kind).await?;
        screens::dish(&all, id, &shelf, &self.cart)
    }

    async fn basket(&self) -> ApiResult<Screen> {
        let title = "Order";
        if self.cart.lines.is_empty() {
            let none = empty(
                "Nothing chosen yet",
                "Open a table and take the order there.",
            );
            let root = column([none, go("Tables", "primary", "tables")]);
            return Ok(Screen::new("dine-team-cart", title, root));
        }
        let table = self.cart.table.as_str();
        let at = if table.is_empty() { COUNTER } else { table };
        let (_, name) = self.shelf(at).await?;
        let open = match table {
            "" => None,
            t => running(self.records, self.org, t).await?,
        };
        let mut parts = vec![text(format!("Order for {name}"), "title")];
        let (lines, fine) =
            screens::chosen(self.records, self.org, &self.cart, &api(self.org), false).await?;
        parts.extend(lines);
        parts.push(go("Add more dishes", "text", format!("take/{at}")));
        if let Some(o) = &open {
            let more = format!("These dishes are added to {}.", o.s("number"));
            parts.push(banner(more, tone::INFO));
        } else {
            for (field, bind, label) in [
                (
                    "guestName",
                    "order.guestName",
                    "Name of the guest (optional)",
                ),
                ("guestPhone", "order.guestPhone", "Phone (optional)"),
                ("note", "order.note", "Note for the kitchen (optional)"),
            ] {
                parts.push(text_field(bind, label, "order.errors", field));
            }
        }
        if fine {
            let body = json!({ "guestName": signal("order.guestName"), "guestPhone": signal("order.guestPhone"), "note": signal("order.note") });
            let then = vec![
                Action::toast("The kitchen has it", tone::SUCCESS),
                Action::navigate("$event.route"),
            ];
            let send = Action::send(
                "POST",
                format!("{}/cart/order", api(self.org)),
                body,
                "order",
                then,
            );
            parts.push(submit(
                "Send to the kitchen",
                "order.busy",
                None,
                vec![send],
            ));
        }
        let none = ["guestName", "guestPhone", "note"].map(|f| (f, json!("")));
        let screen = Screen::new("dine-team-cart", title, column(parts));
        Ok(screen.form("cart", &[]).form("order", &none))
    }

    /// What is out today, by category.
    async fn menu(&self) -> ApiResult<Screen> {
        let all = find(self.records, self.org, "dishes", json!({})).await?;
        let offered = self.records.offered(self.org, "dishes", "category");
        let used = offered
            .iter()
            .filter(|(id, _)| all.iter().any(|d| d.s("category") == id));
        let names: Vec<(&str, &str)> = used.map(|(id, l)| (id.as_str(), l.as_str())).collect();
        let mut parts = vec![text("Say what is out; guests see it at once.", "body")];
        if names.is_empty() {
            parts.push(empty(
                "No dishes yet",
                "An owner writes the menu in the Dine portal.",
            ));
        } else {
            parts.push(tabs("menu.category", &names));
        }
        for (id, _) in &names {
            let rows = all.iter().filter(|d| d.s("category") == *id).map(|d| {
                let there = menu::on(d, "available");
                let to = json!({ "available": !there });
                let label = if there { "It is out" } else { "It is back" };
                let variant = if there { "secondary" } else { "primary" };
                let does = self.does(label, variant, &format!("menu/{}", d.id), to);
                let mut right = vec![does];
                if !there {
                    right.insert(0, badge("Out", tone::ERROR));
                }
                let price = text(self.money(d.f("price")), "caption");
                card(None, [line(d.s("name"), "heading", right), price])
            });
            parts.push(column(rows).visible_when(Condition::eq("menu.category", *id)));
        }
        let first = names.first().map_or("", |n| n.0);
        let screen = Screen::new("dine-team-menu", "Menu", column(parts));
        Ok(screen.form("work", &[]).state("menu.category", first))
    }

    async fn bookings(&self) -> ApiResult<Screen> {
        let since = stamp(now_ms() - 12 * 3_600_000);
        let f =
            json!({ "branch": self.place.id, "status": "booked", "startsAt": { "$gt": since } });
        let mut all = find(self.records, self.org, "reservations", f).await?;
        all.sort_by(|a, b| a.s("startsAt").cmp(b.s("startsAt")));
        let tables = self.names().await?;
        let mut parts = vec![self.head(), go("New booking", "primary", "book")];
        if all.is_empty() {
            parts.push(empty("No bookings", "Tables that guests book appear here."));
        }
        for r in all.iter().take(60) {
            let table = tables.get(r.s("table")).map_or("", String::as_str);
            parts.push(self.booked(r, table).await);
        }
        let screen = Screen::new("dine-team-bookings", "Bookings", column(parts));
        Ok(screen.form("work", &[]))
    }

    async fn booked(&self, r: &RecordView, table: &str) -> Node {
        let path = format!("reservations/{}", r.id);
        let at = screens::when(self.records, self.org, r.s("startsAt")).await;
        let guests = many(r.f("guests"), "guest", "guests");
        let about = [r.s("name"), &guests, table];
        let about: Vec<&str> = about.into_iter().filter(|t| !t.is_empty()).collect();
        let mut parts = vec![text(at, "heading"), text(about.join(" · "), "body")];
        if !r.s("note").is_empty() {
            parts.push(banner(r.s("note"), tone::INFO));
        }
        let mut ways = vec![self.does(
            "They are here",
            "primary",
            &path,
            json!({ "status": "seated" }),
        )];
        if ms(r.s("startsAt")).unwrap_or(0) < now_ms() {
            ways.push(self.does(
                "Did not come",
                "secondary",
                &path,
                json!({ "status": "no-show" }),
            ));
        }
        if !r.s("phone").is_empty() {
            ways.push(call(r.s("phone"), "them"));
        }
        let gone = self.work(&path, json!({ "status": "cancelled" }));
        let ask = Action::confirm(
            "Cancel this booking?",
            "The guest is told.",
            "Cancel it",
            vec![gone],
        );
        ways.push(button("Cancel", "text", vec![ask]));
        parts.push(wrapped(ways));
        card(None, parts)
    }
}

/// Who ordered, and where it goes.
fn guest_card(o: &RecordView) -> Option<Node> {
    let mut parts: Vec<Node> = vec![];
    for (key, style) in [("guestName", "heading"), ("address", "body")] {
        if !o.s(key).is_empty() {
            parts.push(text(o.s(key), style));
        }
    }
    let mut ways = vec![];
    if !o.s("guestPhone").is_empty() {
        ways.push(call(o.s("guestPhone"), "the guest"));
    }
    if !o.s("riderPhone").is_empty() {
        ways.push(call(o.s("riderPhone"), "the rider"));
    }
    if !ways.is_empty() {
        parts.push(wrapped(ways));
    }
    (!parts.is_empty()).then(|| card(None, parts))
}
