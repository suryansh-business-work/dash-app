//! Gift cards. A digital card has a code only from the moment it is emailed; one to print has it from the start, shown
//! once, and works only after it was sold. The shop keeps the code's hash and its last four characters, so nobody here
//! can read it again. A card is redeemed as a whole, into the store credit of whoever
//! signed in with it, once. The cards bought, given or printed together are one order of the desk ([`desk`]).

pub mod desk;
pub mod online;

use crate::money::{self, Money};
use crate::notices::{Letter, page_url};
use crate::orders::steps;
use crate::own::{self, Find, read, rows, whole};
use crate::settings::{Gifts, Settings};
use crate::tx::{self, Stored, Tx, next_number};
use crate::util::{bad_field, clean, conflict, day_in, from_now, iso, new_id, opt, random_code, s};
use crate::{credit, in_tx};
use axum::http::StatusCode;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::token_hash;
use portal_engine::records::{Actor, Records};
use portal_engine::values::{is_date, is_email};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const COLL: &str = "_shop_gift_cards";
pub const WRONG: &str = "_shop_wrong_codes";
pub const DESIGNS: &str = "gift-designs";
pub const MISSING: &str = "No such gift card.";
/// Waiting for its payment, on paper and not sold yet, paid and to be sent on a day, sent or sold, redeemed, past its
/// day, cancelled.
const STATUSES: [&str; 7] = [
    "waiting",
    "printed",
    "scheduled",
    "active",
    "used",
    "expired",
    "cancelled",
];
const LENGTH: usize = 16;
/// Codes a customer may try in an hour.
const TRIES: i64 = 5;
/// Cards of one purchase, or printed at once.
const TOGETHER: i64 = 100;
/// Cards one buyer may leave unpaid.
const UNPAID: u64 = 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Card {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    /// GIFT-1001, or GIFT-1001-2 for the second card of a purchase.
    number: String,
    purchase: String,
    /// The browser's key of the purchase and the card's place in it: a second click buys nothing twice.
    key: Option<String>,
    /// Minor units.
    amount: i64,
    /// One of [`STATUSES`] but `expired`, which the day says.
    status: String,
    hash: Option<String>,
    last4: Option<String>,
    design: Option<String>,
    to_name: String,
    to_email: String,
    message: String,
    from_name: String,
    /// Empty for a card the shop gave.
    from_email: String,
    /// The day it is emailed; None: as soon as it is paid.
    send_on: Option<String>,
    /// The last day it can be redeemed.
    until: Option<String>,
    /// How it was paid; None for a card the shop gave or that waits.
    method: Option<String>,
    events: Vec<Event>,
    /// Who redeemed it.
    customer: Option<String>,
    customer_name: Option<String>,
    created_at: DateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Event {
    at: String,
    by: String,
    text: String,
}

impl Card {
    fn shown(&self) -> &str {
        let over = self.until.as_deref().is_some_and(|u| *u < *day_in(0));
        if self.status == "active" && over {
            "expired"
        } else {
            &self.status
        }
    }

    fn json(&self) -> Value {
        json!({
            "id": self.id, "number": self.number, "purchase": self.purchase, "amount": money::major(self.amount),
            "status": self.shown(), "last4": self.last4, "design": self.design, "toName": self.to_name,
            "toEmail": self.to_email, "message": self.message, "fromName": self.from_name,
            "fromEmail": self.from_email, "sendOn": self.send_on, "until": self.until, "method": self.method,
            "events": self.events, "customer": self.customer, "customerName": self.customer_name,
            "createdAt": iso(self.created_at),
        })
    }

    fn note(&mut self, tx: &Tx<'_>, text: impl Into<String>) {
        self.events.push(Event {
            at: iso(DateTime::now()),
            by: tx.actor.email.clone(),
            text: text.into(),
        });
    }
}

/// `ABCD-EFGH-JKLM-NPQR` as it is kept: letters and digits only.
fn plain(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}
fn grouped(code: &str) -> String {
    let parts: Vec<&str> = (0..code.len())
        .step_by(4)
        .map(|i| &code[i..(i + 4).min(code.len())])
        .collect();
    parts.join("-")
}
fn hash(org: &str, code: &str) -> String {
    token_hash(&format!("{org}:{}", plain(code)))
}

/// What a gift card is bought or given with.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Input {
    pub amount: Money,
    /// How many cards, 1 when left out. Each has its own code.
    pub quantity: Option<i64>,
    /// A gift card design (a record id).
    pub design: Option<String>,
    /// Who gets it.
    pub to_name: String,
    pub to_email: String,
    /// Up to 500 characters to the one who gets it.
    pub message: String,
    pub from_name: String,
    /// Who bought it; empty when the shop gives it.
    pub from_email: String,
    /// The day it is emailed, like 2026-12-24. Left out: at once.
    pub send_on: Option<String>,
}

/// Cards to print.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Batch {
    /// What each card is worth.
    pub amount: Money,
    /// 1 to 100.
    pub quantity: i64,
    /// What the cards are for, up to 200 characters; only the shop sees it.
    pub note: String,
}

/// Is this an amount the shop sells?
fn sold(g: &Gifts, amount: i64) -> bool {
    g.amounts.contains(&amount) || (g.max > 0 && (g.min.max(1)..=g.max).contains(&amount))
}

/// A card as `input` says, checked; its number and place are still missing.
async fn card(tx: &mut Tx<'_>, settings: &Settings, i: &Input) -> ApiResult<Card> {
    if i.amount.0 == 0 {
        return Err(bad_field("amount", "Enter an amount above 0."));
    }
    let to_email = i.to_email.trim().to_lowercase();
    if !is_email(&to_email) {
        return Err(bad_field("toEmail", "Enter a full email address."));
    }
    let blank = blank(tx, settings, i.amount.0);
    let from_email = i.from_email.trim().to_lowercase();
    if !from_email.is_empty() && !is_email(&from_email) {
        return Err(bad_field("fromEmail", "Enter a full email address."));
    }
    let design = i.design.clone().filter(|d| !d.is_empty());
    if let Some(d) = &design {
        let found = tx.maybe(DESIGNS, d).await?;
        if !found.is_some_and(|d| crate::util::yes(d.values(), "active")) {
            return Err(bad_field("design", "Choose an existing design."));
        }
    }
    let send_on = i.send_on.clone().filter(|d| !d.is_empty());
    if let Some(d) = &send_on {
        let soon = is_date(d) && *d >= day_in(0) && *d <= day_in(366);
        if !soon {
            return Err(bad_field("sendOn", "Choose a day in the next 12 months."));
        }
    }
    Ok(Card {
        design,
        to_name: clean(&i.to_name, 120, "toName")?,
        to_email,
        message: clean(&i.message, 500, "message")?,
        from_name: clean(&i.from_name, 120, "fromName")?,
        from_email,
        send_on,
        ..blank
    })
}

/// A card of which only the amount is known.
fn blank(tx: &Tx<'_>, settings: &Settings, amount: i64) -> Card {
    Card {
        id: new_id(),
        org_id: tx.org.to_owned(),
        number: String::new(),
        purchase: String::new(),
        key: None,
        amount,
        status: "waiting".into(),
        hash: None,
        last4: None,
        design: None,
        to_name: String::new(),
        to_email: String::new(),
        message: String::new(),
        from_name: String::new(),
        from_email: String::new(),
        send_on: None,
        until: last_day(settings),
        method: None,
        events: Vec::new(),
        customer: None,
        customer_name: None,
        created_at: DateTime::now(),
    }
}

/// The last day a card that is paid today can be redeemed.
fn last_day(settings: &Settings) -> Option<String> {
    let days = settings.gifts.days;
    (days > 0).then(|| day_in(days))
}

/// The number of the next purchase. Taken after the input was checked, so a mistake uses up none.
async fn number(tx: &Tx<'_>) -> ApiResult<String> {
    let n = next_number(tx.records, tx.org, "gift-cards").await?;
    Ok(format!("GIFT-{n}"))
}

/// Writes the cards of one purchase.
async fn add(
    tx: &mut Tx<'_>,
    one: &Card,
    number: &str,
    quantity: i64,
    key: Option<&str>,
    text: &str,
) -> ApiResult<Vec<Card>> {
    let mut out = Vec::new();
    for n in 1..=quantity {
        let mut c = one.clone();
        c.id = new_id();
        c.purchase = number.to_owned();
        c.number = if n == 1 {
            number.to_owned()
        } else {
            format!("{number}-{n}")
        };
        c.key = key.map(|k| format!("{k}:{n}"));
        c.note(tx, text);
        tx.insert(COLL, own::write(&c)?).await?;
        out.push(c);
    }
    Ok(out)
}

/// Saves a card that is still as it was read: the status it had must still be there.
async fn keep(tx: &mut Tx<'_>, c: &Card, was: &str) -> ApiResult<()> {
    let mut set = own::write(c)?;
    set.remove("_id");
    let one = doc! { "_id": &c.id, "orgId": tx.org, "status": was };
    if tx.update(COLL, one, doc! { "$set": set }).await? {
        Ok(())
    } else {
        Err(conflict(
            "Someone else changed this gift card. Reload it and try again.",
        ))
    }
}

/// Gives the card a new code, which is kept only as its hash.
fn coded(org: &str, c: &mut Card) -> String {
    let code = random_code(LENGTH);
    c.hash = Some(hash(org, &code));
    c.last4 = Some(code[LENGTH - 4..].to_owned());
    code
}

/// Gives the card a new code and emails it. The code is in that email and nowhere else.
async fn send(tx: &mut Tx<'_>, settings: &Settings, c: &mut Card) -> ApiResult<()> {
    let code = coded(tx.org, c);
    c.status = "active".into();
    c.note(tx, format!("Sent to {}", c.to_email));
    let amount = money::shown(c.amount, &tx.records.currency(tx.org));
    let from = if c.from_name.is_empty() {
        crate::notices::shop_name(tx.records, tx.org, settings).await?
    } else {
        c.from_name.clone()
    };
    let picture = match &c.design {
        Some(d) => tx
            .maybe(DESIGNS, d)
            .await?
            .and_then(|d| d.values()["image"]["id"].as_str().map(str::to_owned)),
        None => None,
    };
    let page = settings.page.on;
    let org = tx.org;
    let ends = c
        .until
        .as_ref()
        .map(|u| format!("It can be redeemed until {u}."));
    let letter = Letter {
        kind: "gift-card",
        subject: format!("A gift card from {from}"),
        name: c.to_name.clone(),
        lines: vec![
            format!("{from} sent you a gift card of {amount}."),
            c.message.clone(),
            format!("Your code: {}", grouped(&code)),
            "Sign in to the shop and redeem it: the amount becomes your store credit.".into(),
            ends.unwrap_or_default(),
        ],
        picture: picture
            .filter(|_| page)
            .map(|id| format!("{}/api/public/shop/{org}/images/{id}", portal_url("ecomm"))),
        button: page.then(|| ("Redeem it", page_url(org, "/account/credit"))),
        secret: true,
        ..Letter::default()
    };
    letter.send(tx, settings, &c.to_email).await
}

/// Sends a paid card now, or leaves it for its day.
async fn deliver(tx: &mut Tx<'_>, settings: &Settings, c: &mut Card) -> ApiResult<()> {
    if c.send_on.as_deref().is_some_and(|d| *d > *day_in(0)) {
        c.status = "scheduled".into();
        return Ok(());
    }
    send(tx, settings, c).await
}

/// Writes money for gift cards into the shop's money log.
async fn record(
    tx: &mut Tx<'_>,
    c: &Card,
    kind: &str,
    amount: i64,
    method: &str,
    reference: &str,
) -> ApiResult<()> {
    let number = next_number(tx.records, tx.org, "payments").await?;
    let mut v = Map::new();
    for (k, x) in [
        ("number", json!(format!("PAY-{number}"))),
        ("kind", json!(kind)),
        ("orderNumber", json!(c.purchase)),
        ("customerName", json!(c.from_name)),
        ("method", json!(method)),
        ("amount", money::major(amount)),
        ("reference", json!(reference.trim())),
        ("note", json!("Gift card")),
    ] {
        v.insert(k.into(), x);
    }
    tx.create::<Value>("payments", &v, None, true).await?;
    Ok(())
}

/// Money can only be paid with a listed method that is not store credit itself.
fn real_money(records: &Records, org: &str, method: &str) -> ApiResult<()> {
    if method == credit::METHOD {
        return Err(bad_field(
            "method",
            "Gift cards cannot be paid with store credit.",
        ));
    }
    steps::method(records, org, method)
}

/// What the shop sells and how the cards can look.
pub async fn offer(records: &Records, org: &str, settings: &Settings) -> ApiResult<Value> {
    let g = &settings.gifts;
    let mut on = Map::new();
    on.insert("active".into(), json!(true));
    let mut designs = if g.on {
        records.all(org, DESIGNS, &on).await?
    } else {
        vec![]
    };
    designs.sort_by_key(|d| crate::util::int(&d.values, "position"));
    Ok(json!({
        "on": g.on && !settings.page.test, "amounts": g.amounts.iter().map(|a| money::major(*a)).collect::<Vec<_>>(),
        "min": money::major(g.min), "max": money::major(g.max), "days": g.days, "most": g.most,
        "payNote": settings.page.pay_note,
        "designs": designs.iter().map(|d| json!({
            "id": d.id, "name": d.values["name"], "occasion": d.values["occasion"], "colour": d.values["colour"],
            "image": d.values["image"]["id"],
        })).collect::<Vec<_>>(),
    }))
}

/// A shopper buys cards. They are sent once the shop received the money.
pub async fn buy(
    records: &Records,
    org: &str,
    settings: &Settings,
    i: &Input,
    key: &str,
    actor: &Actor,
) -> ApiResult<Value> {
    let g = &settings.gifts;
    if !g.on || settings.page.test {
        return Err(ApiError::not_found("The shop sells no gift cards."));
    }
    let quantity = i.quantity.unwrap_or(1);
    if !(1..=g.most).contains(&quantity) {
        let why = format!("Buy 1 to {} at once.", g.most);
        return Err(bad_field("quantity", why));
    }
    if !sold(g, i.amount.0) {
        return Err(bad_field("amount", "Choose an amount the shop offers."));
    }
    if i.from_email.trim().is_empty() {
        return Err(bad_field("fromEmail", "Enter a full email address."));
    }
    if i.from_name.trim().is_empty() {
        return Err(bad_field("fromName", "Fill this in."));
    }
    // Whoever can pay online gets the way there, here and in the email.
    let pay = (settings.online.on && online::fits(key)).then(|| online::link(org, key));
    let key = &token_hash(key);
    let answer = |c: &Card, n: i64| json!({ "number": c.purchase, "total": money::major(c.amount * n), "payNote": settings.page.pay_note, "online": pay.is_some() });
    let first = doc! { "orgId": org, "key": format!("{key}:1") };
    if let Some(c) = own::some(records, COLL, first, 1).await?.into_iter().next() {
        return Ok(answer(&read(c)?, quantity));
    }
    let open =
        doc! { "orgId": org, "status": "waiting", "fromEmail": i.from_email.trim().to_lowercase() };
    let coll = records.db.collection::<Document>(COLL);
    if coll.count_documents(open).await? >= UNPAID {
        return Err(conflict(
            "Gift cards of yours still wait for their payment. Pay them first.",
        ));
    }
    let total = money::shown(i.amount.0 * quantity, &records.currency(org));
    let c: ApiResult<Card> = in_tx!(records, org, actor, |tx| {
        let one = card(tx, settings, i).await?;
        let number = number(tx).await?;
        let cards = add(
            tx,
            &one,
            &number,
            quantity,
            Some(key),
            "Bought on the shop page",
        )
        .await?;
        if settings.page.emails {
            let letter = Letter {
                kind: "gift-card",
                subject: format!("Your gift card order {number}"),
                name: one.from_name.clone(),
                lines: vec![
                    if pay.is_some() {
                        format!("Thank you. Please pay {total} for {number}.")
                    } else {
                        format!("Thank you. Please pay {total} and name {number}.")
                    },
                    settings.page.pay_note.clone(),
                    format!(
                        "We email the code to {} once we have the money.",
                        one.to_email
                    ),
                ],
                button: pay.clone().map(|url| ("Pay online", url)),
                ..Letter::default()
            };
            letter.send(tx, settings, &one.from_email).await?;
        }
        let team = Letter {
            kind: "team",
            subject: format!("Gift card order {number} for {total}"),
            lines: vec![
                format!("{} ordered it on the shop page.", one.from_name),
                if pay.is_some() {
                    "The code goes out by itself once it is paid online. Record the payment if the money comes another way.".into()
                } else {
                    "Record the payment to send the code.".into()
                },
            ],
            button: Some((
                "Open the gift cards",
                format!("{}/o/{org}/gift-cards", portal_url("ecomm")),
            )),
            ..Letter::default()
        };
        team.send(tx, settings, &settings.page.team_email).await?;
        Ok(cards[0].clone())
    });
    Ok(answer(&c?, quantity))
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Give {
    pub card: Input,
    /// How it was paid, a value of the "Payment methods" list. Empty: the shop gives it for free.
    pub method: String,
    pub reference: String,
}

/// The shop gives cards, or sells them in person.
pub async fn give(records: &Records, org: &str, i: &Give, actor: &Actor) -> ApiResult<Vec<Value>> {
    let settings = Settings::of(records, org).await?;
    let quantity = i.card.quantity.unwrap_or(1);
    if !(1..=50).contains(&quantity) {
        return Err(bad_field("quantity", "Make 1 to 50 at once."));
    }
    let paid = !i.method.is_empty();
    if paid {
        real_money(records, org, &i.method)?;
    }
    if i.card.amount.0.saturating_mul(quantity) > money::MAX {
        return Err(bad_field("amount", "This is too much."));
    }
    in_tx!(records, org, actor, |tx| {
        let mut one = card(tx, &settings, &i.card).await?;
        one.method = paid.then(|| i.method.clone());
        let text = if paid {
            "Sold by the shop"
        } else {
            "Given by the shop"
        };
        let number = number(tx).await?;
        let mut cards = add(tx, &one, &number, quantity, None, text).await?;
        for c in &mut cards {
            deliver(tx, &settings, c).await?;
            keep(tx, c, "waiting").await?;
        }
        if paid {
            let total = one.amount * quantity;
            record(tx, &cards[0], "payment", total, &i.method, &i.reference).await?;
        }
        Ok(cards.iter().map(Card::json).collect::<Vec<_>>())
    })
}

/// Makes cards to print. This answer is the only place that ever has their codes; they work once each card was sold.
pub async fn print(records: &Records, org: &str, i: &Batch, actor: &Actor) -> ApiResult<Value> {
    let settings = Settings::of(records, org).await?;
    let note = clean(&i.note, 200, "note")?;
    if !(1..=TOGETHER).contains(&i.quantity) {
        let why = format!("Print 1 to {TOGETHER} at once.");
        return Err(bad_field("quantity", why));
    }
    if !(1..=money::MAX / TOGETHER).contains(&i.amount.0) {
        let why = "Enter an amount above 0 that a card can have.";
        return Err(bad_field("amount", why));
    }
    let cards: ApiResult<Vec<Value>> = in_tx!(records, org, actor, |tx| {
        let one = blank(tx, &settings, i.amount.0);
        let number = number(tx).await?;
        let mut out = Vec::new();
        let text = match note.as_str() {
            "" => "Made to print".to_owned(),
            note => format!("Made to print: {note}"),
        };
        for mut c in add(tx, &one, &number, i.quantity, None, &text).await? {
            let code = grouped(&coded(org, &mut c));
            c.status = "printed".into();
            c.until = None;
            keep(tx, &c, "waiting").await?;
            out.push(json!({ "id": c.id, "number": c.number, "amount": money::major(c.amount), "code": code }));
        }
        Ok(out)
    });
    Ok(json!({
        "cards": cards?, "shop": crate::notices::shop_name(records, org, &settings).await?, "days": settings.gifts.days,
        "page": settings.page.on.then(|| page_url(org, "/account/credit")),
    }))
}

async fn live(tx: &mut Tx<'_>, id: &str) -> ApiResult<Card> {
    let found = tx
        .find_one(COLL, doc! { "_id": id, "orgId": tx.org })
        .await?;
    read(found.ok_or_else(|| ApiError::not_found(MISSING))?)
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Paid {
    /// A value of the organization's "Payment methods" list.
    pub method: String,
    /// The payment's number at the bank or provider.
    pub reference: String,
}

/// Records the money for a whole purchase; its cards are sent, or wait for their day. A printed card is sold by itself:
/// from now on its code works.
pub async fn pay(
    records: &Records,
    org: &str,
    id: &str,
    i: &Paid,
    actor: &Actor,
) -> ApiResult<Value> {
    real_money(records, org, &i.method)?;
    let settings = Settings::of(records, org).await?;
    let done: ApiResult<()> = in_tx!(records, org, actor, |tx| {
        let mut c = live(tx, id).await?;
        if c.status == "printed" {
            c.status = "active".into();
            c.until = last_day(&settings);
            c.method = Some(i.method.clone());
            c.note(tx, "Sold by the shop");
            keep(tx, &c, "printed").await?;
            return record(tx, &c, "payment", c.amount, &i.method, &i.reference).await;
        }
        let waiting = doc! { "orgId": org, "purchase": &c.purchase, "status": "waiting" };
        let all = tx.find(COLL, waiting, doc! { "_id": 1 }, TOGETHER).await?;
        if c.status != "waiting" {
            return Err(conflict("This gift card does not wait for a payment."));
        }
        let mut total = 0;
        for d in all {
            let mut one: Card = read(d)?;
            total += one.amount;
            one.method = Some(i.method.clone());
            one.note(tx, "Paid");
            deliver(tx, &settings, &mut one).await?;
            keep(tx, &one, "waiting").await?;
        }
        record(tx, &c, "payment", total, &i.method, &i.reference).await
    });
    done?;
    view(records, org, id).await
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Resend {
    /// Another address to send it to.
    pub email: String,
}

/// Emails a card again with a new code; the old one stops working.
pub async fn resend(
    records: &Records,
    org: &str,
    id: &str,
    i: &Resend,
    actor: &Actor,
) -> ApiResult<Value> {
    let settings = Settings::of(records, org).await?;
    let email = i.email.trim().to_lowercase();
    if !email.is_empty() && !is_email(&email) {
        return Err(bad_field("email", "Enter a full email address."));
    }
    let done: ApiResult<()> = in_tx!(records, org, actor, |tx| {
        let mut c = live(tx, id).await?;
        let was = c.status.clone();
        if !["active", "scheduled"].contains(&c.shown()) {
            return Err(conflict("Only a paid card that can be used is sent."));
        }
        if !email.is_empty() {
            c.to_email.clone_from(&email);
        }
        if c.to_email.is_empty() {
            let why = "This card was printed. Say where the new code goes.";
            return Err(bad_field("email", why));
        }
        send(tx, &settings, &mut c).await?;
        keep(tx, &c, &was).await
    });
    done?;
    view(records, org, id).await
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Stop {
    /// Why, for the card's history.
    pub note: String,
    /// How the money was given back; empty when none was.
    pub method: String,
    pub reference: String,
    /// Of a printed card: also the others printed with it that were not sold.
    pub all: bool,
}

fn end(tx: &Tx<'_>, c: &mut Card, note: &str) {
    c.status = "cancelled".into();
    c.hash = None;
    c.note(tx, format!("Cancelled: {note}"));
}

/// Ends a card nobody redeemed, with its money when it was paid.
pub async fn cancel(
    records: &Records,
    org: &str,
    id: &str,
    i: &Stop,
    actor: &Actor,
) -> ApiResult<Value> {
    let note = clean(&i.note, 500, "note")?;
    if note.is_empty() {
        return Err(bad_field("note", "Say why it is cancelled."));
    }
    let back = !i.method.is_empty();
    if back {
        real_money(records, org, &i.method)?;
    }
    let done: ApiResult<()> = in_tx!(records, org, actor, |tx| {
        let mut c = live(tx, id).await?;
        let was = c.status.clone();
        if ["used", "cancelled"].contains(&was.as_str()) {
            return Err(conflict("This gift card cannot be cancelled any more."));
        }
        if back && c.method.is_none() {
            return Err(bad_field("method", "No money was paid for this card."));
        }
        if i.all && was == "printed" {
            let rest = doc! { "orgId": org, "purchase": &c.purchase, "status": "printed", "_id": { "$ne": id } };
            for d in tx.find(COLL, rest, doc! { "_id": 1 }, TOGETHER).await? {
                let mut other: Card = read(d)?;
                end(tx, &mut other, &note);
                keep(tx, &other, "printed").await?;
            }
        }
        end(tx, &mut c, &note);
        if back {
            c.note(tx, "Money given back");
            record(tx, &c, "refund", c.amount, &i.method, &i.reference).await?;
        }
        keep(tx, &c, &was).await
    });
    done?;
    view(records, org, id).await
}

/// A card with the others of its purchase.
pub async fn view(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let found = own::some(records, COLL, doc! { "_id": id, "orgId": org }, 1).await?;
    let found = found.into_iter().next();
    let c: Card = read(found.ok_or_else(|| ApiError::not_found(MISSING))?)?;
    let others = doc! { "orgId": org, "purchase": &c.purchase, "_id": { "$ne": id } };
    let others = own::some(records, COLL, others, TOGETHER).await?;
    let mut out = c.json();
    out["others"] = others
        .into_iter()
        .map(|d| {
            read::<Card>(d).map(|c| json!({ "id": c.id, "number": c.number, "status": c.shown() }))
        })
        .collect::<ApiResult<Value>>()?;
    if let Some(d) = &c.design {
        let design = tx::read(records, org, DESIGNS, d, "").await.ok();
        out["designName"] = design.map_or(Value::Null, |d| d.values()["name"].clone());
    }
    Ok(out)
}

/// The cards, and what they come to.
pub async fn list(records: &Records, org: &str, q: &Find) -> ApiResult<Value> {
    let mut filter = doc! { "orgId": org };
    let today = day_in(0);
    if let Some(status) = q.status(&STATUSES)? {
        if status == "expired" {
            filter.extend(doc! { "status": "active", "until": { "$lt": &today } });
        } else {
            filter.insert("status", status);
        }
        if status == "active" {
            // None sorts before every day, so it is asked for by itself.
            filter.insert(
                "$nor",
                vec![doc! { "until": { "$type": "string", "$lt": &today } }],
            );
        }
    }
    if !q.customer.is_empty() {
        filter.insert("customer", &q.customer);
    }
    q.words(
        &mut filter,
        &[
            "number",
            "toName",
            "toEmail",
            "fromName",
            "fromEmail",
            "last4",
        ],
    );
    let newest = doc! { "createdAt": -1, "number": 1 };
    let (items, total) = q.of::<Card>(records, COLL, filter, newest).await?;
    let late = doc! { "$and": [{ "$eq": ["$status", "active"] }, { "$eq": [{ "$type": "$until" }, "string"] }, { "$lt": ["$until", &today] }] };
    let sums = rows(records, COLL, vec![
        doc! { "$match": { "orgId": org } },
        doc! { "$group": { "_id": { "$cond": [late, "expired", "$status"] }, "n": { "$sum": 1_i64 }, "amount": { "$sum": "$amount" } } },
    ])
    .await?;
    let mut figures = Map::new();
    for status in STATUSES {
        let d = sums.iter().find(|d| d.get_str("_id") == Ok(status));
        let of = |k: &str| d.map_or(0, |d| whole(d, k));
        figures.insert(
            status.into(),
            json!({ "count": of("n"), "amount": money::major(of("amount")) }),
        );
    }
    Ok(json!({
        "items": items.iter().map(Card::json).collect::<Vec<_>>(), "total": total, "figures": figures,
        "on": Settings::of(records, org).await?.gifts.on,
    }))
}

/// Counts a try and refuses the sixth in an hour, right or wrong.
async fn counted(records: &Records, org: &str, customer: &str) -> ApiResult<String> {
    let tries = records.db.collection::<Document>(WRONG);
    let id = format!("{org}:{customer}");
    let over = doc! { "_id": &id, "until": { "$lte": DateTime::now() } };
    tries.delete_one(over).await?;
    let more = doc! { "$inc": { "n": 1_i64 }, "$setOnInsert": { "orgId": org, "until": from_now(3_600_000) } };
    let now = tries
        .find_one_and_update(doc! { "_id": &id }, more)
        .upsert(true)
        .return_document(ReturnDocument::After)
        .await?;
    if now.map_or(0, |d| whole(&d, "n")) > TRIES {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many codes were tried. Try again in an hour.",
        ));
    }
    Ok(id)
}

/// Turns a card into the store credit of `c`.
pub async fn redeem(
    records: &Records,
    org: &str,
    c: &Stored,
    code: &str,
    actor: &Actor,
) -> ApiResult<Value> {
    let tries = counted(records, org, c.id()).await?;
    let wrong = || bad_field("code", "This code cannot be redeemed. Check it once more.");
    if plain(code).len() != LENGTH {
        return Err(wrong());
    }
    let code = hash(org, code);
    let done: ApiResult<(i64, i64)> = in_tx!(records, org, actor, |tx| {
        let one = doc! { "orgId": org, "hash": &code, "status": "active" };
        let found = tx.find_one(COLL, one).await?.ok_or_else(wrong)?;
        let mut card: Card = read(found)?;
        if card.shown() == "expired" {
            let until = card.until.clone().unwrap_or_default();
            return Err(bad_field(
                "code",
                format!("This card could be redeemed until {until}."),
            ));
        }
        card.status = "used".into();
        card.customer = Some(c.id().to_owned());
        card.customer_name = opt(c.values(), "name").map(str::to_owned);
        card.note(tx, format!("Redeemed by {}", s(c.values(), "name")));
        keep(tx, &card, "active").await?;
        let why = credit::Why {
            kind: "gift-card",
            order: Some(&card.number),
            note: "A gift card was redeemed",
        };
        let balance = credit::give(tx, c.id(), card.amount, &why, None).await?;
        Ok((card.amount, balance))
    });
    let (amount, balance) = done?;
    let coll = records.db.collection::<Document>(WRONG);
    coll.delete_one(doc! { "_id": tries }).await?;
    Ok(json!({ "amount": money::major(amount), "credit": money::major(balance) }))
}

/// Sends, on a clock, the cards whose day has come.
pub async fn sweep(records: Records) -> Result<(), String> {
    let due = doc! { "status": "scheduled", "sendOn": { "$lte": day_in(0) } };
    let found = own::some(&records, COLL, due, 1000)
        .await
        .map_err(|e| e.message)?;
    let clock = Actor::person(credit::CLOCK);
    let mut failed = None;
    for d in found {
        let (Ok(org), Ok(id)) = (d.get_str("orgId"), d.get_str("_id")) else {
            continue;
        };
        let done: ApiResult<()> = async {
            let settings = Settings::of(&records, org).await?;
            in_tx!(&records, org, &clock, |tx| {
                let mut c = live(tx, id).await?;
                if c.status != "scheduled" {
                    return Ok(());
                }
                send(tx, &settings, &mut c).await?;
                keep(tx, &c, "scheduled").await
            })
        }
        .await;
        if let Err(e) = done {
            failed = Some(format!("{org}: {}", e.message));
        }
    }
    let paid = online::sweep(&records).await;
    failed.map_or(paid, Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_codes_as_people_type_them() {
        let code = random_code(LENGTH);
        let typed = grouped(&code);
        assert_eq!(typed.len(), 19);
        assert_eq!(plain(&format!(" {} ", typed.to_lowercase())), code);
        assert_eq!(hash("acme", &typed), hash("acme", &code));
        assert_ne!(hash("acme", &code), hash("other", &code));
    }

    #[test]
    fn sells_listed_amounts_and_those_between() {
        let mut g = Gifts::default();
        assert!(sold(&g, 50_000) && sold(&g, 12_345) && !sold(&g, 9_999));
        (g.min, g.max) = (0, 0);
        assert!(sold(&g, 50_000) && !sold(&g, 12_345) && !sold(&g, 0));
    }
}
