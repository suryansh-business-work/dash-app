//! What the sections of a page show: their products, categories and brands as shoppers see them now. A section that
//! would be empty is left out on the shop page and marked for whoever arranges it.

use super::catalogue::{Names, card, find, in_collection, names, on_sale};
use super::{active, picture, shown_collections};
use crate::collections::{cheaper_by, with_below};
use crate::money;
use crate::orders::{self, Address};
use crate::sections::{Item, Kind, Section, Source};
use crate::settings::Settings;
use crate::tx::Stored;
use crate::util::{Values, opt};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde_json::{Value, json};

/// The lists the sections of a page choose from, read once.
struct Known {
    categories: Vec<RecordView>,
    brands: Vec<RecordView>,
    collections: Vec<RecordView>,
    named: Names,
}

fn cards(found: &[Stored], known: &Known) -> ApiResult<Vec<Value>> {
    found.iter().map(|p| card(p, &known.named)).collect()
}

/// The products `filter` finds, the bestselling first; those chosen by hand in their own order.
async fn products(
    records: &Records,
    org: &str,
    mut filter: Document,
    sort: Document,
    chosen: &[String],
    most: i64,
    known: &Known,
) -> ApiResult<Vec<Value>> {
    filter.extend(on_sale(org));
    let limit = if chosen.is_empty() { most } else { 200 };
    let mut found = find(records, filter, sort, limit).await?;
    if !chosen.is_empty() {
        found.sort_by_key(|p| chosen.iter().position(|c| c == p.id()));
        found.truncate(usize::try_from(most).unwrap_or(24));
    }
    cards(&found, known)
}

/// What a section of products shows, and where "See all" leads (the query of the list).
async fn from_source(
    records: &Records,
    org: &str,
    x: &Section,
    known: &Known,
) -> ApiResult<(Vec<Value>, Value)> {
    let sold = doc! { "values.sold": -1, "_id": 1 };
    let slug = |r: &RecordView| r.values["slug"].clone();
    let (filter, sort, chosen, more) = match x.source {
        Source::Chosen => {
            let filter = doc! { "_id": { "$in": &x.products } };
            (filter, sold, x.products.clone(), Value::Null)
        }
        Source::Collection => {
            let Some(c) = known.collections.iter().find(|c| c.id == x.collection) else {
                return Ok((vec![], Value::Null));
            };
            let (filter, chosen) = in_collection(records, org, c).await?;
            (filter, sold, chosen, json!({ "collection": slug(c) }))
        }
        Source::Category => {
            let Some(c) = known.categories.iter().find(|c| c.id == x.category) else {
                return Ok((vec![], Value::Null));
            };
            let below = with_below(records, org, &c.id).await?;
            let filter = doc! { "values.category": { "$in": below } };
            (filter, sold, vec![], json!({ "category": slug(c) }))
        }
        Source::Bestsellers => (
            doc! { "values.sold": { "$gt": 0 } },
            sold,
            vec![],
            json!({ "sort": "popular" }),
        ),
        Source::New => (
            doc! {},
            doc! { "createdAt": -1, "_id": 1 },
            vec![],
            json!({ "sort": "new" }),
        ),
        Source::Reduced => (cheaper_by(0), sold, vec![], json!({ "sale": "1" })),
        Source::Featured => (
            doc! { "values.featured": true },
            sold,
            vec![],
            json!({ "sort": "featured" }),
        ),
    };
    let found = products(records, org, filter, sort, &chosen, x.most, known).await?;
    Ok((found, more))
}

/// Categories or brands: the chosen ones in their order, else all (categories: those at the top).
fn groups(x: &Section, all: &[RecordView], image: &str) -> Vec<Value> {
    let shown = |r: &&RecordView| json!({ "slug": r.values["slug"], "name": r.values["name"], "image": picture(&r.values, image) });
    if x.groups.is_empty() {
        let top = |r: &&RecordView| opt(&r.values, "parent").is_none();
        return all.iter().filter(top).map(|r| shown(&r)).collect();
    }
    let chosen = |id: &String| all.iter().find(|r| r.id == *id);
    x.groups
        .iter()
        .filter_map(chosen)
        .map(|r| shown(&r))
        .collect()
}

fn item(i: &Item) -> Value {
    json!({
        "eyebrow": i.eyebrow, "title": i.title, "text": i.text, "picture": i.picture, "phonePicture": i.phone_picture,
        "icon": i.icon, "button": i.button, "link": i.link,
    })
}

async fn one(
    records: &Records,
    org: &str,
    settings: &Settings,
    x: &Section,
    known: &Known,
) -> ApiResult<Value> {
    let mut out = json!({
        "id": x.id, "kind": x.kind, "title": x.title, "text": x.text, "button": x.button, "link": x.link, "look": x.look,
        "items": x.items.iter().map(item).collect::<Vec<_>>(),
    });
    let empty = match x.kind {
        Kind::Products => {
            let (found, more) = from_source(records, org, x, known).await?;
            let none = found.is_empty();
            out["products"] = json!(found);
            out["more"] = more;
            none
        }
        Kind::Sale => {
            let mut tabs = Vec::new();
            for off in std::iter::once(&0).chain(&settings.page.deals) {
                let (filter, sold) = (cheaper_by(*off), doc! { "values.sold": -1, "_id": 1 });
                let found = products(records, org, filter, sold, &[], x.most, known).await?;
                if !found.is_empty() {
                    tabs.push(json!({ "off": off, "products": found }));
                }
            }
            let none = tabs.is_empty();
            out["tabs"] = json!(tabs);
            out["until"] = json!(x.until);
            none
        }
        Kind::Categories | Kind::Brands => {
            let all = if x.kind == Kind::Brands {
                groups(x, &known.brands, "logo")
            } else {
                groups(x, &known.categories, "image")
            };
            let none = all.is_empty();
            out["groups"] = json!(all);
            none
        }
        Kind::Delivery => {
            let from = orders::free_from(records, org, &Address::default()).await?;
            out["amount"] = json!(from.map(|f| money::major(f.0)));
            out["everywhere"] = json!(from.is_some_and(|f| f.1));
            from.is_none()
        }
        Kind::Slider | Kind::Banners | Kind::Points | Kind::Text => false,
    };
    out["empty"] = json!(empty);
    Ok(out)
}

/// The sections as the shop page shows them, also the empty ones (`empty`).
pub async fn shown(
    records: &Records,
    org: &str,
    settings: &Settings,
    sections: &[Section],
) -> ApiResult<Vec<Value>> {
    if sections.is_empty() {
        return Ok(vec![]);
    }
    let brands = active(records, org, "brands").await?;
    let known = Known {
        categories: active(records, org, "categories").await?,
        collections: shown_collections(records, org).await?,
        named: names(&brands),
        brands,
    };
    let mut out = Vec::new();
    for x in sections {
        out.push(one(records, org, settings, x, &known).await?);
    }
    Ok(out)
}

/// What a page shows shoppers now; nothing for a page nobody arranged.
pub async fn live(
    records: &Records,
    org: &str,
    settings: &Settings,
    page: &str,
) -> ApiResult<Vec<Value>> {
    let live = crate::sections::live(records, org, page).await?;
    let mut all = shown(records, org, settings, &live).await?;
    all.retain(|x| x["empty"] != json!(true));
    Ok(all)
}

/// Where a link in the shop can lead: its pages, categories, collections and texts, by group.
pub async fn places(records: &Records, org: &str) -> ApiResult<Value> {
    let mut out = vec![
        json!({ "link": "/shop", "label": "All products" }),
        json!({ "link": "/deals", "label": "Deals" }),
        json!({ "link": "/gift-cards", "label": "Gift cards" }),
        json!({ "link": "/track", "label": "Where is my order?" }),
        json!({ "link": "/account", "label": "Account" }),
    ];
    let mut add = |all: &[RecordView], what: &str, before: &str, name: &str| {
        for r in all {
            let v: &Values = &r.values;
            if let (Some(slug), Some(label)) = (opt(v, "slug"), opt(v, name)) {
                out.push(
                    json!({ "link": format!("{before}{slug}"), "label": format!("{what}: {label}") }),
                );
            }
        }
    };
    let categories = active(records, org, "categories").await?;
    add(&categories, "Category", "/shop?category=", "name");
    let collections = shown_collections(records, org).await?;
    add(&collections, "Collection", "/shop?collection=", "name");
    let brands = active(records, org, "brands").await?;
    add(&brands, "Brand", "/shop?brand=", "name");
    let pages = active(records, org, "pages").await?;
    add(&pages, "Page", "/pages/", "title");
    Ok(json!(out))
}
