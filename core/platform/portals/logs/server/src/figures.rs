//! Reads the Monitoring page's figures: MongoDB counts the logs together by day and kind, so a busy organization's
//! numbers are whole and quick, and `monitor` works out the page from them.

use crate::find::{LOGS, MESSAGES, PAYMENTS, now_ms, number};
use crate::monitor::{self, Blocked, Event, Input, Log, MAX_DAYS, Message, Monitoring, Payment};
use crate::{alerts, settings};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::calendar::{add_days, day_number};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::AUDIT;
use portal_engine::records::Records;
use serde::Deserialize;

/// Which days: the last `days` (7), or `from` until `to`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Period {
    pub days: Option<i64>,
    pub from: Option<String>,
    pub to: Option<String>,
    /// The viewer's day, when it is not the server's.
    pub today: Option<String>,
}

impl Period {
    /// The last day and how many days up to it.
    fn read(&self) -> ApiResult<(String, i64)> {
        let wrong = || {
            ApiError::bad_request(format!(
                "Use days like 2026-12-31, the first before the last, and at most {MAX_DAYS} of them."
            ))
        };
        if self.from.is_none() && self.to.is_none() {
            let last = self.today.clone().filter(|d| day_number(d).is_some());
            let days = self.days.unwrap_or(7).clamp(1, MAX_DAYS);
            return Ok((last.unwrap_or_else(today), days));
        }
        let day = |d: &Option<String>| d.as_deref().and_then(day_number).ok_or_else(wrong);
        let days = day(&self.to)? - day(&self.from)? + 1;
        if !(1..=MAX_DAYS).contains(&days) {
            return Err(wrong());
        }
        Ok((self.to.clone().unwrap_or_default(), days))
    }
}

pub fn today() -> String {
    crate::find::iso(now_ms()).chars().take(10).collect()
}

/// A value of the group key, "" when the rows had none.
fn key(d: &Document, name: &str) -> String {
    d.get_document("_id")
        .and_then(|k| k.get_str(name))
        .unwrap_or_default()
        .to_owned()
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn count(d: &Document) -> u64 {
    number(d, "count") as u64
}

/// The rows of `module` since `from`, counted together by day and by `fields`; `more` adds to each group.
async fn grouped(
    records: &Records,
    org: &str,
    module: &str,
    time: &str,
    from: &str,
    mut fields: Document,
    more: Document,
) -> ApiResult<Vec<Document>> {
    let since = DateTime::from_millis(day_number(from).unwrap_or_default() * 86_400_000);
    let own = format!("values.{time}");
    // When it happened: the row's own time, else when it was stored.
    let stored =
        doc! { "$dateToString": { "date": "$createdAt", "format": "%Y-%m-%dT%H:%M:%S.%LZ" } };
    let at = doc! { "$ifNull": [format!("${own}"), stored] };
    fields.insert("day", doc! { "$substrCP": ["$at", 0, 10] });
    let mut group = doc! { "_id": fields, "count": { "$sum": 1 } };
    group.extend(more);
    Ok(records
        .coll(module)
        .aggregate([
            doc! { "$match": { "orgId": org, "deletedAt": Bson::Null, "$or": [{ "createdAt": { "$gte": since } }, { own: { "$gte": from } }] } },
            doc! { "$addFields": { "at": at } },
            doc! { "$group": group },
        ])
        .allow_disk_use(true)
        .await?
        .try_collect()
        .await?)
}

async fn logs(records: &Records, org: &str, from: &str) -> ApiResult<Vec<Log>> {
    let blank = |k: &str| doc! { "$eq": [{ "$ifNull": [format!("$values.{k}"), ""] }, ""] };
    let nameless = doc! { "$and": [blank("errorName"), blank("page")] };
    let fields = doc! {
        "level": "$values.level", "environment": "$values.environment", "errorName": "$values.errorName",
        "page": "$values.page", "app": "$values.app",
        // Without a name or page, the summary tells one error from another.
        "summary": { "$cond": [nameless, "$values.summary", ""] },
    };
    let latest =
        doc! { "last": { "$max": { "when": "$at", "id": "$_id", "summary": "$values.summary" } } };
    let rows = grouped(records, org, LOGS, "occurredAt", from, fields, latest).await?;
    Ok(rows
        .iter()
        .map(|d| {
            let last = |k: &str| {
                let of = d.get_document("last").and_then(|l| l.get_str(k));
                of.unwrap_or_default().to_owned()
            };
            Log {
                id: last("id"),
                when: last("when"),
                summary: last("summary"),
                day: key(d, "day"),
                level: key(d, "level"),
                environment: key(d, "environment"),
                error_name: key(d, "errorName"),
                page: key(d, "page"),
                app: key(d, "app"),
                count: count(d),
            }
        })
        .collect())
}

async fn events(records: &Records, org: &str, from: &str) -> ApiResult<Vec<Event>> {
    let since = DateTime::from_millis(day_number(from).unwrap_or_default() * 86_400_000);
    let day = doc! { "$dateToString": { "date": "$occurredAt", "format": "%Y-%m-%d" } };
    let rows: Vec<Document> = records
        .db
        .collection::<Document>(AUDIT)
        .aggregate([
            doc! { "$match": { "orgId": org, "occurredAt": { "$gte": since } } },
            doc! { "$group": { "_id": { "day": day, "type": "$type", "source": "$source" }, "count": { "$sum": 1 } } },
        ])
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .map(|d| Event {
            day: key(d, "day"),
            kind: key(d, "type"),
            source: key(d, "source"),
            count: count(d),
        })
        .collect())
}

/// The page's figures of a period, with the same number of days before it to compare with.
pub async fn read(records: &Records, org: &str, period: &Period) -> ApiResult<Monitoring> {
    let (last, days) = period.read()?;
    let from = add_days(&last, 1 - 2 * days);
    let first = day_number(&add_days(&last, 1 - days)).unwrap_or_default() * 86_400_000;
    let by = |k: &str| format!("$values.{k}");
    let none = Document::new;
    let sent = doc! { "channel": by("channel"), "status": by("status") };
    let paid = doc! { "status": by("status") };
    let sum = doc! { "amount": { "$sum": by("amount") } };
    let costs = doc! { "cost": { "$sum": by("cost") } };
    let refused = doc! { "mode": by("mode"), "rule": by("rule") };
    let blocks = "blocked-requests";
    let input = Input {
        logs: logs(records, org, &from).await?,
        messages: grouped(records, org, MESSAGES, "sentAt", &from, sent, costs)
            .await?
            .iter()
            .map(|d| Message {
                day: key(d, "day"),
                channel: key(d, "channel"),
                status: key(d, "status"),
                cost: number(d, "cost"),
                count: count(d),
            })
            .collect(),
        payments: grouped(records, org, PAYMENTS, "occurredAt", &from, paid, sum)
            .await?
            .iter()
            .map(|d| Payment {
                day: key(d, "day"),
                status: key(d, "status"),
                amount: number(d, "amount"),
                count: count(d),
            })
            .collect(),
        blocked: grouped(records, org, blocks, "occurredAt", &from, refused, none())
            .await?
            .iter()
            .map(|d| Blocked {
                day: key(d, "day"),
                mode: key(d, "mode"),
                rule: key(d, "rule"),
                count: count(d),
            })
            .collect(),
        events: events(records, org, &from).await?,
        rules: alerts::rules(records, org).await?,
        raised: alerts::raised_since(records, org, first).await?,
        targets: settings::read(records, org).await?.targets,
    };
    Ok(monitor::summarize(&input, &last, days))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn period(from: &str, to: &str) -> Period {
        Period {
            from: Some(from.into()),
            to: Some(to.into()),
            ..Period::default()
        }
    }

    #[test]
    fn a_period_is_the_last_days_or_two_dates() {
        assert_eq!(Period::default().read().unwrap(), (today(), 7));
        let mine = Period {
            days: Some(900),
            today: Some("2026-12-31".into()),
            ..Period::default()
        };
        assert_eq!(mine.read().unwrap(), ("2026-12-31".into(), 366));
        let november = period("2026-11-01", "2026-11-30").read().unwrap();
        assert_eq!(november, ("2026-11-30".into(), 30));
        for (from, to) in [
            ("2026-12-02", "2026-12-01"),
            ("2024-01-01", "2026-01-01"),
            ("", "2026-01-01"),
        ] {
            assert!(period(from, to).read().is_err(), "{from} {to}");
        }
    }
}
