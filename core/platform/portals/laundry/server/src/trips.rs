//! Pickups and deliveries. Planning a day takes the branch's booked pickups and ready home deliveries of that day,
//! shares them among the riders (by direction from the branch, so each rider keeps to one side of town and gets about
//! as many stops), and puts each rider's stops in the shortest order found: nearest stop first, then improved by
//! reversing parts of the round (2-opt) until nothing gets shorter. Riders mark each stop done or failed in their app;
//! a picked-up order waits for the counter, a delivered one is handed over with the money collected.

use crate::flow::{self, Move};
use crate::kit::{
    Get, conflict, find, invalid, must, next_in, now_ms, patch, refused, rupees, stamp, vals,
};
use crate::notify;
use crate::orders::{self, Pay};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::geo::distance_km;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_date;
use serde::Deserialize;
use serde_json::{Value, json};

pub const STOPS: &str = "_laundry_stops";
/// Roads are longer than straight lines.
const ROAD: f64 = 1.3;
/// Average speed in town, and the time spent at a door.
const KMH: f64 = 20.0;
const AT_DOOR_MIN: f64 = 5.0;

/// Visits every point once from `start` and back, short: nearest neighbour, then 2-opt. Answers the order of the
/// points (indexes) and the round's length in straight-line km.
pub fn best_round(start: (f64, f64), points: &[(f64, f64)]) -> (Vec<usize>, f64) {
    let n = points.len();
    if n == 0 {
        return (vec![], 0.0);
    }
    let mut left: Vec<usize> = (0..n).collect();
    let mut order = Vec::with_capacity(n);
    let mut here = start;
    while !left.is_empty() {
        let (k, _) = left
            .iter()
            .enumerate()
            .map(|(k, &i)| (k, distance_km(here, points[i])))
            .fold((0, f64::MAX), |best, x| if x.1 < best.1 { x } else { best });
        let i = left.swap_remove(k);
        here = points[i];
        order.push(i);
    }
    let at = |order: &[usize], k: usize| {
        if k == 0 || k > order.len() {
            start
        } else {
            points[order[k - 1]]
        }
    };
    // Positions 1..=n are the stops; 0 and n+1 are the branch.
    let mut better = true;
    let mut rounds = 0;
    while better && rounds < 50 {
        better = false;
        rounds += 1;
        for a in 1..n {
            for b in a + 1..=n {
                let before = distance_km(at(&order, a - 1), at(&order, a))
                    + distance_km(at(&order, b), at(&order, b + 1));
                let after = distance_km(at(&order, a - 1), at(&order, b))
                    + distance_km(at(&order, a), at(&order, b + 1));
                if after + 1e-9 < before {
                    order[a - 1..b].reverse();
                    better = true;
                }
            }
        }
    }
    (order.clone(), length(start, points, &order))
}

pub fn length(start: (f64, f64), points: &[(f64, f64)], order: &[usize]) -> f64 {
    let mut here = start;
    let mut km = 0.0;
    for &i in order {
        km += distance_km(here, points[i]);
        here = points[i];
    }
    km + if order.is_empty() {
        0.0
    } else {
        distance_km(here, start)
    }
}

/// Shares points among `riders` by their direction from `start`: sorted by angle, cut into runs of equal size.
pub fn share(start: (f64, f64), points: &[(f64, f64)], riders: usize) -> Vec<Vec<usize>> {
    let riders = riders.max(1).min(points.len().max(1));
    let mut by_angle: Vec<usize> = (0..points.len()).collect();
    let angle = |p: (f64, f64)| (p.0 - start.0).atan2(p.1 - start.1);
    by_angle.sort_by(|a, b| angle(points[*a]).total_cmp(&angle(points[*b])));
    let size = points.len().div_ceil(riders);
    let mut out: Vec<Vec<usize>> = by_angle
        .chunks(size.max(1))
        .map(<[usize]>::to_vec)
        .collect();
    out.resize(riders, vec![]);
    out
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Plan {
    /// Id of the branch the riders leave from.
    pub branch: String,
    /// The day, YYYY-MM-DD.
    pub date: String,
    /// Riders' emails; leave empty for every active rider of the branch on duty.
    #[serde(default)]
    pub riders: Vec<String>,
}

struct Stop {
    order: RecordView,
    kind: &'static str,
    at: (f64, f64),
}

/// Plans a day's trips of a branch: every pickup booked and every ready home delivery of that day not yet on a trip.
pub async fn plan(records: &Records, org: &str, p: &Plan, who: &Actor) -> ApiResult<Value> {
    if !is_date(&p.date) {
        return Err(invalid("date", "Choose a day."));
    }
    let branch = must(records, org, "branches", &p.branch).await?;
    let Some(start) = branch.place() else {
        return Err(invalid(
            "branch",
            "Put the branch on the map first (latitude and longitude).",
        ));
    };
    let staff = find(
        records,
        org,
        "staff",
        json!({ "role": "rider", "active": true }),
    )
    .await?;
    let riders: Vec<String> = if p.riders.is_empty() {
        staff
            .iter()
            .filter(|r| r.s("branch") == branch.id && r.yes("onDuty"))
            .map(|r| r.s("email").to_owned())
            .collect()
    } else {
        for r in &p.riders {
            if !staff.iter().any(|x| x.s("email") == r) {
                return Err(invalid("riders", format!("{r} is not an active rider.")));
            }
        }
        p.riders.clone()
    };
    if riders.is_empty() {
        return Err(invalid("riders", "No rider of this branch is on duty."));
    }
    let on_trip = taken(records, org).await?;
    let orders = find(records, org, "orders", json!({ "branch": branch.id })).await?;
    let mut stops = vec![];
    let mut unplaced = vec![];
    for o in orders.into_iter().filter(|o| !on_trip.contains(&o.id)) {
        let kind = match o.s("status") {
            "booked" if o.s("pickupAt").starts_with(&p.date) => "pickup",
            "ready" if o.s("deliveryAt").starts_with(&p.date) => "delivery",
            _ => continue,
        };
        if let Some(at) = o.place() {
            stops.push(Stop { order: o, kind, at });
        } else {
            unplaced
                .push(json!({ "id": o.id, "number": o.s("number"), "why": "No place on the map" }));
        }
    }
    if stops.is_empty() {
        return Ok(json!({ "trips": [], "unplaced": unplaced }));
    }
    let points: Vec<(f64, f64)> = stops.iter().map(|s| s.at).collect();
    let mut trips = vec![];
    for (rider, group) in riders.iter().zip(share(start, &points, riders.len())) {
        if group.is_empty() {
            continue;
        }
        let pts: Vec<(f64, f64)> = group.iter().map(|&i| points[i]).collect();
        let (round, km) = best_round(start, &pts);
        let km = rupees(km * ROAD);
        let minutes = (km / KMH * 60.0 + AT_DOOR_MIN * group.len() as f64).round();
        let n = next_in(records, org, "trip").await? + 100;
        let names: Vec<String> = round
            .iter()
            .map(|&k| stops[group[k]].order.s("number").to_owned())
            .collect();
        let v = vals(json!({
            "label": format!("T{n} {} {}", p.date, rider), "rider": rider, "branch": branch.id, "date": p.date,
            "status": "planned", "stops": group.len(), "doneStops": 0, "km": km, "minutes": minutes,
            "route": names.join(" → "),
        }));
        let trip = records.create(org, "trips", &v, None, who).await?;
        for (seq, &k) in round.iter().enumerate() {
            let s = &stops[group[k]];
            let d = doc! {
                "orgId": org, "trip": &trip.id, "seq": seq as i64, "order": &s.order.id, "number": s.order.s("number"),
                "kind": s.kind, "name": s.order.s("customerName"), "phone": s.order.s("phone"),
                "address": s.order.s("address"), "lat": s.at.0, "lng": s.at.1, "due": s.order.f("due"),
                "status": "open", "rider": rider,
            };
            records
                .db
                .collection::<Document>(STOPS)
                .insert_one(d)
                .await?;
        }
        trips.push(trip.json());
    }
    Ok(json!({ "trips": trips, "unplaced": unplaced }))
}

/// Orders on a trip that is not done or cancelled.
async fn taken(records: &Records, org: &str) -> ApiResult<Vec<String>> {
    let open: Vec<Document> = records
        .db
        .collection::<Document>(STOPS)
        .find(doc! { "orgId": org, "status": "open" })
        .await?
        .try_collect()
        .await?;
    Ok(open
        .iter()
        .filter_map(|d| d.get_str("order").ok().map(str::to_owned))
        .collect())
}

pub async fn stops_of(records: &Records, org: &str, trip: &str) -> ApiResult<Vec<Value>> {
    let all: Vec<Document> = records
        .db
        .collection::<Document>(STOPS)
        .find(doc! { "orgId": org, "trip": trip })
        .sort(doc! { "seq": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(all.iter().map(stop_json).collect())
}

fn stop_json(d: &Document) -> Value {
    let s = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
    json!({
        "id": d.get_object_id("_id").map(|o| o.to_hex()).unwrap_or_default(), "seq": d.get_i64("seq").unwrap_or(0),
        "order": s("order"), "number": s("number"), "kind": s("kind"), "name": s("name"), "phone": s("phone"),
        "address": s("address"), "lat": d.get_f64("lat").unwrap_or(0.0), "lng": d.get_f64("lng").unwrap_or(0.0),
        "due": d.get_f64("due").unwrap_or(0.0), "status": s("status"), "note": s("note"), "at": s("when"),
    })
}

/// A rider (or an owner) may work on the trip.
fn may(trip: &RecordView, email: &str, boss: bool) -> ApiResult<()> {
    if boss || trip.s("rider") == email {
        Ok(())
    } else {
        Err(refused("This trip is another rider's."))
    }
}

/// The rider sets off: deliveries go out.
pub async fn set_off(
    records: &Records,
    org: &str,
    id: &str,
    boss: bool,
    who: &Actor,
) -> ApiResult<RecordView> {
    let trip = must(records, org, "trips", id).await?;
    may(&trip, &who.email, boss)?;
    if trip.s("status") != "planned" {
        return Err(conflict("This trip has already started."));
    }
    for s in stops_of(records, org, id)
        .await?
        .iter()
        .filter(|s| s["kind"] == "delivery")
    {
        let order = s["order"].as_str().unwrap_or_default();
        for item in find(
            records,
            org,
            "items",
            json!({ "order": order, "stage": "ready" }),
        )
        .await?
        {
            let m = Move {
                act: "out",
                by: &who.email,
                ..Move::default()
            };
            flow::shift(records, org, &item, "out", &m).await?;
        }
        flow::rollup(records, org, order).await?;
    }
    patch(
        records,
        org,
        "trips",
        id,
        &vals(json!({ "status": "started" })),
        who,
    )
    .await
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StopDone {
    /// done or failed (nobody home, refused, wrong address).
    pub status: String,
    /// Money collected at the door.
    #[serde(default)]
    pub collected: f64,
    /// cash, upi or card.
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub note: String,
    /// Where the rider is now.
    #[serde(default)]
    pub lat: Option<f64>,
    #[serde(default)]
    pub lng: Option<f64>,
}

/// A stop is done or failed.
pub async fn stop(
    records: &Records,
    org: &str,
    trip_id: &str,
    stop_id: &str,
    s: &StopDone,
    boss: bool,
    who: &Actor,
) -> ApiResult<Value> {
    let trip = must(records, org, "trips", trip_id).await?;
    may(&trip, &who.email, boss)?;
    if trip.s("status") != "started" {
        return Err(conflict("Start the trip first."));
    }
    let oid = mongodb::bson::oid::ObjectId::parse_str(stop_id)
        .map_err(|_| invalid("stop", "Unknown stop."))?;
    let coll = records.db.collection::<Document>(STOPS);
    let st = coll
        .find_one(doc! { "_id": oid, "orgId": org, "trip": trip_id })
        .await?
        .ok_or_else(|| invalid("stop", "Unknown stop."))?;
    if st.get_str("status").unwrap_or_default() != "open" {
        return Err(conflict("This stop is already marked."));
    }
    if !matches!(s.status.as_str(), "done" | "failed") {
        return Err(invalid("status", "Use done or failed."));
    }
    if s.note.chars().count() > 500 {
        return Err(invalid("note", "Use at most 500 characters."));
    }
    let order_id = st.get_str("order").unwrap_or_default().to_owned();
    let kind = st.get_str("kind").unwrap_or_default().to_owned();
    if s.status == "done" {
        if kind == "pickup" {
            patch(
                records,
                org,
                "orders",
                &order_id,
                &vals(json!({ "status": "picked-up" })),
                who,
            )
            .await?;
        } else {
            if s.collected > 0.0 {
                orders::pay(
                    records,
                    org,
                    &order_id,
                    &Pay {
                        amount: s.collected,
                        method: s.method.clone(),
                    },
                    who,
                )
                .await?;
            }
            for item in find(
                records,
                org,
                "items",
                json!({ "order": order_id, "stage": "out" }),
            )
            .await?
            {
                let m = Move {
                    act: "delivered",
                    by: &who.email,
                    ..Move::default()
                };
                flow::shift(records, org, &item, "delivered", &m).await?;
            }
            flow::rollup(records, org, &order_id).await?;
        }
    } else if kind == "delivery" {
        // Back to the shelf: the pieces are ready again for another day.
        for item in find(
            records,
            org,
            "items",
            json!({ "order": order_id, "stage": "out" }),
        )
        .await?
        {
            let m = Move {
                act: "returned",
                by: &who.email,
                note: &s.note,
                ..Move::default()
            };
            flow::shift(records, org, &item, "ready", &m).await?;
        }
        flow::rollup(records, org, &order_id).await?;
    }
    let at = now_ms();
    coll.update_one(
        doc! { "_id": oid },
        doc! { "$set": { "status": &s.status, "note": s.note.trim(), "at": at, "when": stamp(at), "collected": s.collected } },
    )
    .await?;
    if let (Some(lat), Some(lng)) = (s.lat, s.lng) {
        locate(records, org, &who.email, lat, lng).await?;
    }
    let stops = stops_of(records, org, trip_id).await?;
    let done = stops.iter().filter(|x| x["status"] != "open").count();
    let mut v = vals(json!({ "doneStops": done }));
    if done == stops.len() {
        v.insert("status".into(), json!("done"));
    }
    let after = patch(records, org, "trips", trip_id, &v, who).await?;
    Ok(json!({ "trip": after.json(), "stops": stops }))
}

/// Keeps where a rider was last seen.
pub async fn locate(
    records: &Records,
    org: &str,
    email: &str,
    lat: f64,
    lng: f64,
) -> ApiResult<()> {
    if !((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lng)) {
        return Err(invalid("lat", "This place is not on the map."));
    }
    if let Some(r) = find(records, org, "staff", json!({ "email": email }))
        .await?
        .into_iter()
        .next()
    {
        patch(
            records,
            org,
            "staff",
            &r.id,
            &vals(json!({ "lat": lat, "lng": lng })),
            &Actor::person(notify::SYSTEM),
        )
        .await?;
    }
    Ok(())
}

/// Cancels a trip that has not started: its orders can be planned again.
pub async fn cancel(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let trip = must(records, org, "trips", id).await?;
    if trip.s("status") != "planned" {
        return Err(conflict("Only a planned trip can be cancelled."));
    }
    records
        .db
        .collection::<Document>(STOPS)
        .update_many(
            doc! { "orgId": org, "trip": id, "status": "open" },
            doc! { "$set": { "status": "cancelled" } },
        )
        .await?;
    patch(
        records,
        org,
        "trips",
        id,
        &vals(json!({ "status": "cancelled" })),
        who,
    )
    .await
}

/// Stops each rider finished from `start` to `end` (ISO instants), for wages.
pub async fn stops_done(
    records: &Records,
    org: &str,
    start: &str,
    end: &str,
) -> ApiResult<Vec<(String, u32)>> {
    let done: Vec<Document> = records
        .db
        .collection::<Document>(STOPS)
        .find(doc! { "orgId": org, "status": "done", "when": { "$gte": start, "$lte": end } })
        .await?
        .try_collect()
        .await?;
    let mut out: std::collections::BTreeMap<String, u32> = std::collections::BTreeMap::new();
    for d in &done {
        *out.entry(d.get_str("rider").unwrap_or_default().to_owned())
            .or_default() += 1;
    }
    Ok(out.into_iter().collect())
}

/// The rider's trip of today (the one on the road first, then the next planned one).
pub async fn today_of(
    records: &Records,
    org: &str,
    email: &str,
) -> ApiResult<Option<(RecordView, Vec<Value>)>> {
    let today = records.today(org).await;
    let mine = find(
        records,
        org,
        "trips",
        json!({ "rider": email, "date": today }),
    )
    .await?;
    let pick = mine
        .iter()
        .find(|t| t.s("status") == "started")
        .or_else(|| mine.iter().find(|t| t.s("status") == "planned"))
        .cloned();
    match pick {
        Some(t) => {
            let stops = stops_of(records, org, &t.id).await?;
            Ok(Some((t, stops)))
        }
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_are_short() {
        let home = (19.0, 72.8);
        assert_eq!(best_round(home, &[]), (vec![], 0.0));
        // Four corners of a square, given crossed: the best round goes around.
        let pts = [
            (19.01, 72.81),
            (19.03, 72.83),
            (19.01, 72.83),
            (19.03, 72.81),
        ];
        let (order, km) = best_round(home, &pts);
        assert_eq!(order.len(), 4);
        let crossed = length(home, &pts, &[0, 1, 2, 3]);
        assert!(km < crossed, "{km} < {crossed}");
        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, vec![0, 1, 2, 3]);
    }

    #[test]
    fn shares_by_direction() {
        let home = (0.0, 0.0);
        let pts = [
            (1.0, 0.0),
            (0.0, 1.0),
            (-1.0, 0.0),
            (0.0, -1.0),
            (1.0, 0.1),
            (-1.0, -0.1),
        ];
        let groups = share(home, &pts, 2);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups.iter().map(Vec::len).sum::<usize>(), 6);
        assert_eq!(share(home, &pts[..1], 3).len(), 1);
        assert_eq!(share(home, &pts, 0).len(), 1);
        assert_eq!(share(home, &pts, 5).len(), 5);
    }
}
