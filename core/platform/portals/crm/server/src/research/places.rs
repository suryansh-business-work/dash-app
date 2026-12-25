//! Businesses on a map: one search for a kind of business inside a circle or an area somebody drew, through the
//! organization's web search provider. The provider only ranks by the map it is shown, so what lies outside is left
//! out here. Every place says whether the CRM has it already. Nothing is saved: the person picks what to add.

use super::candidate::{self, Clean};
use super::service::live_leads;
use crate::Crm;
use crate::quality::providers::Outside;
use crate::rules;
use axum::http::StatusCode;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::geo::distance_km;
use portal_engine::records::{RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

const MAX_KM: f64 = 50.0;
const MAX_POINTS: usize = 60;
const MAX_QUERY: usize = 120;
/// What one search answers at most, and how often "more" can be asked.
const PER_PAGE: usize = 20;
const MAX_PAGE: u32 = 5;

/// What to look for, and where.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Search {
    /// The kind of business, such as "cafe" or "yoga studio" (2 to 120 characters).
    pub query: String,
    /// The middle of the circle.
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    /// The circle's radius in km, up to 50.
    pub radius_km: Option<f64>,
    /// Instead of a circle: the corners of a drawn area, 3 to 60 pairs of [latitude, longitude].
    pub area: Vec<(f64, f64)>,
    /// 1 to 5: the next results of the same search.
    pub page: u32,
}

/// Where a search looks.
#[derive(Debug, Clone, PartialEq)]
enum Shape {
    Circle((f64, f64), f64),
    Area(Vec<(f64, f64)>),
}

fn on_earth((lat, lng): (f64, f64)) -> bool {
    (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lng)
}

impl Shape {
    fn of(s: &Search) -> Result<Self, (&'static str, &'static str)> {
        if !s.area.is_empty() {
            if !(3..=MAX_POINTS).contains(&s.area.len()) {
                return Err(("area", "Draw the area with 3 to 60 corners"));
            }
            if !s.area.iter().all(|p| on_earth(*p)) {
                return Err(("area", "Draw the area on the map"));
            }
            let shape = Self::Area(s.area.clone());
            return if shape.circle().1 > MAX_KM {
                Err(("area", "Draw a smaller area, up to 100 km across"))
            } else {
                Ok(shape)
            };
        }
        let (Some(lat), Some(lng)) = (s.lat, s.lng) else {
            return Err(("area", "Pick a place on the map"));
        };
        if !on_earth((lat, lng)) {
            return Err(("area", "Pick a place on the map"));
        }
        match s.radius_km {
            Some(r) if (0.1..=MAX_KM).contains(&r) => Ok(Self::Circle((lat, lng), r)),
            _ => Err(("radiusKm", "Pick a radius from 0.1 to 50 km")),
        }
    }

    /// The circle around all of it: its middle and its radius in km.
    fn circle(&self) -> ((f64, f64), f64) {
        match self {
            Self::Circle(at, r) => (*at, *r),
            Self::Area(p) => {
                let ends = |of: fn(&(f64, f64)) -> f64| {
                    p.iter()
                        .map(of)
                        .fold((f64::MAX, f64::MIN), |(a, b), n| (a.min(n), b.max(n)))
                };
                let ((south, north), (west, east)) = (ends(|p| p.0), ends(|p| p.1));
                let middle = (f64::midpoint(south, north), f64::midpoint(west, east));
                let far = p.iter().map(|c| distance_km(middle, *c));
                (middle, far.fold(0.0, f64::max))
            }
        }
    }

    fn holds(&self, at: (f64, f64)) -> bool {
        match self {
            Self::Circle(middle, r) => distance_km(*middle, at) <= *r,
            // A line from the point to the east crosses the edge of an area it is in an odd number of times.
            Self::Area(p) => {
                let edges = p.iter().zip(p.iter().cycle().skip(1));
                edges
                    .filter(|(a, b)| {
                        (a.0 > at.0) != (b.0 > at.0)
                            && at.1 < (b.1 - a.1) * (at.0 - a.0) / (b.0 - a.0) + a.1
                    })
                    .count()
                    % 2
                    == 1
            }
        }
    }
}

fn wrong(field: &str, why: &str) -> ApiError {
    ApiError {
        status: StatusCode::UNPROCESSABLE_ENTITY,
        message: format!("{why}."),
        extra: Some(("fields", json!({ field: why }))),
    }
}

/// The lead or company that shares the place's phone or website.
fn known(place: &Value, leads: &[RecordView], companies: &[RecordView]) -> Value {
    let word = |k: &str| place[k].as_str().unwrap_or_default().to_owned();
    let c = Clean {
        name: word("title"),
        phones: Some(word("phoneNumber"))
            .filter(|p| !p.is_empty())
            .into_iter()
            .collect(),
        website: word("website"),
        ..Clean::default()
    };
    let values = candidate::lead_values(&c);
    [("leads", leads), ("companies", companies)]
        .into_iter()
        .find_map(|(module, rows)| {
            rules::duplicates(
                &values,
                rows.iter().map(|r| (r.id.as_str(), &r.values)),
                None,
            )
            .into_iter()
            .next()
            .map(|d| json!({ "module": module, "id": d.id, "name": d.name }))
        })
        .unwrap_or(Value::Null)
}

/// `{ items, outside, more }`: the places inside, how many the provider named beyond them, and whether to ask on.
pub async fn search(crm: &Crm, records: &Records, org: &str, s: &Search) -> ApiResult<Value> {
    let query = s.query.trim();
    if !(2..=MAX_QUERY).contains(&query.chars().count()) {
        return Err(wrong(
            "query",
            "Say what to look for, in 2 to 120 characters",
        ));
    }
    let shape = Shape::of(s).map_err(|(f, why)| wrong(f, why))?;
    let page = s.page.clamp(1, MAX_PAGE);
    let ((lat, lng), km) = shape.circle();
    let outside = Outside::of(crm, records, org).await;
    if !outside.searches() {
        return Err(ApiError::bad_request(
            "Searching the map needs a web search provider: an admin connects one in Integrations.",
        ));
    }
    let found = outside
        .around(query, PER_PAGE, (lat, lng, km * 1000.0), page)
        .await
        .map_err(|t| ApiError::bad_request(t.message))?;
    let leads = live_leads(records, org).await?;
    let companies = records.all(org, "companies", &Map::new()).await?;
    let total = found.len();
    let items: Vec<Value> = found
        .into_iter()
        .filter_map(|mut p| {
            let at = (p["lat"].as_f64()?, p["lng"].as_f64()?);
            if !shape.holds(at) {
                return None;
            }
            p["known"] = known(&p, &leads, &companies);
            Some(p)
        })
        .collect();
    Ok(json!({
        "outside": total - items.len(), "items": items, "page": page,
        "more": total >= PER_PAGE && page < MAX_PAGE,
    }))
}

#[cfg(test)]
mod unit {
    use super::*;

    const SQUARE: [(f64, f64); 4] = [
        (26.80, 80.90),
        (26.80, 81.00),
        (26.90, 81.00),
        (26.90, 80.90),
    ];

    #[test]
    fn a_place_is_inside_the_circle_or_the_drawn_area() {
        let circle = Shape::Circle((26.85, 80.95), 2.0);
        assert!(circle.holds((26.86, 80.95)) && !circle.holds((26.88, 80.95)));
        let area = Shape::Area(SQUARE.to_vec());
        assert!(area.holds((26.89, 80.99)) && !area.holds((26.89, 81.01)));
        assert!(!area.holds((26.91, 80.95)));
        // An L keeps out what its corner leaves out.
        let l = [
            (0.0, 0.0),
            (0.0, 2.0),
            (1.0, 2.0),
            (1.0, 1.0),
            (2.0, 1.0),
            (2.0, 0.0),
        ];
        let l = Shape::Area(l.to_vec());
        assert!(l.holds((0.5, 1.5)) && l.holds((1.5, 0.5)) && !l.holds((1.5, 1.5)));
        let (middle, km) = area.circle();
        assert!(
            (middle.0 - 26.85).abs() < 1e-9 && (7.0..8.0).contains(&km),
            "{km}"
        );
    }

    #[test]
    fn a_search_needs_a_place_of_a_fair_size() {
        let of = |s: Search| Shape::of(&s).map_err(|e| e.0);
        assert_eq!(of(Search::default()), Err("area"));
        let at = |r| Search {
            lat: Some(26.8),
            lng: Some(80.9),
            radius_km: r,
            ..Search::default()
        };
        assert_eq!(of(at(None)), Err("radiusKm"));
        assert_eq!(of(at(Some(80.0))), Err("radiusKm"));
        assert_eq!(of(at(Some(3.0))), Ok(Shape::Circle((26.8, 80.9), 3.0)));
        assert_eq!(
            of(Search {
                lat: Some(99.0),
                ..at(Some(3.0))
            }),
            Err("area")
        );
        let drawn = |area: &[(f64, f64)]| {
            of(Search {
                area: area.to_vec(),
                ..Search::default()
            })
        };
        assert_eq!(drawn(&SQUARE[..2]), Err("area"));
        assert_eq!(drawn(&[(0.0, 0.0), (0.0, 9.0), (9.0, 9.0)]), Err("area"));
        assert_eq!(drawn(&[(0.0, 0.0), (0.0, 200.0), (1.0, 1.0)]), Err("area"));
        assert!(drawn(&SQUARE).is_ok());
    }
}
