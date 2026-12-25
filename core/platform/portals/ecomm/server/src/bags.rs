//! What a signed-in shopper saved for later and has in the cart, so that it is the same on every device. What they
//! gathered before they signed in joins it; after that the browser and the account keep each other up to date.

use crate::in_tx;
use crate::notices::SHOPPER;
use crate::own::{read, write};
use crate::products;
use crate::tx::Tx;
use crate::util::s;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use portal_engine::values::is_id;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const COLL: &str = "_shop_bags";
/// Days until a bag nobody touches is forgotten.
pub const DAYS: u64 = 400;
const MOST_SAVED: usize = 60;
const MOST_LINES: usize = 100;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Piece {
    variant: String,
    quantity: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bag {
    /// The customer's id.
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    /// Product ids, the latest first: an address can change.
    saved: Vec<String>,
    cart: Vec<Piece>,
    /// The discount code typed in the app.
    #[serde(default)]
    coupon: String,
    /// Pay with points in the app, as far as the shop allows it.
    #[serde(default)]
    points: bool,
    at: DateTime,
}

/// The cart of an account as the app works with it.
#[derive(Debug, Default)]
pub struct InApp {
    /// Variants and how many of each.
    pub lines: Vec<(String, i64)>,
    pub coupon: String,
    /// Pay with points as far as the shop allows it.
    pub points: bool,
    /// The ids of the products kept for later, the latest first.
    pub saved: Vec<String>,
}

/// What the app does to it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Step {
    /// One more of a variant.
    Add { variant: String },
    /// So many of a variant; none takes it out.
    Set { variant: String, quantity: i64 },
    /// A discount code; empty for none.
    Coupon { code: String },
    /// Pay with points, or not.
    Points { on: bool },
    /// These too. What is there already counts once, with the larger number.
    Join { lines: Vec<Piece> },
    /// Keeps a product for later, by its id.
    Save { product: String },
    /// Does not keep it any more.
    Drop { product: String },
    /// Everything was ordered.
    Empty {},
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Form {
    /// Addresses (slugs) of products.
    saved: Vec<String>,
    cart: Vec<Piece>,
    /// Adds this to what the account has; otherwise it takes its place.
    join: bool,
}

impl Piece {
    pub fn new(variant: &str, quantity: i64) -> Self {
        Self {
            variant: variant.to_owned(),
            quantity,
        }
    }
}

fn mine(org: &str, customer: &str) -> Document {
    doc! { "_id": customer, "orgId": org }
}

/// The lines that can be lines, each variant once.
fn cleaned(cart: &[Piece]) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for p in cart {
        if is_id(&p.variant) && p.quantity > 0 && !out.iter().any(|o| o.variant == p.variant) {
            out.push(Piece {
                variant: p.variant.clone(),
                quantity: p.quantity.min(100_000),
            });
        }
    }
    out
}

/// Both carts as one. What is in both counts once, with the larger number: somebody who signs in again did not want
/// it twice.
fn joined(mut cart: Vec<Piece>, kept: &[Piece]) -> Vec<Piece> {
    for k in kept {
        match cart.iter_mut().find(|p| p.variant == k.variant) {
            Some(p) => p.quantity = p.quantity.max(k.quantity),
            None => cart.push(k.clone()),
        }
    }
    cart
}

async fn shown(tx: &mut Tx<'_>, bag: Option<&Bag>) -> ApiResult<Value> {
    let (saved, cart) = bag.map_or((&[][..], &[][..]), |b| (&b.saved[..], &b.cart[..]));
    let found = if saved.is_empty() {
        vec![]
    } else {
        tx.all(products::MODULE, doc! { "_id": { "$in": saved } })
            .await?
    };
    let slugs: Vec<&str> = saved
        .iter()
        .filter_map(|id| found.iter().find(|p| p.id() == id))
        .map(|p| s(p.values(), "slug"))
        .collect();
    Ok(json!({ "saved": slugs, "cart": cart }))
}

async fn kept(tx: &mut Tx<'_>, org: &str, customer: &str) -> ApiResult<Option<Bag>> {
    let found = tx.find_one(COLL, mine(org, customer)).await?;
    found.map(read).transpose()
}

/// What the account has.
pub async fn of(records: &Records, org: &str, customer: &str) -> ApiResult<Value> {
    let by = Actor::person(SHOPPER);
    in_tx!(records, org, &by, |tx| {
        let bag = kept(tx, org, customer).await?;
        shown(tx, bag.as_ref()).await
    })
}

/// Keeps what the browser has and answers what the account has now. A product is saved while it is on sale; what was
/// saved stays when it is not.
pub async fn keep(records: &Records, org: &str, customer: &str, f: &Form) -> ApiResult<Value> {
    if f.saved.len() > MOST_SAVED || f.cart.len() > MOST_LINES {
        return Err(ApiError::bad_request(
            "Save at most 60 products, and at most 100 in the cart.",
        ));
    }
    let by = Actor::person(SHOPPER);
    in_tx!(records, org, &by, |tx| {
        let old = kept(tx, org, customer).await?;
        let found = tx
            .all(
                products::MODULE,
                doc! { "values.slug": { "$in": &f.saved } },
            )
            .await?;
        let before = old.as_ref().map(|b| b.saved.clone()).unwrap_or_default();
        let mut saved: Vec<String> = Vec::new();
        for slug in &f.saved {
            let Some(p) = found.iter().find(|p| s(p.values(), "slug") == slug) else {
                continue;
            };
            let known = s(p.values(), "status") == "active" || before.iter().any(|b| b == p.id());
            if known && !saved.iter().any(|k| k == p.id()) {
                saved.push(p.id().to_owned());
            }
        }
        let mut cart = cleaned(&f.cart);
        if f.join {
            let more: Vec<String> = before.into_iter().filter(|b| !saved.contains(b)).collect();
            saved.extend(more);
            cart = joined(cart, old.as_ref().map_or(&[], |b| &b.cart));
        }
        saved.truncate(MOST_SAVED);
        cart.truncate(MOST_LINES);
        let bag = Bag {
            id: customer.to_owned(),
            org_id: org.to_owned(),
            saved,
            cart,
            coupon: old.as_ref().map(|b| b.coupon.clone()).unwrap_or_default(),
            points: old.as_ref().is_some_and(|b| b.points),
            at: DateTime::now(),
        };
        put(tx, &bag, old.is_some()).await?;
        shown(tx, Some(&bag)).await
    })
}

async fn put(tx: &mut Tx<'_>, bag: &Bag, there: bool) -> ApiResult<()> {
    let mut set = write(bag)?;
    if !there {
        return tx.insert(COLL, set).await;
    }
    set.remove("_id");
    let one = mine(&bag.org_id, &bag.id);
    tx.update(COLL, one, doc! { "$set": set }).await?;
    Ok(())
}

/// The cart for the app's screens.
pub async fn in_app(records: &Records, org: &str, customer: &str) -> ApiResult<InApp> {
    let coll = records.db.collection::<Document>(COLL);
    let Some(found) = coll.find_one(mine(org, customer)).await? else {
        return Ok(InApp::default());
    };
    let bag: Bag = read(found)?;
    let lines = bag.cart.into_iter().map(|p| (p.variant, p.quantity));
    Ok(InApp {
        lines: lines.collect(),
        coupon: bag.coupon,
        points: bag.points,
        saved: bag.saved,
    })
}

/// One step of the app.
pub async fn step(records: &Records, org: &str, customer: &str, step: &Step) -> ApiResult<()> {
    let by = Actor::person(SHOPPER);
    in_tx!(records, org, &by, |tx| {
        if let Step::Save { product } = step {
            let on_sale = doc! { "_id": product, "values.status": "active" };
            if tx.all(products::MODULE, on_sale).await?.is_empty() {
                return Err(ApiError::not_found("This product is no longer there."));
            }
        }
        let old = kept(tx, org, customer).await?;
        let there = old.is_some();
        let mut bag = old.unwrap_or_else(|| Bag {
            id: customer.to_owned(),
            org_id: org.to_owned(),
            saved: vec![],
            cart: vec![],
            coupon: String::new(),
            points: false,
            at: DateTime::now(),
        });
        bag.take(step);
        if bag.cart.len() > MOST_LINES {
            return Err(ApiError::bad_request("A cart holds at most 100 products."));
        }
        bag.at = DateTime::now();
        put(tx, &bag, there).await
    })
}

impl Bag {
    fn take(&mut self, step: &Step) {
        match step {
            Step::Add { variant } => {
                let there = self.cart.iter().find(|p| p.variant == *variant);
                let n = there.map_or(0, |p| p.quantity) + 1;
                self.line(variant, n);
            }
            Step::Set { variant, quantity } => self.line(variant, *quantity),
            Step::Coupon { code } => {
                self.coupon = code.trim().chars().take(60).collect();
            }
            Step::Points { on } => self.points = *on,
            Step::Join { lines } => {
                let cart = std::mem::take(&mut self.cart);
                self.cart = joined(cart, &cleaned(lines));
            }
            Step::Save { product } => {
                self.saved.retain(|p| p != product);
                self.saved.insert(0, product.clone());
                self.saved.truncate(MOST_SAVED);
            }
            Step::Drop { product } => self.saved.retain(|p| p != product),
            Step::Empty {} => {
                self.cart.clear();
                self.coupon.clear();
                self.points = false;
            }
        }
    }

    /// Puts a line where it was, or at the end.
    fn line(&mut self, variant: &str, quantity: i64) {
        let new = Piece {
            variant: variant.to_owned(),
            quantity,
        };
        match self.cart.iter_mut().find(|p| p.variant == variant) {
            Some(p) => *p = new,
            None => self.cart.push(new),
        }
        self.cart = cleaned(&self.cart);
    }
}

/// Who leaves takes it along.
pub async fn forget(tx: &mut Tx<'_>, customer: &str) -> ApiResult<()> {
    let org = tx.org;
    tx.remove(COLL, mine(org, customer)).await
}

/// When a bag is forgotten: an index on `at`.
pub fn ages() -> (&'static str, &'static str, u64) {
    (COLL, "at", DAYS * 86_400)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(n: usize, quantity: i64) -> Piece {
        Piece {
            variant: format!("{n:0>8}-0000-4000-8000-000000000000"),
            quantity,
        }
    }

    #[test]
    fn two_carts_become_one() {
        let here = cleaned(&[piece(1, 2), piece(1, 9), piece(2, 0), Piece::default()]);
        assert_eq!(here, [piece(1, 2)]);
        let both = joined(here, &[piece(1, 1), piece(3, 4)]);
        assert_eq!(both, [piece(1, 2), piece(3, 4)]);
        assert_eq!(joined(vec![piece(1, 1)], &both)[0], piece(1, 2));
    }
}
