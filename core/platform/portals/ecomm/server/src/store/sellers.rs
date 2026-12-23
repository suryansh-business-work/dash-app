//! A seller's own page on the shop (`/sellers/{slug}`): the name, logo and what they say of themselves, their rating
//! from the reviews of their products, and their products on sale. Only an approved seller the shop shows has one; the
//! address is the name in small letters with dashes. A product of such a seller says who sells it.

use super::catalogue::{card, find, names, on_sale};
use super::{Answer, READS, active, opened};
use crate::own::{self, read};
use crate::util::{iso, slugify};
use crate::vendors::{self, APPROVED, Vendor};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use mongodb::bson::{DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde_json::{Value, json};

/// The most products on a seller's page.
const MOST: i64 = 60;

/// The sellers that have a page, by the address of each.
pub async fn shown(records: &Records, org: &str) -> ApiResult<Vec<(String, Vendor)>> {
    let live = doc! { "orgId": org, "status": APPROVED, "visible": true };
    let all = own::some(records, vendors::COLL, live, vendors::LIMIT).await?;
    all.into_iter()
        .map(|d| read::<Vendor>(d).map(|v| (slugify(&v.name), v)))
        .collect()
}

/// The seller with this address, when they have a page.
pub async fn by_slug(records: &Records, org: &str, slug: &str) -> ApiResult<Vendor> {
    shown(records, org)
        .await?
        .into_iter()
        .find(|(s, _)| s == slug)
        .map(|(_, v)| v)
        .ok_or_else(|| ApiError::not_found("There is no such seller."))
}

/// Who sells a product, as its page says it: `{ name, slug }`, or nothing when the shop sells it itself.
pub async fn of_product(records: &Records, org: &str, product: &str) -> ApiResult<Value> {
    let owner = vendors::owners(records, org, &[product.to_owned()]).await?;
    let Some((_, vendor)) = owner.first() else {
        return Ok(Value::Null);
    };
    let found = shown(records, org).await?;
    Ok(found.iter().find(|(_, v)| &v.id == vendor).map_or(
        Value::Null,
        |(slug, v)| json!({ "name": v.name, "slug": slug }),
    ))
}

pub async fn page(
    State(st): State<AppState>,
    Path((org, slug)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    opened(&st, &h, &org, READS).await?;
    let records = &st.records;
    let v = by_slug(records, &org, &slug).await?;
    let ids = vendors::product_ids(records, &org, &v.id).await?;
    let mut filter = on_sale(&org);
    filter.insert("_id", doc! { "$in": &ids });
    let products = find(records, filter, doc! { "values.sold": -1, "_id": 1 }, MOST).await?;
    let brands = names(&active(records, &org, "brands").await?);
    let (mut stars, mut reviews) = (0.0, 0_i64);
    for p in &products {
        let n = p.values()["reviewCount"].as_i64().unwrap_or(0);
        stars += p.values()["rating"].as_f64().unwrap_or(0.0) * n as f64;
        reviews += n;
    }
    let rating = (reviews > 0).then(|| (stars / reviews as f64 * 10.0).round() / 10.0);
    let cards: Vec<Value> = products
        .iter()
        .map(|p| card(p, &brands))
        .collect::<ApiResult<_>>()?;
    let p = &v.profile;
    Ok(Json(json!({
        "name": v.name, "slug": slug, "logo": Some(&p.logo).filter(|l| !l.is_empty()), "about": p.about,
        "website": Some(&p.website).filter(|w| !w.is_empty()), "since": iso(DateTime::from_millis(v.created_at)).get(..10),
        "rating": rating, "reviewCount": reviews, "products": cards,
    })))
}
