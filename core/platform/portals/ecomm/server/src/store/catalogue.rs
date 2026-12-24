//! What shoppers look at: the first page, lists with filters and search, and a product with its reviews. Only products
//! on sale are ever found.

use super::{Answer, READS, active, head, opened, sections, shown_collections};
use crate::activity;
use crate::collections::{self, cheaper_by, in_stock, matching, with_below};
use crate::money;
use crate::products::{self, Detail, Variant, low_at};
use crate::settings::Settings;
use crate::subscriptions;
use crate::tx::Stored;
use crate::util::{Values, int, opt, s, yes};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

const PAGE: i64 = 24;
/// Products in a row of the first page, and related ones.
const ROW: i64 = 8;
const REVIEWS: i64 = 10;
/// The most products asked for by their addresses (`slugs`), all on one page.
const BY_NAME: usize = 60;
/// The most of the shop's own filters shown at once.
const FILTERS: usize = 12;

/// What products on sale are called by id, for brands and the like.
pub(super) type Names = HashMap<String, (String, String)>;

pub(super) fn names(list: &[RecordView]) -> Names {
    list.iter()
        .map(|r| {
            let of = |k| s(&r.values, k).to_owned();
            (r.id.clone(), (of("slug"), of("name")))
        })
        .collect()
}

pub fn on_sale(org: &str) -> Document {
    doc! { "orgId": org, "deletedAt": Bson::Null, "values.status": "active" }
}

pub(super) fn card(p: &Stored, brands: &Names) -> ApiResult<Value> {
    let v = p.values();
    let variants = p.detail::<Detail>()?.variants;
    let mut on = variants.iter().filter(|v| v.active);
    // One variant goes straight into the cart; of several the shopper chooses.
    let only = on.next().filter(|_| on.next().is_none());
    Ok(json!({
        "id": p.id(), "slug": v["slug"], "name": v["name"], "image": v["images"][0]["id"],
        "price": v["price"], "compareAtPrice": v["compareAtPrice"], "badge": v["badge"],
        "rating": v["rating"], "reviewCount": v["reviewCount"],
        "brand": opt(v, "brand").and_then(|b| brands.get(b)).map(|b| &b.1),
        "soldOut": sold_out(v), "variant": only.map(|v| &v.id),
        "from": variants.iter().filter(|v| v.active).any(|x| money::major(x.price) != v["price"]),
    }))
}

pub(super) fn sold_out(v: &Values) -> bool {
    s(v, "stockStatus") == "out-of-stock" && !yes(v, "allowBackorder")
}

pub(super) async fn find(
    records: &Records,
    filter: Document,
    sort: Document,
    most: i64,
) -> ApiResult<Vec<Stored>> {
    let docs: Vec<Document> = records
        .coll(products::MODULE)
        .find(filter)
        .sort(sort)
        .limit(most)
        .await?
        .try_collect()
        .await?;
    Ok(docs.into_iter().map(Stored::new).collect())
}

/// The first page: the sections the shop arranged. Without any, a row for every collection that is shown there, then what
/// is featured, new, cheaper and popular.
pub async fn home(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let settings = opened(&st, &h, &org, READS).await?;
    let records = &st.records;
    let arranged = sections::live(records, &org, &settings, "home").await?;
    if !arranged.is_empty() {
        return Ok(Json(json!({ "rows": [], "sections": arranged })));
    }
    Ok(Json(
        json!({ "rows": usual(records, &org).await?, "sections": [] }),
    ))
}

/// The usual rows of the first page.
pub(super) async fn usual(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let brands = names(&active(records, org, "brands").await?);
    let mut wanted: Vec<(Value, Document, Document, Vec<String>)> = Vec::new();
    for c in shown_collections(records, org).await? {
        if !yes(&c.values, "showOnHome") || wanted.len() >= 8 {
            continue;
        }
        let (filter, chosen) = in_collection(records, org, &c).await?;
        let title = json!({ "title": c.values["name"], "text": c.values["description"], "more": { "collection": c.values["slug"] } });
        wanted.push((title, filter, doc! { "values.sold": -1 }, chosen));
    }
    let row = |title: &str, more: Value| json!({ "title": title, "text": null, "more": more });
    wanted.push((
        row("Featured", json!({ "sort": "featured" })),
        doc! { "values.featured": true },
        doc! { "values.sold": -1 },
        vec![],
    ));
    wanted.push((
        row("New", json!({ "sort": "new" })),
        doc! {},
        doc! { "createdAt": -1 },
        vec![],
    ));
    wanted.push((
        row("Reduced", json!({ "sale": "1" })),
        cheaper_by(0),
        doc! { "values.sold": -1 },
        vec![],
    ));
    wanted.push((
        row("Bestsellers", json!({ "sort": "popular" })),
        doc! { "values.sold": { "$gt": 0 } },
        doc! { "values.sold": -1 },
        vec![],
    ));
    let mut rows = Vec::new();
    for (mut row, filter, sort, chosen) in wanted {
        let mut filter = filter;
        filter.extend(on_sale(org));
        // What is chosen by hand keeps its order, so the first ones are looked for by name.
        let most = if chosen.is_empty() { ROW } else { 200 };
        let mut found = find(records, filter, sort, most).await?;
        if !chosen.is_empty() {
            found.sort_by_key(|p| chosen.iter().position(|c| c == p.id()));
            found.truncate(usize::try_from(ROW).unwrap_or(8));
        }
        if !found.is_empty() {
            row["products"] = found
                .iter()
                .map(|p| card(p, &brands))
                .collect::<ApiResult<Value>>()?;
            rows.push(row);
        }
    }
    Ok(rows)
}

/// What finds a collection's products, and their order when they were chosen by hand.
pub(super) async fn in_collection(
    records: &Records,
    org: &str,
    c: &RecordView,
) -> ApiResult<(Document, Vec<String>)> {
    let stored = crate::tx::read(
        records,
        org,
        collections::MODULE,
        &c.id,
        collections::MISSING,
    );
    let chosen = stored.await?.detail::<collections::Detail>()?.products;
    let filter = matching(records, org, &c.values, &chosen).await?;
    let by_hand = s(&c.values, "kind") != "rules";
    Ok((filter, if by_hand { chosen } else { vec![] }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ListQuery {
    q: String,
    /// Only these products, by address, joined by commas: what a shopper saved for later.
    slugs: String,
    category: String,
    collection: String,
    /// Slugs, joined by commas.
    brand: String,
    #[serde(rename = "type")]
    kind: String,
    min: Option<f64>,
    max: Option<f64>,
    /// `1`: only what can be bought now.
    stock: String,
    /// `1`, or at least this many percent off.
    sale: Option<i64>,
    rating: Option<f64>,
    /// `[["material","Cotton"],["material","Linen"]]`: the shop's own filters, by slug.
    facets: String,
    sort: String,
    page: i64,
}

/// Every word somewhere in the product: its name, codes, tags or short text.
pub(super) fn search(q: &str) -> Vec<Document> {
    q.split_whitespace()
        .take(8)
        .map(|word| {
            let escaped: String = word
                .chars()
                .take(60)
                .flat_map(|c| {
                    let plain = c.is_alphanumeric();
                    (!plain).then_some('\\').into_iter().chain([c])
                })
                .collect();
            let like = doc! { "$regex": escaped, "$options": "i" };
            let fields = ["name", "codes", "tags", "shortDescription"];
            let any: Vec<Document> = fields
                .iter()
                .map(|f| doc! { format!("values.{f}"): like.clone() })
                .collect();
            doc! { "$or": any }
        })
        .collect()
}

pub(super) fn and(parts: Vec<Document>) -> Document {
    if parts.is_empty() {
        doc! {}
    } else {
        doc! { "$and": parts }
    }
}

/// How a list narrows: what every part says, by the dimension it belongs to.
struct Narrowed {
    /// The category, collection and search the list is about.
    base: Vec<Document>,
    parts: Vec<(String, Document)>,
    /// The collection's products in their order.
    chosen: Vec<String>,
    /// The category or collection itself, as the page titles it.
    about: Value,
}

impl Narrowed {
    /// Everything but `dimension`: its counts say what choosing another value would show.
    fn without(&self, dimension: &str) -> Document {
        and(self
            .parts
            .iter()
            .filter(|(d, _)| d != dimension)
            .map(|(_, f)| f.clone())
            .collect())
    }
}

fn about(r: &RecordView) -> Value {
    json!({
        "slug": r.values["slug"], "name": r.values["name"], "description": r.values["description"],
        "image": super::picture(&r.values, "image"),
        "seoTitle": r.values["seoTitle"], "seoDescription": r.values["seoDescription"],
    })
}

async fn narrow(
    records: &Records,
    org: &str,
    q: &ListQuery,
    brands: &[RecordView],
    filters: &[RecordView],
) -> ApiResult<Narrowed> {
    let mut n = Narrowed {
        base: search(&q.q),
        parts: Vec::new(),
        chosen: Vec::new(),
        about: Value::Null,
    };
    if !q.slugs.is_empty() {
        let only: Vec<&str> = q.slugs.split(',').take(BY_NAME).collect();
        n.base.push(doc! { "values.slug": { "$in": only } });
    }
    let called = |r: &&RecordView, slug: &str| s(&r.values, "slug") == slug;
    if !q.category.is_empty() {
        let all = active(records, org, "categories").await?;
        let c = all
            .iter()
            .find(|c| called(c, &q.category))
            .ok_or_else(|| ApiError::not_found("There is no such category."))?;
        let inside = with_below(records, org, &c.id).await?;
        n.base.push(doc! { "values.category": { "$in": inside } });
        n.about = about(c);
    }
    if !q.collection.is_empty() {
        let all = shown_collections(records, org).await?;
        let c = all
            .iter()
            .find(|c| called(c, &q.collection))
            .ok_or_else(|| ApiError::not_found("There is no such collection."))?;
        let (filter, chosen) = in_collection(records, org, c).await?;
        n.base.push(filter);
        n.chosen = chosen;
        n.about = about(c);
    }
    let mut part = |d: &str, f: Document| n.parts.push((d.to_owned(), f));
    if !q.brand.is_empty() {
        let wanted: Vec<&str> = q.brand.split(',').collect();
        let ids: Vec<&str> = brands
            .iter()
            .filter(|b| wanted.contains(&s(&b.values, "slug")))
            .map(|b| b.id.as_str())
            .collect();
        part("brand", doc! { "values.brand": { "$in": ids } });
    }
    if !q.kind.is_empty() {
        part("type", doc! { "values.productType": &q.kind });
    }
    if let Some(min) = q.min {
        part("price", doc! { "values.price": { "$gte": min } });
    }
    if let Some(max) = q.max {
        part("price", doc! { "values.price": { "$lte": max } });
    }
    if q.stock == "1" {
        part("stock", in_stock());
    }
    if let Some(off) = q.sale {
        part("sale", cheaper_by(if off <= 1 { 0 } else { off.min(100) }));
    }
    if let Some(stars) = q.rating {
        part("rating", doc! { "values.rating": { "$gte": stars } });
    }
    let picked: Vec<(String, String)> = serde_json::from_str(&q.facets).unwrap_or_default();
    for f in filters {
        let slug = s(&f.values, "slug");
        let values: Vec<&str> = picked
            .iter()
            .filter(|(k, _)| k == slug)
            .map(|(_, v)| v.as_str())
            .collect();
        if !values.is_empty() {
            let has = doc! { "filter": &f.id, "values": { "$in": values } };
            part(slug, doc! { "detail.facets": { "$elemMatch": has } });
        }
    }
    Ok(n)
}

/// Counts of one field's values, most first.
fn counted(others: Document, field: &str) -> Vec<Document> {
    vec![
        doc! { "$match": others },
        doc! { "$match": { field: { "$type": "string" } } },
        doc! { "$group": { "_id": format!("${field}"), "n": { "$sum": 1 } } },
        doc! { "$sort": { "n": -1, "_id": 1 } },
        doc! { "$limit": 200 },
    ]
}

/// The rows of one branch of the aggregation: `(value, count)`.
fn rows(out: &Document, branch: &str) -> Vec<(String, i64)> {
    let list = out.get_array(branch).map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .filter_map(Bson::as_document)
        .filter_map(|d| Some((d.get_str("_id").ok()?.to_owned(), whole(d, "n"))))
        .collect()
}

fn whole(d: &Document, k: &str) -> i64 {
    match d.get(k) {
        Some(Bson::Int32(n)) => i64::from(*n),
        Some(Bson::Int64(n)) => *n,
        _ => 0,
    }
}

pub async fn list(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<ListQuery>,
    h: HeaderMap,
) -> Answer {
    opened(&st, &h, &org, READS).await?;
    let records = &st.records;
    let brands = active(records, &org, "brands").await?;
    let mut filters = active(records, &org, "filters").await?;
    filters.truncate(FILTERS);
    let n = narrow(records, &org, &q, &brands, &filters).await?;
    let mut base = on_sale(&org);
    base.extend(and(n.base.clone()));
    let all = n.without("");
    let page = q.page.clamp(1, 500);
    let size = if q.slugs.is_empty() {
        PAGE
    } else {
        i64::try_from(BY_NAME).unwrap_or(PAGE)
    };
    let mut sort = match q.sort.as_str() {
        "new" => doc! { "createdAt": -1 },
        "price" => doc! { "values.price": 1 },
        "price-desc" => doc! { "values.price": -1 },
        "rating" => doc! { "values.rating": -1, "values.reviewCount": -1 },
        "popular" => doc! { "values.sold": -1 },
        _ if !n.chosen.is_empty() => doc! { "_at": 1 },
        _ => doc! { "values.featured": -1, "values.sold": -1, "createdAt": -1 },
    };
    sort.insert("_id", 1);
    let mut branches = doc! {
        "items": [
            { "$match": all.clone() },
            { "$addFields": { "_at": { "$indexOfArray": [&n.chosen, "$_id"] } } },
            { "$sort": sort },
            { "$skip": (page - 1) * size },
            { "$limit": size },
            { "$project": { "detail.content": 0, "detail.facets": 0, "values.description": 0, "values.codes": 0 } },
        ],
        "total": [{ "$match": all }, { "$count": "n" }],
        "price": [
            { "$match": n.without("price") },
            { "$group": { "_id": Bson::Null, "min": { "$min": "$values.price" }, "max": { "$max": "$values.price" } } },
        ],
        "brands": counted(n.without("brand"), "values.brand"),
        "types": counted(n.without("type"), "values.productType"),
        "categories": counted(n.without(""), "values.category"),
    };
    for (i, f) in filters.iter().enumerate() {
        branches.insert(
            format!("f{i}"),
            vec![
                doc! { "$match": n.without(s(&f.values, "slug")) },
                doc! { "$unwind": "$detail.facets" },
                doc! { "$match": { "detail.facets.filter": &f.id } },
                doc! { "$unwind": "$detail.facets.values" },
                doc! { "$group": { "_id": "$detail.facets.values", "n": { "$sum": 1 } } },
            ],
        );
    }
    let out = records
        .coll(products::MODULE)
        .aggregate([doc! { "$match": base }, doc! { "$facet": branches }])
        .await?
        .try_next()
        .await?
        .unwrap_or_default();
    let called = names(&brands);
    let items: Vec<Value> = out
        .get_array("items")
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(Bson::as_document)
        .map(|d| card(&Stored::new(d.clone()), &called))
        .collect::<ApiResult<_>>()?;
    let first = |k: &str| -> Document {
        let list = out.get_array(k).ok().and_then(|a| a.first());
        list.and_then(Bson::as_document)
            .cloned()
            .unwrap_or_default()
    };
    let total = whole(&first("total"), "n");
    let price = first("price");
    let edge = |k: &str| price.get(k).cloned().map(Bson::into_relaxed_extjson);
    let types = records.choices(&org, "products", "productType");
    let labelled = |branch: &str, name: &dyn Fn(&str) -> Option<(String, String)>| -> Vec<Value> {
        rows(&out, branch)
            .into_iter()
            .filter_map(|(id, n)| {
                name(&id).map(|(slug, label)| json!({ "value": slug, "label": label, "count": n }))
            })
            .collect()
    };
    let own: Vec<Value> = filters
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let found: HashMap<String, i64> = rows(&out, &format!("f{i}")).into_iter().collect();
            let order = f.values["choices"].as_array().cloned().unwrap_or_default();
            let values: Vec<Value> = order
                .iter()
                .filter_map(Value::as_str)
                .filter_map(|c| {
                    found
                        .get(c)
                        .map(|n| json!({ "value": c, "label": c, "count": n }))
                })
                .collect();
            (!values.is_empty()).then(
                || json!({ "slug": f.values["slug"], "name": f.values["name"], "values": values }),
            )
        })
        .collect();
    let counts: Map<String, Value> = rows(&out, "categories")
        .into_iter()
        .map(|(id, n)| (id, json!(n)))
        .collect();
    Ok(Json(json!({
        "items": items, "total": total, "page": page, "pages": (total + size - 1) / size,
        "about": n.about,
        "price": { "min": edge("min"), "max": edge("max") },
        "brands": labelled("brands", &|id| called.get(id).cloned()),
        "types": labelled("types", &|id| types.iter().find(|(v, _)| v == id).cloned()),
        "categories": counts,
        "filters": own,
    })))
}

/// The tabs of the deals page with how many products each has, all of them first. A tab without any is left out.
pub async fn deals(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let settings = opened(&st, &h, &org, READS).await?;
    let coll = st.records.coll(products::MODULE);
    let mut tabs = Vec::new();
    for off in std::iter::once(&0).chain(&settings.page.deals) {
        let mut filter = on_sale(&org);
        filter.extend(cheaper_by(*off));
        let count = coll.count_documents(filter).await?;
        if count > 0 {
            tabs.push(json!({ "off": off, "count": count }));
        }
    }
    let arranged = sections::live(&st.records, &org, &settings, "deals").await?;
    Ok(Json(json!({ "tabs": tabs, "sections": arranged })))
}

#[derive(Deserialize)]
pub struct SuggestQuery {
    #[serde(default)]
    q: String,
}

/// What somebody may mean while they type, from the second letter on.
pub async fn suggest(
    State(st): State<AppState>,
    Path(org): Path<String>,
    Query(q): Query<SuggestQuery>,
    h: HeaderMap,
) -> Answer {
    opened(&st, &h, &org, READS).await?;
    let records = &st.records;
    let typed = q.q.trim().to_lowercase();
    if typed.chars().count() < 2 {
        return Ok(Json(json!({ "products": [], "groups": [] })));
    }
    let mut filter = on_sale(&org);
    filter.extend(and(search(&typed)));
    let found = find(records, filter, doc! { "values.sold": -1, "_id": 1 }, 6).await?;
    let mut groups = Vec::new();
    for (module, key) in [("categories", "category"), ("brands", "brand")] {
        for r in active(records, &org, module).await? {
            if groups.len() < 6 && s(&r.values, "name").to_lowercase().contains(&typed) {
                groups.push(
                    json!({ "kind": key, "slug": r.values["slug"], "name": r.values["name"] }),
                );
            }
        }
    }
    let products: Value = found
        .iter()
        .map(|p| card(p, &HashMap::new()))
        .collect::<ApiResult<_>>()?;
    Ok(Json(json!({ "products": products, "groups": groups })))
}

/// The product on sale with this address.
pub async fn by_slug(records: &Records, org: &str, slug: &str) -> ApiResult<Stored> {
    let mut filter = on_sale(org);
    filter.insert("values.slug", slug);
    find(records, filter, doc! { "_id": 1 }, 1)
        .await?
        .pop()
        .ok_or_else(|| ApiError::not_found("This product is no longer there."))
}

/// A variant as shoppers see it: whether it can be bought, and how many are left when it is nearly gone.
pub(super) fn variant(v: &Variant, p: &Values, settings: &Settings) -> Value {
    let free = !yes(p, "trackStock") || yes(p, "allowBackorder");
    let (least, most) = v.per_order(settings.max_per_line);
    let few = !free && v.stock > 0 && v.stock <= low_at(p, settings);
    json!({
        "id": v.id, "sku": v.sku, "options": v.options, "label": v.label(), "image": v.image,
        "price": money::major(v.price), "compareAtPrice": money::major_opt(v.compare_at_price),
        "soldOut": v.expired() || (!free && v.stock < least), "least": least, "most": most, "expiresOn": v.expires_on, "left": few.then_some(v.stock),
    })
}

pub async fn product(
    State(st): State<AppState>,
    Path((org, slug)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let settings = opened(&st, &h, &org, READS).await?;
    let records = &st.records;
    let p = by_slug(records, &org, &slug).await?;
    let v = p.values();
    let d: Detail = p.detail()?;
    activity::seen(records, &org, p.id()).await?;
    let brands = active(records, &org, "brands").await?;
    let called = names(&brands);
    let categories = active(records, &org, "categories").await?;
    let path = head::way_to(&categories, v);
    let brand = opt(v, "brand").and_then(|b| called.get(b));
    let currency = records.currency(&org);
    let name = brand.map(|b| b.1.as_str());
    let structured = head::structured(&org, &currency, &p, &d, name, &path);
    let path = path
        .iter()
        .map(|(slug, name)| json!({ "slug": slug, "name": name }));
    let filters = active(records, &org, "filters").await?;
    let facts: Vec<Value> = filters
        .iter()
        .filter_map(|f| {
            let has = d.facets.iter().find(|x| x.filter == f.id)?;
            Some(json!({ "name": f.values["name"], "value": has.values.join(", ") }))
        })
        .collect();
    let like: Vec<Document> = ["category", "brand"]
        .iter()
        .filter_map(|k| opt(v, k).map(|id| doc! { format!("values.{k}"): id }))
        .collect();
    let mut related = Vec::new();
    if !like.is_empty() {
        let mut filter = on_sale(&org);
        filter.extend(doc! { "_id": { "$ne": p.id() }, "$or": like });
        let sort = doc! { "values.sold": -1, "_id": 1 };
        related = find(records, filter, sort, ROW).await?;
    }
    let related: Value = related
        .iter()
        .map(|p| card(p, &called))
        .collect::<ApiResult<_>>()?;
    let images: Vec<&Value> = v["images"]
        .as_array()
        .map(|a| a.iter().map(|i| &i["id"]).collect())
        .unwrap_or_default();
    let on: Vec<Value> = d
        .variants
        .iter()
        .filter(|x| x.active)
        .map(|x| variant(x, v, &settings))
        .collect();
    Ok(Json(json!({
        "id": p.id(), "slug": v["slug"], "name": v["name"], "badge": v["badge"],
        "shortDescription": v["shortDescription"], "description": v["description"],
        "images": images, "options": d.options, "variants": on, "content": d.content, "facts": facts,
        "brand": brand.map(|(slug, name)| json!({ "slug": slug, "name": name })),
        "path": path.collect::<Vec<_>>(), "structured": structured, "tags": v["tags"],
        "returnable": settings.returns_on && yes(v, "returnable"), "returnDays": settings.return_days,
        "video": super::video::played(s(v, "video")),
        "rating": v["rating"], "reviewCount": v["reviewCount"],
        "seoTitle": v["seoTitle"], "seoDescription": v["seoDescription"],
        "related": related,
        "seller": super::sellers::of_product(records, &org, p.id()).await?,
        "subscribe": subscriptions::offer(&settings, &d.subscribe)
            .map(|(weeks, percent)| json!({ "weeks": weeks, "percent": percent })),
    })))
}

#[derive(Deserialize)]
pub struct PageQuery {
    #[serde(default)]
    page: i64,
}

/// The shown reviews of a product, newest first, with how many gave how many stars.
pub async fn reviews(
    State(st): State<AppState>,
    Path((org, slug)): Path<(String, String)>,
    Query(q): Query<PageQuery>,
    h: HeaderMap,
) -> Answer {
    opened(&st, &h, &org, READS).await?;
    let records = &st.records;
    let p = by_slug(records, &org, &slug).await?;
    let shown = doc! { "orgId": &org, "deletedAt": Bson::Null, "values.product": p.id(), "values.status": "published" };
    let page = q.page.clamp(1, 1000);
    let coll = records.coll(crate::reviews::MODULE);
    let stars: Vec<Document> = coll
        .aggregate([
            doc! { "$match": shown.clone() },
            doc! { "$group": { "_id": "$values.rating", "n": { "$sum": 1 } } },
        ])
        .await?
        .try_collect()
        .await?;
    let stars: Map<String, Value> = stars
        .iter()
        .filter_map(|d| Some((d.get_str("_id").ok()?.to_owned(), json!(whole(d, "n")))))
        .collect();
    let found: Vec<Document> = coll
        .find(shown)
        .sort(doc! { "createdAt": -1, "_id": 1 })
        .skip(u64::try_from((page - 1) * REVIEWS).unwrap_or(0))
        .limit(REVIEWS)
        .await?
        .try_collect()
        .await?;
    let items: Vec<Value> = found
        .iter()
        .map(|d| {
            let r = RecordView::from_doc(d);
            json!({
                "id": r.id, "name": first_name(s(&r.values, "reviewer")), "rating": s(&r.values, "rating").parse::<i64>().unwrap_or(0),
                "comment": r.values["comment"], "verified": yes(&r.values, "verified"),
                "reply": r.values["reply"], "at": r.created_at,
            })
        })
        .collect();
    let total = int(p.values(), "reviewCount");
    Ok(Json(json!({
        "items": items, "stars": stars, "total": total, "pages": (total + REVIEWS - 1) / REVIEWS,
    })))
}

/// `Asha Rao` → `Asha R.`: everybody reads reviews.
fn first_name(name: &str) -> String {
    let mut words = name.split_whitespace();
    let first = words.next().unwrap_or_default().to_owned();
    match words.next_back().and_then(|w| w.chars().next()) {
        Some(c) => format!("{first} {c}."),
        None => first,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_for_plain_words() {
        let found = search("mug  a.b*");
        assert_eq!(found.len(), 2);
        let word = found[1].get_array("$or").unwrap()[0].as_document().unwrap();
        let like = word.get_document("values.name").unwrap();
        assert_eq!(like.get_str("$regex").unwrap(), "a\\.b\\*");
    }

    #[test]
    fn shortens_names() {
        assert_eq!(first_name("Asha Devi Rao"), "Asha R.");
        assert_eq!(first_name(" Asha "), "Asha");
        assert_eq!(first_name(""), "");
    }
}
