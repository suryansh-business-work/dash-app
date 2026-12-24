//! What a seller does with an order when the shop lets sellers use its couriers ([`Rules::couriers`]): they ask for
//! prices, book a parcel, get its label and call it back, and for an order that is all theirs they put the address right
//! or cancel it. A parcel is a seller's when it is fetched at an approved place of theirs and holds only their products.

use super::orders::FULFIL;
use super::{OWNS, Rules, Vendor, orders, places, product_ids};
use crate::orders::{self as shop, Address, Contact, Detail};
use crate::parcels::packs::{Pack, packs};
use crate::parcels::{self, Act};
use crate::settings::Settings;
use crate::tx::{Stored, Tx};
use crate::util::{clean, conflict, s};
use crate::{in_tx, notices, orders::steps};
use mongodb::bson::{DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

const NOT_THEIRS: &str =
    "The order has products of others too. Ask the shop to change or cancel it.";

/// What of an order is a seller's to send.
struct Part {
    /// The parcels, by their number.
    parcels: Vec<usize>,
    /// Every product of the order is theirs.
    whole: bool,
}

async fn part(records: &Records, org: &str, vendor: &str, d: &Detail) -> ApiResult<Part> {
    let theirs: HashSet<String> = product_ids(records, org, vendor)
        .await?
        .into_iter()
        .collect();
    let houses = places::approved(records, org, vendor).await?;
    let own = |p: &Pack| p.lines.iter().all(|l| theirs.contains(&l.product));
    let fetched = |p: &Pack| houses.iter().any(|(_, id)| *id == p.warehouse);
    let all = packs(d);
    Ok(Part {
        parcels: all
            .iter()
            .filter(|p| own(p) && fetched(p))
            .map(|p| p.n)
            .collect(),
        whole: !d.lines.is_empty() && all.iter().all(own),
    })
}

/// Adds to an order a seller reads what they may do with it: `parcels`, as the shop's own page shows them, and `can`.
pub async fn add(
    records: &Records,
    org: &str,
    vendor: &str,
    o: &Stored,
    out: &mut Value,
) -> ApiResult<()> {
    let settings = Settings::of(records, org).await?;
    let on = Rules::of(records, org).await?.couriers;
    let d: Detail = o.detail()?;
    let part = part(records, org, vendor, &d).await?;
    let mut parcels = parcels::view(records, org, o, &d, &settings).await?;
    parcels.retain(|p| {
        let n = p["n"].as_u64().and_then(|n| usize::try_from(n).ok());
        on && n.is_some_and(|n| part.parcels.contains(&n))
    });
    let open = ["pending", "paid", "packed"].contains(&s(o.values(), "status"));
    let may = on && part.whole && open;
    out["parcels"] = json!(parcels);
    out["can"] = json!({ "address": may, "cancel": may });
    Ok(())
}

async fn allowed(records: &Records, org: &str) -> ApiResult<()> {
    if Rules::of(records, org).await?.couriers {
        Ok(())
    } else {
        Err(ApiError::forbidden(
            "The shop sends for its sellers, or they use a courier of their own.",
        ))
    }
}

/// The order `id`, when the seller has something in it, and what of it is theirs.
async fn theirs(records: &Records, org: &str, v: &Vendor, id: &str) -> ApiResult<Part> {
    allowed(records, org).await?;
    let o = orders::found(records, org, &v.id, id).await?;
    part(records, org, &v.id, &o.detail()?).await
}

fn read<T: DeserializeOwned>(body: Value) -> ApiResult<T> {
    serde_json::from_value(body)
        .map_err(|e| ApiError::bad_request(format!("The request is not right: {e}.")))
}

/// A step with parcel `n` of an order, as staff take it.
pub async fn parcel(
    records: &Records,
    org: &str,
    v: &Vendor,
    (id, n, what): (&str, usize, &str),
    body: Value,
    actor: &Actor,
) -> ApiResult<Value> {
    if !theirs(records, org, v, id).await?.parcels.contains(&n) {
        return Err(ApiError::not_found("This order has no such parcel."));
    }
    let at = (id, n);
    let none = parcels::Tell::default();
    match what {
        "rates" => parcels::rates(records, org, id, n, &read(body)?, actor).await?,
        "book" => parcels::book(records, org, id, n, &read(body)?, actor).await?,
        "label" => parcels::act(records, org, at, Act::Label, &none, actor).await?,
        "track" => parcels::act(records, org, at, Act::Track, &none, actor).await?,
        "cancel" => parcels::act(records, org, at, Act::Cancel, &none, actor).await?,
        "retry" => parcels::act(records, org, at, Act::Retry, &read(body)?, actor).await?,
        "return" => parcels::act(records, org, at, Act::Return, &read(body)?, actor).await?,
        _ => return Err(ApiError::not_found("There is no such step.")),
    };
    orders::show(records, org, &v.id, id, false).await
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    pub address: Address,
}

/// Puts the address of an order right, until it is with a courier.
pub async fn readdress(
    records: &Records,
    org: &str,
    v: &Vendor,
    id: &str,
    input: Move,
    actor: &Actor,
) -> ApiResult<Value> {
    if !theirs(records, org, v, id).await?.whole {
        return Err(conflict(NOT_THEIRS));
    }
    let to = Contact {
        delivery: Some(input.address.cleaned("address")?),
        ..Contact::default()
    };
    shop::contact(records, org, id, &to, actor).await?;
    orders::show(records, org, &v.id, id, false).await
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stop {
    /// Why; the shop reads it.
    pub note: String,
}

/// Cancels an order the seller cannot send. Money goes back as the shop's settings say, and the team hears why.
pub async fn cancel(
    records: &Records,
    org: &str,
    v: &Vendor,
    id: &str,
    input: &Stop,
    actor: &Actor,
) -> ApiResult<Value> {
    let note = clean(&input.note, 500, "note")?;
    if note.is_empty() {
        return Err(crate::util::bad_field("note", "Say why it is cancelled."));
    }
    if !theirs(records, org, v, id).await?.whole {
        return Err(conflict(NOT_THEIRS));
    }
    let input = steps::Cancel {
        note: format!("{}: {note}", v.name),
        ..steps::Cancel::default()
    };
    let o = steps::cancel(records, org, id, &input, actor).await?;
    let settings = Settings::of(records, org).await?;
    in_tx!(records, org, actor, |tx| {
        let subject = format!("{} cancels order {}", v.name, s(o.values(), "number"));
        let d: Detail = o.detail()?;
        let mut lines = vec![note.clone()];
        if s(o.values(), "status") != "cancelled" {
            lines.push("It is cancelled once the courier says the parcel stays.".into());
        } else if d.paid > d.refunded {
            lines.push("It was paid: give the money back on the order's page.".into());
        }
        notices::team(tx, &settings, subject, lines, &o).await
    })?;
    orders::show(records, org, &v.id, id, false).await
}

/// How far a parcel of an order is: 0 not with a courier, 1 booked, more: on its way or at its end.
pub struct Stage {
    pub pack: Pack,
    pub far: usize,
    pub courier: String,
    pub awb: String,
    pub url: String,
}

/// Writes down how far the sellers' parts of an order are, as the courier has their parcels. What a seller said by hand
/// that they sent stays.
pub async fn follow(tx: &mut Tx<'_>, order: &str, by: &str, stages: &[Stage]) -> ApiResult<()> {
    let products: Vec<&str> = stages
        .iter()
        .flat_map(|x| x.pack.lines.iter().map(|l| l.product.as_str()))
        .collect();
    let owned = doc! { "orgId": tx.org, "product": { "$in": products } };
    let mut parts: BTreeMap<String, Vec<&Stage>> = BTreeMap::new();
    for own in tx.find(OWNS, owned, doc! { "_id": 1 }, 500).await? {
        let (Ok(product), Ok(vendor)) = (own.get_str("product"), own.get_str("vendor")) else {
            continue;
        };
        let mine = parts.entry(vendor.to_owned()).or_default();
        for x in stages {
            let holds = x.pack.lines.iter().any(|l| l.product == product);
            if holds && !mine.iter().any(|y| y.pack.n == x.pack.n) {
                mine.push(x);
            }
        }
    }
    for (vendor, mine) in parts {
        let key = format!("{order}:{vendor}");
        let one = doc! { "_id": &key, "orgId": tx.org };
        let before = tx.find_one(FULFIL, one.clone()).await?;
        let said = |k: &str| {
            let d = before.as_ref();
            d.and_then(|d| d.get_str(k).ok()).unwrap_or_default()
        };
        if said("status") == "shipped" && said("by") != by {
            continue;
        }
        let far = mine.iter().map(|x| x.far).min().unwrap_or(0);
        if far == 0 {
            if said("by") == by {
                tx.remove(FULFIL, one).await?;
            }
            continue;
        }
        let status = if far == 1 { "packed" } else { "shipped" };
        let first = mine[0];
        let mut set = doc! { "orgId": tx.org, "order": order, "vendor": &vendor, "status": status, "courier": &first.courier,
        "tracking": &first.awb, "url": &first.url, "note": "", "at": DateTime::now(), "by": by };
        if before.is_none() {
            set.insert("_id", &key);
            tx.insert(FULFIL, set).await?;
        } else if said("status") != status || said("tracking") != first.awb {
            tx.update(FULFIL, one, doc! { "$set": set }).await?;
        }
    }
    Ok(())
}
