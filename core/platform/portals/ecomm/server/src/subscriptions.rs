//! Subscribe and save: a signed-in shopper gets a variant again every few weeks, a little cheaper. When its day has come
//! the shop either places the order by itself, paid at the door, or writes that it is time to order.
//!
//! The subscription moves on to its next day in the transaction that places the order (or queues the email). Two
//! servers that look at the same moment therefore order once: the second one finds a subscription that is not due.

use crate::accounts::email_of;
use crate::credit::CLOCK;
use crate::in_tx;
use crate::money;
use crate::notices::{Letter, page_url};
use crate::orders::{Address, Event};
use crate::own::{self, Find, read};
use crate::products::{self, Subscribe, Variant};
use crate::settings::Settings;
use crate::stock::called;
use crate::store::checkout::{self, Again};
use crate::tx::{self, Stored, Tx};
use crate::util::{clean, conflict, from_now, iso, new_id, now_iso, now_ms, plural, s};
use crate::{customers, phones, store};
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::token_hash;
use portal_engine::records::{Actor, Records};
use portal_engine::values::FieldErrors;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const COLL: &str = "_shop_subscriptions";
const MISSING: &str = "This subscription is no longer there.";
const NOT_DUE: &str = "This subscription is not due any more.";
const DAY: i64 = 86_400_000;
/// Orders that could not be placed one after the other, until the subscription pauses.
const MOST_FAILURES: i64 = 3;
/// Subscriptions one shopper has at once.
const MOST: u64 = 30;
/// The most that one run of the clock handles for an organization.
const BATCH: i64 = 200;
const STATUSES: [&str; 4] = ["active", "paused", "cancelled", "failing"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum How {
    /// The shop places the order, which is paid when it arrives.
    Delivery,
    /// The shop places the order and asks for its online payment; unpaid, it is cancelled again.
    Online,
    /// The shop writes that it is time to order.
    #[default]
    Remind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Subscription {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    customer: String,
    name: String,
    email: String,
    phone: String,
    product: String,
    variant: String,
    /// What it was called when it was subscribed to.
    title: String,
    quantity: i64,
    weeks: i64,
    /// What is taken off, as it was promised when the shopper subscribed.
    percent: i64,
    how: How,
    /// `active`, `paused` or `cancelled`.
    status: String,
    delivery: Address,
    next_at: Option<DateTime>,
    last_at: Option<DateTime>,
    /// The number of the newest order.
    order: Option<String>,
    runs: i64,
    failures: i64,
    events: Vec<Event>,
    created_at: DateTime,
    /// Customer and variant while it is not cancelled: nobody subscribes to the same thing twice.
    live: Option<String>,
}

/// The subscription an order belongs to. `due`: the day the shop orders for by itself; None when the shopper orders.
#[derive(Debug, Clone)]
pub struct Cycle {
    pub id: String,
    pub due: Option<DateTime>,
}

/// What a subscription takes off one variant.
#[derive(Debug, Clone)]
pub struct Off {
    pub id: String,
    pub variant: String,
    pub percent: i64,
}

impl Off {
    /// The price of one piece.
    pub fn price(&self, full: i64) -> i64 {
        cheaper(full, self.percent)
    }
}

fn cheaper(full: i64, percent: i64) -> i64 {
    full - money::mul_div(full, percent, 100)
}

/// How often a product can come and what that takes off, or None when it cannot be subscribed to.
pub fn offer(settings: &Settings, p: &Subscribe) -> Option<(Vec<i64>, i64)> {
    let shop = &settings.subscriptions;
    let on = shop.on && settings.accounts.on && !settings.page.test && p.on;
    let weeks = if p.weeks.is_empty() {
        shop.weeks.clone()
    } else {
        p.weeks.clone()
    };
    on.then(|| (weeks, p.percent.unwrap_or(shop.percent)))
}

impl Subscription {
    fn due(&self) -> bool {
        self.status == "active" && self.next_at.is_some_and(|at| at <= DateTime::now())
    }

    /// The day after the one it was due: from that one, so that a late run does not move every later one.
    fn following(&self) -> DateTime {
        let weeks = self.weeks * 7 * DAY;
        let from = self.next_at.map_or_else(now_ms, DateTime::timestamp_millis);
        if from + weeks > now_ms() {
            DateTime::from_millis(from + weeks)
        } else {
            from_now(weeks)
        }
    }

    fn event(&mut self, by: &str, kind: &str, text: &str, note: &str) {
        self.events.push(Event {
            at: now_iso(),
            kind: kind.to_owned(),
            text: text.to_owned(),
            note: note.chars().take(500).collect(),
            by: by.to_owned(),
        });
        let many = self.events.len().saturating_sub(50);
        self.events.drain(..many);
    }

    fn json(&self) -> Value {
        json!({
            "id": self.id, "customer": self.customer, "name": self.name, "email": self.email, "phone": self.phone,
            "product": self.product, "variant": self.variant, "title": self.title, "quantity": self.quantity,
            "weeks": self.weeks, "percent": self.percent, "how": self.how, "status": self.status,
            "delivery": self.delivery, "nextAt": self.next_at.map(iso), "lastAt": self.last_at.map(iso),
            "order": self.order, "runs": self.runs, "failures": self.failures, "events": self.events,
            "createdAt": iso(self.created_at),
        })
    }

    async fn of(tx: &mut Tx<'_>, id: &str) -> ApiResult<Self> {
        let one = doc! { "_id": id, "orgId": tx.org };
        let found = tx.find_one(COLL, one).await?;
        read(found.ok_or_else(|| ApiError::not_found(MISSING))?)
    }

    async fn save(&self, tx: &mut Tx<'_>) -> ApiResult<()> {
        let mut set = own::write(self)?;
        set.remove("_id");
        let one = doc! { "_id": &self.id, "orgId": &self.org_id };
        tx.update(COLL, one, doc! { "$set": set }).await?;
        Ok(())
    }

    /// Writes to the shopper about it.
    async fn tell(
        &self,
        tx: &mut Tx<'_>,
        settings: &Settings,
        subject: &str,
        lines: Vec<String>,
        button: &'static str,
    ) -> ApiResult<()> {
        let letter = Letter {
            kind: "subscription",
            subject: subject.to_owned(),
            name: self.name.clone(),
            lines,
            button: Some((button, page_url(tx.org, "/account/subscriptions"))),
            ..Letter::default()
        };
        letter.send(tx, settings, &self.email).await
    }

    fn what(&self) -> String {
        format!("{} x {}", self.quantity, self.title)
    }
}

async fn one(records: &Records, filter: Document) -> ApiResult<Subscription> {
    let found = own::some(records, COLL, filter, 1).await?;
    read(
        found
            .into_iter()
            .next()
            .ok_or_else(|| ApiError::not_found(MISSING))?,
    )
}

/* ------------------------------ what it is worth --------------------------- */

/// What the active subscription `id` of the signed-in shopper takes off. An old link gives nothing, and is no mistake.
pub async fn off(
    records: &Records,
    org: &str,
    settings: &Settings,
    who: Option<&Stored>,
    id: &str,
) -> ApiResult<Option<Off>> {
    let Some(who) = who.filter(|_| settings.subscriptions.on && !id.is_empty()) else {
        return Ok(None);
    };
    let filter = doc! { "_id": id, "orgId": org, "customer": who.id(), "status": "active" };
    let found = own::some(records, COLL, filter, 1).await?;
    let Some(d) = found.into_iter().next() else {
        return Ok(None);
    };
    let s: Subscription = read(d)?;
    Ok(Some(Off {
        id: s.id,
        variant: s.variant,
        percent: s.percent,
    }))
}

/// An order of a subscription was placed: in its transaction, the subscription moves on to the next day.
pub async fn ordered(tx: &mut Tx<'_>, cycle: &Cycle, number: &str) -> ApiResult<()> {
    let mut sub = Subscription::of(tx, &cycle.id).await?;
    if sub.order.as_deref() == Some(number) {
        return Ok(());
    }
    if sub.status != "active" || cycle.due.is_some_and(|due| sub.next_at != Some(due)) {
        return Err(conflict(NOT_DUE));
    }
    if cycle.due.is_none() {
        // Whoever orders by hand waits a whole round for the next one.
        sub.next_at = None;
    }
    sub.next_at = Some(sub.following());
    sub.order = Some(number.to_owned());
    sub.last_at = Some(DateTime::now());
    sub.runs += 1;
    if sub.how != How::Online || cycle.due.is_none() {
        // An order that is still to be paid proves nothing yet.
        sub.failures = 0;
    }
    let by = tx.actor.email.clone();
    sub.event(&by, "ordered", "Ordered", number);
    sub.save(tx).await
}

/// The order the shop placed for a subscription was paid online.
pub async fn paid(tx: &mut Tx<'_>, id: &str) -> ApiResult<()> {
    let one = doc! { "_id": id, "orgId": tx.org, "failures": { "$gt": 0 } };
    tx.update(COLL, one, doc! { "$set": { "failures": 0_i64 } })
        .await?;
    Ok(())
}

/// Nobody paid the order `number` of a subscription that is paid online each time. After a few of them, or when the very
/// first one was not paid, it pauses.
pub async fn unpaid(tx: &mut Tx<'_>, id: &str, number: &str, settings: &Settings) -> ApiResult<()> {
    let one = doc! { "_id": id, "orgId": tx.org };
    let Some(d) = tx.find_one(COLL, one).await? else {
        return Ok(());
    };
    let mut sub: Subscription = read(d)?;
    if sub.how != How::Online || sub.order.as_deref() != Some(number) {
        return Ok(());
    }
    sub.failures += 1;
    let by = tx.actor.email.clone();
    sub.event(&by, "failed", "Not paid in time", number);
    let mut lines = vec![format!(
        "Your order {number} was not paid in time, so we cancelled it."
    )];
    if sub.status == "active" && (sub.runs <= 1 || sub.failures >= MOST_FAILURES) {
        sub.status = "paused".into();
        sub.event(CLOCK, "paused", "Paused", "");
        lines.push("Your subscription is paused until you let it go on.".into());
    }
    let subject = format!("Your order {number} was not paid");
    sub.tell(tx, settings, &subject, lines, "See your subscriptions")
        .await?;
    sub.save(tx).await
}

/* -------------------------------- the shopper ------------------------------ */

/// What a shopper subscribes to.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Input {
    pub variant: String,
    pub quantity: i64,
    pub weeks: i64,
    pub how: How,
    pub name: String,
    pub phone: String,
    pub delivery: Address,
    /// What the phone number was proven with, where the shop wants that for paying at the door.
    pub key: String,
}

/// What becomes of a subscription.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum What {
    /// Keep what is sent with it.
    #[default]
    Save,
    Pause,
    Resume,
    /// Leave the next one out.
    Skip,
    Cancel,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Change {
    /// save, pause, resume, skip (the next one) or cancel (for good).
    pub what: What,
    /// With save; what is left out stays as it is.
    pub quantity: Option<i64>,
    pub weeks: Option<i64>,
    pub how: Option<How>,
    pub phone: Option<String>,
    pub delivery: Option<Address>,
}

fn complete(a: &Address, errors: &mut FieldErrors) {
    for (k, t) in [
        ("line1", &a.line1),
        ("city", &a.city),
        ("country", &a.country),
    ] {
        if t.trim().is_empty() {
            errors.insert(format!("delivery.{k}"), "Fill this in.".into());
        }
    }
}

/// What is wrong with how many and how often.
fn fits(
    settings: &Settings,
    v: Option<&Variant>,
    weeks: &[i64],
    sub: (i64, i64, How),
    errors: &mut FieldErrors,
) {
    let (quantity, every, how) = sub;
    let (least, most) = v.map_or((1, settings.max_per_line), |v| {
        v.per_order(settings.max_per_line)
    });
    if !(least..=most).contains(&quantity) {
        errors.insert("quantity".into(), format!("Choose {least} to {most}."));
    }
    if !weeks.contains(&every) {
        errors.insert("weeks".into(), "Choose how often it comes.".into());
    }
    if how == How::Online && !settings.online.on {
        let why = "The shop takes no online payments now.";
        errors.insert("how".into(), why.into());
    }
    if how == How::Delivery && !settings.page.cod {
        let why = "The shop cannot order for you: nobody can pay at the door now.";
        errors.insert("how".into(), why.into());
    }
}

fn no_problem(errors: FieldErrors) -> ApiResult<()> {
    if errors.is_empty() {
        Ok(())
    } else {
        Err(ApiError::invalid(errors))
    }
}

/// The product on sale with this variant, and what subscribing to it gives.
async fn offered(
    tx: &mut Tx<'_>,
    settings: &Settings,
    variant: &str,
) -> ApiResult<Option<(Stored, Variant, Vec<i64>, i64)>> {
    let Some((p, v)) = products::by_variant(tx, variant).await? else {
        return Ok(None);
    };
    let on = s(p.values(), "status") == "active" && v.active;
    let offer = offer(settings, &p.detail::<products::Detail>()?.subscribe).filter(|_| on);
    Ok(offer.map(|(weeks, percent)| (p, v, weeks, percent)))
}

/// The number of who pays at the door; the shop may want it proven first.
async fn at_the_door(
    records: &Records,
    org: &str,
    settings: &Settings,
    phone: &str,
    key: &str,
) -> ApiResult<String> {
    let whole = phones::whole(phone, settings);
    if settings.online.code.is_empty() {
        return Ok(whole.unwrap_or_else(|_| phone.to_owned()));
    }
    let whole = whole?;
    phones::confirmed(records, org, &whole, &token_hash(key)).await?;
    Ok(whole)
}

const NOT_OFFERED: &str = "The shop does not offer this as a subscription.";

/// Subscribes a shopper. When the shop orders by itself the first order is placed now, or there is no subscription.
pub async fn create(
    records: &Records,
    org: &str,
    settings: &Settings,
    who: &Stored,
    input: &Input,
) -> ApiResult<Value> {
    let by = store::shopper();
    let name = clean(&input.name, 120, "name")?;
    let mut phone = clean(&input.phone, 40, "phone")?;
    if input.how == How::Delivery {
        phone = at_the_door(records, org, settings, &phone, &input.key).await?;
    }
    let delivery = input.delivery.cleaned("delivery")?;
    let mine = doc! { "orgId": org, "customer": who.id(), "live": { "$type": "string" } };
    let has = records.db.collection::<Document>(COLL);
    if has.count_documents(mine).await? >= MOST {
        let why = format!("Keep at most {MOST} subscriptions. Cancel one first.");
        return Err(conflict(why));
    }
    let id = new_id();
    let made: ApiResult<()> = in_tx!(records, org, &by, |tx| {
        let found = offered(tx, settings, &input.variant).await?;
        let Some((p, v, weeks, percent)) = found else {
            return Err(conflict(NOT_OFFERED));
        };
        let mut errors = FieldErrors::new();
        let asked = (input.quantity, input.weeks, input.how);
        fits(settings, Some(&v), &weeks, asked, &mut errors);
        for (k, t) in [("name", &name), ("phone", &phone)] {
            if t.is_empty() {
                errors.insert(k.into(), "Fill this in.".into());
            }
        }
        complete(&delivery, &mut errors);
        no_problem(errors)?;
        let live = format!("{}:{}", who.id(), v.id);
        let same = doc! { "orgId": org, "live": &live };
        if tx.find_one(COLL, same).await?.is_some() {
            let why = "You already have a subscription for this. Change it under Subscriptions in your account.";
            return Err(conflict(why));
        }
        let now = input.how != How::Remind;
        let mut sub = Subscription {
            id: id.clone(),
            org_id: org.to_owned(),
            customer: who.id().to_owned(),
            name: name.clone(),
            email: email_of(who).to_owned(),
            phone: phone.clone(),
            product: p.id().to_owned(),
            variant: v.id.clone(),
            title: called(p.values(), &v),
            quantity: input.quantity,
            weeks: input.weeks,
            percent,
            how: input.how,
            status: "active".into(),
            delivery: delivery.clone(),
            next_at: Some(from_now(if now { 0 } else { input.weeks * 7 * DAY })),
            last_at: None,
            order: None,
            runs: 0,
            failures: 0,
            events: vec![],
            created_at: DateTime::now(),
            live: Some(live),
        };
        sub.event(&by.email, "created", "Subscribed", "");
        tx.insert(COLL, own::write(&sub)?).await
    });
    made?;
    let this = doc! { "_id": &id, "orgId": org };
    if input.how != How::Remind
        && let Err(e) = order(records, org, settings, &one(records, this.clone()).await?).await
    {
        // The clock of a server may have been faster: then there is an order, and all is well.
        let mut none = this.clone();
        none.insert("order", Bson::Null);
        if has.delete_one(none).await?.deleted_count == 1 {
            return Err(e);
        }
    }
    shown(records, org, settings, &one(records, this).await?).await
}

/// A subscription as its shopper sees it: with what it costs now, and whether the shop still has it.
async fn shown(
    records: &Records,
    org: &str,
    settings: &Settings,
    sub: &Subscription,
) -> ApiResult<Value> {
    let nobody = Actor::person("");
    // Read in a transaction that is never committed.
    let mut tx = Tx::begin(records, org, &nobody).await?;
    let found = products::by_variant(&mut tx, &sub.variant).await?;
    let mut out = sub.json();
    let on = found.filter(|(p, v)| s(p.values(), "status") == "active" && v.active);
    let offered = offered(&mut tx, settings, &sub.variant).await?;
    let (least, most) = on.as_ref().map_or((1, settings.max_per_line), |(_, v)| {
        v.per_order(settings.max_per_line)
    });
    for (k, v) in [
        ("offered", json!(offered.map(|o| o.2).unwrap_or_default())),
        ("least", json!(least)),
        ("most", json!(most)),
        ("gone", json!(on.is_none())),
        (
            "price",
            json!(
                on.as_ref()
                    .map(|(_, v)| money::major(cheaper(v.price, sub.percent)))
            ),
        ),
        (
            "image",
            json!(
                on.as_ref()
                    .and_then(|(p, v)| products::photo(p.values(), v))
            ),
        ),
        (
            "slug",
            json!(on.as_ref().map(|(p, _)| s(p.values(), "slug"))),
        ),
    ] {
        out[k] = v;
    }
    // Who works at the shop is nobody's business.
    if let Some(o) = out.as_object_mut() {
        o.remove("customer");
        o.remove("failures");
    }
    for e in out["events"].as_array_mut().into_iter().flatten() {
        e["by"] = json!("");
    }
    Ok(out)
}

/// What a shopper subscribed to, what comes next first and the cancelled ones last.
pub async fn mine(
    records: &Records,
    org: &str,
    settings: &Settings,
    who: &Stored,
) -> ApiResult<Value> {
    let q = Find {
        page_size: Some(100),
        ..Find::default()
    };
    let filter = doc! { "orgId": org, "customer": who.id() };
    let sort = doc! { "status": 1, "nextAt": 1, "_id": 1 };
    let (mut found, _) = q.of::<Subscription>(records, COLL, filter, sort).await?;
    found.sort_by_key(|s| s.status == "cancelled");
    let mut items = Vec::new();
    for sub in &found {
        items.push(shown(records, org, settings, sub).await?);
    }
    Ok(
        json!({ "items": items, "on": settings.subscriptions.on, "delivery": settings.page.cod, "online": settings.online.on }),
    )
}

/// Changes a subscription. `who`: the shopper, who reaches only their own, with the key of a phone number they proved; None
/// for the shop's staff, whose change the shopper gets an email about.
pub async fn change(
    records: &Records,
    org: &str,
    who: Option<(&Stored, &str)>,
    id: &str,
    c: &Change,
    actor: &Actor,
) -> ApiResult<Value> {
    let settings = Settings::of(records, org).await?;
    let saved: ApiResult<Subscription> = in_tx!(records, org, actor, |tx| {
        let mut sub = Subscription::of(tx, id).await?;
        if who.is_some_and(|(w, _)| w.id() != sub.customer) {
            return Err(ApiError::not_found(MISSING));
        }
        if sub.status == "cancelled" {
            return Err(conflict("This subscription was cancelled."));
        }
        let before = (sub.how, sub.phone.clone());
        let (kind, text) = apply(tx, &settings, &mut sub, c).await?;
        if let Some((_, key)) = who
            && sub.how == How::Delivery
            && (sub.how, &sub.phone) != (before.0, &before.1)
        {
            sub.phone = at_the_door(records, org, &settings, &sub.phone, key).await?;
        }
        sub.event(&actor.email, kind, text, "");
        sub.save(tx).await?;
        if who.is_none() {
            let lines = vec![format!("{}: {}.", sub.what(), text.to_lowercase())];
            let subject = "The shop changed your subscription";
            sub.tell(tx, &settings, subject, lines, "See your subscriptions")
                .await?;
        }
        Ok(sub)
    });
    let sub = saved?;
    if who.is_some() {
        shown(records, org, &settings, &sub).await
    } else {
        Ok(sub.json())
    }
}

/// Does what `c` says; the kind and the words of its event.
async fn apply(
    tx: &mut Tx<'_>,
    settings: &Settings,
    sub: &mut Subscription,
    c: &Change,
) -> ApiResult<(&'static str, &'static str)> {
    let offered = offered(tx, settings, &sub.variant).await?;
    Ok(match c.what {
        What::Save => {
            let mut errors = FieldErrors::new();
            sub.quantity = c.quantity.unwrap_or(sub.quantity);
            let before = sub.weeks;
            sub.weeks = c.weeks.unwrap_or(sub.weeks);
            sub.how = c.how.unwrap_or(sub.how);
            if let Some(phone) = &c.phone {
                sub.phone = clean(phone, 40, "phone")?;
            }
            if let Some(a) = &c.delivery {
                sub.delivery = a.cleaned("delivery")?;
            }
            // What was agreed stays possible, also when the shop offers other weeks now.
            let mut weeks = offered.as_ref().map(|o| o.2.clone()).unwrap_or_default();
            weeks.push(before);
            let asked = (sub.quantity, sub.weeks, sub.how);
            fits(
                settings,
                offered.as_ref().map(|o| &o.1),
                &weeks,
                asked,
                &mut errors,
            );
            if sub.phone.is_empty() {
                errors.insert("phone".into(), "Fill this in.".into());
            }
            complete(&sub.delivery, &mut errors);
            no_problem(errors)?;
            ("changed", "Changed")
        }
        What::Pause => {
            if sub.status != "active" {
                return Err(conflict("This subscription is paused already."));
            }
            sub.status = "paused".into();
            ("paused", "Paused")
        }
        What::Resume => {
            if sub.status != "paused" {
                return Err(conflict("This subscription is not paused."));
            }
            if offered.is_none() {
                return Err(conflict(NOT_OFFERED));
            }
            sub.status = "active".into();
            sub.failures = 0;
            // Not at this moment: there is a day to skip it or to change the address.
            if sub.next_at.is_none_or(|at| at < from_now(DAY)) {
                sub.next_at = Some(from_now(DAY));
            }
            ("resumed", "Goes on")
        }
        What::Skip => {
            if sub.status != "active" {
                return Err(conflict(
                    "Only an active subscription has a next one to skip.",
                ));
            }
            sub.next_at = Some(sub.following());
            ("skipped", "The next one was skipped")
        }
        What::Cancel => {
            sub.status = "cancelled".into();
            (sub.next_at, sub.live) = (None, None);
            ("cancelled", "Cancelled")
        }
    })
}

/* ---------------------------------- the desk ------------------------------- */

/// Every subscription, what comes next first, with how many there are of each kind.
pub async fn list(records: &Records, org: &str, q: &Find) -> ApiResult<Value> {
    let with = |status: &str| {
        if status == "failing" {
            doc! { "orgId": org, "failures": { "$gt": 0 }, "status": { "$ne": "cancelled" } }
        } else {
            doc! { "orgId": org, "status": status }
        }
    };
    let mut filter = match q.status(&STATUSES)? {
        Some(status) => with(status),
        None => doc! { "orgId": org },
    };
    if !q.customer.is_empty() {
        filter.insert("customer", &q.customer);
    }
    q.words(&mut filter, &["email", "name", "title", "order"]);
    let sort = doc! { "status": 1, "nextAt": 1, "_id": 1 };
    let (items, total) = q.of::<Subscription>(records, COLL, filter, sort).await?;
    let all = records.db.collection::<Document>(COLL);
    let mut soon = with("active");
    soon.insert("nextAt", doc! { "$lte": from_now(7 * DAY) });
    let settings = Settings::of(records, org).await?;
    Ok(json!({
        "items": items.iter().map(Subscription::json).collect::<Vec<_>>(), "total": total,
        "active": all.count_documents(with("active")).await?, "paused": all.count_documents(with("paused")).await?,
        "failing": all.count_documents(with("failing")).await?, "soon": all.count_documents(soon).await?,
        "on": settings.subscriptions.on,
    }))
}

pub async fn view(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    Ok(one(records, doc! { "_id": id, "orgId": org }).await?.json())
}

/* ---------------------------------- the clock ------------------------------ */

/// Places the order a subscription is due for.
async fn order(
    records: &Records,
    org: &str,
    settings: &Settings,
    sub: &Subscription,
) -> ApiResult<()> {
    let nobody = Actor::person("");
    let found = {
        let mut tx = Tx::begin(records, org, &nobody).await?;
        offered(&mut tx, settings, &sub.variant).await?
    };
    if found.is_none() {
        return Err(conflict(NOT_OFFERED));
    }
    let missing = "The account of this subscription is no longer there.";
    let who = tx::read(records, org, customers::MODULE, &sub.customer, missing).await?;
    let again = Again {
        cycle: Cycle {
            id: sub.id.clone(),
            due: sub.next_at,
        },
        off: Off {
            id: sub.id.clone(),
            variant: sub.variant.clone(),
            percent: sub.percent,
        },
        quantity: sub.quantity,
        name: sub.name.clone(),
        phone: sub.phone.clone(),
        delivery: sub.delivery.clone(),
        online: sub.how == How::Online,
    };
    checkout::again(records, org, settings, &who, again).await
}

/// What went wrong in words for the shopper: the problem of a field, or the message.
fn reason(e: &ApiError) -> String {
    let field = e
        .extra
        .as_ref()
        .and_then(|x| x.1.as_object()?.values().next());
    let field = field.and_then(Value::as_str);
    field.unwrap_or(&e.message).to_owned()
}

/// The order of `seen` could not be placed: tries again tomorrow, or pauses and says why.
async fn failed(
    records: &Records,
    org: &str,
    settings: &Settings,
    seen: &Subscription,
    why: &str,
) -> ApiResult<()> {
    let by = Actor::person(CLOCK);
    in_tx!(records, org, &by, |tx| {
        let mut sub = Subscription::of(tx, &seen.id).await?;
        if !sub.due() || sub.next_at != seen.next_at {
            // Another server placed the order, or the shopper changed something meanwhile.
            return Ok(());
        }
        sub.failures += 1;
        sub.event(CLOCK, "failed", "Could not be ordered", why);
        if sub.failures >= MOST_FAILURES || why == NOT_OFFERED {
            sub.status = "paused".into();
            sub.event(CLOCK, "paused", "Paused", "");
            let lines = vec![
                format!("We could not order {} for you: {why}", sub.what()),
                "Your subscription is paused until you let it go on.".into(),
            ];
            let subject = "Your subscription is paused";
            sub.tell(tx, settings, subject, lines, "See your subscriptions")
                .await?;
        } else {
            sub.next_at = Some(from_now(DAY));
        }
        sub.save(tx).await
    })
}

/// Writes that it is time to order, once for every day.
async fn remind(
    records: &Records,
    org: &str,
    settings: &Settings,
    seen: &Subscription,
) -> ApiResult<()> {
    let by = Actor::person(CLOCK);
    in_tx!(records, org, &by, |tx| {
        let mut sub = Subscription::of(tx, &seen.id).await?;
        if !sub.due() || sub.next_at != seen.next_at {
            return Ok(());
        }
        sub.next_at = Some(sub.following());
        sub.event(CLOCK, "reminded", "Reminded", "");
        let every = plural(sub.weeks, "week", "weeks");
        let lines = vec![
            format!("You wanted to get {} every {every}.", sub.what()),
            format!("Order it from your account and get {}% off.", sub.percent),
        ];
        let subject = format!("Time for your next {}", sub.title);
        sub.tell(tx, settings, &subject, lines, "Order it now")
            .await?;
        sub.save(tx).await
    })
}

/// Handles, on a clock, every subscription whose day has come. A shop that is closed or only tried out waits.
pub async fn sweep(records: Records) -> Result<(), String> {
    own::every_shop(&records, |r, org| Box::pin(run(r, org))).await
}

async fn run(records: &Records, org: &str) -> ApiResult<()> {
    let settings = Settings::of(records, org).await?;
    let on = settings.subscriptions.on && settings.accounts.on && settings.open;
    if !on || !settings.page.on || settings.page.test {
        return Ok(());
    }
    let due = doc! { "orgId": org, "status": "active", "nextAt": { "$lte": DateTime::now() } };
    for d in own::some(records, COLL, due, BATCH).await? {
        let sub: Subscription = read(d)?;
        if sub.how == How::Remind {
            remind(records, org, &settings, &sub).await?;
        } else if let Err(e) = order(records, org, &settings, &sub).await {
            if e.status.is_server_error() {
                return Err(e);
            }
            failed(records, org, &settings, &sub, &reason(&e)).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_is_offered() {
        let mut settings = Settings::default();
        let mut p = Subscribe {
            on: true,
            ..Subscribe::default()
        };
        assert_eq!(offer(&settings, &p), None);
        (settings.subscriptions.on, settings.accounts.on) = (true, true);
        assert_eq!(offer(&settings, &p), Some((vec![2, 4, 8], 10)));
        (p.weeks, p.percent) = (vec![1], Some(0));
        assert_eq!(offer(&settings, &p), Some((vec![1], 0)));
        p.on = false;
        assert_eq!(offer(&settings, &p), None);
        assert_eq!(cheaper(999, 10), 899);
    }
}
