//! Taking a product or a whole seller away safely. A seller (or staff) asks, with a reason. Staff see what it touches
//! (orders still to be sent with it), agree and name a notice window or say no. A clock does the removal once the
//! window is over, and not before every open order with it is done: until then it waits and says how many are left.

use super::{OWNS, Rules, Vendor};
use crate::in_tx;
use crate::notices::Letter;
use crate::own::{self, Find, every_shop, read, whole, write};
use crate::products;
use crate::settings::Settings;
use crate::util::{bad_field, clean, conflict, iso, new_id, now_ms};
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const COLL: &str = "_shop_vendor_removals";
const MISSING: &str = "There is no such removal.";
pub const STATUSES: [&str; 5] = ["requested", "notice", "done", "rejected", "cancelled"];
const DAY: i64 = 86_400_000;
const CLOCK: &str = crate::credit::CLOCK;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Removal {
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    pub vendor: String,
    /// `product` or `seller`.
    pub kind: String,
    pub product: String,
    pub title: String,
    pub reason: String,
    pub status: String,
    pub requested_by: String,
    pub requested_at: i64,
    pub decided_by: String,
    pub decided_at: i64,
    /// What staff told the seller.
    pub note: String,
    pub notice_days: i64,
    /// When it may be done, in milliseconds.
    pub due_at: i64,
    /// Open orders that held it back at the last look.
    pub blocked: i64,
    pub done_at: i64,
}

fn at(ms: i64) -> Value {
    if ms > 0 {
        json!(iso(DateTime::from_millis(ms)))
    } else {
        Value::Null
    }
}

impl Removal {
    fn json(&self, vendor_name: &str, open: i64) -> Value {
        json!({ "id": self.id, "vendor": self.vendor, "vendorName": vendor_name, "kind": self.kind, "product": self.product, "title": self.title,
            "reason": self.reason, "status": self.status, "requestedBy": self.requested_by, "requestedAt": at(self.requested_at),
            "decidedBy": self.decided_by, "decidedAt": at(self.decided_at), "note": self.note, "noticeDays": self.notice_days,
            "dueAt": at(self.due_at), "blocked": self.blocked, "doneAt": at(self.done_at), "openOrders": open })
    }

    fn active(&self) -> bool {
        ["requested", "notice"].contains(&self.status.as_str())
    }
}

/// Orders that still have to be sent and hold one of `products`.
async fn open_orders(records: &Records, org: &str, products: &[String]) -> ApiResult<i64> {
    let filter = doc! { "orgId": org, "deletedAt": Bson::Null, "detail.test": { "$ne": true }, "detail.quiet": { "$ne": true },
    "values.status": { "$in": ["pending", "paid", "packed"] }, "detail.lines.product": { "$in": products } };
    let n = records
        .db
        .collection::<Document>("orders")
        .count_documents(filter)
        .await?;
    Ok(i64::try_from(n).unwrap_or(i64::MAX))
}

async fn products_of(records: &Records, org: &str, r: &Removal) -> ApiResult<Vec<String>> {
    if r.kind == "product" {
        Ok(vec![r.product.clone()])
    } else {
        super::product_ids(records, org, &r.vendor).await
    }
}

async fn names(records: &Records, org: &str) -> ApiResult<Vec<Document>> {
    own::some(records, super::COLL, doc! { "orgId": org }, super::LIMIT).await
}

fn name_in(all: &[Document], id: &str) -> String {
    all.iter()
        .find(|d| d.get_str("_id") == Ok(id))
        .and_then(|d| d.get_str("name").ok())
        .unwrap_or("")
        .to_owned()
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Ask {
    /// The product to take away; left out, the whole seller leaves.
    pub product: Option<String>,
    pub reason: String,
}

/// Asks for a product, or the whole seller, to be taken away.
pub async fn request(
    records: &Records,
    org: &str,
    v: &Vendor,
    input: &Ask,
    actor: &Actor,
) -> ApiResult<Value> {
    let reason = clean(&input.reason, 1000, "reason")?;
    if reason.is_empty() {
        return Err(bad_field("reason", "Say why."));
    }
    if ![super::APPROVED, super::SUSPENDED].contains(&v.status.as_str()) {
        return Err(conflict("Only a seller that sells can ask for a removal."));
    }
    let product = input.product.clone().filter(|p| !p.is_empty());
    let id = new_id();
    in_tx!(records, org, actor, |tx| {
        let (kind, title) = if let Some(p) = &product {
            if tx
                .find_one(OWNS, doc! { "orgId": org, "vendor": &v.id, "product": p })
                .await?
                .is_none()
            {
                return Err(ApiError::not_found("There is no such product."));
            }
            let item = tx.live(products::MODULE, p, products::MISSING).await?;
            ("product", crate::util::s(item.values(), "name").to_owned())
        } else {
            ("seller", v.name.clone())
        };
        let same = if product.is_some() {
            doc! { "orgId": org, "vendor": &v.id, "product": product.clone().unwrap_or_default() }
        } else {
            doc! { "orgId": org, "vendor": &v.id, "kind": "seller" }
        };
        let mut open = same;
        open.insert("status", doc! { "$in": ["requested", "notice"] });
        if tx.find_one(COLL, open).await?.is_some() {
            return Err(conflict("There is a removal for this already."));
        }
        let r = Removal {
            id: id.clone(),
            org_id: org.to_owned(),
            vendor: v.id.clone(),
            kind: kind.into(),
            product: product.clone().unwrap_or_default(),
            title: title.clone(),
            reason: reason.clone(),
            status: "requested".into(),
            requested_by: actor.email.clone(),
            requested_at: now_ms(),
            ..Removal::default()
        };
        tx.insert(COLL, write(&r)?).await?;
        let settings = Settings::of(tx.records, org).await?;
        let line = format!(
            "{} asks to take away {}: {reason}",
            v.name,
            if kind == "seller" {
                "their whole shop".to_owned()
            } else {
                title
            }
        );
        crate::notices::desk(
            tx,
            &settings,
            format!("Removal request: {}", v.name),
            vec![line],
            "sellers",
        )
        .await
    })?;
    show(records, org, &id).await
}

async fn find(records: &Records, org: &str, id: &str) -> ApiResult<Removal> {
    let found = own::some(records, COLL, doc! { "_id": id, "orgId": org }, 1).await?;
    read(
        found
            .into_iter()
            .next()
            .ok_or_else(|| ApiError::not_found(MISSING))?,
    )
}

pub async fn show(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let r = find(records, org, id).await?;
    let open = open_orders(records, org, &products_of(records, org, &r).await?).await?;
    Ok(r.json(&name_in(&names(records, org).await?, &r.vendor), open))
}

/// Removals of one status (all when empty), newest first; of one seller or all.
pub async fn list(
    records: &Records,
    org: &str,
    find: &Find,
    vendor: Option<&str>,
) -> ApiResult<Value> {
    let mut filter = doc! { "orgId": org };
    if let Some(st) = find.status(&STATUSES)? {
        filter.insert("status", st);
    }
    if let Some(v) = vendor {
        filter.insert("vendor", v);
    }
    find.words(&mut filter, &["title", "reason"]);
    let (items, total): (Vec<Removal>, u64) = find
        .of(records, COLL, filter, doc! { "requestedAt": -1 })
        .await?;
    let all = names(records, org).await?;
    let mut out = Vec::new();
    for r in &items {
        let open = if r.active() {
            open_orders(records, org, &products_of(records, org, r).await?).await?
        } else {
            0
        };
        out.push(r.json(&name_in(&all, &r.vendor), open));
    }
    let counts = own::rows(
        records,
        COLL,
        vec![
            doc! { "$match": { "orgId": org } },
            doc! { "$group": { "_id": "$status", "n": { "$sum": 1_i64 } } },
        ],
    )
    .await?;
    let mut by = serde_json::Map::new();
    for st in STATUSES {
        by.insert(st.into(), json!(0));
    }
    for r in &counts {
        by.insert(r.get_str("_id").unwrap_or("").into(), json!(whole(r, "n")));
    }
    Ok(json!({ "items": out, "total": total, "counts": by }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    /// Starts the notice window; the clock removes it after that.
    Approve,
    Reject,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Decide {
    pub decision: Decision,
    #[serde(default)]
    pub note: String,
    /// Days of notice; left out, the shop's usual.
    #[serde(default)]
    pub days: Option<i64>,
}

pub async fn decide(
    records: &Records,
    org: &str,
    id: &str,
    input: &Decide,
    actor: &Actor,
) -> ApiResult<Value> {
    let note = clean(&input.note, 1000, "note")?;
    if input.decision == Decision::Reject && note.is_empty() {
        return Err(bad_field("note", "Tell the seller why."));
    }
    let rules = Rules::of(records, org).await?;
    let days = input.days.unwrap_or(rules.notice_days);
    if !(0..=90).contains(&days) {
        return Err(bad_field("days", "Use 0 to 90 days."));
    }
    let r = find(records, org, id).await?;
    let seller = super::get(records, org, &r.vendor).await?;
    in_tx!(records, org, actor, |tx| {
        let (status, subject, line) = match input.decision {
            Decision::Approve => (
                "notice",
                "Your removal was agreed",
                format!(
                    "The shop agreed. It happens in {days} days, once the orders that are open are done."
                ),
            ),
            Decision::Reject => (
                "rejected",
                "Your removal was not agreed",
                "The shop did not agree to the removal.".to_owned(),
            ),
        };
        let mut set = doc! { "status": status, "decidedBy": &actor.email, "decidedAt": now_ms(), "note": &note };
        if input.decision == Decision::Approve {
            set.insert("noticeDays", days);
            set.insert("dueAt", now_ms() + days * DAY);
        }
        if !tx
            .update(
                COLL,
                doc! { "_id": id, "orgId": org, "status": "requested" },
                doc! { "$set": set },
            )
            .await?
        {
            return Err(conflict("This removal was decided already."));
        }
        let settings = Settings::of(tx.records, org).await?;
        for to in &seller.users {
            let letter = Letter {
                kind: "seller",
                subject: subject.to_owned(),
                name: seller.name.clone(),
                lines: vec![line.clone(), r.title.clone(), note.clone()],
                button: Some((
                    "Open the seller pages",
                    format!("{}/o/{org}/{}", portal_url("ecomm"), super::PAGE),
                )),
                ..Letter::default()
            };
            letter.send(tx, &settings, to).await?;
        }
        Ok(())
    })?;
    show(records, org, id).await
}

/// The seller or staff takes the request back while it has not happened.
pub async fn cancel(
    records: &Records,
    org: &str,
    id: &str,
    vendor: Option<&str>,
    actor: &Actor,
) -> ApiResult<Value> {
    in_tx!(records, org, actor, |tx| {
        let mut filter =
            doc! { "_id": id, "orgId": org, "status": { "$in": ["requested", "notice"] } };
        if let Some(v) = vendor {
            filter.insert("vendor", v);
        }
        let set = doc! { "status": "cancelled", "decidedBy": &actor.email, "decidedAt": now_ms() };
        if tx.update(COLL, filter, doc! { "$set": set }).await? {
            Ok(())
        } else {
            Err(conflict(
                "Only a removal that has not happened can be cancelled.",
            ))
        }
    })?;
    show(records, org, id).await
}

/// Does what was agreed, now that the window is over. Waits while open orders hold it back.
async fn finish(records: &Records, org: &str, r: &Removal) -> ApiResult<()> {
    let clock = Actor::person(CLOCK);
    let ids = products_of(records, org, r).await?;
    let open = open_orders(records, org, &ids).await?;
    let coll = records.db.collection::<Document>(COLL);
    if open > 0 {
        coll.update_one(
            doc! { "_id": &r.id, "orgId": org, "status": "notice" },
            doc! { "$set": { "blocked": open } },
        )
        .await?;
        return Ok(());
    }
    if r.kind == "product" {
        if let Err(e) = products::delete(records, org, &r.product, &clock).await {
            if e.status.is_server_error() {
                return Err(e);
            }
            // Something that cannot be deleted (it is in the way of another rule) is put away instead.
            products::set_status(records, org, &ids, "archived", &clock).await?;
        }
        records
            .db
            .collection::<Document>(OWNS)
            .delete_one(doc! { "orgId": org, "product": &r.product })
            .await?;
    } else {
        for chunk in ids.chunks(100) {
            products::set_status(records, org, chunk, "archived", &clock).await?;
        }
        super::close(records, org, &r.vendor, &clock).await?;
    }
    let done = doc! { "$set": { "status": "done", "doneAt": now_ms(), "blocked": 0 } };
    coll.update_one(
        doc! { "_id": &r.id, "orgId": org, "status": "notice" },
        done,
    )
    .await?;
    Ok(())
}

async fn due(records: &Records, org: &str) -> ApiResult<()> {
    let filter = doc! { "orgId": org, "status": "notice", "dueAt": { "$lte": now_ms() } };
    for d in own::some(records, COLL, filter, 200).await? {
        let r: Removal = read(d)?;
        finish(records, org, &r).await?;
    }
    Ok(())
}

/// On a clock: removals whose notice is over.
pub async fn sweep(records: Records) -> Result<(), String> {
    every_shop(&records, |records, org| Box::pin(due(records, org))).await
}
