//! The food app of the guests (`GET /api/public/dine/{org}/me/screens/{route}`, header `x-customer-session`): `home` (the
//! restaurants, or the menu of the only one), `menu/{branch}`, `dish/{branch}/{dish}`, `cart`, `orders`, `order/{id}`,
//! `book`, `find` ([`crate::seek`]), and `table` and `table/{code}[/{dish}]` ([`crate::seat`]). Its profile is a screen of the Customers portal. The chosen dishes are kept in [`crate::cart`].

use crate::cart::{self, Cart, Put};
use crate::kit::{Get, find, missing, must, now_ms, stamp, vals};
use crate::menu::open_at;
use crate::orders::{self, From, NewOrder};
use crate::public::{self, LOOK, WRITE, app as system, guest, theirs};
use crate::screens::{self, Free, Shelf, call, go, line, many, opens, sent, wrapped};
use crate::settings;
use crate::{floor, seat, seek};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use dashapp_sdui::ui::{
    badge, banner, button, card, column, empty, section, select, submit, text, text_field, timeline,
};
use dashapp_sdui::{Action, Condition, Node, Screen, signal, tone};
use portal_engine::checkout;
use portal_engine::customer::Customer;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::money::money;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;
type One = Path<(String, String)>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/public/dine/{{org}}/me/{path}");
    Router::new()
        .route(&at("screens/{*route}"), get(screen))
        .route(&at("cart/lines"), post(put))
        .route(&at("cart/lines/{id}"), post(quantity))
        .route(&at("cart/kind"), post(kind))
        .route(&at("cart/order"), post(order))
        .route(&at("again/{id}"), post(again))
        .route(&at("pay/{id}"), post(pay))
        .route(&at("times"), get(times))
        .route(&at("find"), get(seek::find))
        .route(&at("reservations"), post(public::reserve))
}

pub fn api(org: &str) -> String {
    format!("/api/public/dine/{org}/me")
}

pub fn owner(c: &Customer) -> String {
    format!("guest:{}", c.id)
}

async fn put(State(st): St, h: HeaderMap, Path(org): Path<String>, Json(p): Json<Put>) -> Answer {
    let c = guest(&st, &h, &org, WRITE).await?;
    // Somebody at a table says so with its code, and orders from the restaurant it stands in.
    let p = if p.table.is_empty() {
        p
    } else {
        let t = floor::by_code(&st.records, &org, &p.table).await?;
        Put {
            branch: t.s("branch").to_owned(),
            kind: "dine-in".into(),
            ..p
        }
    };
    let cart = cart::put(&st.records, &org, &owner(&c), p).await?;
    Ok(Json(json!({ "count": cart.count() })))
}

#[derive(Deserialize)]
pub struct Many {
    #[serde(deserialize_with = "orders::number")]
    pub quantity: f64,
}

async fn quantity(
    State(st): St,
    h: HeaderMap,
    Path((org, id)): One,
    Json(m): Json<Many>,
) -> Answer {
    let c = guest(&st, &h, &org, WRITE).await?;
    let cart = cart::quantity(&st.records, &org, &owner(&c), &id, m.quantity).await?;
    Ok(Json(json!({ "count": cart.count() })))
}

#[derive(Deserialize)]
struct Kind {
    kind: String,
}

async fn kind(State(st): St, h: HeaderMap, Path(org): Path<String>, Json(k): Json<Kind>) -> Answer {
    let c = guest(&st, &h, &org, WRITE).await?;
    if !KINDS.contains(&k.kind.as_str()) {
        return Err(crate::kit::conflict("Choose takeaway or delivery."));
    }
    cart::change(&st.records, &org, &owner(&c), async |cart| {
        cart.kind = k.kind;
        Ok(Json(json!({ "kind": cart.kind })))
    })
    .await
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Send {
    kind: String,
    address: String,
    note: String,
    /// online, cash or later.
    pay: String,
}

/// Orders what is in the cart, once.
async fn order(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(s): Json<Send>,
) -> Answer {
    let c = guest(&st, &h, &org, WRITE).await?;
    let made = cart::change(&st.records, &org, &owner(&c), async |cart| {
        let table = if cart.table.is_empty() {
            None
        } else {
            Some(floor::by_code(&st.records, &org, &cart.table).await?.id)
        };
        if table.is_none() && !KINDS.contains(&s.kind.as_str()) {
            return Err(crate::kit::conflict("Choose takeaway or delivery."));
        }
        let kind = if table.is_some() {
            "dine-in".to_owned()
        } else {
            s.kind
        };
        let delivery = kind == "delivery";
        let n = NewOrder {
            branch: cart.branch.clone(),
            kind,
            table: table.unwrap_or_default(),
            address: if delivery { s.address } else { String::new() },
            note: s.note,
            cash_on_delivery: delivery && s.pay == "cash",
            lines: cart.picks(),
            ..NewOrder::default()
        };
        let made = orders::open(&st.records, &org, &n, From::App(&c), &system()).await;
        let made = made.map_err(cart::aloud)?;
        cart.lines.clear();
        Ok(made)
    })
    .await?;
    if s.pay == "online" {
        // The order stands even when no page can be made; its screen offers to pay again.
        if let Err(e) = public::pay(&st.records, &org, &made, "").await {
            tracing::warn!(org, order = made.id, error = %e.message, "payment page");
        }
    }
    let route = format!("order/{}", made.id);
    Ok(Json(json!({ "id": made.id, "route": route })))
}

/// The page to pay an order at, once there is one.
async fn pay(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let c = guest(&st, &h, &org, WRITE).await?;
    let o = theirs(&st.records, &org, "orders", &id, &c).await?;
    let _ = public::pay(&st.records, &org, &o, "").await?;
    let page = checkout::ready(&st.records, &org, &o.id).await?.map(vals);
    let url = page.as_ref().map_or("", |p| p.s("url"));
    if !url.starts_with("https://") {
        let why = "The payment page is not ready yet. Try again in a moment.";
        return Err(crate::kit::conflict(why));
    }
    Ok(Json(json!({ "url": url })))
}

async fn again(State(st): St, h: HeaderMap, Path((org, id)): One) -> Answer {
    let c = guest(&st, &h, &org, WRITE).await?;
    let o = theirs(&st.records, &org, "orders", &id, &c).await?;
    if !KINDS.contains(&o.s("kind")) {
        return Err(crate::kit::conflict("This was ordered at a table."));
    }
    let n = cart::again(&st.records, &org, &owner(&c), &o).await?;
    Ok(Json(json!({ "dishes": n })))
}

async fn times(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Free>,
) -> Answer {
    guest(&st, &h, &org, LOOK).await?;
    let list = screens::times(&st.records, &org, &api(&org), &q, &[], "orders").await?;
    Ok(Json(list))
}

async fn screen(State(st): St, h: HeaderMap, Path((org, route)): One) -> Answer {
    let c = guest(&st, &h, &org, LOOK).await?;
    let (r, org) = (&st.records, org.as_str());
    let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
    let screen = match parts.as_slice() {
        ["home"] => home(r, org, &c).await?,
        ["menu", branch] => {
            let b = must(r, org, "branches", branch).await?;
            menu(r, org, &c, b, vec![]).await?
        }
        ["dish", branch, id] => {
            let b = must(r, org, "branches", branch).await?;
            let cart = cart::load(r, org, &owner(&c)).await?;
            let shelf = shelf(r, org, b, &cart);
            let all = screens::categories(r, org, &shelf.branch, &shelf.kind).await?;
            screens::dish(&all, id, &shelf, &cart)?
        }
        ["cart"] => basket(r, org, &c).await?,
        ["find"] => seek::page(org),
        ["table"] => seat::find_table(org),
        ["table", code] => seat::table(r, org, code, &c).await?,
        ["table", code, id] => {
            let shelf = seat::shelf(r, org, code).await?;
            let cart = cart::load(r, org, &owner(&c)).await?;
            let all = screens::categories(r, org, &shelf.branch, &shelf.kind).await?;
            screens::dish(&all, id, &shelf, &cart)?
        }
        ["orders"] => mine(r, org, &c).await?,
        ["order", id] => {
            let o = theirs(r, org, "orders", id, &c).await?;
            one(r, org, &o).await?
        }
        ["book"] => {
            let mut places = screens::branches(r, org).await?;
            places.retain(seats);
            let most = settings::load(r, org).await?.most_guests;
            if places.is_empty() {
                let none = empty(
                    "No tables to book",
                    "Call the restaurant, or order food to take away.",
                );
                Screen::new("dine-book", "Book a table", column([none]))
            } else {
                screens::booking(r, org, &api(org), &places, most, &[]).await
            }
        }
        _ => return Err(missing("This page")),
    };
    sent(&screen)
}

/// Seconds between two looks at an order that is on its way.
const LOOKS: u32 = 15;

/// What the app takes orders for.
const KINDS: [&str; 2] = ["delivery", "takeaway"];

fn takes(b: &RecordView) -> Vec<&'static str> {
    let all = b.list("takes");
    KINDS
        .into_iter()
        .filter(|k| all.iter().any(|t| t == k))
        .collect()
}

fn seats(b: &RecordView) -> bool {
    b.list("takes").iter().any(|t| t == "dine-in")
}

/// How the guest orders here: as they chose, else the first way the restaurant offers.
pub fn shelf(records: &Records, org: &str, branch: RecordView, cart: &Cart) -> Shelf {
    let ways = takes(&branch);
    let kind = ways.iter().find(|k| **k == cart.kind).or(ways.first());
    Shelf {
        api: api(org),
        kind: kind.copied().unwrap_or_default().to_owned(),
        table: String::new(),
        route: format!("dish/{}", branch.id),
        currency: records.currency(org),
        org: org.to_owned(),
        photos: true,
        branch,
    }
}

fn row_of(o: &RecordView, currency: &str) -> Value {
    let status = o.s("status");
    let title = format!("{} · {}", o.s("number"), screens::status_word(status));
    let items = o.s("items").replace('\n', ", ");
    let about = format!("{} · {items}", money(o.f("total"), currency));
    opens(
        &title,
        &about,
        screens::status_tone(status),
        format!("order/{}", o.id),
    )
}

/// The last order that came in the past week, until the guest has said how it was.
async fn unrated(records: &Records, org: &str, c: &Customer) -> ApiResult<Option<Node>> {
    let week = stamp(now_ms() - 7 * 86_400_000);
    let f = json!({ "customer": c.id, "status": "completed", "closedAt": { "$gt": week } });
    let mut over = find(records, org, "orders", f).await?;
    over.sort_by(|a, b| a.s("closedAt").cmp(b.s("closedAt")));
    let last = over.pop().filter(|o| o.f("rating") <= 0.0);
    Ok(last.map(|o| {
        let what = text(o.s("items").replace('\n', ", "), "caption");
        let to = go("Rate it", "primary", format!("order/{}", o.id));
        card(Some("How was your last order?"), [what, to])
    }))
}

/// The guest's orders that are not over.
async fn live(records: &Records, org: &str, c: &Customer) -> ApiResult<Vec<Value>> {
    let f = json!({ "customer": c.id, "status": { "$in": orders::LIVE } });
    let currency = records.currency(org);
    let all = find(records, org, "orders", f).await?;
    Ok(all.iter().rev().map(|o| row_of(o, &currency)).collect())
}

async fn home(records: &Records, org: &str, c: &Customer) -> ApiResult<Screen> {
    let mut places = screens::branches(records, org).await?;
    let mut head = vec![];
    let live = live(records, org, c).await?;
    if !live.is_empty() {
        head.push(section("On the way to you", [timeline(live)]));
    }
    head.extend(unrated(records, org, c).await?);
    let mut ways = vec![];
    if !places.is_empty() {
        ways.push(go("Find a dish", "secondary", "find"));
    }
    if places.iter().any(seats) {
        ways.push(go("I am at a table", "secondary", "table"));
        ways.push(go("Book a table", "secondary", "book"));
    }
    if !ways.is_empty() {
        head.push(wrapped(ways));
    }
    if places.len() == 1 {
        return menu(records, org, c, places.remove(0), head).await;
    }
    let now = crate::menu::now(records, org).await;
    if places.is_empty() {
        head.push(empty(
            "Not open yet",
            "There is no restaurant to order from yet.",
        ));
    }
    for b in &places {
        let open = open_at(b, &now);
        let state = if open {
            badge("Open", tone::SUCCESS)
        } else {
            badge("Closed", tone::NEUTRAL)
        };
        let mut parts = vec![];
        parts.extend(screens::photo(org, crate::menu::photo(b), b.s("name")));
        parts.push(line(b.s("name"), "heading", vec![state]));
        let about = [
            b.list("cuisines").join(", "),
            b.s("address").to_owned(),
            b.s("city").to_owned(),
        ];
        let about: Vec<String> = about.into_iter().filter(|t| !t.is_empty()).collect();
        if !about.is_empty() {
            parts.push(text(about.join(" · "), "caption"));
        }
        parts.push(go("See the menu", "primary", format!("menu/{}", b.id)));
        head.push(card(None, parts));
    }
    Ok(Screen::new("dine-home", "Restaurants", column(head)))
}

async fn menu(
    records: &Records,
    org: &str,
    c: &Customer,
    branch: RecordView,
    mut head: Vec<Node>,
) -> ApiResult<Screen> {
    let cart = cart::load(records, org, &owner(c)).await?;
    let now = crate::menu::now(records, org).await;
    let open = open_at(&branch, &now);
    let ways = takes(&branch);
    let shelf = shelf(records, org, branch, &cart);
    let b = &shelf.branch;
    head.extend(screens::photo(org, crate::menu::photo(b), b.s("name")));
    head.push(text(b.s("name"), "title"));
    let mut about = vec![];
    if b.f("minutes") > 0.0 {
        about.push(format!("About {} min", b.f("minutes")));
    }
    if shelf.kind == "delivery" {
        if b.f("deliveryFee") > 0.0 {
            about.push(format!(
                "Delivery {}",
                money(b.f("deliveryFee"), &shelf.currency)
            ));
        }
        if b.f("minOrder") > 0.0 {
            about.push(format!("From {}", money(b.f("minOrder"), &shelf.currency)));
        }
    }
    if !about.is_empty() {
        head.push(text(about.join(" · "), "caption"));
    }
    if !open {
        let opens = match b.s("opens") {
            "" => String::new(),
            t => format!(" It opens at {t}."),
        };
        head.push(banner(format!("Closed now.{opens}"), tone::WARNING));
    } else if ways.is_empty() {
        let why = "This restaurant serves at its tables only.";
        head.push(banner(why, tone::INFO));
    } else if ways.len() > 1 {
        head.push(ways_of(&shelf.api, &shelf.kind, &ways));
    }
    if !cart.lines.is_empty() {
        let n = many(cart.count(), "dish", "dishes");
        head.push(go(&format!("Your order: {n}"), "primary", "cart"));
    }
    let all = screens::categories(records, org, b, &shelf.kind).await?;
    let id = format!("dine-menu-{}", b.id);
    let screen = Screen::new(&id, "Menu", column([]));
    let may = open && !ways.is_empty();
    Ok(screens::menu(screen, head, &all, &shelf, &cart, may))
}

/// Takeaway or delivery; the chosen one stands out.
fn ways_of(api: &str, now: &str, ways: &[&str]) -> Node {
    wrapped(ways.iter().map(|k| {
        let url = format!("{api}/cart/kind");
        let to = Action::send(
            "POST",
            url,
            json!({ "kind": k }),
            "cart",
            vec![Action::Reload],
        );
        let variant = if *k == now { "primary" } else { "secondary" };
        button(screens::kind_word(k), variant, vec![to])
    }))
}

async fn basket(records: &Records, org: &str, c: &Customer) -> ApiResult<Screen> {
    let mut cart = cart::load(records, org, &owner(c)).await?;
    let title = "Your order";
    let branch = records.get(org, "branches", &cart.branch).await?;
    let Some(branch) = branch.filter(|b| b.deleted_at.is_none() && !cart.lines.is_empty()) else {
        let none = empty(
            "Nothing chosen yet",
            "Choose dishes from the menu; they wait here for you.",
        );
        let root = column([none, go("See the menu", "primary", "home")]);
        return Ok(Screen::new("dine-cart", title, root));
    };
    let rules = settings::load(records, org).await?;
    // The code of a table may have been renewed since; its order then cannot be sent.
    let table = if cart.table.is_empty() {
        None
    } else {
        Some(floor::by_code(records, org, &cart.table).await)
    };
    let ways = if table.is_some() {
        "dine-in".clone_into(&mut cart.kind);
        vec![]
    } else {
        // The way of ordering that the menu showed, also when nothing was tapped.
        shelf(records, org, branch.clone(), &cart)
            .kind
            .clone_into(&mut cart.kind);
        takes(&branch)
    };
    let delivery = cart.kind == "delivery";
    let mut parts = vec![text(branch.s("name"), "title")];
    match &table {
        Some(Ok(t)) => parts.push(text(format!("At {}", t.s("name")), "heading")),
        Some(Err(_)) => {
            let why = "The code of your table has changed. Photograph it again.";
            parts.push(banner(why, tone::WARNING));
            parts.push(go("Find my table", "primary", "table"));
        }
        None => {}
    }
    if ways.len() > 1 {
        parts.push(ways_of(&api(org), &cart.kind, &ways));
    }
    let (lines, fine) = screens::chosen(records, org, &cart, &api(org), true).await?;
    parts.extend(lines);
    let fine = fine && !matches!(table, Some(Err(_)));
    let more = if cart.table.is_empty() {
        format!("menu/{}", branch.id)
    } else {
        format!("table/{}", cart.table)
    };
    parts.push(go("Add more dishes", "text", more));
    if delivery {
        let field = text_field("order.address", "Where it goes", "order.errors", "address");
        parts.push(field.set("multiline", true));
    }
    parts.push(text_field(
        "order.note",
        "Note for the restaurant (optional)",
        "order.errors",
        "note",
    ));
    let mut pay: Vec<(&str, &str)> = vec![];
    if rules.pay_online {
        pay.push(("online", online(&records.currency(org))));
    }
    if !delivery {
        pay.push(("later", "At the restaurant"));
    } else if rules.cash_on_delivery {
        pay.push(("cash", "Cash to the rider"));
    }
    if pay.is_empty() {
        pay.push(("later", "The restaurant tells you how"));
    }
    // Each way of ordering keeps its own choice: what can be paid differs.
    let paying = format!("pay-{}", cart.kind);
    let bind = format!("order.{paying}");
    parts.push(select(&bind, "Pay", &pay, "order.errors", "pay"));
    let body = json!({ "kind": cart.kind, "address": signal("order.address"), "note": signal("order.note"), "pay": signal(&bind) });
    let then = vec![
        Action::toast("Your order is sent", tone::SUCCESS),
        Action::navigate("$event.route"),
    ];
    let send = Action::send(
        "POST",
        format!("{}/cart/order", api(org)),
        body,
        "order",
        then,
    );
    if fine {
        let ready = delivery.then(|| Condition::not_empty("order.address"));
        parts.push(submit("Order now", "order.busy", ready, vec![send]));
    }
    // Where their last delivery went is a good guess for this one.
    let before = json!({ "customer": c.id, "kind": "delivery" });
    let before = find(records, org, "orders", before).await?;
    let address = before.last().map_or("", |o| o.s("address"));
    let fields = [
        ("address", json!(address)),
        ("note", json!("")),
        (paying.as_str(), json!(pay[0].0)),
    ];
    Ok(Screen::new("dine-cart", title, column(parts))
        .form("cart", &[])
        .form("order", &fields))
}

/// What the payment page takes: in rupees also UPI.
fn online(currency: &str) -> &'static str {
    if currency == "INR" {
        "Now, by UPI or card"
    } else {
        "Now, by card"
    }
}

async fn mine(records: &Records, org: &str, c: &Customer) -> ApiResult<Screen> {
    let currency = records.currency(org);
    let mut parts = vec![];
    let kept =
        json!({ "customer": c.id, "status": "booked", "endsAt": { "$gt": stamp(now_ms()) } });
    let mut kept = find(records, org, "reservations", kept).await?;
    kept.sort_by(|a, b| a.s("startsAt").cmp(b.s("startsAt")));
    let mut tables = vec![];
    for r in &kept {
        let url = format!("/api/public/dine/{org}/reservations/{}/cancel", r.id);
        let gone = vec![
            Action::toast("Your table is given back", tone::SUCCESS),
            Action::Reload,
        ];
        let cancel = Action::send("POST", url, json!({}), "table", gone);
        let why = "The table is given to other guests.";
        let ask = Action::confirm("Cancel this table?", why, "Cancel the table", vec![cancel]);
        let place = records.get(org, "branches", r.s("branch")).await?;
        let place = place.map_or(String::new(), |b| format!("{} · ", b.s("name")));
        let at = screens::when(records, org, r.s("startsAt")).await;
        tables.push(json!({
            "title": at, "subtitle": format!("{place}{}", many(r.f("guests"), "guest", "guests")), "tone": tone::ACCENT,
            "actionLabel": "Cancel", "onClick": [ask],
        }));
    }
    if !tables.is_empty() {
        parts.push(section("Your tables", [timeline(tables)]));
    }
    let live = live(records, org, c).await?;
    let none = live.is_empty();
    if !none {
        parts.push(section("Now", [timeline(live)]));
    }
    let over = json!({ "customer": c.id, "status": { "$in": ["completed", "cancelled"] } });
    let over = find(records, org, "orders", over).await?;
    let over: Vec<Value> = over
        .iter()
        .rev()
        .take(50)
        .map(|o| row_of(o, &currency))
        .collect();
    if over.is_empty() && none {
        parts.push(empty("No orders yet", "What you order appears here."));
        parts.push(go("See the menu", "primary", "home"));
    } else if !over.is_empty() {
        parts.push(section("Earlier", [timeline(over)]));
    }
    parts.push(go("Book a table", "secondary", "book"));
    Ok(Screen::new("dine-orders", "Orders", column(parts)).form("table", &[]))
}

/// The steps of an order and which of them are behind it.
fn steps(kind: &str, status: &str) -> Vec<Value> {
    let mut all = vec![
        ("placed", "Sent to the restaurant"),
        ("accepted", "Accepted"),
        ("preparing", "Being made"),
        ("ready", "Ready"),
    ];
    match kind {
        "delivery" => all.extend([("out", "On its way"), ("completed", "Delivered")]),
        "dine-in" => all.extend([("served", "Served"), ("completed", "Paid")]),
        _ => all.push(("completed", "Picked up")),
    }
    let at = all.iter().position(|s| s.0 == status).unwrap_or(0);
    all.iter()
        .enumerate()
        .map(|(i, (_, label))| {
            let done = i <= at;
            json!({ "title": label, "done": done, "tone": if done { tone::SUCCESS } else { tone::NEUTRAL } })
        })
        .collect()
}

async fn one(records: &Records, org: &str, o: &RecordView) -> ApiResult<Screen> {
    let currency = records.currency(org);
    let status = o.s("status");
    let url = |work: &str| format!("/api/public/dine/{org}/orders/{}/{work}", o.id);
    let is_live = orders::LIVE.contains(&status);
    let state = badge(screens::status_word(status), screens::status_tone(status));
    let mut parts = vec![line(o.s("number"), "title", vec![state])];
    if status == "cancelled" {
        let why = match o.s("cancelReason") {
            "" => "This order was cancelled.".to_owned(),
            r => format!("This order was cancelled: {r}"),
        };
        parts.push(banner(why, tone::ERROR));
        if o.s("payment") == "refund" {
            let back = money(o.f("paid"), &currency);
            parts.push(banner(
                format!("{back} comes back to you from the restaurant."),
                tone::INFO,
            ));
        }
    } else {
        parts.push(timeline(steps(o.s("kind"), status)));
    }
    if is_live && !o.s("rider").is_empty() {
        let mut rider = vec![text(o.s("rider"), "heading")];
        let mut ways = vec![];
        if !o.s("riderPhone").is_empty() {
            ways.push(call(o.s("riderPhone"), "the rider"));
        }
        if o.s("trackUrl").starts_with("https://") {
            let see = Action::OpenUrl {
                url: o.s("trackUrl").to_owned(),
            };
            ways.push(button("See where it is", "primary", vec![see]));
        }
        rider.push(wrapped(ways));
        parts.push(card(Some("Your rider"), rider));
    }
    if is_live && o.f("due") > 0.0 {
        parts.push(to_pay(records, org, o, &currency).await?);
    }
    let lines = orders::lines(records, org, &o.id).await?;
    parts.push(section(
        "Dishes",
        screens::dishes(&lines, &currency, |_| vec![]),
    ));
    parts.push(card(None, [screens::sums(&o.values, &currency)]));
    if !o.s("address").is_empty() {
        parts.push(card(Some("Delivered to"), [text(o.s("address"), "body")]));
    }
    if let Some(b) = records.get(org, "branches", o.s("branch")).await? {
        let mut place = vec![text(b.s("address"), "caption")];
        if !b.s("phone").is_empty() {
            place.push(call(b.s("phone"), "the restaurant"));
        }
        parts.push(card(Some(b.s("name")), place));
    }
    if status == "placed" {
        let back = Action::send(
            "POST",
            url("cancel"),
            json!({}),
            "work",
            vec![Action::Reload],
        );
        let why = "The restaurant has not said yes to it yet.";
        let ask = Action::confirm("Take this order back?", why, "Take it back", vec![back]);
        parts.push(button("Take the order back", "danger", vec![ask]));
    }
    if status == "completed" {
        if o.f("rating") > 0.0 {
            let stars = format!("You gave it {} of 5.", o.f("rating"));
            parts.push(text(stars, "caption"));
        } else {
            parts.push(rate(url("rate")));
        }
    }
    if !is_live && KINDS.contains(&o.s("kind")) {
        let then = vec![Action::navigate("cart")];
        let url = format!("{}/again/{}", api(org), o.id);
        let again = Action::send("POST", url, json!({}), "work", then);
        parts.push(button("Order this again", "primary", vec![again]).set("busy", "work.busy"));
    }
    if is_live {
        parts.push(button("Look again", "text", vec![Action::Reload]));
    }
    let mut screen = Screen::new(
        &format!("dine-order-{}", o.id),
        o.s("number"),
        column(parts),
    );
    if is_live {
        screen = screen.every(LOOKS);
    }
    Ok(screen
        .form("work", &[])
        .form("rate", &[("rating", json!("5")), ("note", json!(""))]))
}

/// Paying what is left: a tap opens the payment page.
async fn to_pay(records: &Records, org: &str, o: &RecordView, currency: &str) -> ApiResult<Node> {
    let due = money(o.f("due"), currency);
    if !settings::load(records, org).await?.pay_online {
        let how = if o.yes("cashOnDelivery") {
            format!("Have {due} ready for the rider.")
        } else {
            format!("{due} is to be paid to the restaurant.")
        };
        return Ok(banner(how, tone::INFO));
    }
    let url = format!("{}/pay/{}", api(org), o.id);
    let open = Action::OpenUrl {
        url: "$event.url".into(),
    };
    let ask = Action::send("POST", url, json!({}), "work", vec![open]);
    Ok(button(&format!("Pay {due} online"), "primary", vec![ask]).set("busy", "work.busy"))
}

fn rate(url: String) -> Node {
    let stars = [
        ("5", "5, very good"),
        ("4", "4"),
        ("3", "3"),
        ("2", "2"),
        ("1", "1, bad"),
    ];
    let body = json!({ "rating": signal("rate.rating"), "note": signal("rate.note") });
    let then = vec![Action::toast("Thank you", tone::SUCCESS), Action::Reload];
    section(
        "How was it?",
        [
            select("rate.rating", "Stars", &stars, "rate.errors", "rating"),
            text_field(
                "rate.note",
                "Tell the restaurant (optional)",
                "rate.errors",
                "note",
            ),
            submit(
                "Send",
                "rate.busy",
                None,
                vec![Action::send("POST", url, body, "rate", then)],
            ),
        ],
    )
}
