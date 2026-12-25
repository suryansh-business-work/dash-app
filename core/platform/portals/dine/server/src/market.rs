//! The DashApp food app, one app with the restaurants of many businesses: finding one (`/api/public/dine-market`), and
//! the commission DashApp earns on what is ordered there. A guest pays the restaurant itself, through its own gateway;
//! the commission is a percent of that without tax, packing and delivery. The percent is the same for every business,
//! only DashApp's platform admins change it, and an order keeps the one it was made with.

use crate::kit::{
    Desk, Get, Rules, Values, invalid, local_ms, refused, rules_of, rupees, set_rules, stamp, vals,
};
use crate::menu;
use crate::public::restaurant;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use portal_engine::calendar::{first_day_of, parse_month, shift_month};
use portal_engine::error::ApiResult;
use portal_engine::geo::distance_km;
use portal_engine::http::AppState;
use portal_engine::money::money;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{RecordView, Records, escape};
use portal_engine::tenancy::ORGS;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

/// What the app says it is when its guests sign in.
pub const APP: &str = "food-market";
const LOOK: Limit = Limit::per_minute(120, 6000);
/// Where the terms are kept: they belong to no organization, and no organization can be called this.
const EVERYONE: &str = "*";
/// The most restaurants looked through and answered, and orders listed on a statement.
const READ: i64 = 5000;
const SHOWN: usize = 200;
const LISTED: usize = 500;

type Answer = ApiResult<Json<Value>>;
type St = State<AppState>;

pub fn router() -> Router<AppState> {
    Router::new().route("/public/dine-market", get(market))
}

pub fn team() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/dine/{path}");
    Router::new()
        .route(&at("market"), get(terms).put(set_terms))
        .route(&at("market/statement"), get(statement))
        .route(&at("market/totals"), get(totals))
}

/* ------------------------------ finding a restaurant ------------------------------ */

#[derive(Deserialize, Default)]
#[serde(default)]
struct Search {
    city: String,
    /// A part of the restaurant's name or of a cuisine.
    q: String,
    lat: Option<f64>,
    lng: Option<f64>,
}

async fn market(State(st): St, h: HeaderMap, Query(q): Query<Search>) -> Answer {
    let ip = client_ip(&h);
    st.limiter
        .check("dine.market", ip.as_deref(), "market", LOOK)?;
    let like = |text: &str| doc! { "$regex": escape(text.trim()), "$options": "i" };
    let mut f =
        doc! { "deletedAt": null, "values.listed": true, "values.active": { "$ne": false } };
    if !q.city.trim().is_empty() {
        f.insert("values.city", like(&q.city));
    }
    if !q.q.trim().is_empty() {
        let any = [
            doc! { "values.name": like(&q.q) },
            doc! { "values.cuisines": like(&q.q) },
        ];
        f.insert("$or", any.to_vec());
    }
    let here = q
        .lat
        .zip(q.lng)
        .filter(|(lat, lng)| lat.abs() <= 90.0 && lng.abs() <= 180.0);
    let db = &st.records.db;
    let mut rows = db
        .collection::<Document>("branches")
        .find(f)
        .sort(doc! { "values.name": 1 })
        .limit(READ)
        .await?;
    // The name and the clock of the organizations that are open, read once each.
    let mut orgs: HashMap<String, Option<(String, String)>> = HashMap::new();
    let mut found: Vec<(bool, f64, Value)> = vec![];
    while rows.advance().await? {
        let row: Document = rows.deserialize_current()?;
        let org = row.get_str("orgId").unwrap_or_default().to_owned();
        if !orgs.contains_key(&org) {
            let active =
                doc! { "_id": &org, "status": { "$nin": ["suspended", "deleted", "disabled"] } };
            let known = match db.collection::<Document>(ORGS).find_one(active).await? {
                Some(o) => Some((
                    o.get_str("name").unwrap_or_default().to_owned(),
                    menu::now(&st.records, &org).await,
                )),
                None => None,
            };
            orgs.insert(org.clone(), known);
        }
        if let Some(Some((name, now))) = orgs.get(&org) {
            let b = RecordView::from_doc(&row);
            let far = here.zip(b.place()).map(|(a, b)| distance_km(a, b));
            let mut one = restaurant(&b, now);
            one["org"] = json!(org);
            one["business"] = json!(name);
            let two = b.f("forTwo");
            let two = (two > 0.0).then(|| money(two, &st.records.currency(&org)));
            one["forTwoText"] = json!(two);
            one["km"] = json!(far.map(|km| (km * 10.0).round() / 10.0));
            found.push((menu::open_at(&b, now), far.unwrap_or(f64::INFINITY), one));
        }
    }
    // Those that can be ordered from first, then the nearest; the rest by name, as they came.
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1)));
    let found: Vec<Value> = found.into_iter().take(SHOWN).map(|f| f.2).collect();
    Ok(Json(json!({ "restaurants": found })))
}

/* ------------------------------ the commission ------------------------------ */

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Terms {
    /// What DashApp gets of an order that came through its food app.
    pub percent: f64,
    pub saved_at: String,
    pub saved_by: String,
}

impl Rules for Terms {
    const COLL: &'static str = "_dine_market";

    fn check(&self) -> ApiResult<()> {
        if (0.0..=100.0).contains(&self.percent) {
            Ok(())
        } else {
            Err(invalid("percent", "Use 0 to 100."))
        }
    }

    fn sign(&mut self, at: String, by: String) {
        self.saved_at = at;
        self.saved_by = by;
    }
}

/// What a new order through the marketplace keeps of it.
pub async fn mark(records: &Records) -> ApiResult<Values> {
    let terms: Terms = rules_of(records, EVERYONE).await?;
    Ok(vals(
        json!({ "market": true, "commissionPercent": terms.percent }),
    ))
}

/// What guests paid of an order for its food alone: without tax, packing and delivery.
fn sales(o: &Values) -> f64 {
    let total = o.f("total");
    if total <= 0.0 {
        return 0.0;
    }
    let food = (total - o.f("tax") - o.f("fee")).max(0.0);
    rupees(food * (o.f("paid") / total).clamp(0.0, 1.0))
}

/// The commission of an order as it is now; none while it is not completed, or when it came another way.
pub fn commission(o: &Values) -> Option<f64> {
    (o.yes("market") && o.s("status") == "completed")
        .then(|| rupees(sales(o) * o.f("commissionPercent") / 100.0))
}

async fn terms(State(st): St, h: HeaderMap, Path(org): Path<String>) -> Answer {
    Desk::of(&st, &h, &org).await?;
    let t: Terms = rules_of(&st.records, EVERYONE).await?;
    Ok(Json(json!(t)))
}

/// The email of the platform admin who asks; nobody else gets on.
async fn platform_admin(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<String> {
    let (user, _) = st.org(h, org).await?;
    if user.admin {
        Ok(user.email)
    } else {
        Err(refused("Only DashApp platform admins may do this."))
    }
}

async fn set_terms(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(t): Json<Terms>,
) -> Answer {
    let by = platform_admin(&st, &h, &org).await?;
    Ok(Json(json!(set_rules(&st.records, EVERYONE, t, &by).await?)))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Month {
    /// `2026-12`; this month when it is empty.
    month: String,
}

/// The marketplace orders completed in a month by the clock of `org`: only its own, or `all` organizations'. `take`
/// gets each with its organization, the newest first. Answers the month.
async fn each(
    records: &Records,
    org: &str,
    month: &str,
    all: bool,
    mut take: impl FnMut(&str, RecordView),
) -> ApiResult<String> {
    let now = menu::now(records, org).await;
    let month = if month.is_empty() { &now[..7] } else { month };
    if parse_month(month).is_none() {
        return Err(invalid("month", "Use a month such as 2026-12."));
    }
    let start = async |month: &str| {
        let first = format!("{} 00:00", first_day_of(month));
        stamp(local_ms(records, org, &first).await.unwrap_or_default())
    };
    let (from, to) = (start(month).await, start(&shift_month(month, 1)).await);
    let mut f = doc! {
        "deletedAt": null, "values.market": true, "values.status": "completed", "values.closedAt": { "$gte": from, "$lt": to },
    };
    if !all {
        f.insert("orgId", org);
    }
    let orders = records.db.collection::<Document>("orders");
    let mut rows = orders.find(f).sort(doc! { "values.closedAt": -1 }).await?;
    while rows.advance().await? {
        let row: Document = rows.deserialize_current()?;
        take(
            row.get_str("orgId").unwrap_or_default(),
            RecordView::from_doc(&row),
        );
    }
    Ok(month.to_owned())
}

/// How many orders, what they brought, and DashApp's part of it.
#[derive(Default)]
struct Sum {
    orders: u32,
    sales: f64,
    commission: f64,
}

impl Sum {
    fn add(&mut self, o: &RecordView) {
        self.orders += 1;
        self.sales += sales(&o.values);
        self.commission += o.f("commission");
    }

    fn json(&self) -> Value {
        json!({ "orders": self.orders, "sales": rupees(self.sales), "commission": rupees(self.commission) })
    }
}

/// What came through the marketplace in a month, for the owners of the restaurants.
async fn statement(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Month>,
) -> Answer {
    let d = Desk::of(&st, &h, &org).await?;
    d.boss("see what DashApp earns")?;
    let mut sum = Sum::default();
    let mut rows = vec![];
    let month = each(&st.records, &org, &q.month, false, |_, o| {
        sum.add(&o);
        if rows.len() < LISTED {
            rows.push(json!({
                "id": o.id, "number": o.s("number"), "closedAt": o.s("closedAt"), "sales": sales(&o.values),
                "percent": o.f("commissionPercent"), "commission": o.f("commission"),
            }));
        }
    })
    .await?;
    let mut out = sum.json();
    out["month"] = json!(month);
    out["currency"] = json!(st.records.currency(&org));
    out["rows"] = json!(rows);
    Ok(Json(out))
}

/// The same for every organization, for DashApp itself.
async fn totals(
    State(st): St,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Month>,
) -> Answer {
    platform_admin(&st, &h, &org).await?;
    let mut sums: HashMap<String, Sum> = HashMap::new();
    let month = each(&st.records, &org, &q.month, true, |of, o| {
        sums.entry(of.to_owned()).or_default().add(&o);
    })
    .await?;
    let mut all: Vec<(String, Sum)> = sums.into_iter().collect();
    all.sort_by(|a, b| {
        b.1.commission
            .total_cmp(&a.1.commission)
            .then(a.0.cmp(&b.0))
    });
    let mut rows = vec![];
    for (of, sum) in all {
        let mut one = sum.json();
        one["name"] = json!(portal_engine::tenancy::org_name(&st.records.db, &of).await?);
        one["currency"] = json!(st.records.currency(&of));
        one["org"] = json!(of);
        rows.push(one);
    }
    Ok(Json(json!({ "month": month, "organizations": rows })))
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;

    #[test]
    fn the_commission_is_on_the_food_that_was_paid() {
        let o = |change: Value| {
            let mut v = vals(
                json!({ "market": true, "status": "completed", "commissionPercent": 10, "total": 743, "tax": 33, "fee": 50, "paid": 743 }),
            );
            v.extend(vals(change));
            commission(&v)
        };
        assert_eq!(o(json!({})), Some(66.0));
        assert_eq!(
            o(json!({ "paid": 371.5 })),
            Some(33.0),
            "half was given back"
        );
        assert_eq!(
            o(json!({ "paid": 800 })),
            Some(66.0),
            "a tip is the restaurant's"
        );
        assert_eq!(o(json!({ "total": 0, "paid": 0 })), Some(0.0));
        for none in [
            json!({ "status": "cancelled" }),
            json!({ "status": "ready" }),
            json!({ "market": false }),
        ] {
            assert_eq!(o(none), None);
        }
    }
}
