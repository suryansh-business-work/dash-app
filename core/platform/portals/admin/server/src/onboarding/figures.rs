//! How joining goes: what came in over some days, where it stands, how long a decision takes and what is late, with
//! today's meetings.

use super::cases::{self, Case};
use super::{CASES, meetings, now, settings};
use crate::partners;
use crate::people::Caller;
use mongodb::bson::{DateTime, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use portal_engine::values::stamp;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const DAY: i64 = 24 * 60 * 60 * 1000;

/// The middle one, in hours with one decimal; none without any.
fn median(mut all: Vec<i64>) -> Option<f64> {
    all.sort_unstable();
    let n = all.len();
    let middle = match n {
        0 => return None,
        n if n % 2 == 1 => all[n / 2],
        n => i64::midpoint(all[n / 2 - 1], all[n / 2]),
    };
    // Tenths of an hour.
    let tenths = i32::try_from(middle / (DAY / 240)).unwrap_or(i32::MAX);
    Some(f64::from(tenths) / 10.0)
}

/// The applications of the last `days` (7 to 365, 30 when left out), and what waits now of any kind. `tz` says when today is.
pub async fn figures(
    records: &Records,
    org: &str,
    who: &Caller,
    days: i64,
    tz: &str,
) -> ApiResult<Value> {
    who.must_manage()?;
    let meetings = meetings::today(records, org, tz).await?;
    let days = if days == 0 { 30 } else { days.clamp(7, 365) };
    let today = now().div_euclid(DAY) * DAY;
    let first = today - (days - 1) * DAY;
    let rows = records.db.collection::<Case>(CASES);
    let late = settings::of(records, org).await?.answer_days * DAY;
    let mut by_day: BTreeMap<String, u32> = (0..days)
        .map(|d| {
            (
                stamp(DateTime::from_millis(first + d * DAY))[..10].to_owned(),
                0,
            )
        })
        .collect();
    let mut stages: BTreeMap<String, u32> = BTreeMap::new();
    let mut kinds: BTreeMap<String, u32> = BTreeMap::new();
    let mut took = Vec::new();
    let (mut came, mut overdue) = (0_u32, 0_u32);
    let wanted = doc! { "orgId": org, "$or": [
        { "kind": "application", "createdAt": { "$gte": DateTime::from_millis(first) } },
        { "status": { "$in": cases::TO_DO.to_vec() } },
    ] };
    let mut found = rows.find(wanted).await?;
    while found.advance().await? {
        let c = found.deserialize_current()?;
        overdue += u32::from(cases::is_late(&c, late));
        if c.kind != "application" || c.created_at.timestamp_millis() < first {
            continue;
        }
        came += 1;
        *stages.entry(c.status.clone()).or_default() += 1;
        *kinds.entry(c.sent("about").to_owned()).or_default() += 1;
        if let Some(n) = by_day.get_mut(&stamp(c.created_at)[..10]) {
            *n += 1;
        }
        if let Some(at) = c
            .decided_at
            .filter(|_| ["approved", "declined"].contains(&c.status.as_str()))
        {
            took.push(at.timestamp_millis() - c.created_at.timestamp_millis());
        }
    }
    let count = |s: &str| stages.get(s).copied().unwrap_or(0);
    let decided = count("approved") + count("declined");
    let rate = (decided > 0).then(|| f64::from(count("approved") * 100 / decided));
    let names = records.choices(org, partners::MODULE, "type");
    let name = |v: &str| {
        names
            .iter()
            .find(|(k, _)| k == v)
            .map_or(v, |(_, l)| l.as_str())
            .to_owned()
    };
    let kinds: Vec<Value> = kinds
        .iter()
        .map(|(k, n)| json!({ "label": name(k), "count": n }))
        .collect();
    let by_day: Vec<Value> = by_day
        .iter()
        .map(|(d, n)| json!({ "day": d, "count": n }))
        .collect();
    Ok(json!({
        "days": days, "came": came, "stages": stages, "approvedPercent": rate, "hoursToDecide": median(took), "late": overdue,
        "kinds": kinds, "byDay": by_day, "meetings": meetings,
    }))
}

#[cfg(test)]
mod tests {
    use super::median;

    #[test]
    fn the_middle_time_is_said_in_hours() {
        let hour = 3_600_000;
        assert_eq!(median(vec![]), None);
        assert_eq!(median(vec![9 * hour, hour, 2 * hour]), Some(2.0));
        assert_eq!(median(vec![hour, 2 * hour]), Some(1.5));
    }
}
