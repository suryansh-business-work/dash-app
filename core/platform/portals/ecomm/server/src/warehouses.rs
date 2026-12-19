//! Where products lie and couriers fetch parcels. One warehouse is the main one: what names none lies there. An order
//! with products of two warehouses goes out in two parcels (see `parcels`). The courier has to know the address too:
//! Integrations is asked to register it, and says later how it went.

use crate::in_tx;
use crate::orders::Address;
use crate::own::{self, read, rows, whole, write};
use crate::products;
use crate::settings::Settings;
use crate::tx::Tx;
use crate::util::{Values, bad_field, clean, conflict, new_id, now_ms, plural, s};
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use portal_engine::values::{FieldErrors, is_email};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

pub const COLL: &str = "_shop_warehouses";
const MISSING: &str = "There is no such warehouse.";
/// What this portal asks Integrations for, as for parcels.
const ASK: &str = "shipping-requests";
pub const KIND: &str = "pickup";
/// How long the courier may think about it.
const PATIENCE: i64 = 20 * 60_000;
const NO_ANSWER: &str =
    "No answer came. Check that Integrations has a courier that works, and try again.";
const MOST: i64 = 200;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Asked {
    id: String,
    at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Warehouse {
    #[serde(rename = "_id")]
    pub id: String,
    org_id: String,
    pub name: String,
    /// The name in small letters: no two are called the same.
    key: String,
    /// What the courier calls the address.
    pub pickup: String,
    pub address: Address,
    email: String,
    /// The organization, on its main warehouse only: an index allows one.
    #[serde(skip_serializing_if = "Option::is_none")]
    main_of: Option<String>,
    /// Whether the courier knows it: empty (never asked), `ready`, `waiting` (the courier checks it) or `failed`.
    courier: String,
    /// What the courier said about it.
    note: String,
    asked: Option<Asked>,
    /// Changes with every product put there, so that one that is deleted in this moment is not used.
    used_at: i64,
}

impl Warehouse {
    pub fn main(&self) -> bool {
        self.main_of.is_some()
    }

    fn waits(&self) -> bool {
        let asked = self.asked.as_ref();
        asked.is_some_and(|a| now_ms() - a.at < PATIENCE)
    }

    fn json(&self, products: i64) -> Value {
        let late = self.asked.is_some() && !self.waits();
        let (courier, note) = if late {
            ("failed", NO_ANSWER)
        } else {
            (self.courier.as_str(), self.note.as_str())
        };
        json!({
            "id": self.id, "name": self.name, "pickup": self.pickup, "address": self.address, "email": self.email,
            "main": self.main(), "courier": courier, "note": note, "waiting": self.waits(), "products": products,
        })
    }

    async fn save(&self, tx: &mut Tx<'_>) -> ApiResult<()> {
        let mut set = write(self)?;
        set.remove("_id");
        let mut change = doc! { "$set": set };
        if self.main_of.is_none() {
            change.insert("$unset", doc! { "mainOf": "" });
        }
        let filter = doc! { "_id": &self.id, "orgId": &self.org_id };
        tx.update(COLL, filter, change).await?;
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Input {
    /// Such as North store.
    pub name: String,
    /// What the courier calls the address; left empty, the name.
    pub pickup: String,
    /// Who hands the parcels over (name, phone) and where.
    pub address: Address,
    pub email: String,
    /// Products that name no warehouse lie here. There is always exactly one.
    pub main: bool,
}

impl Input {
    fn cleaned(&self) -> ApiResult<Self> {
        let name = clean(&self.name, 60, "name")?;
        let pickup = clean(&self.pickup, 60, "pickup")?;
        let address = self.address.cleaned("address")?;
        let email = self.email.trim().to_lowercase();
        let code = address.postal_code.len();
        let digits = address.phone.chars().filter(char::is_ascii_digit);
        let mut errors = FieldErrors::new();
        for (key, wrong, why) in [
            ("name", name.is_empty(), "Name the warehouse."),
            (
                "email",
                !email.is_empty() && !is_email(&email),
                "Enter a full email address.",
            ),
            (
                "address.name",
                address.name.is_empty(),
                "Say who hands the parcels over.",
            ),
            (
                "address.phone",
                digits.count() < 10,
                "Use a phone number with at least 10 digits.",
            ),
            ("address.line1", address.line1.is_empty(), "Fill this in."),
            ("address.city", address.city.is_empty(), "Fill this in."),
            ("address.region", address.region.is_empty(), "Fill this in."),
            (
                "address.postalCode",
                !(3..=10).contains(&code),
                "Use 3 to 10 characters.",
            ),
            (
                "address.country",
                address.country.is_empty(),
                "Fill this in.",
            ),
        ] {
            if wrong {
                errors.insert(key.into(), why.into());
            }
        }
        if !errors.is_empty() {
            return Err(ApiError::invalid(errors));
        }
        let pickup = if pickup.is_empty() {
            name.clone()
        } else {
            pickup
        };
        Ok(Self {
            name,
            pickup,
            address,
            email,
            main: self.main,
        })
    }
}

/* -------------------------------- what others ask -------------------------- */

async fn one(records: &Records, filter: Document) -> ApiResult<Option<Warehouse>> {
    let coll = records.db.collection::<Document>(COLL);
    coll.find_one(filter).await?.map(read).transpose()
}

/// The main warehouse's id, or nothing for a shop without warehouses.
pub async fn main_id(records: &Records, org: &str) -> ApiResult<Option<String>> {
    let found = one(records, doc! { "orgId": org, "mainOf": org }).await?;
    Ok(found.map(|w| w.id))
}

/// Where a courier fetches what lies in `id`: what the courier calls the address, and its postal code. The settings
/// say it for shops without warehouses.
pub async fn pickup(
    records: &Records,
    org: &str,
    id: &str,
    settings: &Settings,
) -> ApiResult<(String, String)> {
    let found = if id.is_empty() {
        None
    } else {
        one(records, doc! { "_id": id, "orgId": org }).await?
    };
    Ok(found.map_or_else(
        || {
            (
                settings.shipping.pickup.clone(),
                settings.shipping.from.clone(),
            )
        },
        |w| (w.pickup, w.address.postal_code),
    ))
}

/// The names of all warehouses by id.
pub async fn names(records: &Records, org: &str) -> ApiResult<HashMap<String, String>> {
    let all = own::some(records, COLL, doc! { "orgId": org }, MOST).await?;
    let all: Vec<Warehouse> = all.into_iter().map(read).collect::<ApiResult<_>>()?;
    Ok(all.into_iter().map(|w| (w.id, w.name)).collect())
}

/// Puts a product into a warehouse: it has to be there, and stays until this is saved.
pub async fn hold(tx: &mut Tx<'_>, id: &str) -> ApiResult<()> {
    let filter = doc! { "_id": id, "orgId": tx.org };
    let there = doc! { "$set": { "usedAt": now_ms() }, "$inc": { "uses": 1_i64 } };
    if id.is_empty() || tx.update(COLL, filter, there).await? {
        Ok(())
    } else {
        Err(bad_field("warehouse", "Choose one of the warehouses."))
    }
}

/* ------------------------------- what staff do ----------------------------- */

/// All of them, the main one first, with how many products name each.
pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let mut all: Vec<Warehouse> = own::some(records, COLL, doc! { "orgId": org }, MOST)
        .await?
        .into_iter()
        .map(read)
        .collect::<ApiResult<_>>()?;
    all.sort_by_key(|w| (!w.main(), w.key.clone()));
    let counted = vec![
        doc! { "$match": { "orgId": org, "deletedAt": Bson::Null, "detail.warehouse": { "$gt": "" } } },
        doc! { "$group": { "_id": "$detail.warehouse", "n": { "$sum": 1_i64 } } },
    ];
    let counted = rows(records, products::MODULE, counted).await?;
    let of = |id: &str| {
        let row = counted.iter().find(|r| r.get_str("_id") == Ok(id));
        row.map_or(0, |r| whole(r, "n"))
    };
    let items: Vec<Value> = all.iter().map(|w| w.json(of(&w.id))).collect();
    Ok(json!({ "items": items }))
}

async fn load(tx: &mut Tx<'_>, id: &str) -> ApiResult<Warehouse> {
    let filter = doc! { "_id": id, "orgId": tx.org };
    let found = tx.find_one(COLL, filter).await?;
    read(found.ok_or_else(|| ApiError::not_found(MISSING))?)
}

/// Adds (`id` None) or changes a warehouse. The first one is the main one.
pub async fn save(
    records: &Records,
    org: &str,
    id: Option<&str>,
    input: &Input,
    actor: &Actor,
) -> ApiResult<Value> {
    let f = input.cleaned()?;
    let key = f.name.to_lowercase();
    in_tx!(records, org, actor, |tx| {
        let mut w = match id {
            Some(id) => load(tx, id).await?,
            None => Warehouse {
                id: new_id(),
                org_id: org.to_owned(),
                ..Warehouse::default()
            },
        };
        let same = doc! { "orgId": org, "key": &key, "_id": { "$ne": &w.id } };
        if tx.find_one(COLL, same).await?.is_some() {
            return Err(bad_field("name", "Another warehouse has this name."));
        }
        let main = doc! { "orgId": org, "mainOf": org, "_id": { "$ne": &w.id } };
        let other = tx.find_one(COLL, main.clone()).await?.is_some();
        if w.main() && !f.main {
            let why = "Make another warehouse the main one instead.";
            return Err(bad_field("main", why));
        }
        if f.main && other {
            tx.update(COLL, main, doc! { "$unset": { "mainOf": "" } })
                .await?;
        }
        if (&w.pickup, &w.address) != (&f.pickup, &f.address) {
            // The courier has the address that was there before.
            (w.courier, w.note, w.asked) = (String::new(), String::new(), None);
        }
        (w.name, w.key) = (f.name.clone(), key.clone());
        (w.pickup, w.address, w.email) = (f.pickup.clone(), f.address.clone(), f.email.clone());
        w.main_of = (f.main || !other).then(|| org.to_owned());
        if id.is_some() {
            w.save(tx).await?;
        } else {
            tx.insert(COLL, write(&w)?).await?;
        }
        Ok(())
    })?;
    list(records, org).await
}

/// Deletes a warehouse nothing lies in. The main one only as the last.
pub async fn delete(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<Value> {
    in_tx!(records, org, actor, |tx| {
        let w = load(tx, id).await?;
        let others = doc! { "orgId": org, "_id": { "$ne": id } };
        if w.main() && tx.find_one(COLL, others).await?.is_some() {
            return Err(conflict("Make another warehouse the main one first."));
        }
        let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
        let used = tx
            .all(products::MODULE, doc! { "detail.warehouse": id })
            .await?;
        if !used.is_empty() {
            let n = plural(count(used.len()), "product lies", "products lie");
            return Err(conflict(format!("{n} there. Move them first.")));
        }
        let waiting = doc! { "detail.lines.warehouse": id, "values.status": { "$in": ["pending", "paid", "packed"] } };
        let open = tx.all(crate::orders::MODULE, waiting).await?;
        if !open.is_empty() {
            let n = plural(count(open.len()), "order is", "orders are");
            return Err(conflict(format!("{n} still to be sent from there.")));
        }
        tx.remove(COLL, doc! { "_id": id, "orgId": org }).await
    })?;
    list(records, org).await
}

/// Asks the courier to take parcels there, or how far that is.
pub async fn register(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<Value> {
    let settings = Settings::of(records, org).await?;
    if !settings.shipping.on {
        return Err(conflict(
            "Turn on booking couriers in the shop settings first.",
        ));
    }
    in_tx!(records, org, actor, |tx| {
        let mut w = load(tx, id).await?;
        if w.waits() {
            return Err(conflict("The courier has not answered yet. Wait a moment."));
        }
        let a = &w.address;
        let with = json!({
            "status": "queued", "kind": KIND, "pickup": w.pickup, "name": a.name, "phone": a.phone, "email": w.email,
            "line1": a.line1, "line2": a.line2, "city": a.city, "state": a.region, "postcode": a.postal_code,
            "country": a.country,
        });
        let request = new_id();
        tx.ask(ASK, &request, &with).await?;
        w.asked = Some(Asked {
            id: request,
            at: now_ms(),
        });
        w.note.clear();
        w.save(tx).await
    })?;
    list(records, org).await
}

/// Takes the answer to [`register`]: `data.status` is `ready`, or `waiting` while the courier checks the address.
pub async fn answered(records: &Records, org: &str, request: &str, v: &Values) -> ApiResult<()> {
    let by = Actor::person("courier@ecomm");
    in_tx!(records, org, &by, |tx| {
        let filter = doc! { "orgId": org, "asked.id": request };
        let Some(d) = tx.find_one(COLL, filter).await? else {
            return Ok(());
        };
        let mut w: Warehouse = read(d)?;
        w.asked = None;
        let data = v.get("data").and_then(Value::as_object);
        let (courier, note) = match data.filter(|_| s(v, "status") == "completed") {
            Some(d) if s(d, "status") == "waiting" => ("waiting", s(d, "note")),
            Some(d) => ("ready", s(d, "note")),
            None => ("failed", s(v, "error")),
        };
        w.courier = courier.into();
        w.note = note.chars().take(400).collect();
        if courier == "failed" && w.note.is_empty() {
            w.note = NO_ANSWER.into();
        }
        w.save(tx).await
    })
}
