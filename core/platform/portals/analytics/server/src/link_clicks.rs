//! Clicks of Marketing's short links (`marketing.link-clicks.updated`, at most one event per link and minute). Each says
//! how many clicks the link ever had and how many came since the last word. Kept per link and quarter of an hour, so a
//! day can be cut in every time zone, as the count at the start and at the end of it: the same event twice, or an old one
//! late, changes nothing, and what a lost event said is made good by the next.

use crate::period::{DAY_MS, Window, parse_instant};
use crate::store::{self, int, ms, s};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::Envelope;
use std::time::Duration;

pub const CLICKS: &str = "_link_clicks";
const EVENT: &str = "marketing.link-clicks.updated";
const QUARTER: i64 = 15 * 60 * 1000;
const KEEP_DAYS: i64 = 1095;

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    store::coll(db, CLICKS)
        .create_indexes([
            store::index(doc! { "orgId": 1, "at": 1 }, false),
            store::gone_after("endsAt", Duration::ZERO),
        ])
        .await
        .map(|_| ())
}

pub async fn hear(db: &Database, ev: &Envelope) -> Result<(), mongodb::error::Error> {
    let v = &ev.data["values"];
    let link = v["link"].as_str().or(ev.data["id"].as_str());
    let (Some(link), Some(clicks)) = (link, v["clicks"].as_f64()) else {
        return Ok(());
    };
    if ev.kind != EVENT || ev.source != "marketing" || ev.org_id.is_empty() {
        return Ok(());
    }
    let clicks = clicks.max(0.0) as i64;
    let added = (v["added"].as_f64().unwrap_or(0.0) as i64).clamp(0, clicks);
    let at = parse_instant(&ev.occurred_at).unwrap_or_else(store::now);
    let at = at - at.rem_euclid(QUARTER);
    let time = DateTime::from_millis;
    store::coll(db, CLICKS)
        .update_one(
            doc! { "_id": format!("{}|{link}|{at}", ev.org_id) },
            doc! {
                "$setOnInsert": { "orgId": &ev.org_id, "link": link, "at": time(at), "endsAt": time(at + KEEP_DAYS * DAY_MS) },
                "$min": { "before": clicks - added },
                "$max": { "clicks": clicks },
            },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// Clicks of one link in a quarter of an hour.
#[derive(Debug, Clone, PartialEq)]
pub struct Clicked {
    pub link: String,
    pub at: i64,
    pub n: f64,
}

/// What each quarter added, from its counts; `rows` by link and time. Clicks between two quarters that nobody told of
/// belong to the later one. A count that went down starts anew: the link's clicks were erased.
fn added(rows: &[Document]) -> Vec<Clicked> {
    let mut last: Option<(&str, i64)> = None;
    let mut out = Vec::new();
    for d in rows {
        let (link, clicks) = (d.get_str("link").unwrap_or_default(), int(d, "clicks"));
        let before = int(d, "before");
        let from = match last {
            Some((l, n)) if l == link && n <= before => n,
            _ => before,
        };
        last = Some((link, clicks));
        if clicks > from {
            out.push(Clicked {
                link: s(d, "link"),
                at: ms(d, "at"),
                n: (clicks - from) as f64,
            });
        }
    }
    out
}

/// The clicks of the period and of the one it is compared with; None for one of which not everything was heard.
pub async fn of(
    db: &Database,
    org: &str,
    w: &Window,
) -> Result<[Option<Vec<Clicked>>; 2], mongodb::error::Error> {
    let Some(since) = since(db, org).await? else {
        return Ok([None, None]);
    };
    let between = |from: i64, to: i64| async move {
        let span = doc! { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) };
        let rows: Vec<Document> = store::coll(db, CLICKS)
            .find(doc! { "orgId": org, "at": span })
            .sort(doc! { "link": 1, "at": 1 })
            .limit(store::MAX_ROWS)
            .await?
            .try_collect()
            .await?;
        Ok::<_, mongodb::error::Error>(added(&rows))
    };
    let now = between(w.from, w.to).await?;
    let before = if since > w.prev_from {
        None
    } else {
        Some(between(w.prev_from, w.prev_to).await?)
    };
    Ok([Some(now), before])
}

/// When Marketing first told of clicks.
pub async fn since(db: &Database, org: &str) -> Result<Option<i64>, mongodb::error::Error> {
    let first = store::coll(db, CLICKS)
        .find_one(doc! { "orgId": org })
        .sort(doc! { "at": 1 })
        .await?;
    Ok(first.map(|d| ms(&d, "at")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_what_came_and_what_was_lost_between() {
        let row = |link: &str, at: i64, before: i64, clicks: i64| doc! { "link": link, "at": DateTime::from_millis(at), "before": before, "clicks": clicks };
        let rows = [
            row("a", 1, 40, 42),
            // Three clicks nobody told of, then two.
            row("a", 2, 45, 47),
            // Erased, then one.
            row("a", 3, 0, 1),
            row("b", 1, 0, 0),
            row("b", 2, 7, 9),
        ];
        let got: Vec<(String, f64)> = added(&rows).into_iter().map(|c| (c.link, c.n)).collect();
        let want = [("a", 2.0), ("a", 5.0), ("a", 1.0), ("b", 9.0)];
        assert_eq!(got, want.map(|(l, n)| (l.to_owned(), n)));
    }
}
