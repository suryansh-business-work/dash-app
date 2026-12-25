//! Food and service orders: a tab at a table, a takeaway or a delivery. Lines are added at the counter or by the guest
//! from the table QR, carry a size, extras and a note for the kitchen, and go to the kitchen as tickets by station. An
//! order is split by items between guests or merged with another, and billed (all of it, or what is left) as a bill of
//! the counter. Orders are written only here.

use crate::activity;
use crate::coupons;
use crate::desk::{Desk, Values, bad, major, minor, now_iso, num, refuse, text, values};
use crate::kitchen;
use crate::notify;
use crate::pricing::{CartIn, Catalogue, CouponRule, DiscountIn, LineIn, price};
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
    /// Taken off after it was sent; it stays on the order, and is not billed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voided: Option<Voided>,
}

/// Why a line that was sent is not billed, and who said yes to it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Voided {
    pub reason: String,
    pub note: String,
    pub by: String,
    pub approved_by: String,
    pub at: String,
}

impl OrderLine {
    /// Whether it still has to be billed.
    pub fn due(&self) -> bool {
        self.sale.is_empty() && self.voided.is_none()
    }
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
    /// The gateway's id of the payment, once it came, and how it was paid.
    pub payment: String,
    pub method: String,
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
    /// A coupon code that goes on the order.
    pub coupon: String,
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
        self.detail.lines.iter().filter(|l| l.due())
    }

    pub fn table(&self) -> &str {
        text(&self.rec.values, "table")
    }

    /// What the guest paid online, once the gateway said so.
    pub fn paid_online(&self) -> Option<&Online> {
        self.detail.pay.as_ref().filter(|p| p.status == "paid")
    }

    /// An order paid online keeps its lines until it is billed: what goes back then goes back from the bill.
    pub fn not_paid(&self, what: &str) -> ApiResult<()> {
        if self.paid_online().is_none() {
            return Ok(());
        }
        Err(refuse(format!(
            "This order is paid online, so it cannot be {what}. Bill it, then give the money back from the bill."
        )))
    }

    /// The order as pages and tools show it.
    pub fn json(&self) -> Value {
        json!({ "id": self.rec.id, "version": self.rec.version, "values": self.rec.values, "lines": self.detail.lines, "pay": self.detail.pay })
    }
}

pub fn line_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..10].to_owned()
}

pub async fn load(d: &Desk<'_>, id: &str) -> ApiResult<Order> {
    let rec = d.get(MODULE, id).await?;
    let detail = bson::from_document(d.detail(MODULE, id).await?).unwrap_or_default();
    Ok(Order { rec, detail })
}

/// An order that can still change.
pub async fn live(d: &Desk<'_>, id: &str) -> ApiResult<Order> {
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

/// Puts the coupon an order carries on its cart, while the cart is big enough for it.
async fn fitting(d: &Desk<'_>, cart: &mut CartIn, code: &str) -> ApiResult<Option<CouponRule>> {
    let Some(rule) = coupons::kept(d, code).await? else {
        return Ok(None);
    };
    let rules = Rules::load(d).await?;
    let bare = price(cart, &Catalogue::load(d).await?, &rules, None, false)?;
    if bare.subtotal < rule.min_bill {
        return Ok(None);
    }
    cart.coupon.clone_from(&rule.code);
    Ok(Some(rule))
}

/// Saves the lines and what is shown of them (the items and the total) with `set`.
pub async fn save(d: &Desk<'_>, o: &Order, mut set: Values) -> ApiResult<Order> {
    let all: Vec<&OrderLine> = o
        .detail
        .lines
        .iter()
        .filter(|l| l.voided.is_none())
        .collect();
    let shown: Vec<String> = all
        .iter()
        .map(|l| format!("{} × {}", l.qty, l.name))
        .collect();
    let total = if all.is_empty() {
        0
    } else {
        let code = set.get("coupon").and_then(Value::as_str);
        let code = code.unwrap_or(text(&o.rec.values, "coupon")).to_owned();
        let mut cart = as_cart(&all);
        let rule = fitting(d, &mut cart, &code).await?;
        let cat = Catalogue::load(d).await?;
        price(&cart, &cat, &Rules::load(d).await?, rule.as_ref(), false).map_or(0, |p| p.total)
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
        if crate::desk::flag(&item.values, "soldOut") {
            let name = text(&item.values, "name");
            return Err(bad("lines", format!("{name} is sold out.")));
        }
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

/// The coupon a new order carries: the one that was asked for, or for a guest's own order the best that applies by itself.
async fn coupon_for(
    d: &Desk<'_>,
    n: &NewOrder,
    table: Option<&RecordView>,
    lines: &[OrderLine],
    origin: &str,
) -> ApiResult<String> {
    let outlet = table.map(|t| text(&t.values, "outlet")).unwrap_or_default();
    let all: Vec<&OrderLine> = lines.iter().collect();
    let rule = coupons::rule(d, &n.coupon, outlet, Some(&n.guest_phone)).await?;
    if all.is_empty() || (rule.is_none() && origin != "qr") {
        return Ok(rule.map(|r| r.code).unwrap_or_default());
    }
    let (cat, rules) = (Catalogue::load(d).await?, Rules::load(d).await?);
    let priced = price(&as_cart(&all), &cat, &rules, rule.as_ref(), false)?;
    match rule {
        Some(r) => Ok(r.code),
        None => coupons::by_itself(d, outlet, &n.guest_phone, priced.subtotal).await,
    }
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
    let coupon = coupon_for(d, n, table.as_ref(), &lines, origin).await?;
    let session = match &table {
        Some(t) => service::seat(d, t, n.guests).await?,
        None => String::new(),
    };
    let v = values(json!({
        "number": d.number("ORDER").await?, "kind": kind, "table": table.as_ref().map(|t| t.id.clone()).unwrap_or_default(),
        "status": if origin == "qr" { "placed" } else { "open" }, "origin": origin, "guestName": n.guest_name.trim(),
        "guestPhone": n.guest_phone.trim(), "guests": n.guests.max(0.0), "address": n.address.trim(), "note": n.note.trim(),
        "payment": "due", "session": session, "placedAt": now_iso(), "coupon": coupon,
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
    if qty < o.detail.lines[at].qty {
        o.not_paid("made smaller")?;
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
            o.not_paid("cancelled")?;
            kitchen::end_of(d, &o.rec.id).await?;
            set.insert("closedAt".into(), json!(now_iso()));
        }
        _ => return Err(bad("status", "Choose ready, served or cancelled.")),
    }
    let done = save(d, &o, set).await?;
    if to == "cancelled" {
        let said = format!("Cancelled order {}", text(&done.rec.values, "number"));
        activity::note(d, "orders", &said, id).await;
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
    o.not_paid("split")?;
    if parts.is_empty() {
        return Err(bad("lines", "Choose what goes on the other bill."));
    }
    let mut moved = Vec::new();
    for p in parts {
        let Some(l) = o
            .detail
            .lines
            .iter_mut()
            .find(|l| l.id == p.line && l.due())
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
        "coupon": text(v, "coupon"),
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
    other.not_paid("merged")?;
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

/// The bill for what is left of an order, with the coupon it carries unless another one is typed.
async fn sale_of(d: &Desk<'_>, o: &Order, b: &BillOrder) -> ApiResult<NewSale> {
    let left: Vec<&OrderLine> = o.unbilled().collect();
    if left.is_empty() {
        return Err(refuse("Everything on this order is billed."));
    }
    let v = &o.rec.values;
    let mut cart = as_cart(&left);
    let kept_coupon = b.coupon.trim().is_empty();
    if kept_coupon {
        fitting(d, &mut cart, text(v, "coupon")).await?;
    } else {
        cart.coupon.clone_from(&b.coupon);
    }
    cart.discount.clone_from(&b.discount);
    let mut customer = b.customer.clone();
    if customer.name.trim().is_empty() && customer.phone.trim().is_empty() {
        customer.name = text(v, "guestName").to_owned();
        customer.phone = text(v, "guestPhone").to_owned();
    }
    Ok(NewSale {
        cart,
        client_id: b.client_id.clone(),
        register: b.register.clone(),
        payments: b.payments.clone(),
        customer,
        approval: b.approval.clone(),
        kept_coupon,
        online: o.paid_online().map(|p| sales::Online {
            payment: p.payment.clone(),
            cents: minor(p.amount),
            method: p.method.clone(),
        }),
        ..NewSale::default()
    })
}

/// What billing the rest of the order would cost, and what of it is still to pay.
pub async fn quote(d: &Desk<'_>, id: &str, b: &BillOrder) -> ApiResult<Value> {
    let o = load(d, id).await?;
    let n = sale_of(d, &o, b).await?;
    let mut v = if n.kept_coupon {
        let rule = coupons::kept(d, &n.cart.coupon).await?;
        let (cat, rules) = (Catalogue::load(d).await?, Rules::load(d).await?);
        let mut p = price(&n.cart, &cat, &rules, rule.as_ref(), false)?;
        p.over_limit = p.cashier_over(&rules);
        p.json()
    } else {
        crate::counter::quote(d, &n.cart, &b.register, false).await?
    };
    let paid = n.online.map_or(0, |p| p.cents);
    let total = minor(v["total"].as_f64().unwrap_or(0.0));
    v["paidOnline"] = json!(major(paid));
    v["due"] = json!(major((total - paid).max(0)));
    Ok(v)
}

/// An order that can be billed now.
async fn billable(d: &Desk<'_>, id: &str) -> ApiResult<Order> {
    let o = live(d, id).await?;
    if o.status() == "placed" {
        return Err(refuse("Accept the guest's order first."));
    }
    Ok(o)
}

/// A bill for the rest of the order that waits for its payment (`qr.rs`), with the lines it is for.
pub async fn to_pay(
    d: &Desk<'_>,
    id: &str,
    b: &BillOrder,
) -> ApiResult<(sales::Ready, Vec<String>)> {
    let o = billable(d, id).await?;
    if o.paid_online().is_some() {
        return Err(refuse("This order is paid."));
    }
    let ready = sales::ready(d, &sale_of(d, &o, b).await?).await?;
    Ok((ready, o.unbilled().map(|l| l.id.clone()).collect()))
}

/// Bills what is left of the order as a bill of the counter. The order is billed; the table gets a task to clear it
/// when nothing else is open there.
pub async fn bill(d: &Desk<'_>, id: &str, b: &BillOrder) -> ApiResult<Value> {
    let o = billable(d, id).await?;
    let sale = sales::sell(d, &sale_of(d, &o, b).await?).await?;
    let lines: Vec<String> = o.unbilled().map(|l| l.id.clone()).collect();
    let done = billed(d, id, &lines, &sale).await?;
    Ok(json!({ "order": done.json(), "sale": sale }))
}

/// Marks lines as billed on `sale`. The order is billed once nothing is left on it.
pub async fn billed(d: &Desk<'_>, id: &str, lines: &[String], sale: &Value) -> ApiResult<Order> {
    let sale_id = sale["id"].as_str().unwrap_or_default().to_owned();
    let mut o = load(d, id).await?;
    for l in &mut o.detail.lines {
        if l.due() && lines.contains(&l.id) {
            l.sale.clone_from(&sale_id);
        }
    }
    if o.unbilled().next().is_some() || !LIVE.contains(&o.status()) {
        return save(d, &o, Values::new()).await;
    }
    let paid = if text(&o.rec.values, "payment") == "online" {
        "online"
    } else {
        "billed"
    };
    let set =
        json!({ "status": "billed", "payment": paid, "sale": sale_id, "closedAt": now_iso() });
    let done = save(d, &o, values(set)).await?;
    let total = sale["values"]["total"].as_f64().unwrap_or(0.0);
    service::billed(d, &done.rec, minor(total)).await?;
    notify::guest(d, &done.rec, "billed").await?;
    Ok(done)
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
