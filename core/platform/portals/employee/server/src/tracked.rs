//! The hours the Time Tracker counted, as its daily totals say (`_tracked_days`). What was recorded, screenshots
//! included, stays there: its page "My time" shows it, and who looked at it.

use crate::notices;
use crate::rules::{self, Problems, text};
use crate::store::{self, Me};
use futures::TryStreamExt;
use mongodb::bson::doc;
use mongodb::{Collection, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use portal_engine::tenancy;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const EVENTS: [&str; 4] = [
    "tracker.daily-totals.created",
    "tracker.daily-totals.updated",
    "tracker.daily-totals.deleted",
    PAY,
];
/// What an hour earns somebody. Only that person sees it here.
const PAY: &str = "tracker.pay-rates.updated";
/// Minutes of a day: the names of the Time Tracker.
const COUNTED: [&str; 5] = [
    "workedMinutes",
    "activeMinutes",
    "offComputerMinutes",
    "idleMinutes",
    "targetMinutes",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Day {
    #[serde(rename = "_id")]
    key: String,
    org_id: String,
    email: String,
    day: String,
    minutes: [f64; 5],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Pay {
    #[serde(rename = "_id")]
    key: String,
    rate: f64,
    currency: String,
}

fn pays(records: &Records) -> Collection<Pay> {
    records.db.collection("_tracked_pay")
}

fn pay_key(org: &str, email: &str) -> String {
    format!("{org}|{}", email.to_lowercase())
}

/// Keeps what an hour earns; no rate takes it away.
async fn heard_pay(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let v = &ev.data["values"];
    let Some(email) = v["employee"].as_str().filter(|e| !e.is_empty()) else {
        return Ok(());
    };
    let key = pay_key(&ev.org_id, email);
    let one = doc! { "_id": &key };
    let (Some(rate), Some(currency)) = (v["rate"].as_f64(), v["currency"].as_str()) else {
        pays(records).delete_one(one).await?;
        return Ok(());
    };
    let currency = currency.to_owned();
    let row = Pay {
        key,
        rate,
        currency,
    };
    pays(records).replace_one(one, &row).upsert(true).await?;
    Ok(())
}

fn days(records: &Records) -> Collection<Day> {
    records.db.collection("_tracked_days")
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let index = IndexModel::builder()
        .keys(doc! { "orgId": 1, "email": 1, "day": 1 })
        .build();
    days(records).create_index(index).await.map(|_| ())
}

pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if ev.kind == PAY {
        return heard_pay(records, ev).await;
    }
    let id = ev.data["id"].as_str().unwrap_or_default();
    let key = format!("{}|{id}", ev.org_id);
    let one = doc! { "_id": &key };
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let (Some(email), Some(day)) = (text(v, "employee"), text(v, "day")) else {
        return Ok(());
    };
    if ev.kind == EVENTS[2] {
        days(records).delete_one(one).await?;
        return Ok(());
    }
    let row = Day {
        key,
        org_id: ev.org_id.clone(),
        email: email.to_lowercase(),
        day,
        minutes: COUNTED.map(|k| v.get(k).and_then(Value::as_f64).unwrap_or(0.0)),
    };
    days(records).replace_one(one, &row).upsert(true).await?;
    Ok(())
}

fn counted(minutes: [f64; 5]) -> Map<String, Value> {
    let pairs = COUNTED.iter().zip(minutes);
    pairs.map(|(k, n)| ((*k).to_owned(), json!(n))).collect()
}

/// A month of the person's days, and the sum of them.
pub async fn month(me: &Me<'_>, month: Option<String>) -> ApiResult<Value> {
    let today = store::today(me.records, me.org).await;
    let month = month.unwrap_or_else(|| today[..7].to_owned());
    let Some((from, to)) = rules::month_range(&month) else {
        let mut p = Problems::default();
        p.fail("month", "Use a YYYY-MM month");
        return p.done().map(|()| Value::Null);
    };
    let find = doc! { "orgId": me.org, "email": me.email.to_lowercase(), "day": { "$gte": from, "$lte": to } };
    let kept = days(me.records);
    let newest = kept.find(find).sort(doc! { "day": -1 }).await?;
    let all: Vec<Day> = newest.try_collect().await?;
    let mut sum = [0.0; 5];
    for d in &all {
        for (total, n) in sum.iter_mut().zip(d.minutes) {
            *total += n;
        }
    }
    let key = pay_key(me.org, me.email);
    let pay = pays(me.records).find_one(doc! { "_id": key }).await?;
    // As the Time Tracker does it: today's rate for every hour.
    let earned = pay.map(|p| {
        let amount = (p.rate * sum[0] / 60.0 * 100.0).round() / 100.0;
        json!({ "rate": p.rate, "currency": p.currency, "amount": amount })
    });
    let row = |d: &Day| {
        let mut out = counted(d.minutes);
        out.insert("day".into(), json!(d.day));
        Value::Object(out)
    };
    let opens = opens(me).await?;
    Ok(json!({
        "month": month,
        "today": today,
        "total": counted(sum),
        "earned": earned,
        "days": all.iter().map(row).collect::<Vec<_>>(),
        // Where they see what was recorded, when they may open the Time Tracker.
        "details": opens.then(|| notices::link("tracker", me.org, "my-time")),
    }))
}

/// May this person open the Time Tracker?
pub async fn opens(me: &Me<'_>) -> ApiResult<bool> {
    let members = tenancy::members(&me.records.db, me.org).await?;
    Ok(members.iter().any(|m| {
        rules::same_email(&m.email, me.email)
            && (m.role != "member" || m.portals.iter().any(|p| p == "tracker"))
    }))
}
