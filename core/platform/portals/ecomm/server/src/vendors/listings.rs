//! What sellers ask for: a new product to sell, or a change to one of theirs. Nothing reaches the shop page before staff
//! look at it. The request keeps what the seller typed (the same fields as a product); staff approve it, which makes
//! or changes the product, or say no, or ask for changes.

use super::{OWNS, Vendor, basis, places};
use crate::in_tx;
use crate::links;
use crate::notices::Letter;
use crate::own::{self, Find};
use crate::products::{self, Detail, Input};
use crate::settings::Settings;
use crate::stock::Adjust;
use crate::tx::Stored;
use crate::util::{bad_field, clean, conflict, iso, new_id, s};
use mongodb::bson::{self, Bson, DateTime, Document, doc};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::records::{Actor, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const COLL: &str = "_shop_listings";
/// The most photos of one request.
const PHOTOS: usize = 12;
const MISSING: &str = "There is no such request.";
pub const STATUSES: [&str; 5] = ["pending", "changes", "approved", "rejected", "withdrawn"];
/// What a seller may set on a product; the shop sets the rest (the web address, the price rules, what stands out).
const ALLOWED: [&str; 15] = [
    "name",
    "images",
    "productType",
    "category",
    "brand",
    "tags",
    "shortDescription",
    "description",
    "returnable",
    "video",
    "seoTitle",
    "seoDescription",
    "trackStock",
    "allowBackorder",
    "lowStockAt",
];

fn at(d: &Document, k: &str) -> Value {
    d.get_datetime(k).map_or(Value::Null, |t| json!(iso(*t)))
}

fn text<'a>(d: &'a Document, k: &str) -> &'a str {
    d.get_str(k).unwrap_or("")
}

/// The request as the seller sent it: only what a seller may set, as a product input.
fn cleaned(raw: &Value, new: bool) -> ApiResult<(Input, Value)> {
    let Some(map) = raw.as_object() else {
        return Err(ApiError::bad_request("Send the product as an object."));
    };
    let mut map = map.clone();
    map.remove("version");
    map.remove("facets");
    map.remove("subscribe");
    map.remove("content");
    let values = map
        .get("values")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(k) = values.keys().find(|k| !ALLOWED.contains(&k.as_str())) {
        return Err(bad_field(
            &format!("values.{k}"),
            "The shop decides this; a seller cannot set it.",
        ));
    }
    if new && s(&values, "name").trim().is_empty() {
        return Err(bad_field("values.name", "Name the product."));
    }
    map.insert("values".into(), Value::Object(values));
    let input: Input = serde_json::from_value(Value::Object(map.clone()))
        .map_err(|e| ApiError::bad_request(format!("The request is not right: {e}.")))?;
    if new && input.variants.as_ref().is_none_or(Vec::is_empty) {
        return Err(bad_field("variants", "Give the product a price."));
    }
    Ok((input, Value::Object(map)))
}

/// Where the seller's product lies: one of their approved places, or the only one they have.
async fn place_of(records: &Records, org: &str, v: &Vendor, map: &mut Value) -> ApiResult<()> {
    let given = map["warehouse"].as_str().unwrap_or("").to_owned();
    let mine = places::approved(records, org, &v.id).await?;
    if !given.is_empty() {
        if !mine.iter().any(|(_, w)| *w == given) {
            return Err(bad_field(
                "warehouse",
                "Choose one of your approved places.",
            ));
        }
    } else if let [(_, w)] = mine.as_slice() {
        map["warehouse"] = json!(w);
    }
    Ok(())
}

/// The photos of a request, with what is known of each file; their ids.
async fn photos(records: &Records, org: &str, map: &mut Value) -> ApiResult<Vec<String>> {
    let Some(images) = map["values"].get("images").filter(|v| !v.is_null()) else {
        return Ok(Vec::new());
    };
    if images.as_array().is_some_and(|a| a.len() > PHOTOS) {
        let why = format!("Add at most {PHOTOS} photos.");
        return Err(bad_field("values.images", why));
    }
    let mut one = Map::new();
    one.insert("images".into(), images.clone());
    links::check(records, org, products::MODULE, &mut one, None)
        .await
        .map_err(|mut e| {
            if let Some((_, fields)) = &mut e.extra {
                let why = fields["images"].take();
                *fields = json!({ "values.images": why });
            }
            e
        })?;
    let images = one.remove("images").unwrap_or_default();
    let ids = images.as_array().into_iter().flatten();
    let ids = ids
        .filter_map(|f| f["id"].as_str().map(str::to_owned))
        .collect();
    map["values"]["images"] = images;
    Ok(ids)
}

/// What a request's photos are held under until it is decided.
fn held(id: &str) -> String {
    format!("listing:{id}")
}

/// A seller asks for a new product (`product` None) or a change to one of theirs, or sends a request again that staff
/// gave back (`again`).
pub async fn submit(
    records: &Records,
    org: &str,
    v: &Vendor,
    product: Option<&str>,
    again: Option<&str>,
    raw: &Value,
    actor: &Actor,
) -> ApiResult<Value> {
    if !v.live() {
        return Err(conflict(
            "Only a seller the shop approved can list products.",
        ));
    }
    let (input, mut kept) = cleaned(raw, product.is_none())?;
    let now: Detail = match product {
        Some(p) => mine(records, org, v, p).await?.detail()?,
        None => Detail::default(),
    };
    let errors = products::look(&input, &now);
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    let photos = photos(records, org, &mut kept).await?;
    place_of(records, org, v, &mut kept).await?;
    let title = s(kept["values"].as_object().unwrap_or(&Map::new()), "name").to_owned();
    let stored = bson::to_document(&kept).map_err(|e| ApiError::internal(&e))?;
    let id = again.map_or_else(new_id, str::to_owned);
    if again.is_none() {
        files::hold(&records.db, org, &held(&id), &photos).await?;
    }
    let saved = in_tx!(records, org, actor, |tx| {
        if let Some(p) = product {
            let mine = doc! { "orgId": org, "vendor": &v.id, "product": p };
            if tx.find_one(OWNS, mine).await?.is_none() {
                return Err(ApiError::not_found("There is no such product."));
            }
            let open = doc! { "orgId": org, "product": p, "status": { "$in": ["pending", "changes"] }, "_id": { "$ne": &id } };
            if tx.find_one(COLL, open).await?.is_some() {
                return Err(conflict(
                    "A change to this product waits for the shop already.",
                ));
            }
        }
        if again.is_some() {
            let filter = doc! { "_id": &id, "orgId": org, "vendor": &v.id, "status": "changes" };
            let set = doc! { "input": &stored, "status": "pending", "title": &title, "note": "", "createdAt": DateTime::now() };
            if !tx.update(COLL, filter, doc! { "$set": set }).await? {
                return Err(ApiError::not_found(MISSING));
            }
        } else {
            let row = doc! { "_id": &id, "orgId": org, "vendor": &v.id, "kind": if product.is_some() { "change" } else { "new" },
            "product": product.unwrap_or(""), "title": &title, "input": &stored, "status": "pending", "note": "",
            "createdAt": DateTime::now(), "createdBy": &actor.email };
            tx.insert(COLL, row).await?;
        }
        let settings = Settings::of(tx.records, org).await?;
        let line = format!(
            "{} sent {} for the shop to look at: {title}.",
            v.name,
            if product.is_some() {
                "a change to a product"
            } else {
                "a new product"
            }
        );
        crate::notices::desk(
            tx,
            &settings,
            format!("Product request: {title}"),
            vec![line],
            "sellers",
        )
        .await?;
        Ok(id.clone())
    });
    if saved.is_err() && again.is_none() {
        files::hold(&records.db, org, &held(&id), &[]).await?;
    }
    let saved = saved?;
    // Only now is it sure that the request to send again is theirs.
    files::hold(&records.db, org, &held(&saved), &photos).await?;
    show(records, org, &saved, Some(&v.id)).await
}

/// The seller takes a request back while the shop has not decided it.
pub async fn withdraw(
    records: &Records,
    org: &str,
    v: &Vendor,
    id: &str,
    actor: &Actor,
) -> ApiResult<Value> {
    in_tx!(records, org, actor, |tx| {
        let filter = doc! { "_id": id, "orgId": org, "vendor": &v.id, "status": { "$in": ["pending", "changes"] } };
        let change = doc! { "$set": { "status": "withdrawn", "decidedAt": DateTime::now(), "decidedBy": &actor.email } };
        if tx.update(COLL, filter, change).await? {
            Ok(())
        } else {
            Err(conflict("Only a request that waits can be taken back."))
        }
    })?;
    files::hold(&records.db, org, &held(id), &[]).await?;
    show(records, org, id, Some(&v.id)).await
}

fn row(d: &Document, names: &Map<String, Value>) -> Value {
    let vendor = text(d, "vendor");
    let input = d
        .get_document("input")
        .ok()
        .and_then(|i| bson::from_document::<Value>(i.clone()).ok())
        .unwrap_or(Value::Null);
    json!({ "id": text(d, "_id"), "vendor": vendor, "vendorName": names.get(vendor), "kind": text(d, "kind"), "product": text(d, "product"),
        "title": text(d, "title"), "status": text(d, "status"), "note": text(d, "note"), "createdAt": at(d, "createdAt"), "createdBy": text(d, "createdBy"),
        "decidedAt": at(d, "decidedAt"), "decidedBy": text(d, "decidedBy"), "input": input,
        "commission": d.get_i64("commission").ok().map(super::percent) })
}

async fn names(records: &Records, org: &str) -> ApiResult<Map<String, Value>> {
    let all = own::some(records, super::COLL, doc! { "orgId": org }, super::LIMIT).await?;
    Ok(all
        .iter()
        .filter_map(|d| {
            Some((
                d.get_str("_id").ok()?.to_owned(),
                json!(d.get_str("name").ok()?),
            ))
        })
        .collect())
}

/// Requests of one status (all when empty), oldest first so the oldest waits least; of one seller or of every seller.
pub async fn list(
    records: &Records,
    org: &str,
    find: &Find,
    vendor: Option<&str>,
) -> ApiResult<Value> {
    let filter = find.narrow(org, &STATUSES, vendor, &["title"])?;
    let sort = if vendor.is_some() {
        doc! { "createdAt": -1 }
    } else {
        doc! { "createdAt": 1 }
    };
    let (items, total): (Vec<Document>, u64) = find.of(records, COLL, filter, sort).await?;
    let names = names(records, org).await?;
    let by = own::status_counts(records, COLL, org, &STATUSES).await?;
    Ok(
        json!({ "items": items.iter().map(|d| row(d, &names)).collect::<Vec<_>>(), "total": total, "counts": by }),
    )
}

/// One request; for staff with the product as it is now, when it is a change.
pub async fn show(
    records: &Records,
    org: &str,
    id: &str,
    vendor: Option<&str>,
) -> ApiResult<Value> {
    let mut one = doc! { "_id": id, "orgId": org };
    if let Some(v) = vendor {
        one.insert("vendor", v);
    }
    let found = own::some(records, COLL, one, 1).await?;
    let Some(d) = found.first() else {
        return Err(ApiError::not_found(MISSING));
    };
    let mut out = row(d, &names(records, org).await?);
    let product = text(d, "product");
    if !product.is_empty() {
        let p = crate::tx::read(records, org, products::MODULE, product, products::MISSING).await;
        if let Ok(p) = p {
            out["current"] = products::view(records, org, &p).await?;
        }
    }
    for (module, field) in [("categories", "category"), ("brands", "brand")] {
        // What the request names by id, by name.
        let wanted = out["input"]["values"][field].as_str().unwrap_or("");
        let one = doc! { "orgId": org, "_id": wanted };
        if let Some(d) = own::some(records, module, one, 1).await?.first() {
            let name = d
                .get_document("values")
                .ok()
                .map_or("", |v| text(v, "name"));
            out["names"][field] = json!(name);
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    /// Makes the product, or changes it.
    Approve,
    /// Gives the request back to the seller to be changed.
    Changes,
    Reject,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Decide {
    pub decision: Decision,
    /// What the seller reads; needed unless the request is approved.
    #[serde(default)]
    pub note: String,
    /// The shop's commission on this product in percent; left out, the seller's.
    #[serde(default)]
    pub commission: Option<f64>,
    /// Put a new product on sale at once; otherwise it stays a draft for staff to finish.
    #[serde(default)]
    pub publish: bool,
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
    let commission = input
        .commission
        .map(|c| basis(c, "commission"))
        .transpose()?;
    let found = own::some(records, COLL, doc! { "_id": id, "orgId": org }, 1).await?;
    let Some(d) = found.into_iter().next() else {
        return Err(ApiError::not_found(MISSING));
    };
    if !["pending", "changes"].contains(&text(&d, "status"))
        || (text(&d, "status") == "changes" && input.decision != Decision::Reject)
    {
        return Err(conflict(
            "This request was decided already or waits for the seller.",
        ));
    }
    let vendor = super::get(records, org, text(&d, "vendor")).await?;
    let mut product = text(&d, "product").to_owned();
    if input.decision == Decision::Approve {
        if !vendor.live() {
            return Err(conflict("The seller is not approved now."));
        }
        let raw = d
            .get_document("input")
            .ok()
            .and_then(|i| bson::from_document::<Value>(i.clone()).ok())
            .unwrap_or(Value::Null);
        let (mut input_for, _) = cleaned(&raw, product.is_empty())?;
        if product.is_empty() {
            let status = if input.publish { "active" } else { "draft" };
            input_for.values.insert("status".into(), json!(status));
            product = products::save(records, org, None, &input_for, actor)
                .await?
                .id()
                .to_owned();
        } else {
            products::save(records, org, Some(&product), &input_for, actor).await?;
        }
    }
    let (status, subject, line) = match input.decision {
        Decision::Approve => (
            "approved",
            "Your product request was approved",
            "The shop approved your request.",
        ),
        Decision::Changes => (
            "changes",
            "Your product request needs changes",
            "The shop asks you to change your request and send it again.",
        ),
        Decision::Reject => (
            "rejected",
            "Your product request was not accepted",
            "The shop did not accept your request.",
        ),
    };
    in_tx!(records, org, actor, |tx| {
        let mut set = doc! { "status": status, "note": &note, "decidedAt": DateTime::now(), "decidedBy": &actor.email, "product": &product };
        if let Some(c) = commission {
            set.insert("commission", c);
        }
        let open = doc! { "_id": id, "orgId": org, "status": { "$in": ["pending", "changes"] } };
        if !tx.update(COLL, open, doc! { "$set": set }).await? {
            return Err(conflict("Somebody decided this request meanwhile."));
        }
        if input.decision == Decision::Approve {
            let key = doc! { "orgId": org, "product": &product };
            let mut own_row = doc! { "orgId": org, "vendor": &vendor.id, "product": &product, "listing": id, "held": false };
            if let Some(c) = commission {
                own_row.insert("commission", c);
            }
            if tx.find_one(OWNS, key.clone()).await?.is_none() {
                own_row.insert("_id", new_id());
                tx.insert(OWNS, own_row).await?;
            } else if let Some(c) = commission {
                tx.update(OWNS, key, doc! { "$set": { "commission": c } })
                    .await?;
            }
        }
        let settings = Settings::of(tx.records, org).await?;
        for to in &vendor.users {
            let title = text(&d, "title");
            let letter = Letter {
                kind: "seller",
                subject: subject.to_owned(),
                name: vendor.name.clone(),
                lines: vec![line.to_owned(), title.to_owned(), note.clone()],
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
    if input.decision != Decision::Changes {
        // The product has its photos now, or nobody needs them.
        files::hold(&records.db, org, &held(id), &[]).await?;
    }
    show(records, org, id, None).await
}

/// The products of a seller as the seller's page lists them.
pub async fn products_of(
    records: &Records,
    org: &str,
    v: &Vendor,
    find: &Find,
) -> ApiResult<Value> {
    let ids = super::product_ids(records, org, &v.id).await?;
    let mut filter = doc! { "orgId": org, "deletedAt": Bson::Null, "_id": { "$in": &ids } };
    find.words(&mut filter, &["values.name", "values.sku"]);
    let (found, total): (Vec<Document>, u64) = find
        .of(records, products::MODULE, filter, doc! { "updatedAt": -1 })
        .await?;
    let open = own::some(records, COLL, doc! { "orgId": org, "vendor": &v.id, "status": { "$in": ["pending", "changes"] }, "kind": "change" }, 500).await?;
    let waiting: Vec<&str> = open.iter().map(|d| text(d, "product")).collect();
    let items: Vec<Value> = found
        .iter()
        .map(|d| {
            let id = text(d, "_id");
            let v = d.get_document("values").ok().and_then(|x| bson::from_document::<Map<String, Value>>(x.clone()).ok()).unwrap_or_default();
            json!({ "id": id, "name": s(&v, "name"), "status": s(&v, "status"), "sku": s(&v, "sku"), "price": v.get("price"), "stock": v.get("stock"),
                "paused": d.get_document("detail").is_ok_and(|x| x.get_bool("paused").unwrap_or(false)), "stockStatus": s(&v, "stockStatus"), "waiting": waiting.contains(&id) })
        })
        .collect();
    Ok(json!({ "items": items, "total": total }))
}

/// A product of the seller as it is stored.
async fn mine(records: &Records, org: &str, v: &Vendor, id: &str) -> ApiResult<Stored> {
    let mine = doc! { "orgId": org, "vendor": &v.id, "product": id };
    if own::some(records, OWNS, mine, 1).await?.is_empty() {
        return Err(ApiError::not_found("There is no such product."));
    }
    crate::tx::read(records, org, products::MODULE, id, products::MISSING).await
}

/// A product of the seller, for the form that asks for a change.
pub async fn product(records: &Records, org: &str, v: &Vendor, id: &str) -> ApiResult<Value> {
    products::view(records, org, &mine(records, org, v, id).await?).await
}

/// The seller changes the stock of their product; the shop need not agree to that. The log says who did it.
pub async fn stock(
    records: &Records,
    org: &str,
    v: &Vendor,
    id: &str,
    input: &Adjust,
    actor: &Actor,
) -> ApiResult<Value> {
    let d: Detail = mine(records, org, v, id).await?.detail()?;
    for (i, l) in input.lines.iter().enumerate() {
        if !d.variants.iter().any(|x| x.id == l.variant) {
            let field = format!("lines.{i}");
            return Err(bad_field(&field, "This is not a size of your product."));
        }
    }
    let lines = crate::stock::adjust(records, org, input, actor).await?;
    Ok(json!({ "lines": lines }))
}

/// The seller takes their product off the shop page for a while (`on` false), or puts back what they took off.
pub async fn pause(
    records: &Records,
    org: &str,
    v: &Vendor,
    id: &str,
    on: bool,
    actor: &Actor,
) -> ApiResult<Value> {
    let p = mine(records, org, v, id).await?;
    let status = s(p.values(), "status");
    let paused = p.detail::<Detail>()?.paused;
    match (on, status) {
        (true, "active") => return Ok(json!({ "status": "active", "paused": false })),
        (true, _) if !paused => {
            return Err(conflict("The shop took this product off. Ask the shop."));
        }
        (true, _) if !v.visible => {
            return Err(conflict("The shop has your products off its page now."));
        }
        (false, "active") => {}
        (false, _) if paused => return Ok(json!({ "status": status, "paused": true })),
        (false, _) => return Err(conflict("This product is not on sale.")),
        _ => {}
    }
    let to = if on { "active" } else { "draft" };
    let done = products::stand(records, org, &[id.to_owned()], to, !on, actor).await?;
    if let Some(why) = done.iter().find_map(|r| r["error"].as_str()) {
        return Err(conflict(why.to_owned()));
    }
    Ok(json!({ "status": to, "paused": !on }))
}

/// What a seller picks from on the product form: the shop's categories and brands and their own approved places.
pub async fn lookups(records: &Records, org: &str, v: &Vendor) -> ApiResult<Value> {
    let named = |module: &'static str| async move {
        let all = records.all(org, module, &Map::new()).await?;
        Ok::<Vec<Value>, ApiError>(
            all.iter()
                .map(|r| json!({ "id": r.id, "name": s(&r.values, "name") }))
                .collect(),
        )
    };
    let places = places::approved(records, org, &v.id).await?;
    let places: Vec<Value> = places
        .iter()
        .map(|(n, w)| json!({ "id": w, "name": n }))
        .collect();
    Ok(
        json!({ "categories": named("categories").await?, "brands": named("brands").await?, "places": places }),
    )
}
