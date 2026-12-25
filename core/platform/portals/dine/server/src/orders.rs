//! Orders at a table, to take away and to deliver. A guest's order waits for a yes unless the rules say otherwise; then
//! its dishes go to the kitchen as tickets. Money is counted here and nowhere else.

use crate::kit::{
    Get, Values, conflict, find, invalid, locked, must, next_in, now_ms, patch, rupees, stamp, vals,
};
use crate::menu::{self, Line, Menu, Pick};
use crate::settings::{self, Settings};
use crate::{floor, kitchen, market, notify};
use portal_engine::customer::Customer;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_email;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

/// The statuses of an order that is not over.
pub const LIVE: [&str; 6] = ["placed", "accepted", "preparing", "ready", "out", "served"];
pub const METHODS: [&str; 5] = ["cash", "upi", "card", "online", "other"];
const KINDS: [&str; 3] = ["dine-in", "takeaway", "delivery"];

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct NewOrder {
    /// Id of the restaurant (a table says it by itself).
    pub branch: String,
    /// dine-in, takeaway or delivery.
    pub kind: String,
    /// Id of the table of a dine-in order.
    pub table: String,
    pub guest_name: String,
    pub guest_phone: String,
    pub guest_email: String,
    /// Where a delivery goes.
    pub address: String,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    /// A note for the kitchen about the whole order.
    pub note: String,
    /// The guest pays the rider.
    pub cash_on_delivery: bool,
    pub lines: Vec<Pick>,
}

/// Where an order comes from.
pub enum From<'a> {
    Team,
    Qr,
    App(&'a Customer),
}

/// A number as a program sends it or as somebody typed it in an app ("1,250.50"); what is no number fits no rule.
pub fn typed(v: &Value) -> f64 {
    match v {
        Value::String(s) => s.trim().replace(',', "").parse().unwrap_or(f64::NAN),
        v => v.as_f64().unwrap_or(f64::NAN),
    }
}

pub fn number<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Value::deserialize(d).map(|v| typed(&v))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn stars<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    number(d).map(|n| if n.fract() == 0.0 { n as u8 } else { 0 })
}

/// What an order comes to.
struct Sums {
    subtotal: f64,
    tax: f64,
    total: f64,
}

fn sums(lines: &[(f64, f64)], discount: f64, fee: f64, tax_included: bool) -> Sums {
    let subtotal: f64 = lines.iter().map(|(total, _)| total).sum();
    let part = if subtotal > 0.0 {
        (1.0 - discount / subtotal).max(0.0)
    } else {
        0.0
    };
    let mut tax = 0.0;
    for (total, percent) in lines {
        let paid = total * part;
        tax += if tax_included {
            paid - paid / (1.0 + percent / 100.0)
        } else {
            paid * percent / 100.0
        };
    }
    let added = if tax_included { 0.0 } else { rupees(tax) };
    Sums {
        subtotal: rupees(subtotal),
        tax: rupees(tax),
        total: rupees(subtotal * part + added + fee),
    }
}

fn payment(total: f64, paid: f64, status: &str) -> &'static str {
    if status == "cancelled" {
        return if paid > 0.0 { "refund" } else { "due" };
    }
    if paid >= total {
        "paid"
    } else if paid > 0.0 {
        "partly"
    } else {
        "due"
    }
}

/// The restaurant, the prices and what else an order needs, checked.
struct Plan {
    branch: RecordView,
    lines: Vec<Line>,
    fee: f64,
    sums: Sums,
}

async fn plan(
    records: &Records,
    org: &str,
    n: &NewOrder,
    rules: &Settings,
    guest: bool,
) -> ApiResult<Plan> {
    if !KINDS.contains(&n.kind.as_str()) {
        return Err(invalid("kind", "Choose dine-in, takeaway or delivery."));
    }
    let branch = must(records, org, "branches", &n.branch).await?;
    let now = menu::now(records, org).await;
    if !menu::on(&branch, "active") || (guest && !menu::open_at(&branch, &now)) {
        return Err(conflict(format!("{} is closed now.", branch.s("name"))));
    }
    if !branch.list("takes").contains(&n.kind) {
        let kind = n.kind.replace('-', " ");
        let why = format!("{} takes no {kind} orders.", branch.s("name"));
        return Err(invalid("kind", why));
    }
    let menu = Menu::load(records, org).await?;
    let lines = menu.price(&branch, &n.kind, &now[11..16], &n.lines)?;
    let fee = match n.kind.as_str() {
        "dine-in" => 0.0,
        "delivery" => branch.f("packing") + branch.f("deliveryFee"),
        _ => branch.f("packing"),
    };
    let priced: Vec<(f64, f64)> = lines.iter().map(|l| (l.total(), l.tax_percent)).collect();
    let sums = sums(&priced, 0.0, fee, rules.tax_included);
    if guest && n.kind == "delivery" && sums.subtotal < branch.f("minOrder") {
        let why = format!("A delivery is for {} or more.", branch.f("minOrder"));
        return Err(invalid("lines", why));
    }
    Ok(Plan {
        branch,
        lines,
        fee,
        sums,
    })
}

/// What an order would come to, for a `guest` or as the team takes it.
pub async fn quote(records: &Records, org: &str, n: &NewOrder, guest: bool) -> ApiResult<Value> {
    let rules = settings::load(records, org).await?;
    let p = plan(records, org, n, &rules, guest).await?;
    let lines: Vec<Value> = p
        .lines
        .iter()
        .map(|l| json!({ "what": l.what, "options": l.options, "quantity": l.quantity, "price": l.price, "total": l.total() }))
        .collect();
    Ok(json!({
        "lines": lines, "subtotal": p.sums.subtotal, "tax": p.sums.tax, "taxIncluded": rules.tax_included, "fee": p.fee,
        "total": p.sums.total, "minutes": p.branch.f("minutes"), "payOnline": rules.pay_online, "cashOnDelivery": rules.cash_on_delivery,
    }))
}

fn listed(lines: &[RecordView]) -> String {
    let one = |l: &RecordView| {
        let options = match l.s("options") {
            "" => String::new(),
            o => format!(" ({o})"),
        };
        format!("{} × {}{options}", l.f("quantity"), l.s("what"))
    };
    lines.iter().map(one).collect::<Vec<_>>().join("\n")
}

/// A new order. The team's goes to the kitchen at once; a guest's when the team (or the rules) say yes.
pub async fn open(
    records: &Records,
    org: &str,
    n: &NewOrder,
    from: From<'_>,
    who: &Actor,
) -> ApiResult<RecordView> {
    let rules = settings::load(records, org).await?;
    let team = matches!(from, From::Team);
    let marketed = matches!(from, From::App(c) if c.app == market::APP);
    let mut n = n.clone();
    let table = if n.kind == "dine-in" {
        if n.table.is_empty() {
            return Err(invalid("table", "Choose the table."));
        }
        let t = must(records, org, "tables", &n.table).await?;
        if !menu::on(&t, "active") {
            return Err(invalid("table", "This table is not in use."));
        }
        t.s("branch").clone_into(&mut n.branch);
        Some(t)
    } else {
        None
    };
    let (origin, customer) = match from {
        From::Team => ("counter", ""),
        From::Qr => ("qr", ""),
        From::App(c) => {
            n.guest_phone.clone_from(&c.phone);
            if n.guest_name.trim().is_empty() {
                n.guest_name.clone_from(&c.name);
            }
            ("app", c.id.as_str())
        }
    };
    if n.kind == "delivery" && n.address.trim().is_empty() {
        return Err(invalid("address", "Write where it goes."));
    }
    if n.kind == "delivery" && n.guest_phone.trim().is_empty() {
        return Err(invalid("guestPhone", "The rider needs a phone number."));
    }
    if n.cash_on_delivery && (n.kind != "delivery" || !rules.cash_on_delivery) {
        return Err(invalid("cashOnDelivery", "Choose another way to pay."));
    }
    if !n.guest_email.is_empty() && !is_email(&n.guest_email) {
        return Err(invalid("guestEmail", "Enter an email address."));
    }
    for (field, text, most) in [
        ("guestName", &n.guest_name, 100),
        ("address", &n.address, 500),
        ("note", &n.note, 500),
    ] {
        if text.chars().count() > most {
            return Err(invalid(field, format!("Use up to {most} letters.")));
        }
    }
    let p = plan(records, org, &n, &rules, !team).await?;
    let number = format!("D{}", 1000 + next_in(records, org, "orders").await?);
    let mut v = vals(json!({
        "number": number, "kind": n.kind, "branch": p.branch.id, "table": table.as_ref().map(|t| t.id.clone()), "status": "placed",
        "origin": origin, "guestName": n.guest_name.trim(), "guestPhone": n.guest_phone.trim(), "guestEmail": n.guest_email.trim(),
        "customer": customer, "note": n.note.trim(), "subtotal": p.sums.subtotal, "discount": 0, "tax": p.sums.tax, "fee": p.fee,
        "total": p.sums.total, "paid": 0, "due": p.sums.total, "payment": "due", "cashOnDelivery": n.cash_on_delivery,
    }));
    if n.kind == "delivery" {
        v.extend(vals(
            json!({ "address": n.address.trim(), "lat": n.lat, "lng": n.lng }),
        ));
    }
    if marketed {
        v.extend(market::mark(records).await?);
    }
    let order = records.create(org, "orders", &v, None, who).await?;
    let made = write_lines(records, org, &order.id, &p.lines, who).await?;
    let items = vals(json!({ "items": listed(&made) }));
    let order = patch(records, org, "orders", &order.id, &items, who).await?;
    if let Some(t) = &table {
        let busy = vals(json!({ "status": "busy" }));
        patch(records, org, "tables", &t.id, &busy, who).await?;
    }
    if team || rules.auto_accept {
        return accept(records, org, &order.id, who).await;
    }
    Ok(order)
}

async fn write_lines(
    records: &Records,
    org: &str,
    order: &str,
    lines: &[Line],
    who: &Actor,
) -> ApiResult<Vec<RecordView>> {
    let day = records.today(org).await;
    let mut made = vec![];
    for l in lines {
        let v = vals(json!({
            "what": l.what, "order": order, "dish": l.dish, "options": l.options, "picked": l.picked, "quantity": l.quantity, "price": l.price,
            "total": l.total(), "taxPercent": l.tax_percent, "station": l.station, "note": l.note, "day": day,
        }));
        made.push(records.create(org, "lines", &v, None, who).await?);
    }
    Ok(made)
}

fn key(order: &str) -> String {
    format!("order:{order}")
}

pub async fn lines(records: &Records, org: &str, order: &str) -> ApiResult<Vec<RecordView>> {
    find(records, org, "lines", json!({ "order": order })).await
}

/// Counts an order again after `changes`, and closes it when it is served or delivered and paid.
async fn count(
    records: &Records,
    org: &str,
    order: &str,
    changes: Value,
    who: &Actor,
) -> ApiResult<RecordView> {
    let mut v = vals(changes);
    let o = must(records, org, "orders", order).await?;
    let read = |v: &Values, k: &str| {
        if v.contains_key(k) { v.f(k) } else { o.f(k) }
    };
    let rules = settings::load(records, org).await?;
    let mine = lines(records, org, order).await?;
    let priced: Vec<(f64, f64)> = mine
        .iter()
        .map(|l| (l.f("total"), l.f("taxPercent")))
        .collect();
    let subtotal: f64 = priced.iter().map(|l| l.0).sum();
    let discount = read(&v, "discount").min(subtotal);
    let s = sums(&priced, discount, o.f("fee"), rules.tax_included);
    let paid = rupees(read(&v, "paid"));
    let mut status = match v.s("status") {
        "" => o.s("status").to_owned(),
        s => s.to_owned(),
    };
    let due = if status == "cancelled" {
        0.0
    } else {
        rupees((s.total - paid).max(0.0))
    };
    if status == "served" && due == 0.0 {
        "completed".clone_into(&mut status);
    }
    let over = ["completed", "cancelled"].contains(&status.as_str());
    v.extend(vals(json!({
        "status": status, "items": listed(&mine), "subtotal": s.subtotal, "discount": discount, "tax": s.tax, "total": s.total, "paid": paid,
        "due": due, "payment": payment(s.total, paid, &status),
    })));
    let mut now = o.values.clone();
    now.extend(v.clone());
    if let Some(part) = market::commission(&now) {
        v.insert("commission".into(), json!(part));
    }
    if over && o.s("closedAt").is_empty() {
        v.insert("closedAt".into(), json!(stamp(now_ms())));
    }
    let after = patch(records, org, "orders", order, &v, who).await?;
    if over && !["completed", "cancelled"].contains(&o.s("status")) {
        if !o.s("table").is_empty() {
            floor::left(records, org, o.s("table"), status == "completed", who).await?;
        }
        if status == "completed" {
            notify::order(records, org, &after, "completed").await?;
        }
    }
    Ok(after)
}

/// Says yes to an order and sends it to the kitchen.
pub async fn accept(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let after = locked(records, org, &key(id), async {
        let o = must(records, org, "orders", id).await?;
        if o.s("status") != "placed" {
            return Err(conflict("This order was already answered."));
        }
        patch(
            records,
            org,
            "orders",
            id,
            &vals(json!({ "status": "accepted" })),
            who,
        )
        .await?;
        fire(records, org, id, who).await
    })
    .await?;
    if after.s("origin") != "counter" {
        notify::order(records, org, &after, "accepted").await?;
    }
    Ok(after)
}

/// Sends the lines that are new to the kitchen: a ticket for each station. What needs no cooking is ready at once.
async fn fire(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let order = must(records, org, "orders", id).await?;
    let mine = lines(records, org, id).await?;
    let new: Vec<&RecordView> = mine.iter().filter(|l| l.s("ticket").is_empty()).collect();
    let mut stations: Vec<&str> = new.iter().map(|l| l.s("station")).collect();
    stations.sort_unstable();
    stations.dedup();
    for station in stations {
        let these: Vec<&RecordView> = new
            .iter()
            .copied()
            .filter(|l| l.s("station") == station)
            .collect();
        let ticket = if station.is_empty() {
            "-".to_owned()
        } else {
            let t = kitchen::ticket(records, org, &order, station, &these, who).await?;
            t.id
        };
        for l in these {
            let v = vals(json!({ "ticket": ticket }));
            patch(records, org, "lines", &l.id, &v, who).await?;
        }
    }
    progress(records, org, id, who).await
}

/// An order is ready when the kitchen has nothing left to make for it.
async fn progress(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let order = must(records, org, "orders", id).await?;
    if !["accepted", "preparing", "ready", "served"].contains(&order.s("status")) {
        return Ok(order);
    }
    let making = json!({ "order": id, "status": { "$in": ["new", "preparing"] } });
    let left = !find(records, org, "tickets", making).await?.is_empty();
    let status = match (left, order.s("status")) {
        (true, _) => "preparing",
        (false, "served") => "served",
        (false, _) => "ready",
    };
    let mut change = json!({ "status": status });
    if status == "ready" && order.s("status") != "ready" {
        change["readyAt"] = json!(stamp(now_ms()));
    }
    let after = count(records, org, id, change, who).await?;
    if after.s("status") == "ready" && order.s("status") == "preparing" {
        notify::order(records, org, &after, "ready").await?;
    }
    Ok(after)
}

/// The same, for a caller that does not hold the order: the rider's news may come at the same moment.
pub async fn cooked(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    locked(records, org, &key(id), progress(records, org, id, who)).await
}

/// More dishes on an open order; they go to the kitchen at once.
pub async fn add(
    records: &Records,
    org: &str,
    id: &str,
    picks: &[Pick],
    who: &Actor,
) -> ApiResult<RecordView> {
    locked(records, org, &key(id), async {
        let o = must(records, org, "orders", id).await?;
        if !["accepted", "preparing", "ready", "served"].contains(&o.s("status")) {
            return Err(conflict("Nothing can be added to this order."));
        }
        let branch = must(records, org, "branches", o.s("branch")).await?;
        let now = menu::now(records, org).await;
        let menu = Menu::load(records, org).await?;
        let more = menu.price(&branch, o.s("kind"), &now[11..16], picks)?;
        write_lines(records, org, id, &more, who).await?;
        fire(records, org, id, who).await
    })
    .await
}

/// Takes a dish off an order. What the kitchen has begun only an owner or admin takes off.
pub async fn take_off(
    records: &Records,
    org: &str,
    id: &str,
    line: &str,
    boss: bool,
    who: &Actor,
) -> ApiResult<RecordView> {
    locked(records, org, &key(id), async {
        let o = must(records, org, "orders", id).await?;
        let l = must(records, org, "lines", line).await?;
        if l.s("order") != id || !LIVE.contains(&o.s("status")) {
            return Err(conflict("This order is over."));
        }
        if lines(records, org, id).await?.len() == 1 {
            return Err(conflict("This is the only dish. Cancel the order instead."));
        }
        if !["", "-"].contains(&l.s("ticket")) {
            kitchen::take_off(records, org, &l, boss, who).await?;
        }
        records
            .set_deleted(org, "lines", line, true, None, who)
            .await?;
        count(records, org, id, json!({}), who).await?;
        progress(records, org, id, who).await
    })
    .await
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Step {
    /// served, out (with a rider), completed or cancelled.
    pub status: String,
    /// Why it is cancelled.
    #[serde(default)]
    pub reason: String,
}

/// The team moves an order on.
pub async fn step(
    records: &Records,
    org: &str,
    id: &str,
    s: &Step,
    who: &Actor,
) -> ApiResult<RecordView> {
    let after = locked(records, org, &key(id), async {
        let o = must(records, org, "orders", id).await?;
        let (now, kind) = (o.s("status"), o.s("kind"));
        let fits = match s.status.as_str() {
            "served" => kind == "dine-in" && ["preparing", "ready"].contains(&now),
            "out" => kind == "delivery" && now == "ready",
            "completed" => ["ready", "out", "served"].contains(&now),
            "cancelled" => LIVE.contains(&now),
            _ => {
                return Err(invalid(
                    "status",
                    "Choose served, out, completed or cancelled.",
                ));
            }
        };
        if !fits {
            return Err(conflict(format!("This order is {now}.")));
        }
        if s.status == "completed" && o.f("due") > 0.0 {
            return Err(conflict(format!("{} is still to be paid.", o.f("due"))));
        }
        if s.status == "cancelled" {
            return cancel(records, org, &o, s.reason.trim(), who).await;
        }
        count(records, org, id, json!({ "status": s.status }), who).await
    })
    .await?;
    match s.status.as_str() {
        "out" => notify::order(records, org, &after, "out").await?,
        "cancelled" if after.s("origin") != "counter" => {
            notify::order(records, org, &after, "declined").await?;
        }
        _ => {}
    }
    Ok(after)
}

async fn cancel(
    records: &Records,
    org: &str,
    o: &RecordView,
    why: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    if why.is_empty() || why.chars().count() > 200 {
        return Err(invalid("reason", "Say why, in up to 200 letters."));
    }
    kitchen::call_off(records, org, &o.id, who).await?;
    let v = json!({ "status": "cancelled", "cancelReason": why });
    count(records, org, &o.id, v, who).await
}

/// The guest takes their order back, while nobody has said yes to it.
pub async fn take_back(
    records: &Records,
    org: &str,
    id: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    locked(records, org, &key(id), async {
        let o = must(records, org, "orders", id).await?;
        if o.s("status") != "placed" {
            return Err(conflict(
                "The restaurant is already making this order. Call them.",
            ));
        }
        cancel(records, org, &o, "The guest took it back", who).await
    })
    .await
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Money {
    #[serde(deserialize_with = "number")]
    #[schemars(with = "f64")]
    pub amount: f64,
    /// cash, upi, card, online or other.
    pub method: String,
}

fn right(m: &Money, most: f64) -> ApiResult<()> {
    if !METHODS.contains(&m.method.as_str()) {
        return Err(invalid("method", "Choose how it was paid."));
    }
    if !m.amount.is_finite() || m.amount < 0.01 || rupees(m.amount) > most {
        return Err(invalid("amount", format!("Use 0.01 to {most}.")));
    }
    Ok(())
}

/// Money received; several people may each pay a part.
pub async fn pay(
    records: &Records,
    org: &str,
    id: &str,
    m: &Money,
    who: &Actor,
) -> ApiResult<RecordView> {
    locked(records, org, &key(id), paid(records, org, id, m, who)).await
}

async fn paid(
    records: &Records,
    org: &str,
    id: &str,
    m: &Money,
    who: &Actor,
) -> ApiResult<RecordView> {
    let o = must(records, org, "orders", id).await?;
    right(m, o.f("due"))?;
    book(records, org, &o, m, "received", who).await?;
    let paid = o.f("paid") + rupees(m.amount);
    count(records, org, id, json!({ "paid": paid }), who).await
}

async fn book(
    records: &Records,
    org: &str,
    o: &RecordView,
    m: &Money,
    status: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    let v = vals(json!({
        "label": o.s("number"), "order": o.id, "amount": rupees(m.amount), "method": m.method, "status": status, "at": stamp(now_ms()),
    }));
    records.create(org, "payments", &v, None, who).await
}

/// Money from the gateway. It is written down whatever became of the order meanwhile.
pub async fn paid_online(
    records: &Records,
    org: &str,
    id: &str,
    amount: f64,
    payment: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    locked(records, org, &key(id), async {
        let o = must(records, org, "orders", id).await?;
        let mut v = vals(json!({
            "label": o.s("number"), "order": id, "amount": rupees(amount), "method": "online", "status": "received", "at": stamp(now_ms()),
        }));
        if !payment.is_empty() {
            v.insert("gatewayPayment".into(), json!(payment));
        }
        records.create(org, "payments", &v, None, who).await?;
        let paid = o.f("paid") + amount;
        count(records, org, id, json!({ "paid": paid }), who).await
    })
    .await
}

/// Money given back, of an order that was cancelled or changed.
pub async fn give_back(
    records: &Records,
    org: &str,
    id: &str,
    m: &Money,
    who: &Actor,
) -> ApiResult<RecordView> {
    locked(records, org, &key(id), async {
        let o = must(records, org, "orders", id).await?;
        right(m, o.f("paid"))?;
        book(records, org, &o, m, "returned", who).await?;
        let paid = o.f("paid") - rupees(m.amount);
        count(records, org, id, json!({ "paid": paid }), who).await
    })
    .await
}

pub async fn discount(
    records: &Records,
    org: &str,
    id: &str,
    amount: f64,
    who: &Actor,
) -> ApiResult<RecordView> {
    locked(records, org, &key(id), async {
        let o = must(records, org, "orders", id).await?;
        if !LIVE.contains(&o.s("status")) {
            return Err(conflict("This order is over."));
        }
        if !(0.0..=o.f("subtotal")).contains(&amount) {
            let why = format!("Use 0 to {}.", o.f("subtotal"));
            return Err(invalid("amount", why));
        }
        count(records, org, id, json!({ "discount": rupees(amount) }), who).await
    })
    .await
}

/// Guests move to another table with their order.
pub async fn move_to(
    records: &Records,
    org: &str,
    id: &str,
    table: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    locked(records, org, &key(id), async {
        let o = must(records, org, "orders", id).await?;
        let t = must(records, org, "tables", table).await?;
        if o.s("kind") != "dine-in" || !LIVE.contains(&o.s("status")) {
            return Err(conflict("This order is not at a table."));
        }
        if t.s("branch") != o.s("branch") || !menu::on(&t, "active") {
            return Err(invalid("table", "Choose a table of the same restaurant."));
        }
        let after = patch(
            records,
            org,
            "orders",
            id,
            &vals(json!({ "table": table })),
            who,
        )
        .await?;
        kitchen::moved(records, org, id, t.s("name"), who).await?;
        patch(
            records,
            org,
            "tables",
            table,
            &vals(json!({ "status": "busy" })),
            who,
        )
        .await?;
        if o.s("table") != table {
            floor::left(records, org, o.s("table"), true, who).await?;
        }
        Ok(after)
    })
    .await
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stars {
    /// 1 (bad) to 5 (very good).
    #[serde(deserialize_with = "stars")]
    #[schemars(with = "u8")]
    pub rating: u8,
    #[serde(default)]
    pub note: String,
}

/// The guest rates a finished order, once.
pub async fn rate(
    records: &Records,
    org: &str,
    id: &str,
    s: &Stars,
    who: &Actor,
) -> ApiResult<RecordView> {
    if !(1..=5).contains(&s.rating) {
        return Err(invalid("rating", "Choose 1 to 5."));
    }
    if s.note.chars().count() > 1000 {
        return Err(invalid("note", "Use up to 1000 letters."));
    }
    locked(records, org, &key(id), async {
        let o = must(records, org, "orders", id).await?;
        if o.s("status") != "completed" || o.f("rating") > 0.0 {
            return Err(conflict("This order cannot be rated."));
        }
        let v = vals(json!({ "rating": s.rating, "ratingNote": s.note.trim() }));
        patch(records, org, "orders", id, &v, who).await
    })
    .await
}

/// What Fleet says about the delivery of an order: who brings it, that it left, and that it arrived.
pub async fn delivery(
    records: &Records,
    org: &str,
    id: &str,
    job: &Values,
    who: &Actor,
) -> ApiResult<()> {
    let left = locked(records, org, &key(id), async {
        let Some(o) = records.get(org, "orders", id).await? else {
            return Ok(None);
        };
        if o.s("kind") != "delivery" || !LIVE.contains(&o.s("status")) {
            return Ok(None);
        }
        let mut v = json!({ "rider": job.s("riderName"), "riderPhone": job.s("riderPhone"), "trackUrl": job.s("trackUrl") });
        // Also when the kitchen forgot to say that it was ready.
        let left = job.s("status") == "picked-up" && o.s("status") != "out";
        if left {
            v["status"] = json!("out");
        }
        let mut after = count(records, org, id, v, who).await?;
        if job.s("status") == "delivered" {
            let cash = job.f("collected").min(after.f("due"));
            if cash > 0.0 {
                let m = Money { amount: cash, method: "cash".into() };
                after = paid(records, org, id, &m, who).await?;
            }
            // Something still to pay keeps it open for the team.
            let to = if after.f("due") > 0.0 { "out" } else { "completed" };
            after = count(records, org, id, json!({ "status": to }), who).await?;
        }
        Ok(left.then_some(after))
    })
    .await?;
    match left {
        Some(o) => notify::order(records, org, &o, "out").await,
        None => Ok(()),
    }
}

/// An order with its lines, tickets and payments.
pub async fn page(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let o = must(records, org, "orders", id).await?;
    let of = async |module: &str| -> ApiResult<Vec<Value>> {
        let rows = find(records, org, module, json!({ "order": id })).await?;
        Ok(rows.iter().map(RecordView::json).collect())
    };
    Ok(
        json!({ "order": o.json(), "lines": of("lines").await?, "tickets": of("tickets").await?, "payments": of("payments").await? }),
    )
}

/// Orders that are not over, the oldest first, and those closed today.
pub async fn board(records: &Records, org: &str, branch: &str) -> ApiResult<Value> {
    let with = |mut f: Value| {
        if !branch.is_empty() {
            f["branch"] = json!(branch);
        }
        f
    };
    let open = find(
        records,
        org,
        "orders",
        with(json!({ "status": { "$in": LIVE } })),
    )
    .await?;
    let since = stamp(now_ms() - 12 * 3_600_000);
    let done =
        json!({ "status": { "$in": ["completed", "cancelled"] }, "closedAt": { "$gte": since } });
    let mut done = find(records, org, "orders", with(done)).await?;
    done.reverse();
    let taken: f64 = done
        .iter()
        .filter(|o| o.s("status") == "completed")
        .map(|o| o.f("total"))
        .sum();
    let json = |all: &[RecordView]| all.iter().map(RecordView::json).collect::<Vec<_>>();
    Ok(json!({ "open": json(&open), "done": json(&done), "taken": rupees(taken) }))
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::{payment, sums};

    #[test]
    fn tax_is_on_top_or_inside() {
        let lines = [(200.0, 5.0), (100.0, 18.0)];
        let s = sums(&lines, 0.0, 30.0, false);
        assert_eq!((s.subtotal, s.tax, s.total), (300.0, 28.0, 358.0));
        let s = sums(&lines, 150.0, 0.0, false);
        assert_eq!((s.tax, s.total), (14.0, 164.0));
        let s = sums(&[(105.0, 5.0)], 0.0, 0.0, true);
        assert_eq!((s.tax, s.total), (5.0, 105.0));
        assert_eq!(sums(&[], 0.0, 0.0, false).total, 0.0);
    }

    #[test]
    fn a_payment_has_a_name() {
        assert_eq!(payment(100.0, 0.0, "placed"), "due");
        assert_eq!(payment(100.0, 40.0, "ready"), "partly");
        assert_eq!(payment(100.0, 100.0, "ready"), "paid");
        assert_eq!(payment(100.0, 40.0, "cancelled"), "refund");
    }
}
