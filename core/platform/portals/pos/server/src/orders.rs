//! Food and service orders: a tab at a table, a takeaway or a delivery. Lines are added at the counter or by the guest
//! from the table QR, carry a size, extras and a note for the kitchen, and go to the kitchen as tickets by station. An
//! order is split by items between guests or merged with another, and billed (all of it, or what is left) as a bill of
//! the counter. Orders are written only here.

use crate::desk::{Desk, Values, bad, major, minor, now_iso, num, refuse, text, values};
use crate::kitchen;
use crate::notify;
use crate::pricing::{CartIn, Catalogue, DiscountIn, LineIn, price};
use crate::rules::Rules;
use crate::sales::{self, Customer, NewSale, Pay};
use crate::service;
use crate::staff::Approval;
use mongodb::bson::{self, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::RecordView;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MODULE: &str = "orders";
const KINDS: [&str; 3] = ["dine-in", "takeaway", "delivery"];
/// Orders that still take lines and can be billed.
pub const LIVE: [&str; 5] = ["placed", "open", "preparing", "ready", "served"];

/// One line of an order, kept in its `detail`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct OrderLine {
    pub id: String,
    pub item: String,
    pub name: String,
    pub variant: String,
    pub modifiers: Vec<String>,
    pub qty: f64,
    /// The price of one with its size and extras when it was ordered.
    pub price: f64,
    pub note: String,
    pub station: String,
    /// The kitchen ticket it went on; empty until it is sent.
    pub ticket: String,
    /// The bill that paid it; empty until it is billed.
    pub sale: String,
}

/// A payment page of the gateway for the guest (`pay.rs`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Online {
    pub request: String,
    /// waiting, open, paid, failed or ended.
    pub status: String,
    pub url: String,
    pub amount: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Detail {
    pub lines: Vec<OrderLine>,
    pub pay: Option<Online>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct NewOrder {
    /// dine-in, takeaway or delivery.
    pub kind: String,
    /// The table (id) of a dine-in order.
    pub table: String,
    pub guest_name: String,
    pub guest_phone: String,
    pub guests: f64,
    /// Where a delivery goes.
    pub address: String,
    /// A note for the kitchen about the whole order.
    pub note: String,
    pub lines: Vec<LineIn>,
}

/// What a bill of an order is paid with (the rest comes from the order).
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct BillOrder {
    /// An id the counter made for this bill; the same id never makes a second bill.
    pub client_id: String,
    pub register: String,
    pub payments: Vec<Pay>,
    pub discount: Option<DiscountIn>,
    pub coupon: String,
    pub approval: Option<Approval>,
    /// Who pays; the guest of the order when empty.
    pub customer: Customer,
}

/// A part of a line: `qty` of line `line`.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Part {
    pub line: String,
    pub qty: f64,
}

/// An order with its lines.
pub struct Order {
    pub rec: RecordView,
    pub detail: Detail,
}

impl Order {
    pub fn status(&self) -> &str {
        text(&self.rec.values, "status")
    }

    fn unbilled(&self) -> impl Iterator<Item = &OrderLine> {
        self.detail.lines.iter().filter(|l| l.sale.is_empty())
    }

    /// The order as pages and tools show it.
    pub fn json(&self) -> Value {
        json!({ "id": self.rec.id, "version": self.rec.version, "values": self.rec.values, "lines": self.detail.lines, "pay": self.detail.pay })
    }
}

fn line_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..10].to_owned()
}

pub async fn load(d: &Desk<'_>, id: &str) -> ApiResult<Order> {
    let rec = d.get(MODULE, id).await?;
    let detail = bson::from_document(d.detail(MODULE, id).await?).unwrap_or_default();
    Ok(Order { rec, detail })
}

/// An order that can still change.
async fn live(d: &Desk<'_>, id: &str) -> ApiResult<Order> {
    let o = load(d, id).await?;
    if !LIVE.contains(&o.status()) {
        return Err(refuse(format!("This order is {}.", o.status())));
    }
    Ok(o)
}

fn as_cart(lines: &[&OrderLine]) -> CartIn {
    CartIn {
        lines: lines
            .iter()
            .map(|l| LineIn {
                item: l.item.clone(),
                qty: l.qty,
                variant: l.variant.clone(),
                modifiers: l.modifiers.clone(),
                note: l.note.clone(),
                ..LineIn::default()
            })
            .collect(),
        ..CartIn::default()
    }
}

/// Saves the lines and what is shown of them (the items and the total) with `set`.
async fn save(d: &Desk<'_>, o: &Order, mut set: Values) -> ApiResult<Order> {
    let shown: Vec<String> = o
        .detail
        .lines
        .iter()
        .map(|l| format!("{} × {}", l.qty, l.name))
        .collect();
    let all: Vec<&OrderLine> = o.detail.lines.iter().collect();
    let total = if all.is_empty() {
        0
    } else {
        let cat = Catalogue::load(d).await?;
        price(&as_cart(&all), &cat, &Rules::load(d).await?, None, false).map_or(0, |p| p.total)
    };
    set.insert("items".into(), json!(shown.join(", ")));
    set.insert("total".into(), json!(major(total)));
    let rec = d.change(MODULE, &o.rec, set).await?;
    let detail = bson::to_document(&o.detail).map_err(|e| ApiError::internal(&e))?;
    d.put_detail(MODULE, &rec.id, detail).await?;
    Ok(Order {
        rec,
        detail: o.detail.clone(),
    })
}

/// Lines priced from the menu. `guests` takes only what is on the table menu and served now.
async fn lines_of(d: &Desk<'_>, asked: &[LineIn], guests: bool) -> ApiResult<Vec<OrderLine>> {
    if asked.is_empty() {
        return Err(bad("lines", "Add something to the order."));
    }
    let rules = Rules::load(d).await?;
    let minute = crate::menu::minute_now(&rules);
    let cat = Catalogue::load(d).await?;
    let mut out = Vec::new();
    for l in asked {
        let item = d.maybe("items", &l.item).await?;
        let Some(item) = item.filter(|i| crate::desk::flag(&i.values, "active")) else {
            return Err(bad("lines", "Choose items that are on sale."));
        };
        let shown = crate::menu::shown(&item.id, &item.values, minute);
        if guests && !(shown["onMenu"] == true && shown["now"] == true) {
            return Err(bad(
                "lines",
                format!("{} is not served now.", text(&item.values, "name")),
            ));
        }
        let one = LineIn {
            qty: 1.0,
            discount: 0.0,
            price: None,
            ..l.clone()
        };
        let priced = price(
            &CartIn {
                lines: vec![one],
                ..CartIn::default()
            },
            &cat,
            &rules,
            None,
            false,
        )?;
        if !(l.qty > 0.0 && l.qty <= 1000.0) {
            return Err(bad("lines", "Every line needs a quantity above 0."));
        }
        let p = &priced.lines[0];
        out.push(OrderLine {
            id: line_id(),
            item: item.id.clone(),
            name: p.name.clone(),
            variant: l.variant.clone(),
            modifiers: l.modifiers.clone(),
            qty: l.qty,
            price: major(p.price),
            note: p.note.clone(),
            station: text(&item.values, "station").to_owned(),
            ..OrderLine::default()
        });
    }
    Ok(out)
}

/// Opens an order at the counter (`counter`), or as a guest's order from the table QR (`qr`) that waits for a yes.
pub async fn open(d: &Desk<'_>, n: &NewOrder, origin: &str) -> ApiResult<Order> {
    let rules = Rules::load(d).await?;
    if !rules.table_service {
        return Err(refuse(
            "Turn on tables, kitchen and food orders in Settings first.",
        ));
    }
    let kind = if n.kind.is_empty() {
        "dine-in"
    } else {
        n.kind.as_str()
    };
    if !KINDS.contains(&kind) {
        return Err(bad("kind", "Choose dine-in, takeaway or delivery."));
    }
    let table = if kind == "dine-in" {
        let t = d.maybe(service::TABLES, &n.table).await?;
        let Some(t) = t.filter(|t| t.values.get("active") != Some(&json!(false))) else {
            return Err(bad("table", "Choose a table that is in use."));
        };
        Some(t)
    } else {
        None
    };
    if kind == "delivery" && n.address.trim().is_empty() {
        return Err(bad("address", "Write where it goes."));
    }
    let lines = lines_of(d, &n.lines, origin == "qr").await?;
    let session = match &table {
        Some(t) => service::seat(d, t, n.guests).await?,
        None => String::new(),
    };
    let v = values(json!({
        "number": d.number("ORDER").await?, "kind": kind, "table": table.as_ref().map(|t| t.id.clone()).unwrap_or_default(),
        "status": if origin == "qr" { "placed" } else { "open" }, "origin": origin, "guestName": n.guest_name.trim(),
        "guestPhone": n.guest_phone.trim(), "guests": n.guests.max(0.0), "address": n.address.trim(), "note": n.note.trim(),
        "payment": "due", "session": session, "placedAt": now_iso(),
    }));
    let rec = d.make(MODULE, &v, None).await?;
    let o = Order {
        rec,
        detail: Detail { lines, pay: None },
    };
    save(d, &o, Values::new()).await
}

pub async fn add(d: &Desk<'_>, id: &str, asked: &[LineIn]) -> ApiResult<Order> {
    let mut o = live(d, id).await?;
    let more = lines_of(d, asked, false).await?;
    o.detail.lines.extend(more);
    save(d, &o, Values::new()).await
}

/// Changes a line not sent yet: its quantity (0 takes it out) and its note.
pub async fn change_line(
    d: &Desk<'_>,
    id: &str,
    line: &str,
    qty: f64,
    note: &str,
) -> ApiResult<Order> {
    let mut o = live(d, id).await?;
    let Some(at) = o.detail.lines.iter().position(|l| l.id == line) else {
        return Err(ApiError::not_found("There is no such line."));
    };
    if !o.detail.lines[at].ticket.is_empty() || !o.detail.lines[at].sale.is_empty() {
        return Err(refuse(
            "This line went to the kitchen or was billed; it cannot change.",
        ));
    }
    if !(0.0..=1000.0).contains(&qty) {
        return Err(bad("qty", "Use a quantity from 0 to 1000."));
    }
    if qty == 0.0 {
        o.detail.lines.remove(at);
    } else {
        o.detail.lines[at].qty = qty;
        o.detail.lines[at].note = note.trim().chars().take(200).collect();
    }
    save(d, &o, Values::new()).await
}

/// The note of the whole order, which the kitchen sees on the tickets sent after it.
pub async fn set_note(d: &Desk<'_>, id: &str, note: &str) -> ApiResult<Order> {
    let o = live(d, id).await?;
    let note: String = note.trim().chars().take(300).collect();
    save(d, &o, values(json!({ "note": note }))).await
}

/// Sends the lines not sent yet to the kitchen: one ticket for each station.
pub async fn send(d: &Desk<'_>, id: &str) -> ApiResult<Order> {
    let mut o = live(d, id).await?;
    if o.status() == "placed" {
        return Err(refuse("Accept the guest's order first."));
    }
    let fresh: Vec<usize> = (0..o.detail.lines.len())
        .filter(|&i| o.detail.lines[i].ticket.is_empty() && o.detail.lines[i].sale.is_empty())
        .collect();
    if fresh.is_empty() {
        return Err(refuse("Nothing new to send to the kitchen."));
    }
    let mut stations: Vec<String> = Vec::new();
    for &i in &fresh {
        let s = &o.detail.lines[i].station;
        if !stations.contains(s) {
            stations.push(s.clone());
        }
    }
    let mut made = false;
    for station in stations {
        let mine: Vec<usize> = fresh
            .iter()
            .copied()
            .filter(|&i| o.detail.lines[i].station == station)
            .collect();
        let ticket = if station.is_empty() {
            "-".to_owned()
        } else {
            made = true;
            let lines: Vec<&OrderLine> = mine.iter().map(|&i| &o.detail.lines[i]).collect();
            kitchen::make(d, &o.rec, &station, &lines).await?
        };
        for i in mine {
            o.detail.lines[i].ticket.clone_from(&ticket);
        }
    }
    let set = if made {
        values(json!({ "status": "preparing" }))
    } else {
        Values::new()
    };
    save(d, &o, set).await
}

/// Moves an order by hand: ready, served or cancelled. A cancelled order ends its tickets.
pub async fn set_status(d: &Desk<'_>, id: &str, to: &str) -> ApiResult<Order> {
    let o = live(d, id).await?;
    let mut set = values(json!({ "status": to }));
    match to {
        "ready" => drop(set.insert("readyAt".into(), json!(now_iso()))),
        "served" => {}
        "cancelled" => {
            if o.detail.lines.iter().any(|l| !l.sale.is_empty()) {
                return Err(refuse(
                    "Part of this order is billed; it cannot be cancelled.",
                ));
            }
            kitchen::end_of(d, &o.rec.id).await?;
            set.insert("closedAt".into(), json!(now_iso()));
        }
        _ => return Err(bad("status", "Choose ready, served or cancelled.")),
    }
    let done = save(d, &o, set).await?;
    if to == "cancelled" {
        service::left(d, &done.rec).await?;
    } else {
        notify::guest(d, &done.rec, to).await?;
    }
    Ok(done)
}

/// Says yes to a guest's order from the table QR: it opens and goes to the kitchen.
pub async fn accept(d: &Desk<'_>, id: &str) -> ApiResult<Order> {
    let o = live(d, id).await?;
    if o.status() != "placed" {
        return Err(refuse("This order was already answered."));
    }
    save(d, &o, values(json!({ "status": "open" }))).await?;
    let sent = send(d, id).await?;
    notify::guest(d, &sent.rec, "accepted").await?;
    Ok(sent)
}

/// Says no to a guest's order from the table QR.
pub async fn decline(d: &Desk<'_>, id: &str) -> ApiResult<Order> {
    let o = live(d, id).await?;
    if o.status() != "placed" {
        return Err(refuse("This order was already answered."));
    }
    let done = save(
        d,
        &o,
        values(json!({ "status": "cancelled", "closedAt": now_iso() })),
    )
    .await?;
    notify::guest(d, &done.rec, "declined").await?;
    service::left(d, &done.rec).await?;
    Ok(done)
}

/// Moves `parts` of the lines to a new order of the same table and guest, to be billed apart.
pub async fn split(d: &Desk<'_>, id: &str, parts: &[Part]) -> ApiResult<(Order, Order)> {
    let mut o = live(d, id).await?;
    if parts.is_empty() {
        return Err(bad("lines", "Choose what goes on the other bill."));
    }
    let mut moved = Vec::new();
    for p in parts {
        let Some(l) = o
            .detail
            .lines
            .iter_mut()
            .find(|l| l.id == p.line && l.sale.is_empty())
        else {
            return Err(bad(
                "lines",
                "Choose lines of this order that are not billed.",
            ));
        };
        if !(p.qty > 0.0 && p.qty <= l.qty) {
            return Err(bad(
                "lines",
                format!("Move from 1 to {} of {}.", l.qty, l.name),
            ));
        }
        let mut part = l.clone();
        part.id = line_id();
        part.qty = p.qty;
        l.qty -= p.qty;
        moved.push(part);
    }
    o.detail.lines.retain(|l| l.qty > 0.0);
    if o.unbilled().next().is_none() {
        return Err(bad("lines", "Leave something on this order."));
    }
    let v = &o.rec.values;
    let copy = values(json!({
        "number": d.number("ORDER").await?, "kind": text(v, "kind"), "table": text(v, "table"), "status": text(v, "status"),
        "origin": text(v, "origin"), "guestName": text(v, "guestName"), "guestPhone": text(v, "guestPhone"), "address": text(v, "address"),
        "note": text(v, "note"), "payment": "due", "session": text(v, "session"), "placedAt": text(v, "placedAt"),
    }));
    let rec = d.make(MODULE, &copy, None).await?;
    let other = save(
        d,
        &Order {
            rec,
            detail: Detail {
                lines: moved,
                pay: None,
            },
        },
        Values::new(),
    )
    .await?;
    let this = save(d, &o, Values::new()).await?;
    Ok((this, other))
}

/// Moves what is not billed of `from` onto this order; `from` is cancelled.
pub async fn merge(d: &Desk<'_>, id: &str, from: &str) -> ApiResult<Order> {
    if id == from {
        return Err(bad("from", "Choose another order."));
    }
    let mut o = live(d, id).await?;
    let other = live(d, from).await?;
    if other.detail.lines.iter().any(|l| !l.sale.is_empty()) {
        return Err(refuse(
            "Part of the other order is billed; bill the rest of it on its own.",
        ));
    }
    o.detail.lines.extend(other.detail.lines.iter().cloned());
    let emptied = Order {
        rec: other.rec,
        detail: Detail::default(),
    };
    let note = format!("Merged into {}", text(&o.rec.values, "number"));
    save(
        d,
        &emptied,
        values(json!({ "status": "cancelled", "note": note, "closedAt": now_iso() })),
    )
    .await?;
    save(d, &o, Values::new()).await
}

fn cart_of(o: &Order, b: &BillOrder) -> CartIn {
    let left: Vec<&OrderLine> = o.unbilled().collect();
    CartIn {
        discount: b.discount.clone(),
        coupon: b.coupon.clone(),
        ..as_cart(&left)
    }
}

/// What billing the rest of the order would cost.
pub async fn quote(d: &Desk<'_>, id: &str, b: &BillOrder) -> ApiResult<Value> {
    let o = load(d, id).await?;
    if o.unbilled().next().is_none() {
        return Err(refuse("Everything on this order is billed."));
    }
    crate::counter::quote(d, &cart_of(&o, b), &b.register, false).await
}

/// Bills what is left of the order as a bill of the counter. The order is billed; the table gets a task to clear it
/// when nothing else is open there.
pub async fn bill(d: &Desk<'_>, id: &str, b: &BillOrder) -> ApiResult<Value> {
    let o = live(d, id).await?;
    if o.status() == "placed" {
        return Err(refuse("Accept the guest's order first."));
    }
    if o.unbilled().next().is_none() {
        return Err(refuse("Everything on this order is billed."));
    }
    let v = &o.rec.values;
    let mut customer = b.customer.clone();
    if customer.name.trim().is_empty() && customer.phone.trim().is_empty() {
        customer.name = text(v, "guestName").to_owned();
        customer.phone = text(v, "guestPhone").to_owned();
    }
    let n = NewSale {
        cart: cart_of(&o, b),
        client_id: b.client_id.clone(),
        register: b.register.clone(),
        payments: b.payments.clone(),
        customer,
        approval: b.approval.clone(),
        ..NewSale::default()
    };
    let sale = sales::sell(d, &n).await?;
    let sale_id = sale["id"].as_str().unwrap_or_default().to_owned();
    let mut o = load(d, id).await?;
    for l in o.detail.lines.iter_mut().filter(|l| l.sale.is_empty()) {
        l.sale.clone_from(&sale_id);
    }
    let paid = if text(&o.rec.values, "payment") == "online" {
        "online"
    } else {
        "billed"
    };
    let done = save(
        d,
        &o,
        values(
            json!({ "status": "billed", "payment": paid, "sale": sale_id, "closedAt": now_iso() }),
        ),
    )
    .await?;
    service::billed(
        d,
        &done.rec,
        minor(num(
            &sale["values"].as_object().cloned().unwrap_or_default(),
            "total",
        )),
    )
    .await?;
    notify::guest(d, &done.rec, "billed").await?;
    Ok(json!({ "order": done.json(), "sale": sale }))
}

/// The guest's stars for an order they had: once, from 1 to 5.
pub async fn rate(d: &Desk<'_>, id: &str, stars: f64, note: &str) -> ApiResult<Order> {
    let o = load(d, id).await?;
    if !matches!(o.status(), "served" | "billed" | "ready") {
        return Err(refuse("Rate the order once it is served."));
    }
    if num(&o.rec.values, "rating") > 0.0 {
        return Err(refuse("This order was already rated. Thank you!"));
    }
    if !(1.0..=5.0).contains(&stars) || stars.fract() != 0.0 {
        return Err(bad("rating", "Give 1 to 5 stars."));
    }
    let note: String = note.trim().chars().take(500).collect();
    let rec = d
        .change(
            MODULE,
            &o.rec,
            values(json!({ "rating": stars, "ratingNote": note })),
        )
        .await?;
    Ok(Order {
        rec,
        detail: o.detail,
    })
}

/// The detail of an order, kept as it is.
pub async fn keep(d: &Desk<'_>, o: &Order) -> ApiResult<()> {
    let detail = bson::to_document(&o.detail).map_err(|e| ApiError::internal(&e))?;
    d.put_detail(MODULE, &o.rec.id, detail).await
}

/// Orders by status and kind since `from`, what the billed ones made, how long the kitchen took and the guests' stars.
pub async fn today(d: &Desk<'_>, from: &str) -> ApiResult<Value> {
    let all = d
        .find(MODULE, doc! { "values.placedAt": { "$gte": from } })
        .await?;
    let mut by_status = serde_json::Map::new();
    let mut by_kind = serde_json::Map::new();
    let (mut takings, mut minutes, mut timed, mut stars, mut rated) = (0, 0_i64, 0_i64, 0.0, 0_u32);
    for o in &all {
        let v = &o.values;
        for (map, key) in [(&mut by_status, "status"), (&mut by_kind, "kind")] {
            let n = map.get(text(v, key)).and_then(Value::as_i64).unwrap_or(0);
            map.insert(text(v, key).to_owned(), json!(n + 1));
        }
        if text(v, "status") == "billed" {
            takings += minor(num(v, "total"));
        }
        if num(v, "rating") > 0.0 {
            stars += num(v, "rating");
            rated += 1;
        }
        if let (Ok(at), Ok(ready)) = (
            bson::DateTime::parse_rfc3339_str(text(v, "placedAt")),
            bson::DateTime::parse_rfc3339_str(text(v, "readyAt")),
        ) {
            minutes += (ready.timestamp_millis() - at.timestamp_millis()) / 60_000;
            timed += 1;
        }
    }
    let open = all
        .iter()
        .filter(|o| LIVE.contains(&text(&o.values, "status")))
        .count();
    Ok(json!({
        "orders": all.len(), "open": open, "byStatus": by_status, "byKind": by_kind, "takings": major(takings),
        "kitchenMinutes": if timed > 0 { json!(minutes / timed) } else { Value::Null },
        "rating": if rated > 0 { json!((stars / f64::from(rated) * 10.0).round() / 10.0) } else { Value::Null }, "rated": rated,
    }))
}
