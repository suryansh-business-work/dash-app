//! Where a delivery goes and what it costs: the zone of its last drop, how far it is, and the fee that fits best.

use crate::jobs::NewStop;
use crate::kit::{Get, find, local_text, now_ms, rupees};
use portal_engine::error::ApiResult;
use portal_engine::geo::distance_km;
use portal_engine::records::{RecordView, Records};
use serde_json::json;

/// Roads are longer than straight lines.
const ROAD: f64 = 1.3;
/// Average speed in town, and the time spent at a door.
pub const KMH: f64 = 20.0;
const AT_DOOR_MIN: f64 = 4.0;

pub type Point = (f64, f64);

pub fn road_km(a: Point, b: Point) -> f64 {
    distance_km(a, b) * ROAD
}

/// The length of a round over the points that are known.
pub fn length(points: &[Point]) -> f64 {
    let km: f64 = points.windows(2).map(|p| road_km(p[0], p[1])).sum();
    (km * 10.0).round() / 10.0
}

pub fn minutes(km: f64, stops: usize) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let doors = stops as f64 * AT_DOOR_MIN;
    (km / KMH * 60.0 + doors).ceil()
}

#[derive(Debug, Clone, Default)]
pub struct Fare {
    pub zone: String,
    pub zone_name: String,
    /// Zones are set up, and the place lies in none of them.
    pub outside: bool,
    pub km: f64,
    pub price: f64,
}

fn covers(zone: &RecordView, s: &NewStop) -> bool {
    let codes = zone.list("pincodes");
    let named = |code: &String| {
        *code == s.pincode
            || s.address
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|word| word == code)
    };
    if codes.iter().any(named) {
        return true;
    }
    match (zone.place(), s.lat, s.lng) {
        (Some(centre), Some(lat), Some(lng)) => {
            distance_km(centre, (lat, lng)) <= zone.f("radiusKm")
        }
        _ => false,
    }
}

/// Whether a time of the day lies in the rush hours of a fee.
fn rush(fee: &RecordView, clock: &str) -> bool {
    let (from, until) = (fee.s("rushFrom"), fee.s("rushUntil"));
    if from.is_empty() || until.is_empty() {
        return false;
    }
    if from <= until {
        from <= clock && clock < until
    } else {
        clock >= from || clock < until
    }
}

fn cost(fee: &RecordView, km: f64, stops: usize, cash: bool, clock: &str) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let more = stops.saturating_sub(2) as f64;
    let mut sum =
        fee.f("base") + (km - fee.f("freeKm")).max(0.0) * fee.f("perKm") + more * fee.f("perStop");
    if rush(fee, clock) {
        sum *= 1.0 + fee.f("rushPercent") / 100.0;
    }
    rupees(sum + if cash { fee.f("codFee") } else { 0.0 })
}

pub async fn fare(
    records: &Records,
    org: &str,
    stops: &[NewStop],
    vehicle: &str,
) -> ApiResult<Fare> {
    let used = json!({ "active": { "$ne": false } });
    let mut zones = find(records, org, "zones", used.clone()).await?;
    // A zone that does not say where it is, is not used yet.
    zones.retain(|z| !z.list("pincodes").is_empty() || z.place().is_some());
    let last = stops.last();
    let zone = last.and_then(|s| zones.iter().find(|z| covers(z, s)));
    let points: Vec<Point> = stops
        .iter()
        .filter_map(|s| Some((s.lat?, s.lng?)))
        .collect();
    let km = length(&points);
    let id = zone.map(|z| z.id.clone()).unwrap_or_default();
    let clock = local_text(records, org, now_ms()).await;
    let cash = stops.iter().any(|s| s.cod > 0.0);
    let fees = find(records, org, "fees", used).await?;
    let fits = |f: &&RecordView| {
        (f.s("zone").is_empty() || f.s("zone") == id)
            && (f.s("vehicle").is_empty() || f.s("vehicle") == vehicle)
    };
    let score = |f: &&RecordView| {
        u8::from(!f.s("zone").is_empty()) * 2 + u8::from(!f.s("vehicle").is_empty())
    };
    let best = fees.iter().filter(fits).max_by_key(score);
    Ok(Fare {
        zone: id,
        zone_name: zone.map(|z| z.s("name").to_owned()).unwrap_or_default(),
        outside: zone.is_none() && !zones.is_empty(),
        km,
        price: best.map_or(0.0, |f| cost(f, km, stops.len(), cash, &clock[11..16])),
    })
}
