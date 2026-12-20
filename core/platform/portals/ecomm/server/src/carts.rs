//! Carts nobody ordered: kept when a shopper is signed in or typed their email at the checkout, one per address. The
//! shop reminds by itself as often as its settings say; whoever says stop is never written to again.

use crate::in_tx;
use crate::money;
use crate::notices::{Letter, page_url};
use crate::own::{self, Find, read, rows, whole};
use crate::products;
use crate::settings::Settings;
use crate::stock::called;
use crate::tx::{Stored, Tx};
use crate::util::{conflict, from_now, iso, new_id, s, secret};
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::token_hash;
use portal_engine::records::{Actor, Records};
use portal_engine::values::is_email;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const COLL: &str = "_shop_carts";
const MISSING: &str = "This cart is no longer there.";
const STATUSES: [&str; 4] = ["open", "reminded", "ordered", "stopped"];
const DAY: i64 = 86_400_000;
const HOUR: i64 = 3_600_000;
/// Days until a cart is forgotten.
const KEPT: i64 = 90;
/// The most emails one run of the clock writes for an organization.
const BATCH: i64 = 200;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Piece {
    variant: String,
    quantity: i64,
    /// What it was called and cost when the cart was kept.
    title: String,
    total: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cart {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    email: String,
    /// The signed-in shopper whose cart it is.
    customer: Option<String>,
    /// Their name; what a guest typed is not used in emails.
    name: String,
    lines: Vec<Piece>,
    /// Minor units.
    value: i64,
    ordered: bool,
    /// The address never wants to be reminded again.
    stopped: bool,
    reminders: i64,
    /// The emails since the cart changed last.
    #[serde(default)]
    round: i64,
    reminded_at: Option<DateTime>,
    /// The hash of the key in the last reminder's links.
    token: Option<String>,
    order: Option<String>,
    touched_at: DateTime,
    /// When it is forgotten; None for who said stop.
    expires_at: Option<DateTime>,
}

impl Cart {
    fn status(&self) -> &'static str {
        if self.stopped {
            "stopped"
        } else if self.ordered {
            "ordered"
        } else if self.reminders > 0 {
            "reminded"
        } else {
            "open"
        }
    }

    fn json(&self) -> Value {
        let lines = self.lines.iter().map(
            |l| json!({ "title": l.title, "quantity": l.quantity, "total": money::major(l.total) }),
        );
        json!({
            "id": self.id, "email": self.email, "customer": self.customer, "name": self.name,
            "lines": lines.collect::<Vec<_>>(), "value": money::major(self.value), "status": self.status(),
            "reminders": self.reminders, "remindedAt": self.reminded_at.map(iso), "order": self.order,
            "touchedAt": iso(self.touched_at),
        })
    }
}

/// What a filter for a status looks like.
fn with_status(status: &str) -> Document {
    match status {
        "stopped" => doc! { "stopped": true },
        "ordered" => doc! { "stopped": false, "ordered": true },
        "reminded" => doc! { "stopped": false, "ordered": false, "reminders": { "$gt": 0 } },
        _ => doc! { "stopped": false, "ordered": false, "reminders": 0 },
    }
}

/// Keeps what is in a cart. `who` is the signed-in shopper, whose cart no guest can overwrite.
pub async fn keep(
    records: &Records,
    org: &str,
    settings: &Settings,
    email: &str,
    who: Option<&Stored>,
    wanted: &[(String, i64)],
) -> ApiResult<()> {
    let email = email.trim().to_lowercase();
    if !settings.carts.on || settings.page.test || !is_email(&email) {
        return Ok(());
    }
    if wanted.len() > 100 {
        return Err(ApiError::bad_request("A cart holds at most 100 products."));
    }
    let by = Actor::person(crate::notices::SHOPPER);
    in_tx!(records, org, &by, |tx| {
        let mut lines: Vec<Piece> = Vec::new();
        for (variant, quantity) in wanted {
            let found = products::by_variant(tx, variant).await?;
            let Some((p, v)) =
                found.filter(|(p, v)| s(p.values(), "status") == "active" && v.active)
            else {
                continue;
            };
            let (least, most) = v.per_order(settings.max_per_line);
            let quantity = (*quantity).clamp(least, most);
            lines.push(Piece {
                variant: v.id.clone(),
                quantity,
                title: called(p.values(), &v),
                total: v.price.saturating_mul(quantity),
            });
        }
        let one = doc! { "orgId": org, "email": &email };
        let old = tx
            .find_one(COLL, one.clone())
            .await?
            .map(read::<Cart>)
            .transpose()?;
        let hers = old.as_ref().is_some_and(|c| c.customer.is_some());
        if old.as_ref().is_some_and(|c| c.stopped) || (who.is_none() && (hers || lines.is_empty()))
        {
            return Ok(());
        }
        let value = lines.iter().map(|l| l.total).fold(0, i64::saturating_add);
        let mut set = doc! {
            "lines": mongodb::bson::to_bson(&lines).map_err(|e| ApiError::internal(&e))?,
            "value": value, "touchedAt": DateTime::now(), "expiresAt": from_now(KEPT * DAY),
            "customer": who.map(Stored::id), "name": who.map_or("", |c| s(c.values(), "name")),
        };
        let Some(old) = old else {
            if lines.is_empty() {
                return Ok(());
            }
            let new = Cart {
                id: new_id(),
                org_id: org.to_owned(),
                email: email.clone(),
                customer: None,
                name: String::new(),
                lines: vec![],
                value: 0,
                ordered: false,
                stopped: false,
                reminders: 0,
                round: 0,
                reminded_at: None,
                token: None,
                order: None,
                touched_at: DateTime::now(),
                expires_at: None,
            };
            let mut new = own::write(&new)?;
            new.extend(set);
            return tx.insert(COLL, new).await;
        };
        if old.ordered && lines.is_empty() {
            // The cart empties because it was ordered.
            return Ok(());
        }
        if old.lines != lines {
            // Something else to remind of.
            set.insert("round", 0_i64);
        }
        if old.ordered {
            // A new cart after an order may be reminded of again.
            set.extend(doc! { "ordered": false, "order": Bson::Null, "reminders": 0_i64, "remindedAt": Bson::Null, "token": Bson::Null });
        }
        tx.update(COLL, one, doc! { "$set": set }).await?;
        Ok(())
    })
}

/// The address ordered: its cart is done, in the order's own transaction.
pub async fn ordered(tx: &mut Tx<'_>, email: &str, order: &Stored) -> ApiResult<()> {
    let open = doc! { "orgId": tx.org, "email": email, "ordered": false };
    let set = doc! { "ordered": true, "order": s(order.values(), "number"), "touchedAt": DateTime::now() };
    tx.update(COLL, open, doc! { "$set": set }).await?;
    Ok(())
}

/// Writes one reminder. `hand`: a person asked for it, at most once a day.
async fn remind_in(tx: &mut Tx<'_>, settings: &Settings, id: &str, hand: bool) -> ApiResult<bool> {
    let one = doc! { "_id": id, "orgId": tx.org };
    let found = tx.find_one(COLL, one.clone()).await?;
    let c: Cart = read(found.ok_or_else(|| ApiError::not_found(MISSING))?)?;
    let pause = if hand {
        DAY
    } else {
        settings.carts.again * HOUR
    };
    let lately = c
        .reminded_at
        .is_some_and(|at| at.timestamp_millis() > from_now(-pause).timestamp_millis());
    let why = if c.stopped {
        Some("This address does not want reminders.")
    } else if c.ordered || c.lines.is_empty() {
        Some("There is nothing left to remind of.")
    } else if lately {
        Some("This cart was reminded of in the last 24 hours.")
    } else {
        None
    };
    match why {
        Some(why) if hand => return Err(conflict(why)),
        Some(_) => return Ok(false),
        None if !hand && c.round >= settings.carts.most => return Ok(false),
        None => (),
    }
    let token = secret();
    let currency = tx.records.currency(tx.org);
    let mut lines = vec!["You left something in your cart. It is still there.".to_owned()];
    if !settings.carts.coupon.is_empty() {
        let code = &settings.carts.coupon;
        lines.push(format!("Use the code {code} at the checkout."));
    }
    let shown = |l: &Piece| {
        (
            format!("{} x {}", l.quantity, l.title),
            money::shown(l.total, &currency),
        )
    };
    let path = |what: &str| page_url(tx.org, &format!("/cart?{what}={token}"));
    let letter = Letter {
        kind: "cart",
        subject: "Your cart is waiting".into(),
        name: c.name.clone(),
        lines,
        rows: c.lines.iter().take(30).map(shown).collect(),
        button: Some(("Back to your cart", path("restore"))),
        stop: Some(path("stop")),
        // The links open the cart, so they are not kept here.
        secret: true,
        ..Letter::default()
    };
    letter.send(tx, settings, &c.email).await?;
    // The links of the emails before keep working.
    let set = doc! {
        "$set": { "token": token_hash(&token), "remindedAt": DateTime::now() },
        "$push": { "links": { "$each": [token_hash(&token)], "$slice": -20 } },
        "$inc": { "reminders": 1_i64, "round": 1_i64 },
    };
    tx.update(COLL, one, set).await
}

/// Reminds of one cart because a person asked for it.
pub async fn remind(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<Value> {
    let settings = Settings::of(records, org).await?;
    if !settings.page.on {
        return Err(conflict("Open the shop page first: the email leads there."));
    }
    let sent: ApiResult<bool> =
        in_tx!(records, org, actor, |tx| remind_in(tx, &settings, id, true)
            .await);
    sent?;
    let one = doc! { "_id": id, "orgId": org };
    let found = own::some(records, COLL, one, 1).await?;
    let c: Cart = read(
        found
            .into_iter()
            .next()
            .ok_or_else(|| ApiError::not_found(MISSING))?,
    )?;
    Ok(c.json())
}

/// The cart a reminder's link belongs to.
fn linked(org: &str, token: &str) -> Document {
    let hash = token_hash(token);
    doc! { "orgId": org, "$or": [{ "token": &hash }, { "links": &hash }] }
}

/// The cart of a reminder's link.
pub async fn restore(records: &Records, org: &str, token: &str) -> ApiResult<Value> {
    let mut one = linked(org, token);
    one.insert("ordered", false);
    let found = own::some(records, COLL, one, 1).await?;
    let c: Cart = read(
        found
            .into_iter()
            .next()
            .ok_or_else(|| ApiError::not_found(MISSING))?,
    )?;
    let settings = Settings::of(records, org).await?;
    let lines = c
        .lines
        .iter()
        .map(|l| json!({ "variant": l.variant, "quantity": l.quantity }));
    Ok(json!({ "lines": lines.collect::<Vec<_>>(), "coupon": settings.carts.coupon }))
}

/// Never writes to the address of a reminder again.
pub async fn stop(records: &Records, org: &str, token: &str) -> ApiResult<()> {
    let one = linked(org, token);
    let nothing: Vec<Document> = vec![];
    let set = doc! { "stopped": true, "expiresAt": Bson::Null, "lines": nothing, "value": 0_i64 };
    let coll = records.db.collection::<Document>(COLL);
    let done = coll.update_one(one, doc! { "$set": set }).await?;
    if done.matched_count == 0 {
        return Err(ApiError::not_found("This link no longer works."));
    }
    Ok(())
}

/// The carts, with what waits in them and what came back in the last 30 days.
pub async fn list(records: &Records, org: &str, q: &Find) -> ApiResult<Value> {
    let mut filter = doc! { "orgId": org };
    match q.status(&STATUSES)? {
        Some(status) => filter.extend(with_status(status)),
        // What a signed-in shopper emptied is nothing to look at.
        None => drop(filter.insert("lines.0", doc! { "$exists": true })),
    }
    q.words(&mut filter, &["email", "name", "lines.title", "order"]);
    let newest = doc! { "touchedAt": -1, "_id": 1 };
    let (items, total) = q.of::<Cart>(records, COLL, filter, newest).await?;
    let sum = |filter: Document| async move {
        let mut here = doc! { "orgId": org };
        here.extend(filter);
        let group =
            doc! { "_id": Bson::Null, "n": { "$sum": 1_i64 }, "value": { "$sum": "$value" } };
        let found = rows(
            records,
            COLL,
            vec![doc! { "$match": here }, doc! { "$group": group }],
        );
        let found = found.await?;
        let of = |k: &str| found.first().map_or(0, |d| whole(d, k));
        ApiResult::Ok((of("n"), of("value")))
    };
    let waiting = doc! { "stopped": false, "ordered": false, "lines.0": { "$exists": true } };
    let (open, open_value) = sum(waiting).await?;
    let since = doc! { "$gte": from_now(-30 * DAY) };
    let back = doc! { "ordered": true, "reminders": { "$gt": 0 }, "touchedAt": since };
    let (recovered, recovered_value) = sum(back).await?;
    let settings = Settings::of(records, org).await?;
    Ok(json!({
        "items": items.iter().map(Cart::json).collect::<Vec<_>>(), "total": total,
        "open": open, "openValue": money::major(open_value),
        "recovered": recovered, "recoveredValue": money::major(recovered_value),
        "on": settings.carts.on, "hours": settings.carts.hours, "most": settings.carts.most,
    }))
}

/// Reminds, on a clock, of carts nobody touched for as many hours as each shop says. Old ones are left alone.
pub async fn sweep(records: Records) -> Result<(), String> {
    own::every_shop(&records, |r, org| Box::pin(run(r, org))).await
}

async fn run(records: &Records, org: &str) -> ApiResult<()> {
    let by = Actor::person(crate::credit::CLOCK);
    let settings = Settings::of(records, org).await?;
    let c = &settings.carts;
    if !c.on || c.hours == 0 || !settings.page.on || settings.page.test {
        return Ok(());
    }
    let left = from_now(-c.hours * HOUR);
    let long = c.hours + c.again * (c.most - 1);
    let old = from_now(-long * HOUR - 7 * DAY);
    let pause = from_now(-c.again * HOUR);
    let waiting = doc! {
        "orgId": org, "stopped": false, "ordered": false, "lines.0": { "$exists": true },
        "touchedAt": { "$lte": left, "$gte": old },
        "$and": [
            { "$or": [{ "round": { "$lt": c.most } }, { "round": Bson::Null, "reminders": 0 }] },
            { "$or": [{ "remindedAt": Bson::Null }, { "remindedAt": { "$lte": pause } }] },
        ],
    };
    for c in own::some(records, COLL, waiting, BATCH).await? {
        let id = c.get_str("_id").unwrap_or_default();
        let sent: ApiResult<bool> =
            in_tx!(records, org, &by, |tx| remind_in(tx, &settings, id, false)
                .await);
        sent?;
    }
    Ok(())
}
