//! What a seller hears about the orders with their products: a new one to send, one that was called off, and a parcel
//! that could not be delivered or comes back. A seller reads only their own lines, as on their pages.

use super::{COLL, OWNS, PAGE, Vendor};
use crate::notices::Letter;
use crate::orders::{Detail, Line};
use crate::own::read;
use crate::settings::Settings;
use crate::tx::{Stored, Tx};
use crate::util::{s, yes};
use mongodb::bson::doc;
use portal_engine::config::portal_url;
use portal_engine::error::ApiResult;
use std::collections::BTreeMap;

/// An order may go out: it is paid, or is paid at the door.
pub fn to_send(order: &Stored) -> bool {
    let v = order.values();
    s(v, "status") == "paid" || (s(v, "status") == "pending" && yes(v, "payOnDelivery"))
}

/// A new order that may go out.
pub async fn ordered(
    tx: &mut Tx<'_>,
    settings: &Settings,
    order: &Stored,
    d: &Detail,
) -> ApiResult<()> {
    let subject = format!("New order {}", s(order.values(), "number"));
    let line = "Somebody ordered these products of yours. Please pack and send them.";
    tell(tx, settings, (order, d), &d.lines, &subject, line).await
}

/// An order the seller was to send is called off.
pub async fn called_off(
    tx: &mut Tx<'_>,
    settings: &Settings,
    order: &Stored,
    d: &Detail,
) -> ApiResult<()> {
    let subject = format!("Order {} was cancelled", s(order.values(), "number"));
    let line = "Please do not send these products.";
    tell(tx, settings, (order, d), &d.lines, &subject, line).await
}

/// Tells every seller of `lines` what happened to them.
pub async fn tell(
    tx: &mut Tx<'_>,
    settings: &Settings,
    (order, d): (&Stored, &Detail),
    lines: &[Line],
    subject: &str,
    text: &str,
) -> ApiResult<()> {
    if d.test {
        return Ok(());
    }
    let ids: Vec<&str> = lines.iter().map(|l| l.product.as_str()).collect();
    let owned = doc! { "orgId": tx.org, "product": { "$in": ids } };
    let mut theirs: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for own in tx.find(OWNS, owned, doc! { "_id": 1 }, 500).await? {
        let (Ok(product), Ok(vendor)) = (own.get_str("product"), own.get_str("vendor")) else {
            continue;
        };
        let rows = theirs.entry(vendor.to_owned()).or_default();
        for l in lines.iter().filter(|l| l.product == product) {
            rows.push((format!("{} x {}", l.quantity, l.title()), l.sku.clone()));
        }
    }
    let link = format!("{}/o/{}/{PAGE}", portal_url("ecomm"), tx.org);
    for (id, rows) in theirs {
        let one = doc! { "_id": &id, "orgId": tx.org };
        let Some(found) = tx.find_one(COLL, one).await? else {
            continue;
        };
        let seller: Vendor = read(found)?;
        for to in &seller.users {
            let letter = Letter {
                kind: "seller",
                subject: subject.to_owned(),
                name: seller.name.clone(),
                lines: vec![text.to_owned()],
                rows: rows.clone(),
                button: Some(("Open the seller pages", link.clone())),
                order: Some(order.id().to_owned()),
                ..Letter::default()
            };
            letter.send(tx, settings, to).await?;
        }
    }
    Ok(())
}
