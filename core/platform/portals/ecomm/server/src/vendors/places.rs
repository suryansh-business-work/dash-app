//! Where a seller's parcels are fetched, and which postal codes they deliver to. The seller proposes a place; once staff
//! approve it, it becomes a warehouse of the shop (so an order with the seller's products goes out as its own parcel,
//! fetched there) and the postal codes count at the checkout. A change to an approved place waits for staff again, and
//! until they answer the old address and codes hold.

use super::Vendor;
use crate::in_tx;
use crate::orders::Address;
use crate::own::{self, Find, read, whole, write};
use crate::postcodes::plain;
use crate::products;
use crate::util::{bad_field, clean, conflict, iso, new_id, now_ms};
use crate::warehouses;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const COLL: &str = "_shop_vendor_places";
const MISSING: &str = "There is no such place.";
pub const STATUSES: [&str; 4] = ["pending", "changes", "approved", "rejected"];
const MOST_CODES: usize = 5000;
const MOST: i64 = 50;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Place {
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    pub vendor: String,
    pub name: String,
    pub address: Address,
    pub email: String,
    /// The postal codes the seller delivers to from here, as they are compared; none: everywhere.
    pub pincodes: Vec<String>,
    pub status: String,
    pub note: String,
    /// The shop's warehouse made when it was approved, and the codes that count at the checkout until a change is.
    pub warehouse: String,
    pub serves: Vec<String>,
    pub created_at: i64,
    pub decided_by: String,
    pub decided_at: i64,
}

impl Place {
    fn json(&self) -> Value {
        let at = |ms: i64| (ms > 0).then(|| iso(DateTime::from_millis(ms)));
        json!({ "id": self.id, "vendor": self.vendor, "name": self.name, "address": self.address, "email": self.email, "pincodes": self.pincodes,
            "status": self.status, "note": self.note, "approvedBefore": !self.warehouse.is_empty(), "decidedAt": at(self.decided_at), "decidedBy": self.decided_by })
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Input {
    /// Such as "Main warehouse".
    pub name: String,
    /// Who hands the parcels over (name, phone) and where.
    pub address: Address,
    pub email: String,
    /// The postal codes delivered to; leave empty to deliver everywhere.
    pub pincodes: Vec<String>,
}

impl Input {
    fn cleaned(&self) -> ApiResult<(String, Address, String, Vec<String>)> {
        let name = clean(&self.name, 60, "name")?;
        if name.is_empty() {
            return Err(bad_field("name", "Name the place."));
        }
        let address = self.address.cleaned("address")?;
        let digits = address.phone.chars().filter(char::is_ascii_digit).count();
        for (key, bad, why) in [
            (
                "address.name",
                address.name.is_empty(),
                "Say who hands the parcels over.",
            ),
            (
                "address.phone",
                digits < 10,
                "Use a phone number with at least 10 digits.",
            ),
            ("address.line1", address.line1.is_empty(), "Fill this in."),
            ("address.city", address.city.is_empty(), "Fill this in."),
            ("address.region", address.region.is_empty(), "Fill this in."),
            (
                "address.postalCode",
                !(3..=10).contains(&address.postal_code.chars().count()),
                "Use 3 to 10 characters.",
            ),
            (
                "address.country",
                address.country.is_empty(),
                "Fill this in.",
            ),
        ] {
            if bad {
                return Err(bad_field(key, why));
            }
        }
        let email = self.email.trim().to_lowercase();
        if !email.is_empty() && !portal_engine::values::is_email(&email) {
            return Err(bad_field("email", "Enter a full email address."));
        }
        let codes: BTreeSet<String> = self
            .pincodes
            .iter()
            .map(|c| plain(c))
            .filter(|c| !c.is_empty())
            .collect();
        if codes.iter().any(|c| !(2..=12).contains(&c.chars().count())) {
            return Err(bad_field(
                "pincodes",
                "A postal code has 2 to 12 letters and digits.",
            ));
        }
        if codes.len() > MOST_CODES {
            return Err(bad_field("pincodes", "Use at most 5,000 postal codes."));
        }
        Ok((name, address, email, codes.into_iter().collect()))
    }
}

async fn all_of(records: &Records, org: &str, vendor: &str) -> ApiResult<Vec<Place>> {
    let found = own::some(records, COLL, doc! { "orgId": org, "vendor": vendor }, MOST).await?;
    found.into_iter().map(read).collect()
}

/// The places of a seller that were approved: `(name, warehouse id)`.
pub async fn approved(
    records: &Records,
    org: &str,
    vendor: &str,
) -> ApiResult<Vec<(String, String)>> {
    let all = all_of(records, org, vendor).await?;
    Ok(all
        .into_iter()
        .filter(|p| !p.warehouse.is_empty())
        .map(|p| (p.name, p.warehouse))
        .collect())
}

pub async fn list(records: &Records, org: &str, vendor: &str) -> ApiResult<Value> {
    let mut all = all_of(records, org, vendor).await?;
    all.sort_by_key(|p| p.created_at);
    Ok(json!({ "items": all.iter().map(Place::json).collect::<Vec<_>>() }))
}

/// Every place waiting for staff, or of one status.
pub async fn queue(records: &Records, org: &str, find: &Find) -> ApiResult<Value> {
    let mut filter = doc! { "orgId": org };
    if let Some(st) = find.status(&STATUSES)? {
        filter.insert("status", st);
    }
    find.words(&mut filter, &["name", "address.city", "address.postalCode"]);
    let (items, total): (Vec<Place>, u64) = find
        .of(records, COLL, filter, doc! { "createdAt": 1 })
        .await?;
    let names = own::some(records, super::COLL, doc! { "orgId": org }, super::LIMIT).await?;
    let name = |id: &str| {
        names
            .iter()
            .find(|d| d.get_str("_id") == Ok(id))
            .and_then(|d| d.get_str("name").ok())
            .unwrap_or("")
            .to_owned()
    };
    let items: Vec<Value> = items
        .iter()
        .map(|p| {
            let mut j = p.json();
            j["vendorName"] = json!(name(&p.vendor));
            j["codes"] = json!(p.pincodes.len());
            j
        })
        .collect();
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
    Ok(json!({ "items": items, "total": total, "counts": by }))
}

/// A seller adds (`id` None) or changes a place; it waits for the shop.
pub async fn save(
    records: &Records,
    org: &str,
    v: &Vendor,
    id: Option<&str>,
    input: &Input,
    actor: &Actor,
) -> ApiResult<Value> {
    if !v.live() {
        return Err(conflict("Only a seller the shop approved can add places."));
    }
    let (name, address, email, pincodes) = input.cleaned()?;
    in_tx!(records, org, actor, |tx| {
        let same = doc! { "orgId": org, "vendor": &v.id, "name": &name, "_id": { "$ne": id.unwrap_or("") } };
        if tx.find_one(COLL, same).await?.is_some() {
            return Err(bad_field("name", "You have a place with this name."));
        }
        match id {
            None => {
                let there = tx
                    .find(
                        COLL,
                        doc! { "orgId": org, "vendor": &v.id },
                        doc! { "_id": 1 },
                        MOST + 1,
                    )
                    .await?;
                if there.len() as i64 >= MOST {
                    return Err(conflict("A seller can have 50 places at most."));
                }
                let p = Place {
                    id: new_id(),
                    org_id: org.to_owned(),
                    vendor: v.id.clone(),
                    name: name.clone(),
                    address: address.clone(),
                    email: email.clone(),
                    pincodes: pincodes.clone(),
                    status: "pending".into(),
                    created_at: now_ms(),
                    ..Place::default()
                };
                tx.insert(COLL, write(&p)?).await
            }
            Some(id) => {
                let found = tx
                    .find_one(COLL, doc! { "_id": id, "orgId": org, "vendor": &v.id })
                    .await?;
                let mut p: Place = read(found.ok_or_else(|| ApiError::not_found(MISSING))?)?;
                (p.name, p.address, p.email, p.pincodes) = (
                    name.clone(),
                    address.clone(),
                    email.clone(),
                    pincodes.clone(),
                );
                p.status = "pending".into();
                p.note.clear();
                let mut set = write(&p)?;
                set.remove("_id");
                tx.update(COLL, doc! { "_id": id, "orgId": org }, doc! { "$set": set })
                    .await?;
                Ok(())
            }
        }
    })?;
    list(records, org, &v.id).await
}

/// A seller takes away a place nothing lies in.
pub async fn delete(
    records: &Records,
    org: &str,
    v: &Vendor,
    id: &str,
    actor: &Actor,
) -> ApiResult<Value> {
    let found = own::some(
        records,
        COLL,
        doc! { "_id": id, "orgId": org, "vendor": &v.id },
        1,
    )
    .await?;
    let p: Place = read(
        found
            .into_iter()
            .next()
            .ok_or_else(|| ApiError::not_found(MISSING))?,
    )?;
    if !p.warehouse.is_empty() {
        let lies = doc! { "orgId": org, "detail.warehouse": &p.warehouse, "deletedAt": mongodb::bson::Bson::Null };
        if !own::some(records, products::MODULE, lies, 1)
            .await?
            .is_empty()
        {
            return Err(conflict(
                "Products lie in this place. Move them to another place first.",
            ));
        }
        warehouses::delete(records, org, &p.warehouse, actor).await?;
    }
    records
        .db
        .collection::<Document>(COLL)
        .delete_one(doc! { "_id": id, "orgId": org })
        .await?;
    list(records, org, &v.id).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    /// Makes (or updates) the shop's warehouse for it and starts counting its postal codes.
    Approve,
    Changes,
    Reject,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Decide {
    pub decision: Decision,
    #[serde(default)]
    pub note: String,
}

pub async fn decide(
    records: &Records,
    org: &str,
    id: &str,
    input: &Decide,
    actor: &Actor,
) -> ApiResult<Value> {
    let note = clean(&input.note, 1000, "note")?;
    if input.decision != Decision::Approve && note.is_empty() {
        return Err(bad_field("note", "Tell the seller why."));
    }
    let found = own::some(records, COLL, doc! { "_id": id, "orgId": org }, 1).await?;
    let p: Place = read(
        found
            .into_iter()
            .next()
            .ok_or_else(|| ApiError::not_found(MISSING))?,
    )?;
    if p.status != "pending" {
        return Err(conflict("This place was decided already."));
    }
    let seller = super::get(records, org, &p.vendor).await?;
    let mut warehouse = p.warehouse.clone();
    if input.decision == Decision::Approve {
        if !seller.live() {
            return Err(conflict("The seller is not approved now."));
        }
        let wh = warehouses::Input {
            name: format!("{} - {}", seller.name, p.name)
                .chars()
                .take(60)
                .collect(),
            pickup: String::new(),
            address: p.address.clone(),
            email: p.email.clone(),
            main: match warehouse.is_empty() {
                true => false,
                false => {
                    warehouses::main_id(records, org).await?.as_deref() == Some(warehouse.as_str())
                }
            },
        };
        let saved = warehouses::save(
            records,
            org,
            (!warehouse.is_empty()).then_some(warehouse.as_str()),
            &wh,
            actor,
        )
        .await?;
        let key = wh.name.to_lowercase();
        let list = saved["items"].as_array().cloned().unwrap_or_default();
        warehouse = list
            .iter()
            .find(|w| w["name"].as_str().is_some_and(|n| n.to_lowercase() == key))
            .and_then(|w| w["id"].as_str())
            .unwrap_or_default()
            .to_owned();
    }
    let status = match input.decision {
        Decision::Approve => "approved",
        Decision::Changes => "changes",
        Decision::Reject => "rejected",
    };
    in_tx!(records, org, actor, |tx| {
        let mut set = doc! { "status": status, "note": &note, "decidedAt": now_ms(), "decidedBy": &actor.email, "warehouse": &warehouse };
        if input.decision == Decision::Approve {
            set.insert("serves", &p.pincodes);
        }
        let open = doc! { "_id": id, "orgId": org, "status": "pending" };
        if tx.update(COLL, open, doc! { "$set": set }).await? {
            Ok(())
        } else {
            Err(conflict("Somebody decided this place meanwhile."))
        }
    })?;
    queue(records, org, &Find::default()).await
}

/// What a seller's products cannot be sent to: the name of the seller who does not deliver to `postal`, when one of the
/// products belongs to a seller with approved places that do not reach it.
pub async fn out_of_reach(
    records: &Records,
    org: &str,
    products: &[String],
    postal: &str,
) -> ApiResult<Option<String>> {
    let owners = super::owners(records, org, products).await?;
    let vendors: BTreeSet<&String> = owners.iter().map(|(_, v)| v).collect();
    let code = plain(postal);
    for v in vendors {
        let live: Vec<Place> = all_of(records, org, v)
            .await?
            .into_iter()
            .filter(|p| !p.warehouse.is_empty())
            .collect();
        if live.is_empty()
            || live
                .iter()
                .any(|p| p.serves.is_empty() || p.serves.contains(&code))
        {
            continue;
        }
        let name = super::get(records, org, v).await?.name;
        return Ok(Some(name));
    }
    Ok(None)
}
