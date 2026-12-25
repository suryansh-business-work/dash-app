//! The shipping desk: the parcels that need somebody, and what is done with many orders at once: booking couriers,
//! labels, and the papers that are printed.

use super::shape::{After, Measure, Tell};
use super::{Act, Book, COLL, PATIENCE, Parcel, act, ask_prices, book, kept};
use crate::orders::{self, MODULE};
use crate::own::{self, Find, rows, whole};
use crate::tx::Stored;
use crate::util::now_ms;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// Why a parcel needs somebody: it could not be booked, the courier does not fetch it, nobody took it, or it comes back.
const CASES: [&str; 4] = ["booking", "pickup", "delivery", "back"];
/// Until a booked parcel should have been fetched.
const FETCHED: i64 = 2 * 86_400_000;
/// The most orders one click sends out, and the most it prints.
const SENT: usize = 50;
const PRINTED: usize = 100;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Many {
    /// The orders' record ids.
    pub orders: Vec<String>,
}

impl Many {
    fn ids(&self, most: usize) -> ApiResult<Vec<&str>> {
        let mut ids: Vec<&str> = self.orders.iter().map(String::as_str).collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() || ids.len() > most {
            return Err(ApiError::bad_request(format!("Choose 1 to {most} orders.")));
        }
        Ok(ids)
    }
}

/// The stages that find them, each with its `case` and its `order`.
fn waiting(org: &str) -> Vec<Document> {
    let late = now_ms() - PATIENCE;
    let is = |status: &str| doc! { "$eq": ["$status", status] };
    let case = doc! { "$switch": { "branches": [
        { "case": is("booked"), "then": "pickup" },
        { "case": is("failed-delivery"), "then": "delivery" },
        { "case": { "$in": ["$status", ["failed", "asked"]] }, "then": "booking" },
    ], "default": "back" } };
    vec![
        doc! { "$match": { "orgId": org, "dealt": Bson::Null, "$or": [
            { "status": { "$in": ["failed", "failed-delivery", "returning", "returned", "lost"] } },
            { "status": "asked", "waiting.at": { "$lt": late } },
            { "status": "booked", "since": { "$lt": now_ms() - FETCHED } },
        ] } },
        // The first parcels were kept before an order could have more of them.
        doc! { "$set": { "orderId": { "$ifNull": ["$orderId", "$_id"] } } },
        doc! { "$lookup": { "from": MODULE, "localField": "orderId", "foreignField": "_id", "as": "order" } },
        doc! { "$unwind": "$order" },
        doc! { "$set": { "case": case } },
        // What was cancelled or sent another way needs no courier any more.
        doc! { "$match": { "order.orgId": org, "order.deletedAt": Bson::Null, "$or": [
            { "case": { "$ne": "booking" } },
            { "order.values.status": { "$in": ["pending", "paid", "packed"] } },
        ] } },
    ]
}

/// How many parcels need somebody, by case.
pub async fn counts(records: &Records, org: &str) -> ApiResult<Map<String, Value>> {
    let count = doc! { "$group": { "_id": "$case", "n": { "$sum": 1_i64 } } };
    let counted = rows(records, COLL, [waiting(org), vec![count]].concat()).await?;
    let of = |case: &str| {
        let row = counted.iter().find(|r| r.get_str("_id") == Ok(case));
        row.map_or(0, |r| whole(r, "n"))
    };
    Ok(CASES
        .iter()
        .map(|c| ((*c).to_owned(), json!(of(c))))
        .collect())
}

/// The parcels that need somebody, the oldest first, and how many of each case there are.
pub async fn needs(records: &Records, org: &str, q: &Find) -> ApiResult<Value> {
    let mut found = waiting(org);
    let counts = counts(records, org).await?;
    let mut filter = Document::new();
    if let Some(case) = q.status(&CASES)? {
        filter.insert("case", case);
    }
    let names = ["number", "awb", "courier", "order.values.customerName"];
    q.words(&mut filter, &names);
    let size = q.page_size.unwrap_or(25).clamp(1, 100);
    found.extend([
        doc! { "$match": filter },
        doc! { "$sort": { "since": 1, "_id": 1 } },
        doc! { "$facet": {
            "items": [{ "$skip": (q.page.unwrap_or(1).clamp(1, 100_000) - 1) * size }, { "$limit": size }],
            "total": [{ "$count": "n" }],
        } },
    ]);
    let page = rows(records, COLL, found).await?;
    let total = own::list(page.first(), "total");
    let total = total.first().map_or(0, |t| whole(t, "n"));
    let items = own::list(page.first(), "items")
        .into_iter()
        .map(row)
        .collect::<ApiResult<Vec<_>>>()?;
    Ok(
        json!({ "items": items, "total": total, "counts": counts, "courier": super::line::view(records, org).await? }),
    )
}

fn row(mut found: Document) -> ApiResult<Value> {
    let o = Stored::new(match found.remove("order") {
        Some(Bson::Document(d)) => d,
        _ => Document::new(),
    });
    let case = found.get_str("case").unwrap_or_default().to_owned();
    let p = Parcel::read(found)?;
    let v = o.values();
    let late = p.status == "asked" || (p.waiting.is_some() && p.waits(PATIENCE).is_none());
    let error = if late {
        super::NO_ANSWER
    } else {
        p.error.as_str()
    };
    Ok(json!({
        "id": p.id, "order": o.id(), "n": p.n, "number": p.number, "customerName": v["customerName"], "phone": v["phone"], "city": v["city"],
        "total": v["total"], "payOnDelivery": v["payOnDelivery"], "orderStatus": v["status"],
        "case": case, "status": p.status, "text": p.text, "error": error, "courier": p.courier, "awb": p.awb,
        "trackingUrl": p.tracking_url, "since": p.since, "waiting": p.waits(PATIENCE),
    }))
}

/// One answer per parcel: what was done, or why not.
async fn each(
    records: &Records,
    org: &str,
    ids: Vec<&str>,
    label: bool,
    actor: &Actor,
) -> ApiResult<Vec<Value>> {
    let mut out = Vec::new();
    for id in ids {
        let o = match orders::find(records, org, id).await {
            Ok(o) => o,
            Err(e) if e.status.is_server_error() => return Err(e),
            Err(e) => {
                out.push(
                    json!({ "id": id, "n": 1, "number": "", "ok": false, "error": e.message }),
                );
                continue;
            }
        };
        let mut all = kept(records, org, o.id(), &o.detail()?).await?;
        if !label && all.iter().any(|(_, p)| p.free().is_ok()) {
            // What is at a courier already stays there; the others go now.
            all.retain(|(_, p)| p.free().is_ok());
        }
        for (one, p) in all {
            let mut line = json!({ "id": id, "n": one.n, "number": one.number(&o), "ok": true });
            let done = if label {
                label_of(records, org, (id, one.n), &p, actor).await
            } else {
                send(records, org, (id, one.n), &p, actor).await
            };
            match done {
                Ok(more) => line["done"] = more,
                Err(e) if e.status.is_server_error() => return Err(e),
                Err(e) => (line["ok"], line["error"]) = (json!(false), json!(e.message)),
            }
            out.push(line);
        }
    }
    Ok(out)
}

async fn send(
    records: &Records,
    org: &str,
    (id, n): (&str, usize),
    p: &Parcel,
    actor: &Actor,
) -> ApiResult<Value> {
    let o = orders::find(records, org, id).await?;
    if p.prices(o.view.version).is_some() {
        book(records, org, o.id(), n, &Book::default(), actor).await?;
    } else {
        let usual = Measure::default();
        ask_prices(records, org, (o.id(), n), &usual, Some(After::Book), actor).await?;
    }
    Ok(json!("asked"))
}

async fn label_of(
    records: &Records,
    org: &str,
    at: (&str, usize),
    p: &Parcel,
    actor: &Actor,
) -> ApiResult<Value> {
    if !p.label_url.is_empty() {
        return Ok(json!({ "url": p.label_url, "courier": p.courier, "awb": p.awb }));
    }
    if p.waits(PATIENCE) != Some("label") {
        act(records, org, at, Act::Label, &Tell::default(), actor).await?;
    }
    Ok(json!({ "waiting": true }))
}

/// Books the recommended courier for many orders, also again for those that could not be booked. Where the prices are
/// not known or too old, they are asked for first and the courier is booked when they come.
pub async fn send_out(
    records: &Records,
    org: &str,
    many: &Many,
    actor: &Actor,
) -> ApiResult<Vec<Value>> {
    each(records, org, many.ids(SENT)?, false, actor).await
}

/// The couriers' labels of many orders. Where there is none yet, it is asked for: look again a moment later.
pub async fn labels(
    records: &Records,
    org: &str,
    many: &Many,
    actor: &Actor,
) -> ApiResult<Vec<Value>> {
    each(records, org, many.ids(PRINTED)?, true, actor).await
}

/// Everything the invoices, packing slips, address labels and the courier's list of many orders say.
pub async fn papers(records: &Records, org: &str, many: &Many) -> ApiResult<Value> {
    let mut orders = Vec::new();
    for id in many.ids(PRINTED)? {
        let o = orders::find(records, org, id).await?;
        orders.push(orders::view(records, org, &o).await?);
    }
    orders.sort_by_key(|o| {
        o["record"]["values"]["number"]
            .as_str()
            .unwrap_or("")
            .to_owned()
    });
    Ok(json!({ "orders": orders }))
}
