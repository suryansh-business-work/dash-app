//! Segments: groups of customers by what they do. Every rule that is filled in must fit.

use crate::kit::{Get, find, invalid, must, now_ms, patch, stamp, vals};
use crate::notify;
use mongodb::bson::{Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

/// The most customers one message goes to.
const MOST: usize = 1000;

fn filter(org: &str, s: &RecordView, now: i64) -> Document {
    let mut f = doc! { "orgId": org, "deletedAt": null };
    for (rule, field) in [
        ("minVisits", "visits"),
        ("minSpent", "spent"),
        ("minPoints", "points"),
    ] {
        if s.f(rule) > 0.0 {
            f.insert(format!("values.{field}"), doc! { "$gte": s.f(rule) });
        }
    }
    #[allow(clippy::cast_possible_truncation)]
    let ago = |days: f64| stamp(now - days as i64 * 86_400_000);
    let mut seen = Document::new();
    // Who asked not to be grouped by what they do is in no group.
    f.insert("values.tracking", doc! { "$ne": false });
    if s.f("seenWithin") > 0.0 {
        seen.insert("$gte", ago(s.f("seenWithin")));
    }
    if s.f("notSeenFor") > 0.0 {
        seen.insert("$gt", "");
        seen.insert("$lt", ago(s.f("notSeenFor")));
    }
    if !seen.is_empty() {
        f.insert("values.lastSeen", seen);
    }
    let used = s.list("usedIn");
    if !used.is_empty() {
        f.insert("values.portals", doc! { "$in": used });
    }
    if !s.s("tag").is_empty() {
        f.insert("values.tags", s.s("tag"));
    }
    if !s.s("city").is_empty() {
        let city = portal_engine::records::escape(s.s("city").trim());
        f.insert(
            "values.city",
            doc! { "$regex": format!("^\\s*{city}\\s*$"), "$options": "i" },
        );
    }
    if s.f("birthdayWithin") > 0.0 {
        f.insert("values.birthday", doc! { "$gt": "" });
    }
    f
}

/// Whether a birthday (`YYYY-MM-DD`) comes up within `days` from `today`, today included.
fn soon(birthday: &str, today: &str, days: i64) -> bool {
    let Some(day) = birthday.get(4..) else {
        return false;
    };
    // A leap day is kept on 1 March in other years.
    (0..days.min(366)).any(|n| {
        let d = add_days(today, n);
        d.ends_with(day)
            || (day == "-02-29" && d.ends_with("-03-01") && add_days(&d, -1).ends_with("-02-28"))
    })
}

/// The customers of a segment, those seen last first.
pub async fn people(records: &Records, org: &str, s: &RecordView) -> ApiResult<Vec<RecordView>> {
    let mut rows = records
        .db
        .collection::<Document>("customers")
        .find(filter(org, s, now_ms()))
        .sort(doc! { "values.lastSeen": -1, "createdAt": -1 })
        .await?;
    let today = records.today(org).await;
    #[allow(clippy::cast_possible_truncation)]
    let days = s.f("birthdayWithin") as i64;
    let mut out = vec![];
    while rows.advance().await? {
        let c = RecordView::from_doc(&rows.deserialize_current()?);
        if days == 0 || soon(c.s("birthday"), &today, days) {
            out.push(c);
        }
    }
    Ok(out)
}

/// A segment with its customers (the first 200), counted now.
pub async fn page(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<Value> {
    let s = must(records, org, "segments", id).await?;
    let all = people(records, org, &s).await?;
    let s = counted(records, org, &s, all.len(), who).await?;
    let items: Vec<Value> = all.iter().take(200).map(RecordView::json).collect();
    Ok(json!({ "segment": s.json(), "items": items, "total": all.len() }))
}

async fn counted(
    records: &Records,
    org: &str,
    s: &RecordView,
    n: usize,
    who: &Actor,
) -> ApiResult<RecordView> {
    // Looking at a segment that did not change is no change.
    if s.values.get("people").and_then(Value::as_f64) == Some(crate::whole(n)) {
        return Ok(s.clone());
    }
    let v = vals(json!({ "people": n, "countedAt": stamp(now_ms()) }));
    patch(records, org, "segments", &s.id, &v, who).await
}

/// Every hour: how many customers each segment has.
pub async fn count(records: &Records, org: &str, who: &Actor) -> ApiResult<()> {
    for s in find(records, org, "segments", json!({})).await? {
        let n = people(records, org, &s).await?.len();
        counted(records, org, &s, n, who).await?;
    }
    Ok(())
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Offer {
    pub subject: String,
    /// The words of the message.
    pub text: String,
}

/// Sends a message to the customers of a segment who may get offers: `{ sent, skipped }`.
pub async fn message(records: &Records, org: &str, id: &str, o: &Offer) -> ApiResult<Value> {
    let (subject, text) = (o.subject.trim(), o.text.trim());
    if subject.is_empty() || subject.chars().count() > 150 {
        return Err(invalid("subject", "Write a subject of up to 150 letters."));
    }
    if text.is_empty() || text.chars().count() > 1000 {
        return Err(invalid("text", "Write a message of up to 1000 letters."));
    }
    let s = must(records, org, "segments", id).await?;
    let all = people(records, org, &s).await?;
    if all.len() > MOST {
        return Err(invalid(
            "text",
            format!(
                "This segment has {} customers; a message goes to at most {MOST}. Make it smaller.",
                all.len()
            ),
        ));
    }
    let mut sent = 0;
    for c in &all {
        if notify::offer(records, org, c, subject, text).await? {
            sent += 1;
        }
    }
    Ok(json!({ "sent": sent, "skipped": all.len() - sent }))
}

#[cfg(test)]
mod tests {
    use super::soon;

    #[test]
    fn birthdays_come_round() {
        assert!(soon("1990-12-31", "2026-12-28", 7));
        assert!(soon("1990-01-02", "2026-12-28", 7));
        assert!(!soon("1990-01-04", "2026-12-28", 7));
        assert!(soon("1990-12-28", "2026-12-28", 1));
        assert!(soon("1992-02-29", "2027-02-28", 2));
        assert!(soon("1992-02-29", "2028-02-28", 2));
        assert!(!soon("", "2028-02-28", 2));
    }
}
