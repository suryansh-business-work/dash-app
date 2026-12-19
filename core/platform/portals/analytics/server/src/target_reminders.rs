//! Reminding people to report on their monthly target: once a day through the last days of the month and the first of
//! the next, for as long as the report is missing. The organization sets both, or switches it off. Each reminder is a
//! `deliveries` record, which Communications mails.

use crate::alerts::SYSTEM;
use crate::audit;
use crate::kept::Kept;
use crate::letter::{Letter, Part};
use crate::mails::org_name;
use crate::period::{DAY_MS, day_key};
use crate::settings;
use crate::store;
use crate::team_targets::{TARGETS, Target};
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc, from_document};
use portal_engine::calendar::{
    add_days, day_name, first_day_of, last_day_of, month_name, shift_month,
};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::records::{Actor, Records};
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const SETTINGS: &str = "_target_settings";
const MOST_DAYS: i64 = 15;
/// Nobody is reminded in the middle of the night: from this hour on, where the organization is.
const FROM_HOUR: i64 = 9;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Reminders {
    pub enabled: bool,
    /// The last days of the month on which people are reminded, 1 to 15.
    pub days_before: i64,
    /// The first days of the next month on which they still are, 0 to 15.
    pub days_after: i64,
}

impl Default for Reminders {
    fn default() -> Self {
        Self {
            enabled: true,
            days_before: 3,
            days_after: 3,
        }
    }
}

impl Reminders {
    /// The months whose reminders run on `today` (`YYYY-MM-DD`): the one that ends, the one that just ended, or both.
    pub fn months_on(&self, today: &str) -> Vec<String> {
        let month = &today[..7];
        if !self.enabled {
            return Vec::new();
        }
        let mut out = Vec::new();
        if today < add_days(&first_day_of(month), self.days_after).as_str() {
            out.push(shift_month(month, -1));
        }
        if today > add_days(&last_day_of(month), -self.days_before).as_str() {
            out.push(month.to_owned());
        }
        out
    }

    /// The last day a month's report is asked for.
    pub fn last_day(&self, month: &str) -> String {
        add_days(&last_day_of(month), self.days_after)
    }
}

pub async fn load(db: &Database, org: &str) -> Result<Reminders, mongodb::error::Error> {
    let d = store::coll(db, SETTINGS)
        .find_one(doc! { "_id": org })
        .await?;
    Ok(
        d.and_then(|d| from_document(d.get_document("values").ok()?.clone()).ok())
            .unwrap_or_default(),
    )
}

pub async fn save(records: &Records, org: &str, by: &str, r: Reminders) -> ApiResult<Reminders> {
    let mut e = FieldErrors::new();
    for (key, v, least) in [
        ("daysBefore", r.days_before, 1),
        ("daysAfter", r.days_after, 0),
    ] {
        if !(least..=MOST_DAYS).contains(&v) {
            e.insert(key.into(), format!("Use {least} to {MOST_DAYS} days."));
        }
    }
    if !e.is_empty() {
        return Err(ApiError::invalid(e));
    }
    let values = mongodb::bson::to_bson(&r).map_err(|e| ApiError::internal(&e))?;
    store::coll(&records.db, SETTINGS)
        .update_one(
            doc! { "_id": org },
            doc! { "$set": { "values": values, "updatedBy": by, "updatedAt": DateTime::now() } },
        )
        .upsert(true)
        .await?;
    let about = ("target-reminders", "Target reminders");
    audit::publish(
        records,
        org,
        by,
        "target-reminders.updated",
        about,
        json!(r),
    )
    .await;
    Ok(r)
}

/// The organization's day at `now`.
pub async fn today(db: &Database, org: &str, now: i64) -> Result<String, mongodb::error::Error> {
    Ok(day_key(now, settings::offset_for(db, org).await?))
}

/// The months whose reports are due now.
pub async fn due_months(
    db: &Database,
    org: &str,
    now: i64,
) -> Result<Vec<String>, mongodb::error::Error> {
    let day = today(db, org, now).await?;
    Ok(load(db, org).await?.months_on(&day))
}

/// Queues one mail about a target to the person it is for.
async fn mail(records: &Records, org: &str, t: &Target, (title, said): (&str, &str), link: &str) {
    let goals = t.goals.iter().map(|g| {
        let figure = g.target.map(|n| {
            format!(
                ": {} {}",
                crate::alerts::format_value(Some(n), "number", ""),
                g.unit
            )
        });
        format!("{}{}", g.title, figure.unwrap_or_default().trim_end())
    });
    let letter = Letter {
        from: org_name(&records.db, org).await,
        title: title.to_owned(),
        parts: vec![
            Part::Text(said.to_owned()),
            Part::Text(goals.collect::<Vec<_>>().join("\n")),
        ],
        open: Some(("Open your target".into(), format!("{link}/team-targets"))),
        why: "You get this because your organization sets monthly targets.".into(),
    };
    let values: Map<String, Value> = json!({
        "subject": title, "recipient": t.person, "kind": "target", "body": letter.html(), "status": "queued",
    })
    .as_object()
    .cloned()
    .unwrap_or_default();
    let by = Actor::person(SYSTEM);
    if let Err(e) = records.create(org, "deliveries", &values, None, &by).await {
        tracing::error!(error = %e.message, org, "target mail not queued");
    }
}

/// Tells somebody that they have a new target.
pub async fn announce(records: &Records, org: &str, t: &Target, link: &str) {
    let month = month_name(&t.month);
    let title = format!("Your target for {month}");
    let said =
        format!("You have a target for {month}. When the month ends, report how far you came.");
    mail(records, org, t, (&title, &said), link).await;
}

/// Reminds everybody whose report is missing while its reminders run, once a day each; how many were reminded. Who
/// left the organization is not asked for a month they will not finish.
pub async fn run_due(records: &Records, now: i64, link: impl Fn(&str) -> String) -> usize {
    let coll = store::coll(&records.db, TARGETS);
    let waits = doc! { "body.status": "assigned" };
    let orgs = match coll.distinct("orgId", waits).await {
        Ok(o) => o,
        Err(e) => {
            tracing::error!(error = %e, "reading targets failed");
            return 0;
        }
    };
    let mut sent = 0;
    for org in orgs.iter().filter_map(Bson::as_str) {
        match remind(records, org, now, &link(org)).await {
            Ok(n) => sent += n,
            Err(e) => tracing::error!(error = %e.message, org, "target reminders failed"),
        }
    }
    sent
}

async fn remind(records: &Records, org: &str, now: i64, link: &str) -> ApiResult<usize> {
    let db = &records.db;
    let offset = settings::offset_for(db, org).await?;
    if !store::org_exists(db, org).await
        || (now + offset * 60_000).rem_euclid(DAY_MS) < FROM_HOUR * 3_600_000
    {
        return Ok(0);
    }
    let (day, window) = (day_key(now, offset), load(db, org).await?);
    let months = window.months_on(&day);
    let f: Document = doc! { "body.status": "assigned", "body.month": { "$in": &months }, "body.reminded": { "$ne": &day } };
    let order = (doc! { "_id": 1 }, 1000);
    let mut sent = 0;
    for t in Kept::<Target>::list(db, TARGETS, org, f, order).await? {
        // Claimed first, so that two servers never remind the same person twice.
        let claimed = store::coll(db, TARGETS)
            .update_one(
                doc! { "_id": &t.id, "orgId": org, "body.status": "assigned", "body.reminded": { "$ne": &day } },
                doc! { "$set": { "body.reminded": &day } },
            )
            .await?;
        let t = t.body;
        if claimed.modified_count == 0 || !records.staff().is_staff(org, &t.person).await? {
            continue;
        }
        let month = month_name(&t.month);
        let title = format!("Report on your target for {month}");
        let last = day_name(&window.last_day(&t.month));
        let said = format!(
            "Say how much of your target for {month} is done and what you achieved, by {last}."
        );
        mail(records, org, &t, (&title, &said), link).await;
        sent += 1;
    }
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminds_around_the_end_of_a_month() {
        let r = Reminders::default();
        for (day, months) in [
            ("2026-11-27", vec![]),
            ("2026-11-28", vec!["2026-11"]),
            ("2026-11-30", vec!["2026-11"]),
            ("2026-12-03", vec!["2026-11"]),
            ("2026-12-04", vec![]),
            ("2027-01-01", vec!["2026-12"]),
            ("2028-02-27", vec!["2028-02"]),
        ] {
            assert_eq!(r.months_on(day), months, "{day}");
        }
        assert_eq!(r.last_day("2026-11"), "2026-12-03");
        let wide = Reminders {
            days_before: 15,
            days_after: 15,
            ..r.clone()
        };
        assert_eq!(wide.months_on("2026-02-14"), ["2026-01", "2026-02"]);
        let short = Reminders {
            days_after: 0,
            ..r.clone()
        };
        assert!(short.months_on("2026-12-01").is_empty());
        let off = Reminders {
            enabled: false,
            ..r
        };
        assert!(off.months_on("2026-11-30").is_empty());
    }
}
