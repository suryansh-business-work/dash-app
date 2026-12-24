//! Orders: placing and changing them. What an order costs, its stock and its points are worked out here, in one
//! transaction; `steps` takes it from payment to delivery.

mod shape;
pub mod steps;

use crate::coupons;
use crate::credit;
use crate::customers::{self, Who};
use crate::money::{self, MAX, Money};
use crate::notices;
use crate::own;
use crate::pricing::{self, Item, Terms};
use crate::products;
use crate::settings::Settings;
use crate::stock::{self, Change, Why};
use crate::subscriptions::{self, Cycle};
use crate::tx::{self, Save, Stored, Tx, checked, next_number, same_version};
use crate::util::{Values, bad_field, clean, conflict, int, now_iso, opt, s, yes};
use crate::{carts, in_tx, online, parcels, returns, vendors, warehouses};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use serde_json::{Map, Value, json};
use shape::put_figures;
pub use shape::{Address, Contact, Detail, DiscountKind, Event, Input, Line, LineInput};
use std::collections::HashMap;

pub const MODULE: &str = "orders";
pub const MISSING: &str = "No such order.";

/// An order worked out and not saved yet.
pub struct Draft {
    pub detail: Detail,
    /// What is left of every line's variant, and whether it can be sold beyond that.
    left: Vec<(i64, bool)>,
    /// The shipping rates that fit the order.
    rates: Vec<Rate>,
}

/// The line of one variant: as it is sold now, or as it was already ordered.
async fn line(
    tx: &mut Tx<'_>,
    i: usize,
    input: &LineInput,
    old: Option<&Detail>,
    settings: &Settings,
    main: &str,
) -> ApiResult<(Line, i64, bool)> {
    let problem = |m: String| bad_field(&format!("lines.{i}"), m);
    let ordered = old.and_then(|o| {
        o.lines
            .iter()
            .find(|l| l.variant == input.variant || l.sku == input.variant)
    });
    let found = products::by_variant(tx, &input.variant).await?;
    let (mut least, mut most) = (1, settings.max_per_line);
    let now = match found {
        Some((p, v)) => {
            let what = stock::called(p.values(), &v);
            if ordered.is_none() && (s(p.values(), "status") != "active" || !v.active) {
                return Err(problem(format!("{what} is not on sale.")));
            }
            if ordered.is_none() && v.expired() {
                return Err(problem(format!("{what} is past its date.")));
            }
            (least, most) = v.per_order(settings.max_per_line);
            let (tax_name, tax_rate) = products::tax_of(tx, p.values()).await?;
            let free = !yes(p.values(), "trackStock") || yes(p.values(), "allowBackorder");
            let line = Line {
                product: p.id().to_owned(),
                variant: v.id.clone(),
                name: s(p.values(), "name").to_owned(),
                options: v.label(),
                sku: v.sku.clone(),
                image: products::photo(p.values(), &v),
                price: v.price,
                cost: v.cost,
                weight: v.weight.unwrap_or(0),
                tax_name,
                tax_code: s(p.values(), "taxCode").to_owned(),
                tax_rate,
                returnable: yes(p.values(), "returnable"),
                warehouse: products::lies_in(&p, main)?,
                ..Line::default()
            };
            Some((line, v.stock, free))
        }
        None => None,
    };
    let (mut line, left, free) = match (ordered, now) {
        // What was ordered stays as it was ordered, also when the product changed since.
        (Some(o), Some((_, left, free))) => (o.clone(), left + o.quantity, free),
        (Some(o), None) => (o.clone(), o.quantity, false),
        (None, Some(now)) => now,
        (None, None) => {
            return Err(problem(format!(
                "There is no variant \"{}\".",
                input.variant
            )));
        }
    };
    if !(least..=most).contains(&input.quantity) {
        return Err(problem(format!("Order {least} to {most} of one variant.")));
    }
    line.quantity = input.quantity;
    if let Some(p) = input.price {
        line.price = p.0;
    }
    Ok((line, left, free))
}

/// Does a shipping rate reach this address and order?
fn rate_fits(rate: &Values, to: &Address, items: i64, weight: i64) -> bool {
    let list = |k: &str| -> Vec<String> {
        rate.get(k)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(|t| t.trim().to_lowercase())
                    .collect()
            })
            .unwrap_or_default()
    };
    let within = |k: &str, value: &str| {
        let list = list(k);
        list.is_empty() || list.contains(&value.trim().to_lowercase())
    };
    let squeezed = |t: &str| t.replace([' ', '-'], "").to_lowercase();
    let postal = squeezed(&to.postal_code);
    let prefixes = list("postalPrefixes");
    let from = money::of(rate.get("minSubtotal")).unwrap_or(0);
    let up_to = money::of(rate.get("maxSubtotal")).unwrap_or(i64::MAX);
    let most = int(rate, "maxWeight");
    within("countries", &to.country)
        && within("regions", &to.region)
        && (prefixes.is_empty() || prefixes.iter().any(|p| postal.starts_with(&squeezed(p))))
        && (from..=up_to).contains(&items)
        && (most == 0 || weight <= most)
}

fn rate_charge(rate: &Values, items: i64) -> i64 {
    match money::of(rate.get("freeAbove")) {
        Some(free) if items >= free => 0,
        _ => money::of(rate.get("amount")).unwrap_or(0),
    }
}

/// A shipping rate that fits: `(id, name, charge, delivery time)`.
pub type Rate = (String, String, i64, String);

/// From how much on delivery is free, by the smallest of the active rates that can be. True: wherever it goes; false:
/// only for some addresses, when `to` is not known yet.
pub async fn free_from(
    records: &Records,
    org: &str,
    to: &Address,
) -> ApiResult<Option<(i64, bool)>> {
    let mut on = Map::new();
    on.insert("active".into(), json!(true));
    let known = !to.country.trim().is_empty();
    let limits = ["countries", "regions", "postalPrefixes"];
    let mut found: Vec<(bool, i64)> = Vec::new();
    for r in records.all(org, "shipping-rates", &on).await? {
        let v = &r.values;
        let free = money::of(v.get("freeAbove")).unwrap_or(0);
        if free <= 0 || rate_charge(v, 0) == 0 {
            continue;
        }
        let anywhere = limits.iter().all(|k| {
            v.get(*k)
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty)
        });
        let within = money::of(v.get("maxSubtotal")).is_none_or(|most| free <= most);
        if within && (!known || rate_fits(v, to, free, 0)) {
            found.push((!(anywhere || known), free));
        }
    }
    Ok(found.into_iter().min().map(|(some, free)| (free, !some)))
}

/// The active shipping rates that fit, in the order of the list.
pub async fn rates_for(
    tx: &mut Tx<'_>,
    to: &Address,
    items: i64,
    weight: i64,
) -> ApiResult<Vec<Rate>> {
    let mut known = tx
        .all("shipping-rates", doc! { "values.active": true })
        .await?;
    known.sort_by_key(|r| (int(r.values(), "position"), r.view.created_at.clone()));
    let fits = known
        .iter()
        .filter(|r| rate_fits(r.values(), to, items, weight));
    Ok(fits
        .map(|r| {
            let v = r.values();
            (
                r.id().to_owned(),
                s(v, "name").to_owned(),
                rate_charge(v, items),
                s(v, "deliveryTime").to_owned(),
            )
        })
        .collect())
}

pub fn rates_json(rates: &[Rate]) -> Value {
    rates
        .iter()
        .map(|(id, name, charge, time)| {
            json!({ "id": id, "name": name, "amount": money::major(*charge), "deliveryTime": time })
        })
        .collect()
}

/// Works out an order; nothing is written. `old` is the order being changed.
async fn work_out(
    tx: &mut Tx<'_>,
    input: &Input,
    old: Option<&Detail>,
    settings: &Settings,
) -> ApiResult<Draft> {
    if input.lines.is_empty() || input.lines.len() > 100 {
        return Err(bad_field("lines", "Add 1 to 100 products to the order."));
    }
    let main = warehouses::main_id(tx.records, tx.org).await?;
    let main = main.unwrap_or_default();
    let mut lines: Vec<Line> = Vec::new();
    let mut left = Vec::new();
    for (i, l) in input.lines.iter().enumerate() {
        let (line, stock, free) = line(tx, i, l, old, settings, &main).await?;
        if lines.iter().any(|x| x.variant == line.variant) {
            return Err(bad_field(
                &format!("lines.{i}"),
                "This product is in the order twice.",
            ));
        }
        lines.push(line);
        left.push((stock, free));
    }
    let mut items: Vec<Item> = lines
        .iter()
        .map(|l| Item {
            quantity: l.quantity,
            price: l.price,
            tax_rate: l.tax_rate,
            full_price: false,
        })
        .collect();
    let subtotal = items
        .iter()
        .map(|i| i128::from(i.quantity) * i128::from(i.price))
        .sum::<i128>();
    let subtotal = i64::try_from(subtotal)
        .ok()
        .filter(|t| *t <= MAX)
        .ok_or_else(|| bad_field("lines", "This order is too large."))?;
    let code = input.coupon.trim().to_uppercase();
    let coupon = match old.filter(|o| o.coupon.is_some() && o.coupon_code == code) {
        _ if code.is_empty() => None,
        // A coupon that counted when the order was placed goes on counting.
        Some(o) => {
            let rules = o.coupon_rules.clone();
            let covered = rules.cover(tx.records, tx.org, &lines).await?;
            let found = coupons::Found {
                id: o.coupon.clone().unwrap_or_default(),
                code,
                percent: o.discount_value,
                rules,
            };
            Some((found, covered))
        }
        None => Some(coupons::find(tx, &code, &lines, &input.email, &input.phone).await?),
    };
    let coupon = coupon.map(|(c, covered)| {
        for (item, covered) in items.iter_mut().zip(&covered) {
            item.full_price = !covered;
        }
        let off = c.off(coupons::worth(&lines, &covered));
        (c, off)
    });
    let (discount_kind, discount_value) = match &coupon {
        Some((c, _)) => (DiscountKind::Percent, c.percent),
        None => (input.discount_kind, input.discount.0),
    };
    let discount = match discount_kind {
        _ if coupon.is_some() => coupon.as_ref().map_or(0, |(_, off)| *off),
        DiscountKind::Amount => discount_value,
        DiscountKind::Percent if discount_value <= 10_000 => {
            money::mul_div(subtotal, discount_value, 10_000)
        }
        DiscountKind::Percent => {
            return Err(bad_field("discount", "Enter a percentage from 0 to 100."));
        }
    };
    if discount > subtotal {
        return Err(bad_field(
            "discount",
            "The discount is more than the items cost.",
        ));
    }
    if subtotal < settings.min_order {
        let currency = tx.records.currency(tx.org);
        return Err(bad_field(
            "lines",
            format!(
                "Orders start at {}.",
                money::shown(settings.min_order, &currency)
            ),
        ));
    }
    let net = subtotal - discount;
    let points = match old {
        // The points of a placed order stay; only what they pay must still fit.
        Some(o) if o.points_worth > net => {
            return Err(bad_field(
                "lines",
                "The points used on this order are worth more than its items now.",
            ));
        }
        Some(o) => (o.points_used, o.points_worth),
        None if input.points == 0 => (0, 0),
        None => {
            let who = match input.customer.as_deref().filter(|c| !c.is_empty()) {
                Some(id) => tx.maybe(customers::MODULE, id).await?,
                None => None,
            };
            let balance = int(customers::needed(who.as_ref())?.values(), "points");
            (
                input.points,
                customers::worth(input.points, balance, net, settings)?,
            )
        }
    };
    let online_percent = match old {
        Some(o) => o.online_percent,
        None if input.pay_online => settings.online.percent,
        None => 0,
    };
    let online_off = money::mul_div(net - points.1, online_percent, 100);
    let weight: i64 = lines.iter().map(|l| l.weight * l.quantity).sum();
    let delivery = input.delivery.cleaned("delivery")?;
    let rates = rates_for(tx, &delivery, net, weight).await?;
    let picked = input.shipping_rate.as_deref().filter(|r| !r.is_empty());
    let (shipping_name, shipping) = match (picked, input.shipping) {
        (Some(id), None) => match (rates.iter().find(|r| r.0 == id), old) {
            (Some(r), _) => (r.1.clone(), r.2),
            (None, Some(o)) if o.shipping_rate.as_deref() == Some(id) => {
                (o.shipping_name.clone(), o.shipping)
            }
            _ => {
                return Err(bad_field(
                    "shippingRate",
                    "This shipping rate does not fit the order.",
                ));
            }
        },
        (_, Some(own)) => ("Shipping".into(), own.0),
        (None, None) => (String::new(), 0),
    };
    let fee = match (input.pay_on_delivery, input.fee) {
        (false, _) => 0,
        (true, Some(own)) => own.0,
        (true, None) => old
            .filter(|o| o.cod)
            .map_or(settings.page.cod_fee, |o| o.fee),
    };
    let terms = Terms {
        discount,
        points: points.1 + online_off,
        shipping: shipping + fee,
        shipping_tax_rate: settings.shipping_tax,
        inclusive: old.map_or(settings.prices_include_tax, |o| o.inclusive),
        round: settings.round_total,
    };
    let priced = pricing::price(&items, &terms);
    if priced.total > MAX {
        return Err(bad_field("lines", "This order is too large."));
    }
    for (l, p) in lines.iter_mut().zip(&priced.lines) {
        (l.gross, l.off, l.tax, l.total) = (p.gross, p.off, p.tax, p.total);
    }
    // What a placed order took stays with it; a new one takes it when it is saved.
    let credit = match old {
        Some(o) => (o.credit_used, o.credit_back),
        None => (input.credit.0, 0),
    };
    if old.is_none() && credit.0 > 0 {
        if credit.0 > priced.total {
            return Err(bad_field("credit", "This is more than the order costs."));
        }
        let Some(id) = input.customer.as_deref().filter(|c| !c.is_empty()) else {
            let why = "Choose the customer whose store credit is used.";
            return Err(bad_field("credit", why));
        };
        let who = tx.live(customers::MODULE, id, customers::MISSING).await?;
        if credit::of(&who)? < credit.0 {
            return Err(credit::too_much(&who, tx));
        }
    }
    let detail = Detail {
        credit_used: credit.0,
        credit_back: credit.1,
        lines,
        delivery,
        billing: input
            .billing
            .as_ref()
            .map(|b| b.cleaned("billing"))
            .transpose()?,
        discount_kind,
        discount_value,
        coupon_code: coupon
            .as_ref()
            .map(|(c, _)| c.code.clone())
            .unwrap_or_default(),
        coupon_rules: coupon
            .as_ref()
            .map(|(c, _)| c.rules.clone())
            .unwrap_or_default(),
        coupon: coupon.map(|(c, _)| c.id),
        fee,
        cod: input.pay_on_delivery,
        shipping_rate: picked
            .filter(|_| input.shipping.is_none())
            .map(str::to_owned),
        shipping_name,
        shipping,
        shipping_tax: priced.shipping_tax,
        shipping_tax_rate: settings.shipping_tax,
        inclusive: terms.inclusive,
        points_used: points.0,
        points_worth: points.1,
        online_percent,
        online_off,
        subtotal: priced.subtotal,
        discount: priced.discount,
        tax: priced.tax,
        round_off: priced.round_off,
        total: priced.total,
        ..Detail::default()
    };
    Ok(Draft {
        detail,
        left,
        rates,
    })
}

/// What an order would cost, with the shipping rates that fit it and what is left of every line. Nothing is saved.
pub async fn quote(
    records: &Records,
    org: &str,
    input: &Input,
    change: Option<&str>,
) -> ApiResult<Value> {
    let settings = Settings::of(records, org).await?;
    let nobody = Actor::person("");
    let old: Option<Detail> = match change {
        Some(id) => Some(
            tx::read(records, org, MODULE, id, MISSING)
                .await?
                .detail()?,
        ),
        None => None,
    };
    // Read in one transaction that is never committed.
    let mut tx = Tx::begin(records, org, &nobody).await?;
    let d = work_out(&mut tx, input, old.as_ref(), &settings).await?;
    let postal = input.delivery.postal_code.trim();
    if old.is_none() && !postal.is_empty() {
        let products: Vec<String> = d.detail.lines.iter().map(|l| l.product.clone()).collect();
        if let Some(seller) = vendors::places::out_of_reach(records, org, &products, postal).await?
        {
            let why = format!("{seller} does not deliver to this address.");
            return Err(bad_field("delivery.postalCode", why));
        }
    }
    let mut out = d.detail.json();
    for (l, (left, free)) in out["lines"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .zip(d.left)
    {
        l["left"] = json!(left);
        l["short"] = json!(!free && l["quantity"].as_i64().unwrap_or(0) > left);
    }
    out["shippingRates"] = rates_json(&d.rates);
    if old.is_none() {
        out["due"] = money::major(d.detail.total - d.detail.credit_used);
    }
    out["pointsEarned"] = json!(customers::earned_for(
        d.detail.total - d.detail.shipping - d.detail.fee,
        &settings
    ));
    Ok(out)
}

/// The plain fields of the order's record that come from the caller, checked.
fn header(
    records: &Records,
    org: &str,
    input: &Input,
    status: &str,
    number: &str,
) -> ApiResult<Values> {
    let mut v = Map::new();
    let email = input.email.trim().to_lowercase();
    for (k, t) in [
        ("number", number),
        ("status", status),
        ("customerName", input.name.trim()),
        ("email", &email),
        ("phone", input.phone.trim()),
        ("channel", input.channel.as_deref().unwrap_or_default()),
        ("discountCode", input.discount_code.trim()),
        ("reference", input.reference.trim()),
        ("note", input.note.trim()),
        ("city", input.delivery.city.trim()),
    ] {
        v.insert(k.into(), json!(t));
    }
    v.insert("payOnDelivery".into(), json!(input.pay_on_delivery));
    checked(records, org, MODULE, &v)
}

/// Fills in the name and contact of a known customer where the caller left them out.
async fn with_customer(records: &Records, org: &str, input: &Input) -> ApiResult<Input> {
    let mut input = input.clone();
    if let Some(id) = input.customer.as_deref().filter(|c| !c.is_empty()) {
        let c = records
            .coll(customers::MODULE)
            .find_one(doc! { "_id": id, "orgId": org, "deletedAt": Bson::Null })
            .await?
            .map(Stored::new)
            .ok_or_else(|| bad_field("customer", "Choose an existing customer."))?;
        for (to, k) in [
            (&mut input.name, "name"),
            (&mut input.email, "email"),
            (&mut input.phone, "phone"),
        ] {
            if to.trim().is_empty() {
                s(c.values(), k).clone_into(to);
            }
        }
    } else {
        input.customer = None;
    }
    if input.name.trim().is_empty() {
        if !input.email.trim().is_empty() || !input.phone.trim().is_empty() {
            return Err(bad_field("name", "Enter the customer's name."));
        }
        input.name = "Walk-in customer".into();
    }
    Ok(input)
}

fn leaving(lines: &[Line]) -> Vec<Change> {
    lines.iter().map(|l| l.change(-l.quantity)).collect()
}

/// Takes a new order: counts its money, takes its stock and points, and records a payment when it came with one.
pub async fn place(
    records: &Records,
    org: &str,
    input: &Input,
    actor: &Actor,
) -> ApiResult<Stored> {
    place_from(records, org, input, None, None, actor).await
}

/// [`place`]; an order of the shop page brings the hash of its `key`, one of a subscription its `cycle`.
pub async fn place_from(
    records: &Records,
    org: &str,
    input: &Input,
    key: Option<String>,
    cycle: Option<&Cycle>,
    actor: &Actor,
) -> ApiResult<Stored> {
    let settings = Settings::of(records, org).await?;
    if !settings.open {
        return Err(conflict("The shop is closed: new orders are not taken."));
    }
    let mut input = with_customer(records, org, input).await?;
    let test = key.is_some() && settings.page.test;
    if test {
        // Nobody's points or credit, and no customer who seems to have bought something.
        (input.customer, input.points, input.credit) = (None, 0, Money(0));
    }
    let input = input;
    header(records, org, &input, "pending", "-")?;
    if let Some(p) = &input.payment {
        steps::method(records, org, &p.method)?;
        if p.method == credit::METHOD {
            let why = "Enter the store credit to use as `credit`, not as a payment.";
            return Err(bad_field("method", why));
        }
    }
    // Once before a number is taken, so that an order that cannot be placed does not use one up.
    quote(records, org, &input, None).await?;
    let number = if test {
        format!("TEST-{}", next_number(records, org, "test-orders").await?)
    } else {
        let n = next_number(records, org, MODULE).await?;
        format!("{}{n}", settings.order_prefix)
    };
    in_tx!(records, org, actor, |tx| {
        place_in(tx, &input, &settings, &number, key.clone(), cycle).await
    })
}

async fn place_in(
    tx: &mut Tx<'_>,
    input: &Input,
    settings: &Settings,
    number: &str,
    key: Option<String>,
    cycle: Option<&Cycle>,
) -> ApiResult<Stored> {
    if let Some(k) = &key {
        // The same click twice: one order.
        let filter = doc! { "orgId": tx.org, "deletedAt": Bson::Null, "detail.key": k };
        if let Some(o) = tx.find_one(MODULE, filter).await? {
            return Ok(Stored::new(o));
        }
    }
    let reference = input.reference.trim();
    if !reference.is_empty() {
        let filter =
            doc! { "orgId": tx.org, "deletedAt": Bson::Null, "values.reference": reference };
        if let Some(o) = tx.find_one(MODULE, filter).await?.map(Stored::new) {
            return Err(conflict(format!(
                "Order {} already has the reference {reference}.",
                s(o.values(), "number")
            )));
        }
    }
    let mut d = work_out(tx, input, None, settings).await?.detail;
    let mut values = header(tx.records, tx.org, input, "pending", number)?;
    (d.web, d.key) = (key.is_some(), key);
    d.test = d.web && settings.page.test;
    if let Some(c) = &d.coupon {
        values.insert("discountCode".into(), json!(d.coupon_code));
        if !d.test {
            coupons::count(tx, c, 1).await?;
        }
    }
    let who = Who {
        id: input.customer.as_deref(),
        name: input.name.trim(),
        email: s(&values, "email"),
        phone: s(&values, "phone"),
        address: d.delivery.values(),
    };
    let customer = if d.test {
        None
    } else {
        customers::for_order(tx, &who).await?
    };
    let customer = customer.as_ref().map(|c| c.id().to_owned());
    values.insert("customer".into(), json!(customer));
    let sold = Why {
        kind: "sold",
        order: Some(number),
        ..Why::default()
    };
    if !d.test {
        stock::shift(tx, &leaving(&d.lines), &sold, settings).await?;
    }
    if let (Some(c), true) = (&customer, d.points_used > 0) {
        let note = "Used on an order";
        customers::points(tx, c, "used", -d.points_used, Some(number), note).await?;
    }
    let cycle = cycle.filter(|_| !d.test);
    if let Some(c) = cycle {
        subscriptions::ordered(tx, c, number).await?;
        d.subscription = Some(c.id.clone());
    }
    let from = cycle.map_or("", |_| "From a subscription");
    d.event(tx, "placed", "Order placed", from);
    d.pay_until = input.pay_until;
    d.renewal = cycle.is_some_and(|c| c.due.is_some());
    if let (Some(c), true) = (&customer, d.credit_used > 0) {
        let why = credit::Why {
            kind: "used",
            order: Some(number),
            note: "Used on an order",
        };
        credit::take(tx, c, d.credit_used, &why).await?;
        d.paid = d.credit_used;
        let text = steps::money_text(tx, "Paid", d.credit_used, credit::METHOD);
        d.event(tx, "payment", &text, "");
    }
    if d.test && !input.pay_on_delivery {
        d.paid = d.total;
        d.event(tx, "payment", "Paid for the test", "");
    }
    let paid = input.payment.as_ref().map(|p| (p, d.total - d.paid));
    if let Some((p, amount)) = paid.filter(|(_, left)| *left > 0) {
        d.paid += amount;
        let text = steps::money_text(tx, "Paid", amount, &p.method);
        d.event(tx, "payment", &text, &p.reference);
    }
    if d.due(false) == 0 {
        values.insert("status".into(), json!("paid"));
    }
    put_figures(&mut values, &d);
    d.quiet = d.pay_until.is_some() && !d.test && d.due(false) > 0;
    let order = tx.create(MODULE, &values, Some(&d), !d.quiet).await?;
    if d.credit_used > 0 {
        let (used, way) = (d.credit_used, credit::METHOD);
        steps::record(tx, &order, "payment", used, way, "", "").await?;
    }
    if let Some((p, amount)) = paid.filter(|(_, left)| *left > 0) {
        steps::record(tx, &order, "payment", amount, &p.method, &p.reference, "").await?;
    }
    if let Some(c) = &customer {
        customers::recount(tx, c).await?;
    }
    if !d.quiet {
        // What the shop orders by itself is not the cart the shopper is filling.
        welcome(tx, settings, &order, &d, !d.renewal).await?;
    } else if !d.renewal {
        online::start(tx, &order, &d, settings).await?;
    } else {
        notices::to_pay(tx, settings, &order, &d).await?;
    }
    Ok(order)
}

/// Tells the customer and the shop about a new order. One that is paid online is new when it is paid.
pub async fn welcome(
    tx: &mut Tx<'_>,
    settings: &Settings,
    order: &Stored,
    d: &Detail,
    by_hand: bool,
) -> ApiResult<()> {
    notices::order(tx, settings, order, d, &d.events).await?;
    if d.web && !d.test && by_hand {
        carts::ordered(tx, s(order.values(), "email"), order).await?;
    }
    if vendors::news::to_send(order) {
        vendors::news::ordered(tx, settings, order, d).await?;
    }
    if d.web {
        let total = money::shown(d.total, &tx.records.currency(tx.org));
        let subject = format!("New order {} for {total}", s(order.values(), "number"));
        let lines = vec![
            format!(
                "{} ordered on the shop page.",
                s(order.values(), "customerName")
            ),
            s(order.values(), "items").to_owned(),
        ];
        notices::team(tx, settings, subject, lines, order).await?;
    }
    Ok(())
}

/// Changes what was ordered, for an order that waits for its payment.
pub async fn change(
    records: &Records,
    org: &str,
    id: &str,
    input: &Input,
    actor: &Actor,
) -> ApiResult<Stored> {
    let settings = Settings::of(records, org).await?;
    let mut input = with_customer(records, org, input).await?;
    input.payment = None;
    in_tx!(records, org, actor, |tx| {
        let before = tx.live(MODULE, id, MISSING).await?;
        same_version(&before, input.version)?;
        if s(before.values(), "status") != "pending" {
            return Err(conflict(
                "Only an order that waits for its payment can be changed. Cancel it or make a return instead.",
            ));
        }
        parcels::none_on_its_way(tx, id).await?;
        let old: Detail = before.detail()?;
        if old.quiet {
            let why = "The customer is paying this order at the moment. Wait, or cancel it.";
            return Err(conflict(why));
        }
        let mut d = work_out(tx, &input, Some(&old), &settings).await?.detail;
        (d.paid, d.refunded) = (old.paid, old.refunded);
        d.events.clone_from(&old.events);
        (d.web, d.key, d.test) = (old.web, old.key.clone(), old.test);
        d.refunding = old.refunding;
        // It costs something else now: a page that asks for the old amount is closed.
        online::close(tx, id).await?;
        if d.coupon != old.coupon && !d.test {
            for (c, by) in [(&old.coupon, -1), (&d.coupon, 1)] {
                if let Some(c) = c {
                    coupons::count(tx, c, by).await?;
                }
            }
        }
        if d.total < d.paid - d.refunded {
            return Err(conflict(
                "The order would cost less than what is already paid. Give money back first.",
            ));
        }
        let number = s(before.values(), "number").to_owned();
        let mut pieces: HashMap<&str, (i64, &Line)> = HashMap::new();
        for l in &old.lines {
            pieces.insert(&l.variant, (l.quantity, l));
        }
        for l in &d.lines {
            pieces.entry(&l.variant).or_insert((0, l)).0 -= l.quantity;
        }
        let moved: Vec<Change> = pieces.values().map(|(n, l)| l.change(*n)).collect();
        let why = Why {
            kind: "order-changed",
            order: Some(&number),
            ..Why::default()
        };
        if !d.test {
            stock::shift(tx, &moved, &why, &settings).await?;
        }
        parcels::forget_prices(tx, id).await?;
        d.event(tx, "changed", "Order changed", "");
        let mut values = header(tx.records, tx.org, &input, "pending", &number)?;
        if d.coupon.is_some() {
            values.insert("discountCode".into(), json!(d.coupon_code));
        }
        // The customer of an order stays; contact details may differ.
        values.insert("customer".into(), before.values()["customer"].clone());
        if d.due(false) == 0 {
            values.insert("status".into(), json!("paid"));
        }
        put_figures(&mut values, &d);
        let saved = tx
            .save(MODULE, &before, &values, Some(&d), Save::Change)
            .await?;
        if let Some(c) = opt(&values, "customer") {
            customers::recount(tx, c).await?;
        }
        Ok(saved)
    })
}

/// Changes where an order goes and whom to ask, until it is sent.
pub async fn contact(
    records: &Records,
    org: &str,
    id: &str,
    input: &Contact,
    actor: &Actor,
) -> ApiResult<Stored> {
    in_tx!(records, org, actor, |tx| {
        let before = tx.live(MODULE, id, MISSING).await?;
        same_version(&before, input.version)?;
        if !["pending", "paid", "packed"].contains(&s(before.values(), "status")) {
            return Err(conflict("The order has already been sent or cancelled."));
        }
        let mut d: Detail = before.detail()?;
        let mut values = before.values().clone();
        for (k, t) in [
            ("customerName", &input.name),
            ("email", &input.email),
            ("phone", &input.phone),
            ("note", &input.note),
        ] {
            if let Some(t) = t {
                values.insert(k.into(), json!(t));
            }
        }
        if let Some(a) = &input.delivery {
            let to = a.cleaned("delivery")?;
            if to != d.delivery {
                // The courier has the address that was there before.
                parcels::none_on_its_way(tx, id).await?;
            }
            d.delivery = to;
            values.insert("city".into(), json!(d.delivery.city));
        }
        if let Some(a) = &input.billing {
            d.billing = Some(a.cleaned("billing")?).filter(|a| *a != Address::default());
        }
        d.event(tx, "changed", "Delivery details changed", "");
        let how = if d.quiet { Save::Quiet } else { Save::Change };
        tx.save(MODULE, &before, &values, Some(&d), how).await
    })
}

/// Keeps a note on the order's timeline.
pub async fn note(
    records: &Records,
    org: &str,
    id: &str,
    text: &str,
    actor: &Actor,
) -> ApiResult<Stored> {
    let text = clean(text, 1000, "note")?;
    if text.is_empty() {
        return Err(bad_field("note", "Write the note first."));
    }
    in_tx!(records, org, actor, |tx| {
        let before = tx.live(MODULE, id, MISSING).await?;
        let mut d: Detail = before.detail()?;
        d.event(tx, "note", "Note", &text);
        tx.save(MODULE, &before, before.values(), Some(&d), Save::Figure)
            .await
    })
}

/// What can be done with an order now.
fn actions(values: &Values, d: &Detail, settings: &Settings) -> Value {
    let status = s(values, "status");
    let open = ["pending", "paid", "packed"].contains(&status);
    let cancelled = status == "cancelled";
    let due = d.due(cancelled);
    let may_go = due == 0 || yes(values, "payOnDelivery");
    let late = returns::too_late(values, settings);
    json!({
        "change": status == "pending" && !d.quiet,
        "contact": open,
        "pack": matches!(status, "pending" | "paid") && may_go,
        "ship": open && may_go,
        "deliver": status == "shipped",
        "track": status == "shipped",
        "cancel": open,
        "pay": due > 0,
        "refund": d.paid > d.refunded,
        "return": settings.returns_on && status == "delivered" && !late,
        "lateReturn": settings.returns_on && status == "delivered" && late,
    })
}

/// An order as its page, the invoice and the tools show it.
pub async fn view(records: &Records, org: &str, o: &Stored) -> ApiResult<Value> {
    let settings = Settings::of(records, org).await?;
    let d: Detail = o.detail()?;
    let mut record = [o.view.clone()];
    records
        .with_refs(org, records.module(MODULE)?, &mut record)
        .await?;
    let mut out = d.json();
    out["record"] = record[0].json();
    out["actions"] = actions(o.values(), &d, &settings);
    out["refundable"] = money::major(d.paid - d.refunded);
    out["creditOn"] = json!(opt(o.values(), "customer").is_some());
    out["credit"] = match opt(o.values(), "customer") {
        Some(id) => tx::read(records, org, customers::MODULE, id, customers::MISSING)
            .await
            .map_or(json!(0), |c| money::major(credit::of(&c).unwrap_or(0))),
        None => json!(0),
    };
    for module in ["payments", "returns"] {
        let filter = doc! { "orgId": org, "deletedAt": Bson::Null, "values.order": o.id() };
        let docs: Vec<Document> = records
            .coll(module)
            .find(filter)
            .sort(doc! { "createdAt": 1 })
            .await?
            .try_collect()
            .await?;
        out[module] = docs
            .into_iter()
            .map(|d| Stored::new(d).view.json())
            .collect();
    }
    let mut all = parcels::view(records, org, o, &d, &settings).await?;
    out["parcel"] = all.remove(0);
    out["otherParcels"] = json!(all);
    out["shop"] = letterhead(&settings);
    let (tries, most) = online::of_order(records, org, o.id(), &d, &settings).await?;
    out["online"] = tries;
    out["toOriginal"] = money::major(most);
    Ok(out)
}

/// The parts of `of` with these names.
fn picked(of: &Value, keys: &[&str]) -> Value {
    keys.iter()
        .map(|k| ((*k).to_owned(), of[*k].clone()))
        .collect::<Map<_, _>>()
        .into()
}

/// What the shop writes over its invoices.
fn letterhead(settings: &Settings) -> Value {
    let keys = [
        "shopName",
        "legalName",
        "taxNumber",
        "address",
        "email",
        "phone",
        "website",
        "invoiceNote",
    ];
    picked(&settings.json(), &keys)
}

/// The invoice as the customer gets it: what is printed on it and nothing else of the order.
pub fn invoice(o: &Stored, settings: &Settings) -> ApiResult<Value> {
    let keys = [
        "lines",
        "delivery",
        "billing",
        "pricesIncludeTax",
        "taxes",
        "pointsUsed",
        "pointsWorth",
        "onlineOff",
        "subtotal",
        "discount",
        "shipping",
        "shippingName",
        "fee",
        "roundOff",
        "total",
        "creditUsed",
    ];
    let mut out = picked(&o.detail::<Detail>()?.json(), &keys);
    let named = ["number", "customerName", "note", "paid", "refunded", "due"];
    let values = picked(&json!(o.values()), &named);
    out["record"] = json!({ "createdAt": o.view.created_at, "values": values });
    out["shop"] = letterhead(settings);
    Ok(out)
}

/// The order with this record id or number.
pub async fn find(records: &Records, org: &str, key: &str) -> ApiResult<Stored> {
    records
        .coll(MODULE)
        .find_one(doc! { "orgId": org, "deletedAt": Bson::Null, "$or": [{ "_id": key }, { "values.number": key.trim().to_uppercase() }] })
        .await?
        .map(Stored::new)
        .ok_or_else(|| ApiError::not_found(MISSING))
}

/// A product's sales of the last 30 days, without cancelled orders: `{ orders, units, sales }`.
pub async fn sales_of(records: &Records, org: &str, product: &str) -> ApiResult<Value> {
    let since = mongodb::bson::DateTime::from_millis(
        mongodb::bson::DateTime::now().timestamp_millis() - 30 * 86_400_000,
    );
    let rows: Vec<Document> = records
        .coll(MODULE)
        .aggregate([
            doc! { "$match": { "orgId": org, "deletedAt": Bson::Null, "createdAt": { "$gte": since }, "values.status": { "$ne": "cancelled" }, "detail.test": { "$ne": true }, "detail.lines.product": product } },
            doc! { "$unwind": "$detail.lines" },
            doc! { "$match": { "detail.lines.product": product } },
            doc! { "$group": { "_id": "$_id", "units": { "$sum": "$detail.lines.quantity" }, "sales": { "$sum": "$detail.lines.total" } } },
            doc! { "$group": { "_id": Bson::Null, "orders": { "$sum": 1_i64 }, "units": { "$sum": "$units" }, "sales": { "$sum": "$sales" } } },
        ])
        .await?
        .try_collect()
        .await?;
    let of = |k: &str| rows.first().and_then(|r| r.get_i64(k).ok()).unwrap_or(0);
    Ok(json!({ "orders": of("orders"), "units": of("units"), "sales": money::major(of("sales")) }))
}

/// Deletes every order that was only a test, with its returns. Answers how many.
pub async fn clear_tests(records: &Records, org: &str, actor: &Actor) -> ApiResult<i64> {
    let tests = doc! { "orgId": org, "deletedAt": Bson::Null, "detail.test": true };
    let found = own::some(records, MODULE, tests, 5000).await?;
    let mut done = 0;
    for o in found.into_iter().map(Stored::new) {
        let gone: ApiResult<()> = in_tx!(records, org, actor, |tx| {
            let Some(o) = tx.maybe(MODULE, o.id()).await? else {
                return Ok(());
            };
            let theirs = doc! { "values.order": o.id() };
            for r in tx.all(returns::MODULE, theirs).await? {
                tx.delete(returns::MODULE, &r).await?;
            }
            tx.delete(MODULE, &o).await
        });
        gone?;
        done += 1;
    }
    Ok(done)
}

impl Detail {
    /// Writes one line of the order's timeline.
    pub fn event(&mut self, tx: &Tx<'_>, kind: &str, text: &str, note: &str) {
        self.events.push(Event {
            at: now_iso(),
            kind: kind.to_owned(),
            text: text.to_owned(),
            note: note.trim().to_owned(),
            by: tx.actor.email.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate(v: Value) -> Values {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn finds_the_rates_that_fit() {
        let to = Address {
            country: "India".into(),
            region: "Uttar Pradesh".into(),
            postal_code: "226 001".into(),
            ..Address::default()
        };
        let fits = |v: Value| rate_fits(&rate(v), &to, 50_000, 900);
        assert!(fits(json!({ "amount": 50 })));
        assert!(fits(
            json!({ "countries": ["india"], "regions": ["uttar pradesh"], "postalPrefixes": ["226"] })
        ));
        assert!(!fits(json!({ "countries": ["Nepal"] })));
        assert!(!fits(json!({ "regions": ["Bihar"] })));
        assert!(!fits(json!({ "postalPrefixes": ["110", "2267"] })));
        assert!(!fits(json!({ "minSubtotal": 500.01 })));
        assert!(!fits(json!({ "maxSubtotal": 499.99 })));
        assert!(fits(
            json!({ "minSubtotal": 500, "maxSubtotal": 500, "maxWeight": 900 })
        ));
        assert!(!fits(json!({ "maxWeight": 899 })));
        let r = rate(json!({ "amount": 49.5, "freeAbove": 999 }));
        assert_eq!(
            (rate_charge(&r, 99_899), rate_charge(&r, 99_900)),
            (4950, 0)
        );
    }
}
