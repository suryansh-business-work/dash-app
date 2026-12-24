//! What a seller sold and has to ship. A seller sees only the lines of their own products, with the address to send to
//! and nothing else about the buyer (no email, no payment). They write down that they packed and shipped them; the
//! shop's own order status is the shop's.

use super::{Vendor, offers, percent};
use crate::in_tx;
use crate::money;
use crate::orders::{Address, Detail, Line};
use crate::own::{self, Find, rows, whole};
use crate::products;
use crate::stock::pattern;
use crate::tx::Stored;
use crate::util::iso;
use crate::util::{Values, bad_field, clean, conflict, millis, now_ms, s};
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const ORDERS: &str = "orders";
pub const FULFIL: &str = "_shop_vendor_fulfil";
const LIST: [&str; 5] = ["ship", "shipped", "delivered", "cancelled", "all"];

/// What a seller sold in a time: orders, pieces, the money of the lines, the shop's commission on it and the orders
/// that still have to be sent. Before returns and refunds.
#[derive(Debug, Default, Clone)]
pub struct Figures {
    pub orders: i64,
    pub units: i64,
    pub sales: i64,
    pub commission: i64,
    pub open: i64,
}

impl Figures {
    pub fn json(&self) -> Value {
        json!({ "orders": self.orders, "units": self.units, "sales": money::major(self.sales),
            "commission": money::major(self.commission), "payout": money::major(self.sales - self.commission), "open": self.open })
    }
}

fn live_orders(org: &str, since: Option<i64>) -> Document {
    let mut m = doc! { "orgId": org, "deletedAt": Bson::Null, "detail.test": { "$ne": true }, "detail.quiet": { "$ne": true } };
    if let Some(ms) = since {
        m.insert("createdAt", doc! { "$gte": DateTime::from_millis(ms) });
    }
    m
}

/// The lines of live orders that belong to sellers, as `(seller, order, product commission, status, day, pieces, money)`
/// rows of the database.
async fn sold(
    records: &Records,
    org: &str,
    vendor: Option<&str>,
    since: Option<i64>,
) -> ApiResult<Vec<Document>> {
    let mut m = live_orders(org, since);
    m.insert("values.status", doc! { "$ne": "cancelled" });
    let mut own = doc! { "own.orgId": org };
    if let Some(v) = vendor {
        own.insert("own.vendor", v);
    }
    let pipeline = vec![
        doc! { "$match": m },
        doc! { "$unwind": "$detail.lines" },
        doc! { "$lookup": { "from": super::OWNS, "localField": "detail.lines.product", "foreignField": "product", "as": "own" } },
        doc! { "$unwind": "$own" },
        doc! { "$match": own },
        doc! { "$group": { "_id": { "v": "$own.vendor", "o": "$_id", "bp": "$own.commission", "st": "$values.status", "at": "$createdAt" },
        "units": { "$sum": "$detail.lines.quantity" }, "sales": { "$sum": "$detail.lines.total" } } },
        doc! { "$limit": 50_000 },
    ];
    rows(records, ORDERS, pipeline).await
}

/// The figures of every seller (or of one) since `since`, by seller id.
pub async fn figures(
    records: &Records,
    org: &str,
    vendor: Option<&str>,
    since: Option<i64>,
) -> ApiResult<HashMap<String, Figures>> {
    let found = sold(records, org, vendor, since).await?;
    let usual: HashMap<String, i64> =
        own::some(records, super::COLL, doc! { "orgId": org }, super::LIMIT)
            .await?
            .iter()
            .filter_map(|d| Some((d.get_str("_id").ok()?.to_owned(), whole(d, "commission"))))
            .collect();
    let offers = offers::all(records, org).await?;
    let mut out: HashMap<String, Figures> = HashMap::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for r in found {
        let Ok(id) = r.get_document("_id") else {
            continue;
        };
        let (Ok(v), Ok(o)) = (id.get_str("v"), id.get_str("o")) else {
            continue;
        };
        let own_rate = match id.get("bp") {
            Some(Bson::Int64(n)) => *n,
            Some(Bson::Int32(n)) => i64::from(*n),
            _ => usual.get(v).copied().unwrap_or(0),
        };
        let at = id.get_datetime("at").map_or(0, |d| d.timestamp_millis());
        let (units, sales) = (whole(&r, "units"), whole(&r, "sales"));
        let f = out.entry(v.to_owned()).or_default();
        f.units += units;
        f.sales += sales;
        f.commission += money::mul_div(sales, offers::rate(own_rate, &offers, v, at), 10_000);
        if seen.insert((v.to_owned(), o.to_owned())) {
            f.orders += 1;
            f.open += i64::from(["pending", "paid", "packed"].contains(&s_of(id, "st")));
        }
    }
    Ok(out)
}

fn s_of<'a>(d: &'a Document, k: &str) -> &'a str {
    d.get_str(k).unwrap_or("")
}

/// What a seller sees first: the last 30 days against all of it, what to ship, the best sellers and what runs low.
pub async fn dashboard(records: &Records, org: &str, v: &Vendor) -> ApiResult<Value> {
    let month = now_ms() - 30 * 86_400_000;
    let all = figures(records, org, Some(&v.id), None).await?;
    let recent = figures(records, org, Some(&v.id), Some(month)).await?;
    let get = |m: &HashMap<String, Figures>| m.get(&v.id).cloned().unwrap_or_default();
    let ids = super::product_ids(records, org, &v.id).await?;
    let top = vec![
        doc! { "$match": live_orders(org, None) },
        doc! { "$match": { "values.status": { "$ne": "cancelled" }, "detail.lines.product": { "$in": &ids } } },
        doc! { "$unwind": "$detail.lines" },
        doc! { "$match": { "detail.lines.product": { "$in": &ids } } },
        doc! { "$group": { "_id": "$detail.lines.product", "name": { "$first": "$detail.lines.name" }, "units": { "$sum": "$detail.lines.quantity" }, "sales": { "$sum": "$detail.lines.total" } } },
        doc! { "$sort": { "units": -1 } },
        doc! { "$limit": 5 },
    ];
    let top: Vec<Value> = rows(records, ORDERS, top)
        .await?
        .iter()
        .map(|r| json!({ "product": s_of(r, "_id"), "name": s_of(r, "name"), "units": whole(r, "units"), "sales": money::major(whole(r, "sales")) }))
        .collect();
    let low = doc! { "orgId": org, "_id": { "$in": &ids }, "values.stockStatus": { "$in": ["low-stock", "out-of-stock"] } };
    let low = own::some(records, products::MODULE, low, 20).await?;
    let low: Vec<Value> = low
        .iter()
        .map(|d| json!({ "product": s_of(d, "_id"), "name": d.get_document("values").map_or("", |x| s_of(x, "name")), "stock": d.get_document("values").map_or(0, |x| whole(x, "stock")) }))
        .collect();
    let to_ship = to_ship(records, org, &v.id).await?;
    Ok(
        json!({ "all": get(&all).json(), "month": get(&recent).json(), "toShip": to_ship, "top": top, "low": low, "products": ids.len(),
        "commission": percent(v.commission) }),
    )
}

/// Orders with the seller's products that wait for them to ship.
async fn to_ship(records: &Records, org: &str, vendor: &str) -> ApiResult<i64> {
    Ok(list(
        records,
        org,
        vendor,
        &Find {
            status: "ship".into(),
            page_size: Some(1),
            ..Find::default()
        },
        false,
    )
    .await?["total"]
        .as_i64()
        .unwrap_or(0))
}

/// Can the seller ship it now: paid, or paid at the door, and not cancelled.
fn may_ship(values: &Values) -> bool {
    match s(values, "status") {
        "paid" | "packed" => true,
        "pending" => values.get("payOnDelivery").and_then(Value::as_bool) == Some(true),
        _ => false,
    }
}

fn address(a: &Address) -> Value {
    json!({ "name": a.name, "phone": a.phone, "line1": a.line1, "line2": a.line2, "city": a.city, "region": a.region, "postalCode": a.postal_code, "country": a.country })
}

fn line(l: &Line) -> Value {
    json!({ "product": l.product, "title": l.title(), "sku": l.sku, "quantity": l.quantity, "price": money::major(l.price), "total": money::major(l.total) })
}

/// What is needed to work out a seller's share of orders.
struct Share {
    usual: i64,
    offers: Vec<offers::Offer>,
    owned: HashMap<String, Option<i64>>,
}

async fn share(records: &Records, org: &str, vendor: &str) -> ApiResult<Share> {
    let usual = super::get(records, org, vendor).await?.commission;
    let owned = own::some(
        records,
        super::OWNS,
        doc! { "orgId": org, "vendor": vendor },
        5000,
    )
    .await?
    .iter()
    .filter_map(|d| {
        Some((
            d.get_str("product").ok()?.to_owned(),
            d.get_i64("commission").ok(),
        ))
    })
    .collect();
    Ok(Share {
        usual,
        offers: offers::all(records, org).await?,
        owned,
    })
}

impl Share {
    /// The money of a seller's lines and the shop's commission on them, at the rates of the day `at` they were ordered.
    fn cut(&self, vendor: &str, lines: &[&Line], at: i64) -> (i64, i64) {
        let (mut sales, mut commission) = (0, 0);
        for l in lines {
            let own = self
                .owned
                .get(&l.product)
                .copied()
                .flatten()
                .unwrap_or(self.usual);
            sales += l.total;
            commission +=
                money::mul_div(l.total, offers::rate(own, &self.offers, vendor, at), 10_000);
        }
        (sales, commission)
    }
}

/// A delivered order a seller is owed for: the money of their lines and the shop's commission on them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Owed {
    pub id: String,
    pub number: String,
    pub at: i64,
    pub sales: i64,
    pub commission: i64,
}

/// The delivered orders with the seller's products, ordered until `until`, that no payout holds (`paid`), oldest first.
pub async fn owed(
    records: &Records,
    org: &str,
    vendor: &str,
    until: i64,
    paid: &HashSet<String>,
) -> ApiResult<Vec<Owed>> {
    let share = share(records, org, vendor).await?;
    let ids: Vec<&String> = share.owned.keys().collect();
    let mut m = live_orders(org, None);
    m.insert("values.status", "delivered");
    m.insert("detail.lines.product", doc! { "$in": ids });
    m.insert("createdAt", doc! { "$lte": DateTime::from_millis(until) });
    let mut out = Vec::new();
    for d in own::some(records, ORDERS, m, 5000).await? {
        let o = Stored::new(d);
        if paid.contains(o.id()) {
            continue;
        }
        let det: Detail = o.detail()?;
        let mine: Vec<&Line> = det
            .lines
            .iter()
            .filter(|l| share.owned.contains_key(&l.product))
            .collect();
        let at = millis(&o.view.created_at).unwrap_or(0);
        let (sales, commission) = share.cut(vendor, &mine, at);
        out.push(Owed {
            id: o.id().to_owned(),
            number: s(o.values(), "number").to_owned(),
            at,
            sales,
            commission,
        });
    }
    out.sort_by_key(|o| o.at);
    Ok(out)
}

/// One order as its seller sees it: their lines, their share and where they stand with it.
async fn present(
    records: &Records,
    org: &str,
    vendor: &str,
    o: &Stored,
    share: &Share,
    staff: bool,
) -> ApiResult<Value> {
    let det: Detail = o.detail()?;
    let mine: Vec<&Line> = det
        .lines
        .iter()
        .filter(|l| share.owned.contains_key(&l.product))
        .collect();
    let at = millis(&o.view.created_at).unwrap_or(0);
    let (sales, commission) = share.cut(vendor, &mine, at);
    let f = fulfilment(records, org, o.id(), vendor).await?;
    let mut row = json!({
        "id": o.id(), "number": s(o.values(), "number"), "status": s(o.values(), "status"), "createdAt": o.view.created_at,
        "customer": if det.delivery.name.is_empty() { s(o.values(), "customerName") } else { det.delivery.name.as_str() }, "delivery": address(&det.delivery), "lines": mine.iter().map(|l| line(l)).collect::<Vec<_>>(),
        "total": money::major(sales), "commission": money::major(commission), "payout": money::major(sales - commission),
        "fulfil": f.as_ref().map(fulfil_json), "canShip": may_ship(o.values()) && f.as_ref().is_none_or(|f| s_of(f, "status") != "shipped"),
        "cod": det.cod,
    });
    if staff {
        row["email"] = json!(s(o.values(), "email"));
    }
    Ok(row)
}

/// The seller's own lines of orders, newest first, for the seller or for staff.
pub async fn list(
    records: &Records,
    org: &str,
    vendor: &str,
    find: &Find,
    staff: bool,
) -> ApiResult<Value> {
    let status = find.status(&LIST)?.unwrap_or("all");
    let ids = super::product_ids(records, org, vendor).await?;
    let mut filter = live_orders(org, None);
    filter.insert("detail.lines.product", doc! { "$in": &ids });
    let shipped = fulfilled(records, org, vendor, "shipped").await?;
    match status {
        "ship" => {
            filter.insert("_id", doc! { "$nin": &shipped });
            filter.insert(
                "$or",
                vec![
                    doc! { "values.status": { "$in": ["paid", "packed"] } },
                    doc! { "values.status": "pending", "values.payOnDelivery": true },
                ],
            );
        }
        "shipped" => {
            filter.insert("_id", doc! { "$in": &shipped });
        }
        "delivered" | "cancelled" => {
            filter.insert("values.status", status);
        }
        _ => {}
    }
    if !find.q.trim().is_empty() {
        let any = vec![
            doc! { "values.number": pattern(&find.q) },
            doc! { "values.customerName": pattern(&find.q) },
        ];
        filter.insert("$and", vec![doc! { "$or": any }]);
    }
    let (found, total): (Vec<Document>, u64) = find
        .of(records, ORDERS, filter, doc! { "createdAt": -1 })
        .await?;
    let share = share(records, org, vendor).await?;
    let mut out = Vec::new();
    for d in found {
        out.push(present(records, org, vendor, &Stored::new(d), &share, staff).await?);
    }
    Ok(json!({ "items": out, "total": total }))
}

async fn fulfilled(
    records: &Records,
    org: &str,
    vendor: &str,
    status: &str,
) -> ApiResult<Vec<String>> {
    let found = own::some(
        records,
        FULFIL,
        doc! { "orgId": org, "vendor": vendor, "status": status },
        5000,
    )
    .await?;
    Ok(found
        .iter()
        .filter_map(|d| d.get_str("order").ok().map(str::to_owned))
        .collect())
}

async fn fulfilment(
    records: &Records,
    org: &str,
    order: &str,
    vendor: &str,
) -> ApiResult<Option<Document>> {
    let one = doc! { "_id": format!("{order}:{vendor}"), "orgId": org };
    Ok(own::some(records, FULFIL, one, 1).await?.into_iter().next())
}

fn fulfil_json(d: &Document) -> Value {
    json!({ "status": s_of(d, "status"), "courier": s_of(d, "courier"), "tracking": s_of(d, "tracking"), "url": s_of(d, "url"),
        "note": s_of(d, "note"), "at": d.get_datetime("at").ok().map(|t| iso(*t)), "by": s_of(d, "by") })
}

/// An order with products of the seller, as it is kept.
pub async fn found(records: &Records, org: &str, vendor: &str, id: &str) -> ApiResult<Stored> {
    let ids = super::product_ids(records, org, vendor).await?;
    let one = doc! { "_id": id, "orgId": org, "deletedAt": Bson::Null, "detail.lines.product": { "$in": &ids } };
    let found = own::some(records, ORDERS, one, 1).await?;
    let found = found.into_iter().next();
    found
        .map(Stored::new)
        .ok_or_else(|| ApiError::not_found("There is no such order."))
}

/// One order of a seller.
pub async fn show(
    records: &Records,
    org: &str,
    vendor: &str,
    id: &str,
    staff: bool,
) -> ApiResult<Value> {
    let o = found(records, org, vendor, id).await?;
    let share = share(records, org, vendor).await?;
    let mut out = present(records, org, vendor, &o, &share, staff).await?;
    if !staff {
        super::sending::add(records, org, vendor, &o, &mut out).await?;
    }
    Ok(out)
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Ship {
    /// `packed` (ready to go) or `shipped` (on its way).
    pub status: String,
    /// The courier; left empty, the one the shop approved for the seller.
    pub courier: String,
    /// The courier's number for the parcel; needed to say shipped.
    pub tracking: String,
    pub note: String,
}

/// The seller writes down that they packed or shipped their part of an order. Only forward, and only while the order is
/// paid or paid at the door and not cancelled. The order gets a note on its timeline.
pub async fn ship(
    records: &Records,
    org: &str,
    v: &Vendor,
    order: &str,
    input: &Ship,
    actor: &Actor,
) -> ApiResult<Value> {
    if !["packed", "shipped"].contains(&input.status.as_str()) {
        return Err(bad_field("status", "Choose packed or shipped."));
    }
    let (courier, tracking, note) = (
        clean(&input.courier, 60, "courier")?,
        clean(&input.tracking, 80, "tracking")?,
        clean(&input.note, 300, "note")?,
    );
    let link = &v.connect.courier;
    let courier = if courier.is_empty() && link.status == "approved" && link.mode == "own" {
        link.name.clone()
    } else {
        courier
    };
    if input.status == "shipped" && (courier.is_empty() || tracking.is_empty()) {
        return Err(ApiError::invalid(
            [
                (
                    "courier".to_owned(),
                    if courier.is_empty() {
                        "Name the courier."
                    } else {
                        ""
                    }
                    .to_owned(),
                ),
                (
                    "tracking".to_owned(),
                    if tracking.is_empty() {
                        "Enter the number of the parcel."
                    } else {
                        ""
                    }
                    .to_owned(),
                ),
            ]
            .into_iter()
            .filter(|(_, m)| !m.is_empty())
            .collect(),
        ));
    }
    let url = if link.status == "approved"
        && link.mode == "own"
        && link.name == courier
        && link.tracking_url.contains("{awb}")
    {
        link.tracking_url.replace("{awb}", &tracking)
    } else {
        String::new()
    };
    let ids = super::product_ids(records, org, &v.id).await?;
    let text = {
        let word = if input.status == "shipped" {
            "shipped"
        } else {
            "packed"
        };
        let by = format!("{} {word} their part", v.name);
        let extra = [courier.as_str(), tracking.as_str()]
            .iter()
            .filter(|x| !x.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        if extra.is_empty() {
            format!("{by}.")
        } else {
            format!("{by} ({extra}).")
        }
    };
    in_tx!(records, org, actor, |tx| {
        let found = tx.find_one(ORDERS, doc! { "_id": order, "orgId": org, "detail.lines.product": { "$in": &ids }, "deletedAt": Bson::Null }).await?;
        let o = Stored::new(found.ok_or_else(|| ApiError::not_found("There is no such order."))?);
        if !may_ship(o.values()) {
            return Err(conflict(
                "This order cannot be sent now: it is not paid, or it was cancelled.",
            ));
        }
        let key = format!("{order}:{}", v.id);
        let before = tx
            .find_one(FULFIL, doc! { "_id": &key, "orgId": org })
            .await?;
        let was = before.as_ref().map_or("", |d| s_of(d, "status"));
        if was == "shipped" || (was == input.status) {
            return Err(conflict("This was written down already."));
        }
        let mut set = doc! { "orgId": org, "order": order, "vendor": &v.id, "status": &input.status, "courier": &courier, "tracking": &tracking,
        "url": &url, "note": &note, "at": DateTime::now(), "by": &actor.email };
        if before.is_none() {
            set.insert("_id", &key);
            tx.insert(FULFIL, set).await?;
        } else {
            tx.update(
                FULFIL,
                doc! { "_id": &key, "orgId": org },
                doc! { "$set": set },
            )
            .await?;
        }
        Ok(())
    })?;
    crate::orders::note(records, org, order, &text, actor).await?;
    show(records, org, &v.id, order, false).await
}
