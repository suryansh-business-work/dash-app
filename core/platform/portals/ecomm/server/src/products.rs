//! Products: their plain fields, options, variants and page texts, what they need to go on sale, and their stock
//! figures. A product without options has exactly one variant.

mod shape;

use crate::money;
use crate::settings::Settings;
use crate::tx::{self, Save, Stored, Tx, checked, next_number, same_version};
use crate::util::{Values, bad_field, conflict, int, opt, plural, s, slugify, yes};
use crate::{activity, in_tx, links, stock, warehouses};
use mongodb::bson::{Bson, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use portal_engine::values::FieldErrors;
use serde_json::{Map, Value, json};
pub use shape::{Content, Detail, Facet, Input, Subscribe, Variant};
use shape::{clean_content, clean_options, clean_subscribe, clean_variants};
use std::collections::{BTreeSet, HashSet};

pub const MODULE: &str = "products";
pub const MISSING: &str = "No such product.";

/// Fields people fill in; the rest of the module is worked out here.
pub const EDITABLE: [&str; 23] = [
    "name",
    "slug",
    "status",
    "productType",
    "category",
    "brand",
    "tags",
    "lowStockAt",
    "trackStock",
    "allowBackorder",
    "taxRate",
    "taxCode",
    "images",
    "shortDescription",
    "description",
    "badge",
    "featured",
    "returnable",
    "noCod",
    "video",
    "videoFile",
    "seoTitle",
    "seoDescription",
];

/// The level at which a product counts as low.
pub fn low_at(values: &Values, settings: &Settings) -> i64 {
    if values.get("lowStockAt").is_some_and(|v| !v.is_null()) {
        int(values, "lowStockAt")
    } else {
        settings.low_stock_at
    }
}

/// `in-stock`, `low-stock`, `out-of-stock` or `not-tracked`.
pub fn stock_status(values: &Values, variants: &[Variant], settings: &Settings) -> &'static str {
    if !yes(values, "trackStock") {
        return "not-tracked";
    }
    let low = low_at(values, settings);
    let on_sale: Vec<i64> = variants
        .iter()
        .filter(|v| v.active)
        .map(|v| v.stock)
        .collect();
    if on_sale.iter().all(|n| *n <= 0) {
        "out-of-stock"
    } else if on_sale.iter().any(|n| *n <= low) {
        "low-stock"
    } else {
        "in-stock"
    }
}

/// Writes what the variants say into the plain fields the lists show.
pub fn figures(values: &mut Values, variants: &[Variant], settings: &Settings) {
    let cheapest = variants.iter().filter(|v| v.active).min_by_key(|v| v.price);
    let codes: BTreeSet<&str> = variants
        .iter()
        .flat_map(|v| [v.sku.as_str(), v.barcode.as_str()])
        .filter(|c| !c.is_empty())
        .collect();
    let codes: Vec<&str> = codes.into_iter().collect();
    let status = stock_status(values, variants, settings);
    for (k, v) in [
        ("sku", json!(variants.first().map(|v| &v.sku))),
        ("codes", json!(codes.join(" "))),
        ("price", money::major(cheapest.map_or(0, |v| v.price))),
        (
            "compareAtPrice",
            money::major_opt(cheapest.and_then(|v| v.compare_at_price)),
        ),
        ("weight", json!(variants.first().and_then(|v| v.weight))),
        (
            "stock",
            json!(variants.iter().map(|v| v.stock).sum::<i64>()),
        ),
        ("stockStatus", json!(status)),
        ("variantCount", json!(variants.len())),
    ] {
        values.insert(k.into(), v);
    }
}

/// A courier asks for all four.
fn measured(v: &Variant) -> bool {
    [v.weight, v.length, v.width, v.height]
        .iter()
        .all(|n| n.is_some_and(|n| n > 0))
}

/// The warehouse a product lies in: its own, or the main one.
pub fn lies_in(p: &Stored, main: &str) -> ApiResult<String> {
    let own = p.detail::<Detail>()?.warehouse;
    Ok(if own.is_empty() { main.to_owned() } else { own })
}

/// What a product still needs before it can go on sale: `{ id, label, ok, needed }`. `housed`: it lies in a warehouse.
pub fn checks(
    values: &Values,
    variants: &[Variant],
    settings: &Settings,
    housed: bool,
) -> Vec<Value> {
    let on_sale = || variants.iter().filter(|v| v.active);
    let has = |k: &str| match values.get(k) {
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::String(t)) => !t.is_empty(),
        _ => false,
    };
    let sellable = !yes(values, "trackStock")
        || yes(values, "allowBackorder")
        || on_sale().any(|v| v.stock > 0);
    [
        (
            "price",
            "A price on every variant",
            on_sale().all(|v| v.price > 0),
        ),
        ("photo", "At least one photo", has("images")),
        ("category", "A category", has("category")),
        ("description", "A description", has("description")),
        ("stock", "Something in stock", sellable),
        ("taxCode", "A tax code", has("taxCode")),
        (
            "parcel",
            "The weight and size of every variant",
            on_sale().all(measured),
        ),
        ("warehouse", "A warehouse couriers fetch it from", housed),
    ]
    .into_iter()
    .map(|(id, label, ok)| {
        let needed = id == "price" || settings.publish_needs.iter().any(|n| n == id);
        json!({ "id": id, "label": label, "ok": ok, "needed": needed })
    })
    .collect()
}

fn ready(
    values: &Values,
    variants: &[Variant],
    settings: &Settings,
    housed: bool,
) -> ApiResult<()> {
    let missing: Vec<String> = checks(values, variants, settings, housed)
        .iter()
        .filter(|c| c["needed"] == true && c["ok"] == false)
        .map(|c| c["label"].as_str().unwrap_or_default().to_lowercase())
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(bad_field(
            "status",
            format!(
                "Before it goes on sale the product needs {}.",
                missing.join(", ")
            ),
        ))
    }
}

/// A web address nobody else uses: the one asked for, or the name with a number when it is taken.
async fn free_slug(tx: &mut Tx<'_>, values: &mut Values, id: Option<&str>) -> ApiResult<()> {
    let asked = slugify(s(values, "slug"));
    let name = slugify(s(values, "name"));
    let base = [asked.as_str(), name.as_str(), "product"]
        .into_iter()
        .find(|b| !b.is_empty())
        .unwrap_or_default()
        .to_owned();
    for n in 1..200 {
        let slug = if n == 1 {
            base.clone()
        } else {
            format!("{base}-{n}")
        };
        let filter = doc! { "orgId": tx.org, "deletedAt": Bson::Null, "values.slug": &slug, "_id": { "$ne": id.unwrap_or("") } };
        if tx.find_one(MODULE, filter).await?.is_none() {
            values.insert("slug".into(), json!(slug));
            return Ok(());
        }
        if !asked.is_empty() {
            break;
        }
    }
    Err(bad_field(
        "slug",
        "Another product already uses this web address.",
    ))
}

/// Refuses SKUs another product of the organization uses.
async fn free_skus(tx: &mut Tx<'_>, variants: &[Variant], id: Option<&str>) -> ApiResult<()> {
    let skus: Vec<&str> = variants.iter().map(|v| v.sku.as_str()).collect();
    let filter = doc! { "orgId": tx.org, "deletedAt": Bson::Null, "detail.variants.sku": { "$in": &skus }, "_id": { "$ne": id.unwrap_or("") } };
    let Some(other) = tx.find_one(MODULE, filter).await?.map(Stored::new) else {
        return Ok(());
    };
    let taken: HashSet<String> = other
        .detail::<Detail>()?
        .variants
        .into_iter()
        .map(|v| v.sku)
        .collect();
    let errors: FieldErrors = skus
        .iter()
        .enumerate()
        .filter(|(_, sku)| taken.contains(**sku))
        .map(|(i, _)| {
            (
                format!("variants.{i}.sku"),
                format!("{} already uses this SKU.", s(other.values(), "name")),
            )
        })
        .collect();
    Err(ApiError::invalid(errors))
}

/// Gives variants without a SKU one of the shop's series.
async fn mint(
    records: &Records,
    org: &str,
    settings: &Settings,
    variants: &mut [Variant],
) -> ApiResult<()> {
    if variants.iter().all(|v| !v.sku.is_empty()) {
        return Ok(());
    }
    let n = next_number(records, org, "skus").await?;
    let base = format!("{}{n}", settings.sku_prefix);
    let one = variants.len() == 1;
    for (i, v) in variants.iter_mut().enumerate() {
        if v.sku.is_empty() {
            v.sku = if one {
                base.clone()
            } else {
                format!("{base}-{}", i + 1)
            };
        }
    }
    Ok(())
}

/// `values` as the module takes them; its problems go to `errors` with the others.
fn plain_values(
    records: &Records,
    org: &str,
    values: Values,
    errors: &mut FieldErrors,
) -> ApiResult<Values> {
    let values = match checked(records, org, MODULE, &values) {
        Ok(v) => v,
        Err(ApiError {
            extra: Some((_, Value::Object(fields))),
            ..
        }) => {
            errors.extend(
                fields
                    .iter()
                    .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned())),
            );
            return Ok(values);
        }
        Err(e) => return Err(e),
    };
    if !(0..=1_000_000).contains(&int(&values, "lowStockAt")) {
        errors.insert("lowStockAt".into(), "Enter a whole number from 0.".into());
    }
    Ok(values)
}

/// What a caller says a product has of the shop's filters: only values the filters know.
async fn clean_facets(
    records: &Records,
    org: &str,
    input: &[Facet],
    errors: &mut FieldErrors,
) -> ApiResult<Vec<Facet>> {
    let known = records.all(org, "filters", &Map::new()).await?;
    let mut out: Vec<Facet> = Vec::new();
    for f in input.iter().filter(|f| !f.values.is_empty()) {
        let choices = known
            .iter()
            .find(|k| k.id == f.filter)
            .and_then(|k| k.values.get("choices"))
            .and_then(Value::as_array);
        let fits = |v: &String| choices.is_some_and(|c| c.iter().any(|x| x == v.as_str()));
        if !f.values.iter().all(fits) || out.iter().any(|o| o.filter == f.filter) {
            errors.insert("facets".into(), "Choose from the shop's filters.".into());
        }
        out.push(f.clone());
    }
    Ok(out)
}

/// Creates (`id` None) or changes a product.
pub async fn save(
    records: &Records,
    org: &str,
    id: Option<&str>,
    input: &Input,
    actor: &Actor,
) -> ApiResult<Stored> {
    let settings = Settings::of(records, org).await?;
    if let Some(k) = input
        .values
        .keys()
        .find(|k| !EDITABLE.contains(&k.as_str()))
    {
        return Err(bad_field(
            k,
            "The shop works this out; it cannot be set here.",
        ));
    }
    let before = match id {
        Some(id) => Some(tx::read(records, org, MODULE, id, MISSING).await?),
        None => None,
    };
    if let Some(b) = &before {
        same_version(b, input.version)?;
    }
    let old: Detail = before
        .as_ref()
        .map(Stored::detail)
        .transpose()?
        .unwrap_or_default();
    let mut errors = FieldErrors::new();
    let options = input
        .options
        .as_ref()
        .map_or_else(|| old.options.clone(), |o| clean_options(o, &mut errors));
    let mut variants = match &input.variants {
        None if before.is_some() && input.options.is_none() => old.variants.clone(),
        list => clean_variants(
            list.as_deref().unwrap_or_default(),
            &options,
            &old.variants,
            &mut errors,
        ),
    };
    let content = input
        .content
        .as_ref()
        .map_or_else(|| old.content.clone(), |c| clean_content(c, &mut errors));
    let facets = match &input.facets {
        Some(f) => clean_facets(records, org, f, &mut errors).await?,
        None => old.facets.clone(),
    };
    let subscribe = input.subscribe.as_ref().map_or_else(
        || old.subscribe.clone(),
        |s| clean_subscribe(s, &mut errors),
    );
    let mut values = before
        .as_ref()
        .map(|b| b.values().clone())
        .unwrap_or_default();
    values.extend(input.values.clone());
    let mut values = plain_values(records, org, values, &mut errors)?;
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    links::check(
        records,
        org,
        MODULE,
        &mut values,
        before.as_ref().map(Stored::values),
    )
    .await?;
    let photos: Vec<&str> = values["images"]
        .as_array()
        .map(|a| a.iter().filter_map(|p| p["id"].as_str()).collect())
        .unwrap_or_default();
    for v in &mut variants {
        // A photo that left the product leaves its variants too.
        v.image = v.image.take().filter(|i| photos.contains(&i.as_str()));
    }
    let warehouse = input
        .warehouse
        .clone()
        .unwrap_or_else(|| old.warehouse.clone());
    let main = warehouses::main_id(records, org).await?;
    mint(records, org, &settings, &mut variants).await?;
    let detail = Detail {
        options,
        variants,
        content,
        facets,
        subscribe,
        warehouse,
        paused: old.paused,
    };
    let has_main = main.is_some();
    in_tx!(records, org, actor, |tx| {
        if detail.warehouse != old.warehouse {
            warehouses::hold(tx, &detail.warehouse).await?;
        }
        write(
            tx,
            id,
            &values,
            &detail,
            &settings,
            (input.version, has_main),
        )
        .await
    })
}

async fn write(
    tx: &mut Tx<'_>,
    id: Option<&str>,
    values: &Values,
    detail: &Detail,
    settings: &Settings,
    (version, has_main): (Option<i64>, bool),
) -> ApiResult<Stored> {
    let mut values = values.clone();
    let mut detail = detail.clone();
    let before = match id {
        Some(id) => Some(tx.live(MODULE, id, MISSING).await?),
        None => None,
    };
    let mut known: Vec<Variant> = Vec::new();
    if let Some(b) = &before {
        same_version(b, version)?;
        let now: Detail = b.detail()?;
        detail.paused = now.paused && s(&values, "status") == s(b.values(), "status");
        known = now.variants;
        // Stock and sales may have moved while this was being edited: what is stored now counts.
        for k in ["sold", "rating", "reviewCount"] {
            values.insert(k.into(), b.values().get(k).cloned().unwrap_or(Value::Null));
        }
    }
    let mut moves: Vec<(Variant, i64, &str)> = Vec::new();
    for v in &mut detail.variants {
        if let Some(k) = known.iter().find(|k| k.id == v.id) {
            v.stock = k.stock;
        } else if v.stock > 0 {
            moves.push((v.clone(), v.stock, "initial"));
        }
    }
    for mut gone in known {
        if gone.stock != 0 && !detail.variants.iter().any(|v| v.id == gone.id) {
            let left = std::mem::take(&mut gone.stock);
            moves.push((gone, -left, "removed"));
        }
    }
    free_slug(tx, &mut values, id).await?;
    free_skus(tx, &detail.variants, id).await?;
    figures(&mut values, &detail.variants, settings);
    if s(&values, "status") == "active" {
        let housed = has_main || !detail.warehouse.is_empty();
        ready(&values, &detail.variants, settings, housed)?;
    }
    let saved = match &before {
        Some(b) => {
            let saved = tx
                .save(MODULE, b, &values, Some(&detail), Save::Change)
                .await?;
            activity::note(tx, b, &saved).await?;
            saved
        }
        None => tx.create(MODULE, &values, Some(&detail), true).await?,
    };
    for (v, quantity, kind) in moves {
        let why = stock::Why {
            kind,
            note: (kind == "removed").then_some("The variant was removed."),
            ..stock::Why::default()
        };
        stock::log(tx, saved.id(), &v, quantity, &why).await?;
    }
    Ok(saved)
}

/// The problems of the options and variants of `input`, before anything is saved.
pub fn look(input: &Input, old: &Detail) -> FieldErrors {
    let mut errors = FieldErrors::new();
    let options = match &input.options {
        Some(o) => clean_options(o, &mut errors),
        None => old.options.clone(),
    };
    if let Some(list) = &input.variants {
        clean_variants(list, &options, &old.variants, &mut errors);
    }
    errors
}

/// Puts products on sale, back to draft or away. Answers what became of each.
pub async fn set_status(
    records: &Records,
    org: &str,
    ids: &[String],
    status: &str,
    actor: &Actor,
) -> ApiResult<Vec<Value>> {
    stand(records, org, ids, status, false, actor).await
}

/// As [`set_status`]; `paused`: the seller does it, for a while.
pub async fn stand(
    records: &Records,
    org: &str,
    ids: &[String],
    status: &str,
    paused: bool,
    actor: &Actor,
) -> ApiResult<Vec<Value>> {
    if !["draft", "active", "archived"].contains(&status) {
        return Err(bad_field("status", "Choose draft, active or archived."));
    }
    if ids.is_empty() || ids.len() > 100 {
        return Err(ApiError::bad_request("Choose 1 to 100 products."));
    }
    let settings = Settings::of(records, org).await?;
    let has_main = warehouses::main_id(records, org).await?.is_some();
    let mut out = Vec::new();
    for id in ids {
        let one: ApiResult<String> = in_tx!(records, org, actor, |tx| {
            let p = tx.live(MODULE, id, MISSING).await?;
            let name = s(p.values(), "name").to_owned();
            if s(p.values(), "status") != status {
                let mut d: Detail = p.detail()?;
                if status == "active" {
                    let housed = has_main || !d.warehouse.is_empty();
                    ready(p.values(), &d.variants, &settings, housed)?;
                }
                let mut values = p.values().clone();
                values.insert("status".into(), json!(status));
                d.paused = paused;
                let saved = tx.save(MODULE, &p, &values, Some(&d), Save::Change).await?;
                activity::note(tx, &p, &saved).await?;
            }
            Ok(name)
        });
        out.push(match one {
            Ok(name) => json!({ "id": id, "name": name, "ok": true }),
            Err(e) if e.status.is_server_error() => return Err(e),
            Err(e) => {
                let why = e.extra.as_ref().and_then(|(_, f)| f["status"].as_str());
                json!({ "id": id, "ok": false, "error": why.unwrap_or(&e.message) })
            }
        });
    }
    Ok(out)
}

/// A draft copy with its own SKUs and no stock.
pub async fn duplicate(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<Stored> {
    let p = tx::read(records, org, MODULE, id, MISSING).await?;
    let d: Detail = p.detail()?;
    let mut values: Map<String, Value> = p
        .values()
        .iter()
        .filter(|(k, _)| EDITABLE.contains(&k.as_str()) && *k != "slug")
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let name: String = s(p.values(), "name").chars().take(480).collect();
    values.insert("name".into(), json!(format!("{name} (copy)")));
    values.insert("status".into(), json!("draft"));
    let input = Input {
        version: None,
        values,
        options: Some(d.options),
        variants: Some(d.variants.into_iter().map(Variant::again).collect()),
        content: Some(d.content),
        facets: Some(d.facets),
        subscribe: Some(d.subscribe),
        warehouse: Some(d.warehouse),
    };
    save(records, org, None, &input, actor).await
}

/// Deletes a product that has nothing left to send.
pub async fn delete(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<()> {
    in_tx!(records, org, actor, |tx| {
        let p = tx.live(MODULE, id, MISSING).await?;
        let waiting = doc! { "detail.lines.product": id, "values.status": { "$in": ["pending", "paid", "packed"] } };
        let open = i64::try_from(tx.all("orders", waiting).await?.len()).unwrap_or(0);
        if open > 0 {
            return Err(conflict(format!(
                "{} still to be sent. Archive the product instead.",
                plural(open, "order with it is", "orders with it are")
            )));
        }
        tx.delete(MODULE, &p).await
    })
}

/// Works out the stock state of every product without its own level, after the shop's level changed.
pub async fn new_low_level(records: &Records, org: &str, actor: &Actor) -> ApiResult<()> {
    let settings = Settings::of(records, org).await?;
    let mut own = Map::new();
    own.insert("lowStockAt".into(), Value::Null);
    for p in records.all(org, MODULE, &own).await? {
        in_tx!(records, org, actor, |tx| {
            if let Some(p) = tx.maybe(MODULE, &p.id).await? {
                let mut values = p.values().clone();
                figures(&mut values, &p.detail::<Detail>()?.variants, &settings);
                if values.get("stockStatus") != p.values().get("stockStatus") {
                    tx.save::<Detail>(MODULE, &p, &values, None, Save::Told)
                        .await?;
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// A product as its page shows it.
pub async fn view(records: &Records, org: &str, p: &Stored) -> ApiResult<Value> {
    let settings = Settings::of(records, org).await?;
    let d: Detail = p.detail()?;
    let names = warehouses::names(records, org).await?;
    let housed = !d.warehouse.is_empty() || warehouses::main_id(records, org).await?.is_some();
    let mut record = [p.view.clone()];
    records
        .with_refs(org, records.module(MODULE)?, &mut record)
        .await?;
    Ok(json!({
        "record": record[0].json(),
        "options": d.options,
        "variants": d.variants.iter().map(Variant::json).collect::<Vec<_>>(),
        "content": d.content,
        "facets": d.facets, "subscribe": d.subscribe,
        "paused": d.paused, "warehouse": d.warehouse, "warehouseName": names.get(&d.warehouse),
        "checks": checks(p.values(), &d.variants, &settings, housed),
        "lowStockAt": low_at(p.values(), &settings),
    }))
}

/// The product and variant of a variant id or SKU.
pub async fn by_variant(tx: &mut Tx<'_>, key: &str) -> ApiResult<Option<(Stored, Variant)>> {
    let sku = key.trim().to_uppercase();
    let filter = doc! { "orgId": tx.org, "deletedAt": Bson::Null, "$or": [{ "detail.variants.id": key }, { "detail.variants.sku": &sku }] };
    let Some(p) = tx.find_one(MODULE, filter).await?.map(Stored::new) else {
        return Ok(None);
    };
    let hit = p
        .detail::<Detail>()?
        .variants
        .into_iter()
        .find(|v| v.id == key || v.sku == sku);
    Ok(hit.map(|v| (p, v)))
}

/// The photo of a variant: its own, else the product's cover.
pub fn photo(values: &Values, variant: &Variant) -> Option<String> {
    variant.image.clone().or_else(|| {
        values
            .get("images")
            .and_then(|i| i[0]["id"].as_str())
            .map(str::to_owned)
    })
}

/// The tax of a product: its rate's name and hundredths of a percent.
pub async fn tax_of(tx: &mut Tx<'_>, values: &Values) -> ApiResult<(String, i64)> {
    let Some(id) = opt(values, "taxRate") else {
        return Ok((String::new(), 0));
    };
    let rate = tx.maybe("tax-rates", id).await?;
    Ok(rate
        .filter(|t| yes(t.values(), "active"))
        .map(|t| {
            (
                s(t.values(), "name").to_owned(),
                crate::settings::percent(t.values(), "rate").unwrap_or(0),
            )
        })
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(v: Value) -> Values {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn tells_the_stock_and_the_figures() {
        let settings = Settings::default();
        let v = |price, stock, active| Variant {
            price,
            stock,
            active,
            sku: format!("S{price}"),
            ..Variant::default()
        };
        let mut p = values(json!({ "trackStock": true }));
        let state = |p: &Values, list: &[Variant]| stock_status(p, list, &settings);
        assert_eq!(state(&p, &[v(1, 0, true)]), "out-of-stock");
        assert_eq!(state(&p, &[v(1, 9, false)]), "out-of-stock");
        assert_eq!(state(&p, &[v(1, 5, true), v(2, 50, true)]), "low-stock");
        assert_eq!(state(&p, &[v(1, 0, true), v(2, 50, true)]), "low-stock");
        assert_eq!(state(&p, &[v(1, 6, true)]), "in-stock");
        p.insert("lowStockAt".into(), json!(0));
        assert_eq!(state(&p, &[v(1, 1, true)]), "in-stock");
        let list = [v(300, 1, true), v(100, 2, false), v(200, 3, true)];
        figures(&mut p, &list, &settings);
        assert_eq!((&p["price"], &p["stock"]), (&json!(2), &json!(6)));
        assert_eq!(p["codes"], "S100 S200 S300");
        p.insert("trackStock".into(), json!(false));
        assert_eq!(state(&p, &[]), "not-tracked");
    }

    #[test]
    fn says_what_is_missing() {
        let p = values(json!({ "trackStock": true, "category": "c", "images": [] }));
        let free = Variant {
            active: true,
            ..Variant::default()
        };
        let e = ready(&p, &[free], &Settings::default(), false).unwrap_err();
        let (_, fields) = e.extra.unwrap();
        assert_eq!(
            fields["status"],
            "Before it goes on sale the product needs a price on every variant, at least one photo."
        );
    }
}
