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
    at: DateTime,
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
            at: DateTime::now(),
        };
        let mut set = write(&bag)?;
        if old.is_some() {
            set.remove("_id");
            tx.update(COLL, mine(org, customer), doc! { "$set": set })
                .await?;
        } else {
            tx.insert(COLL, set).await?;
        }
        shown(tx, Some(&bag)).await
    })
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
