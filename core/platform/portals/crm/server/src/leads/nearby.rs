//! The Nearby tab of a lead: the other leads of the CRM around it, nearest first, inside a radius of 0.5 to 50 km.
//! Distances are straight lines between the map points of the two leads (a lead's map-link pin, else its area's or
//! its city's centre, see `places`); a point that is only an area or a city makes the distance approximate. A lead
//! with no point has no Nearby list. Members keep a shortlist of the leads found around a lead; the table, the map
//! and the CSV download come from the same answer. Nothing is added to the CRM. Only when somebody asks for it are the
//! nearest ones measured by road, through the maps connection of Integrations.

use crate::leads::calling::LINE;
use crate::leads::model::contacts_of;
use crate::leads::places;
use crate::leads::service::{self, MODULE, every_lead, labelled};
use crate::rules::text;
use crate::store;
use futures::TryStreamExt;
use mongodb::IndexModel;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::geo::{MAX_RADIUS_KM, MIN_RADIUS_KM, distance_km};
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

/// The leads a member kept from a lead's Nearby list: one document per pair.
pub const SHORTLIST: &str = "crm_nearby_shortlist";
/// The radius when none is asked.
pub const RADIUS_KM: f64 = 5.0;
/// The most leads one answer lists, nearest first.
pub const MOST: usize = 300;
/// The most leads measured by road at once, nearest first (`maps.distance` takes no more).
pub const MOST_ROADS: usize = 24;
const MISSING: &str = "Lead not found";

pub async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    store::coll(db, SHORTLIST)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "org": 1, "lead": 1 })
                .build(),
        )
        .await?;
    Ok(())
}

/// What the Nearby tab asks.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Ask {
    /// Kilometres around the lead, 0.5 to 50 (5 when left out).
    pub radius_km: Option<f64>,
    /// Only leads of this lead type.
    pub lead_type: Option<String>,
    /// Only the shortlisted leads.
    pub shortlisted: Option<bool>,
}

fn rounded(km: f64) -> f64 {
    (km * 100.0).round() / 100.0
}

async fn kept(records: &Records, org: &str, lead: &str) -> ApiResult<HashSet<String>> {
    let docs: Vec<Document> = store::coll(&records.db, SHORTLIST)
        .find(doc! { "org": org, "lead": lead })
        .await?
        .try_collect()
        .await?;
    Ok(docs
        .iter()
        .filter_map(|d| d.get_str("other").ok().map(str::to_owned))
        .collect())
}

/// The leads around lead `id`, nearest first, with the centre, the radius and how many leads have no place.
pub async fn around(records: &Records, org: &str, id: &str, ask: &Ask) -> ApiResult<Value> {
    let radius = ask.radius_km.unwrap_or(RADIUS_KM);
    if !(MIN_RADIUS_KM..=MAX_RADIUS_KM).contains(&radius) {
        return Err(ApiError::bad_request("Pick a radius between 0.5 and 50 km"));
    }
    let lead = records
        .get(org, MODULE, id)
        .await?
        .filter(|l| l.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found(MISSING))?;
    service::place_unplaced(records, org, places::PLACE_BATCH).await?;
    let points = service::points(records, org).await?;
    let Some((lat, lng, precision)) = points.get(id).cloned() else {
        return Ok(json!({
            "centre": null, "radiusKm": radius, "items": [], "total": 0, "truncated": false, "unlocated": 0,
            "measure": "straight",
            "why": "This lead has no place on the map. Add a map link, or a city on the location list, to see who is near it.",
        }));
    };
    let types: BTreeMap<String, String> = labelled(records, org, "leadType").into_iter().collect();
    let shortlist = kept(records, org, id).await?;
    let wanted_type = ask
        .lead_type
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty());
    let mut unlocated = 0usize;
    let mut rows: Vec<(f64, Value)> = Vec::new();
    for l in every_lead(records, org, 50_000).await? {
        if l.id == id {
            continue;
        }
        let t = |k: &str| text(&l.values, k).unwrap_or_default();
        if wanted_type.is_some_and(|w| w != t("leadType")) {
            continue;
        }
        let listed = shortlist.contains(&l.id);
        if ask.shortlisted == Some(true) && !listed {
            continue;
        }
        let Some((plat, plng, pprec)) = points.get(&l.id) else {
            unlocated += 1;
            continue;
        };
        let km = distance_km((lat, lng), (*plat, *plng));
        if km > radius {
            continue;
        }
        let contacts = contacts_of(&l.values);
        let first = |f: fn(&crate::leads::model::Contact) -> &String| {
            contacts
                .iter()
                .map(f)
                .find(|v| !v.trim().is_empty())
                .cloned()
                .unwrap_or_default()
        };
        let kind = t("leadType");
        rows.push((
            km,
            json!({
                "id": l.id, "name": t("name"), "company": t("company"), "leadType": kind,
                "leadTypeLabel": types.get(&kind).cloned().unwrap_or_else(|| kind.clone()),
                "stage": t("stage"), "city": t("city"), "area": t("area"),
                "phone": first(|c| &c.phone), "email": first(|c| &c.email),
                "lat": plat, "lng": plng, "precision": pprec, "distanceKm": rounded(km),
                "approximate": pprec != "pin" || precision != "pin", "shortlisted": listed,
            }),
        ));
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total = rows.len();
    let items: Vec<Value> = rows.into_iter().take(MOST).map(|(_, v)| v).collect();
    Ok(json!({
        "centre": { "id": lead.id, "name": text(&lead.values, "name").unwrap_or_default(), "lat": lat, "lng": lng, "precision": precision },
        "radiusKm": radius, "items": items, "total": total, "truncated": total > MOST, "unlocated": unlocated,
        "shortlisted": shortlist.len(), "measure": "straight",
    }))
}

/// How far the nearest of those leads are by road, by car: kilometres and minutes, null where no road leads.
pub async fn roads(
    records: &Records,
    org: &str,
    id: &str,
    ask: &Ask,
    by: &str,
) -> ApiResult<Value> {
    let found = around(records, org, id, ask).await?;
    let near = found["items"].as_array().map_or(&[][..], Vec::as_slice);
    let near = &near[..near.len().min(MOST_ROADS)];
    if near.is_empty() {
        return Ok(json!({ "items": [], "provider": null }));
    }
    let at = |v: &Value| json!({ "lat": v["lat"], "lng": v["lng"] });
    let args =
        json!({ "from": at(&found["centre"]), "to": near.iter().map(at).collect::<Vec<_>>() });
    let said = LINE
        .ask(records, org, "maps.distance", "", args, by)
        .await?;
    let items = near.iter().enumerate().map(|(n, l)| {
        let road = &said["items"][n];
        let km = road["meters"].as_f64().map(|m| rounded(m / 1000.0));
        let minutes = road["seconds"].as_f64().map(|s| (s / 60.0).ceil());
        json!({ "id": l["id"], "name": l["name"], "roadKm": km, "minutes": minutes, "approximate": l["approximate"] })
    });
    Ok(json!({ "items": items.collect::<Vec<_>>(), "provider": said["provider"] }))
}

/// The places a typed address may mean, the likeliest first: the one picked becomes a lead's map link.
pub async fn find_address(
    records: &Records,
    org: &str,
    address: &str,
    by: &str,
) -> ApiResult<Value> {
    let address = address.trim();
    if !(3..=300).contains(&address.chars().count()) {
        return Err(ApiError::bad_request(
            "Type an address of 3 to 300 characters",
        ));
    }
    let args = json!({ "address": address });
    Ok(LINE.ask(records, org, "maps.geocode", "", args, by).await?)
}

/// Puts lead `other` on the shortlist of lead `id`, or takes it off.
pub async fn shortlist(
    records: &Records,
    org: &str,
    id: &str,
    other: &str,
    on: bool,
    by: &str,
) -> ApiResult<Value> {
    if id == other {
        return Err(ApiError::bad_request("A lead is not near itself"));
    }
    for one in [id, other] {
        records
            .get(org, MODULE, one)
            .await?
            .filter(|l| l.deleted_at.is_none())
            .ok_or_else(|| ApiError::not_found(MISSING))?;
    }
    let rows = store::coll(&records.db, SHORTLIST);
    let key = doc! { "_id": format!("{org}:{id}:{other}") };
    if on {
        let set = doc! { "org": org, "lead": id, "other": other, "by": by, "at": store::now_ms() };
        rows.update_one(key, doc! { "$set": set })
            .upsert(true)
            .await?;
    } else {
        rows.delete_one(key).await?;
    }
    let count = rows
        .count_documents(doc! { "org": org, "lead": id })
        .await?;
    Ok(json!({ "lead": id, "other": other, "shortlisted": on, "count": count }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_to_ten_metres() {
        assert!((rounded(1.23456) - 1.23).abs() < f64::EPSILON);
    }
}
