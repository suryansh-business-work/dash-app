//! The cart and the checkout. The browser keeps only what is in the cart; what it costs, whether it is there and how
//! it can be paid is worked out here every time, by the same rules as the orders staff enter.

use super::{Answer, FORMS, READS, opened, read, robot, shopper};
use crate::accounts::{self, Book, email_of};
use crate::bags;
use crate::credit;
use crate::customers;
use crate::money::{self, Money};
use crate::orders::{self, Address, Detail, Input, LineInput};
use crate::phones;
use crate::postcodes;
use crate::products;
use crate::settings::Settings;
use crate::stock::called;
use crate::subscriptions::{self, Cycle, Off};
use crate::tx::{Stored, Tx};
use crate::util::{bad_field, conflict, int, now_ms, s, yes};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use mongodb::bson::{Bson, DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::records::{Actor, Records};
use portal_engine::values::{FieldErrors, is_email};
use serde::Deserialize;
use serde_json::{Value, json};

/// How a shopper pays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pays {
    /// Nothing chosen yet.
    #[default]
    Open,
    Delivery,
    Later,
    /// Before the order counts, through the shop's payment gateway.
    Online,
    /// No money at all: only while the shop is being tried out.
    Test,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Want {
    pub(super) variant: String,
    pub(super) quantity: i64,
    /// The lower price of a subscription, worked out here.
    #[serde(skip)]
    price: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Cart {
    pub(super) lines: Vec<Want>,
    pub(super) coupon: String,
    pub(super) delivery: Address,
    pub(super) shipping_rate: String,
    pub(super) pay: Pays,
    email: String,
    phone: String,
    /// Pay with the store credit of whoever is signed in, as far as it goes.
    pub(super) credit: bool,
    /// Pay with the points of whoever is signed in, as far as the shop allows it.
    pub(super) points: bool,
    /// How many that are, worked out here.
    #[serde(skip)]
    using: i64,
    /// The subscription of the shopper this is ordered for.
    subscription: String,
    /// What that takes off.
    #[serde(skip)]
    off: Option<Off>,
}

impl Cart {
    /// So many of these variants, with a discount code.
    pub(super) fn of(lines: Vec<(String, i64)>, coupon: String) -> Self {
        let line = |(variant, quantity)| Want {
            variant,
            quantity,
            price: None,
        };
        Self {
            lines: lines.into_iter().map(line).collect(),
            coupon,
            ..Self::default()
        }
    }

    fn input(&self, lines: &[Want], who: Option<&Stored>) -> Input {
        Input {
            customer: who.map(|c| c.id().to_owned()),
            lines: lines
                .iter()
                .map(|l| LineInput {
                    variant: l.variant.clone(),
                    quantity: l.quantity,
                    price: l.price.map(Money),
                })
                .collect(),
            delivery: self.delivery.clone(),
            coupon: self.coupon.clone(),
            shipping_rate: Some(self.shipping_rate.clone()).filter(|r| !r.is_empty()),
            pay_on_delivery: self.pay == Pays::Delivery,
            pay_online: self.pay == Pays::Online,
            // Who signed in orders with the address they proved.
            // An app's customers may have none; then the one they typed in gets the news of this order.
            email: who
                .map(email_of)
                .filter(|e| !e.is_empty())
                .unwrap_or(&self.email)
                .to_owned(),
            phone: self.phone.clone(),
            points: self.using,
            ..Input::default()
        }
    }
}

const NOT_HERE: &str = "Not possible at this postal code.";

/// Why an order cannot be paid on delivery, or None.
fn no_cod(settings: &Settings, items: i64, postal: &str, currency: &str) -> Option<String> {
    let p = &settings.page;
    let plain = |t: &str| t.replace([' ', '-'], "").to_lowercase();
    if !p.cod {
        return Some("The shop does not offer it.".into());
    }
    if items < p.cod_min {
        let from = money::shown(p.cod_min, currency);
        return Some(format!("Only for orders from {from}."));
    }
    if p.cod_max > 0 && items > p.cod_max {
        let to = money::shown(p.cod_max, currency);
        return Some(format!("Only for orders up to {to}."));
    }
    let postal = plain(postal);
    let blocked = |c: &String| !postal.is_empty() && postal.starts_with(&plain(c));
    if p.cod_blocked.iter().any(blocked) {
        return Some(NOT_HERE.into());
    }
    None
}

/// Why the products of these cart lines cannot be paid on delivery, or None.
fn never_at_the_door(lines: &Value) -> Option<String> {
    let all = lines.as_array()?;
    let one = all.iter().find(|l| l["noCod"] == true)?;
    let name = one["name"].as_str().unwrap_or_default();
    Some(format!("{name} cannot be paid on delivery."))
}

async fn has_rates(records: &Records, org: &str) -> ApiResult<bool> {
    let on = doc! { "orgId": org, "deletedAt": Bson::Null, "values.active": true };
    let n = records.coll("shipping-rates").count_documents(on).await?;
    Ok(n > 0)
}

/// What the first problem of a quote is about, and its words.
fn problem_of(e: &ApiError) -> Option<(String, String)> {
    let fields = e.extra.as_ref()?.1.as_object()?;
    let (k, v) = fields.iter().next()?;
    Some((k.clone(), v.as_str()?.to_owned()))
}

/// A cart line as the shop has it now: the JSON for the page, and the line at the price it has for this shopper (None
/// when it cannot be ordered) with what it comes to.
async fn line(
    tx: &mut Tx<'_>,
    want: &Want,
    settings: &Settings,
    off: Option<&Off>,
) -> ApiResult<(Value, Option<Want>, i64)> {
    let found = products::by_variant(tx, &want.variant).await?;
    let on = found.filter(|(p, v)| s(p.values(), "status") == "active" && v.active);
    let Some((p, v)) = on else {
        let gone = json!({ "variant": want.variant, "quantity": want.quantity, "gone": true, "problem": "No longer in the shop." });
        return Ok((gone, None, 0));
    };
    let free = !yes(p.values(), "trackStock") || yes(p.values(), "allowBackorder");
    let left = if free { i64::MAX } else { v.stock.max(0) };
    let left = if v.expired() { 0 } else { left };
    let (least, most) = v.per_order(settings.max_per_line);
    let most = most.min(left);
    let problem = if left < least {
        Some("Sold out.".to_owned())
    } else if want.quantity > most {
        Some(format!("Only {most} can be ordered."))
    } else if want.quantity < 1 {
        Some("Choose how many.".to_owned())
    } else if want.quantity < least {
        Some(format!("Order at least {least}."))
    } else {
        None
    };
    let off = off.filter(|o| o.variant == v.id);
    let price = off.map_or(v.price, |o| o.price(v.price));
    let before = off.map(|_| v.price).or(v.compare_at_price);
    let total = price.saturating_mul(want.quantity.max(0));
    let out = json!({
        "variant": v.id, "slug": s(p.values(), "slug"), "name": s(p.values(), "name"), "options": v.label(),
        "title": called(p.values(), &v), "image": products::photo(p.values(), &v), "quantity": want.quantity,
        "price": money::major(price), "compareAtPrice": money::major_opt(before),
        "total": money::major(total), "least": least, "most": most, "gone": false, "problem": problem,
        "subscribed": off.map(|o| o.percent), "noCod": yes(p.values(), "noCod"),
    });
    let good = problem.is_none().then(|| Want {
        price: off.map(|_| price),
        ..want.clone()
    });
    Ok((out, good, total))
}

/// What the cart holds and costs now, with everything that keeps it from being ordered said where it belongs.
pub async fn cart(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, READS).await?;
    let mut cart: Cart = read(body)?;
    let who = accounts::signed_in(&st, &org, &settings, &h).await?;
    let id = &cart.subscription;
    cart.off = subscriptions::off(&st.records, &org, &settings, who.as_ref(), id).await?;
    let out = work_out(&st.records, &org, &settings, &mut cart, who.as_ref()).await?;
    Ok(Json(out))
}

pub(super) async fn work_out(
    records: &Records,
    org: &str,
    settings: &Settings,
    cart: &mut Cart,
    who: Option<&Stored>,
) -> ApiResult<Value> {
    if cart.lines.len() > 100 {
        return Err(ApiError::bad_request("A cart holds at most 100 products."));
    }
    cart.using = 0;
    let nobody = Actor::person("");
    let currency = records.currency(org);
    let mut lines = Vec::new();
    let mut good: Vec<Want> = Vec::new();
    let mut items = 0_i64;
    // Read in one transaction that is never committed.
    let mut tx = Tx::begin(records, org, &nobody).await?;
    for want in &cart.lines {
        let (out, fine, amount) = line(&mut tx, want, settings, cart.off.as_ref()).await?;
        lines.push(out);
        if let Some(fine) = fine {
            good.push(fine);
            items = items.saturating_add(amount);
        }
    }
    drop(tx);
    let mut out = json!({ "lines": lines, "subtotal": money::major(items), "total": money::major(items), "shippingRates": [] });
    if !settings.open {
        out["problem"] = json!("The shop takes no orders at the moment.");
    } else if good.len() < cart.lines.len() {
        out["problem"] = json!("Some products cannot be ordered as they are.");
    } else if items < settings.min_order {
        let least = money::shown(settings.min_order, &currency);
        out["problem"] = json!(format!("Orders start at {least}."));
    }
    if good.is_empty() || items < settings.min_order {
        return Ok(out);
    }
    if good.len() == cart.lines.len() {
        // With the prices they have for this shopper.
        cart.lines.clone_from(&good);
    }
    // What the shopper chose may no longer fit: it is let go and said, and the rest is still worked out.
    let mut quote = loop {
        let e = match orders::quote(records, org, &cart.input(&good, who), None).await {
            Ok(q) => break q,
            Err(e) => e,
        };
        match problem_of(&e) {
            Some((k, m)) if k == "coupon" && !cart.coupon.is_empty() => {
                cart.coupon.clear();
                out["couponProblem"] = json!(m);
            }
            Some((k, _)) if k == "shippingRate" && !cart.shipping_rate.is_empty() => {
                cart.shipping_rate.clear();
            }
            Some((k, m)) if k == "delivery.postalCode" => {
                out["problem"] = json!(m);
                out["delivers"] = json!(false);
                return Ok(out);
            }
            _ => return Err(e),
        }
    };
    let part = |q: &Value, k: &str| money::of(q.get(k)).unwrap_or(0);
    let net = part(&quote, "subtotal") - part(&quote, "discount");
    let balance = match who {
        Some(c) if !settings.page.test => int(c.values(), "points"),
        _ => 0,
    };
    let most = customers::most_points(balance, net, settings);
    if cart.points && most > 0 {
        cart.using = most;
        quote = orders::quote(records, org, &cart.input(&good, who), None).await?;
    }
    let worth = most.saturating_mul(settings.loyalty.point_value);
    out["pointsMost"] = json!({ "points": most, "worth": money::major(worth) });
    let mut at_the_door = true;
    let asked = !cart.delivery.country.trim().is_empty();
    let rates = quote["shippingRates"].clone();
    if let (Some(first), true) = (
        rates[0]["id"].as_str(),
        asked && cart.shipping_rate.is_empty(),
    ) {
        // The first rate that fits, until the shopper chooses another.
        first.clone_into(&mut cart.shipping_rate);
        quote = orders::quote(records, org, &cart.input(&good, who), None).await?;
    }
    let total = |q: &Value| money::of(q.get("total")).unwrap_or(0);
    let there = match who {
        Some(c) if settings.credit.on && !settings.page.test => credit::of(c)?,
        _ => 0,
    };
    if cart.credit && there > 0 {
        if cart.pay == Pays::Delivery {
            // Nobody pays at the door, or for that, what the credit covers by itself.
            let mut free = cart.clone();
            free.pay = Pays::Open;
            let without = orders::quote(records, org, &free.input(&good, who), None).await?;
            if there >= total(&without) {
                cart.pay = Pays::Open;
                quote = without;
            }
        }
        let used = there.min(total(&quote));
        out["creditUsed"] = money::major(used);
        out["due"] = money::major(total(&quote) - used);
    } else {
        out["creditUsed"] = json!(0);
        out["due"] = quote["total"].clone();
    }
    out["credit"] = money::major(there);
    for k in [
        "subtotal",
        "discount",
        "onlineOff",
        "coupon",
        "pointsUsed",
        "pointsWorth",
        "shipping",
        "fee",
        "tax",
        "total",
        "shippingRate",
        "shippingName",
        "pricesIncludeTax",
        "roundOff",
    ] {
        out[k] = quote[k].clone();
    }
    if asked {
        let place = postcodes::served(records, org, &cart.delivery.postal_code).await?;
        let reached = place.is_some() || !settings.page.postcodes_only;
        let delivers = reached && (rates[0].is_object() || !has_rates(records, org).await?);
        out["shippingRates"] = rates;
        out["deliveryDays"] = json!(place.as_ref().map(|p| p.days).filter(|d| *d > 0));
        at_the_door = place.is_none_or(|p| p.cod);
        out["delivers"] = json!(delivers);
        if !delivers && out["problem"].is_null() {
            out["problem"] = json!("The shop does not deliver to this address.");
        }
    }
    let cod = no_cod(settings, net, &cart.delivery.postal_code, &currency)
        .or_else(|| never_at_the_door(&out["lines"]))
        .or_else(|| (!at_the_door).then(|| NOT_HERE.to_owned()));
    if let Some((from, everywhere)) = orders::free_from(records, org, &cart.delivery).await? {
        let left = (from - net).max(0);
        out["freeDelivery"] = json!({ "from": money::major(from), "left": money::major(left), "everywhere": everywhere });
    }
    out["cod"] =
        json!({ "ok": cod.is_none(), "why": cod, "fee": money::major(settings.page.cod_fee) });
    Ok(out)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
struct Place {
    country: String,
    region: String,
    postal_code: String,
    /// The variant on the page, if it is about one.
    variant: String,
}

/// Does the shop deliver there, for how much, and can it be paid at the door?
pub async fn delivery(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, READS).await?;
    let place: Place = read(body)?;
    if place.postal_code.trim().is_empty() {
        return Err(bad_field("postalCode", "Enter a postal code."));
    }
    let records = &st.records;
    let to = Address {
        country: place.country,
        region: place.region,
        postal_code: place.postal_code,
        ..Address::default()
    };
    let nobody = Actor::person("");
    let mut tx = Tx::begin(records, &org, &nobody).await?;
    let one = Want {
        variant: place.variant,
        quantity: 1,
        price: None,
    };
    let (shown, _, price) = line(&mut tx, &one, &settings, None).await?;
    let rates = orders::rates_for(&mut tx, &to, price, 0).await?;
    let cod = no_cod(&settings, price, &to.postal_code, &records.currency(&org))
        .or_else(|| never_at_the_door(&json!([shown])));
    let spot = postcodes::served(records, &org, &to.postal_code).await?;
    let reached = spot.is_some() || !settings.page.postcodes_only;
    let delivers = reached && (!rates.is_empty() || !has_rates(records, &org).await?);
    Ok(Json(json!({
        "delivers": delivers,
        "rates": orders::rates_json(&rates),
        "cod": delivers && cod.is_none() && spot.as_ref().is_none_or(|p| p.cod),
        "place": spot.as_ref().map(postcodes::Place::name).filter(|n| !n.is_empty()),
        "days": spot.map(|p| p.days).filter(|d| *d > 0),
    })))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
struct Checkout {
    /// Random, made by the browser and kept there: whoever has it placed the order. The same key twice is the same
    /// order, so a second click or a lost answer never orders twice.
    key: String,
    lines: Vec<Want>,
    name: String,
    email: String,
    phone: String,
    delivery: Address,
    billing: Option<Address>,
    coupon: String,
    shipping_rate: String,
    pay: Pays,
    note: String,
    /// Pay with store credit as far as it goes.
    credit: bool,
    /// Pay with points as far as the shop allows it.
    points: bool,
    /// Keep the address in the account.
    save_address: bool,
    /// The subscription of the shopper this is ordered for.
    subscription: String,
    /// The total the shopper saw, and what of it was still to be paid.
    total: Option<Money>,
    due: Option<Money>,
}

fn complete(c: &Checkout, signed_in: bool) -> ApiResult<()> {
    let mut errors = FieldErrors::new();
    for (k, t) in [
        ("name", &c.name),
        ("phone", &c.phone),
        ("delivery.line1", &c.delivery.line1),
        ("delivery.city", &c.delivery.city),
        ("delivery.country", &c.delivery.country),
    ] {
        if t.trim().is_empty() {
            errors.insert(k.to_owned(), "Fill this in.".to_owned());
        }
    }
    if !signed_in && !is_email(c.email.trim()) {
        errors.insert("email".into(), "Enter a full email address.".into());
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(ApiError::invalid(errors))
    }
}

/// Whether the shop takes the order as it was worked out.
fn possible(cart: &Cart, quote: &Value) -> ApiResult<()> {
    if let Some(p) = quote["problem"].as_str() {
        return Err(conflict(p));
    }
    if let (Pays::Delivery, Some(why)) = (cart.pay, quote["cod"]["why"].as_str()) {
        return Err(bad_field("pay", why));
    }
    Ok(())
}

/// Where orders of the shop page come from, when the organization has that name.
fn channel(records: &Records, org: &str) -> Option<String> {
    let offered = records.offered(org, orders::MODULE, "channel");
    let website = offered.iter().any(|(v, _)| v == "website");
    website.then(|| "website".to_owned())
}

/// An order the shop places by itself for a subscription: paid at the door or online, sent the first way that fits.
pub struct Again {
    pub cycle: Cycle,
    pub off: Off,
    pub quantity: i64,
    pub name: String,
    pub phone: String,
    pub delivery: Address,
    /// Paid online each time, instead of at the door.
    pub online: bool,
}

/// How long the order of a subscription waits for its online payment, in milliseconds.
const WAITS: i64 = 72 * 3_600_000;

/// Places that order by the same rules as the checkout. The same day of the same subscription is the same order.
pub async fn again(
    records: &Records,
    org: &str,
    settings: &Settings,
    who: &Stored,
    a: Again,
) -> ApiResult<()> {
    let day = a.cycle.due.map_or(0, DateTime::timestamp_millis);
    let key = token_hash(&format!("{}:{day}", a.cycle.id));
    let mut cart = Cart {
        lines: vec![Want {
            variant: a.off.variant.clone(),
            quantity: a.quantity,
            price: None,
        }],
        delivery: a.delivery,
        phone: a.phone,
        pay: if a.online {
            Pays::Online
        } else {
            Pays::Delivery
        },
        off: Some(a.off),
        ..Cart::default()
    };
    let quote = work_out(records, org, settings, &mut cart, Some(who)).await?;
    if let Some(p) = quote["lines"][0]["problem"].as_str() {
        return Err(conflict(p));
    }
    possible(&cart, &quote)?;
    let input = Input {
        name: a.name,
        pay_until: a.online.then(|| now_ms() + WAITS),
        channel: channel(records, org),
        ..cart.input(&cart.lines, Some(who))
    };
    let by = shopper();
    orders::place_from(records, org, &input, Some(key), Some(&a.cycle), &by).await?;
    Ok(())
}

/// Takes a shopper's order.
pub async fn place(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(mut body): Json<Value>,
) -> Answer {
    let settings = opened(&st, &h, &org, FORMS).await?;
    if robot(&mut body) {
        return Ok(Json(json!({ "number": "" })));
    }
    let records = &st.records;
    let c: Checkout = read(body)?;
    if !(32..=200).contains(&c.key.len()) {
        return Err(ApiError::bad_request("Reload the page and try again."));
    }
    let key = token_hash(&c.key);
    if let Some(o) = known(records, &org, &key).await? {
        return Ok(Json(placed(&o)?));
    }
    let who = accounts::signed_in(&st, &org, &settings, &h).await?;
    if who.is_none() && !settings.accounts.guests {
        return Err(accounts::sign_in_first());
    }
    complete(&c, who.is_some())?;
    let offered = match c.pay {
        Pays::Later => settings.page.pay_later,
        Pays::Test => settings.page.test,
        Pays::Online => settings.online.on && !settings.page.test,
        _ => true,
    };
    if !offered {
        return Err(bad_field("pay", "The shop does not offer this."));
    }
    // As messages are sent to it.
    let phone = phones::whole(&c.phone, &settings).unwrap_or(c.phone);
    let mut cart = Cart {
        lines: c.lines,
        coupon: c.coupon,
        delivery: c.delivery,
        shipping_rate: c.shipping_rate.clone(),
        pay: c.pay,
        email: c.email,
        phone,
        credit: c.credit,
        points: c.points,
        using: 0,
        off: subscriptions::off(records, &org, &settings, who.as_ref(), &c.subscription).await?,
        subscription: c.subscription,
    };
    let quote = work_out(records, &org, &settings, &mut cart, who.as_ref()).await?;
    possible(&cart, &quote)?;
    if let Some(p) = quote["couponProblem"].as_str() {
        return Err(bad_field("coupon", p));
    }
    if cart.shipping_rate != c.shipping_rate {
        return Err(bad_field("shippingRate", "Choose how it is sent."));
    }
    let due = money::of(quote.get("due")).unwrap_or(0);
    if cart.pay == Pays::Open && due > 0 {
        return Err(bad_field("pay", "Choose how you pay."));
    }
    let asks = cart.pay == Pays::Delivery && due > 0 && !settings.online.code.is_empty();
    if asks && !proven(&st, &org, &settings, &h, &cart.phone).await? {
        phones::confirmed(records, &org, &cart.phone, &key).await?;
    }
    let same =
        |k: &str, seen: Option<Money>| seen.is_none_or(|t| money::of(quote.get(k)) == Some(t.0));
    if !same("total", c.total) || !same("due", c.due) {
        return Err(conflict(
            "The price has changed. Look at the new total and order again.",
        ));
    }
    let input = Input {
        name: c.name,
        billing: c.billing,
        note: c.note,
        pay_until: (cart.pay == Pays::Online).then(|| now_ms() + settings.online.minutes * 60_000),
        channel: channel(records, &org),
        credit: Money(money::of(quote.get("creditUsed")).unwrap_or(0)),
        ..cart.input(&cart.lines, who.as_ref())
    };
    // Only what is in the cart counts: the subscription moves on when its product is ordered.
    let off = cart
        .off
        .filter(|_| cart.lines.iter().any(|l| l.price.is_some()));
    let cycle = off.map(|o| Cycle {
        id: o.id,
        due: None,
    });
    let o =
        orders::place_from(records, &org, &input, Some(key), cycle.as_ref(), &shopper()).await?;
    let d: Detail = o.detail()?;
    if let Some(c) = who.as_ref().filter(|_| c.save_address && !d.test) {
        // The order stands, also when the address book cannot be changed in this moment.
        let kept = accounts::book(records, &org, c.id(), Book::Keep(&d.delivery)).await;
        drop(kept);
    }
    if let Some(c) = who.as_ref().filter(|_| accounts::from_app(&h)) {
        // The app has its cart here only.
        bags::step(records, &org, c.id(), &bags::Step::Empty {}).await?;
    }
    Ok(Json(placed(&o)?))
}

/// Whether the app's customer proved this number when they signed in.
async fn proven(
    st: &AppState,
    org: &str,
    settings: &Settings,
    h: &HeaderMap,
    phone: &str,
) -> ApiResult<bool> {
    let theirs = accounts::app_phone(st, org, h).await?;
    let theirs = theirs.and_then(|p| phones::whole(&p, settings).ok());
    Ok(theirs.as_deref() == Some(phone))
}

/// What the browser hears about its order; `pay`: it is paid on the next page.
fn placed(o: &Stored) -> ApiResult<Value> {
    let d: Detail = o.detail()?;
    let cancelled = s(o.values(), "status") == "cancelled";
    Ok(json!({
        "number": o.values()["number"], "total": money::major(d.total), "due": money::major(d.due(cancelled)),
        "test": d.test, "pay": d.quiet && !cancelled,
        // The screen of the app that shows it.
        "route": format!("order/{}", s(o.values(), "number")),
    }))
}

/// The order this key already placed.
async fn known(records: &Records, org: &str, key: &str) -> ApiResult<Option<Stored>> {
    let filter = doc! { "orgId": org, "deletedAt": Bson::Null, "detail.key": key };
    let found = records.coll(orders::MODULE).find_one(filter).await?;
    Ok(found.map(Stored::new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_who_can_pay_at_the_door() {
        let mut settings = Settings::default();
        let check = |settings: &Settings, items, postal| {
            no_cod(settings, items, postal, "EUR").unwrap_or_default()
        };
        assert_eq!(check(&settings, 1, ""), "");
        settings.page.cod_min = 1000;
        settings.page.cod_max = 5000;
        settings.page.cod_blocked = vec!["22-6".into()];
        assert!(check(&settings, 999, "").contains("from"));
        assert!(check(&settings, 5001, "").contains("up to"));
        assert!(check(&settings, 5000, "22 60 01").contains("postal code"));
        assert_eq!(check(&settings, 5000, "110001"), "");
        settings.page.cod = false;
        assert!(check(&settings, 5000, "").contains("not offer"));
    }
}
