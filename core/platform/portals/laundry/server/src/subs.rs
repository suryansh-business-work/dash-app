//! Monthly packages. Subscribing gives a customer a package for a month (from a day to the day before the same date of
//! the next month) with its quota of pieces or kilos; orders take from it (see [`crate::orders`]). Each day the clock
//! ends packages whose month is over, renews those that renew by themselves (carrying unused pieces when the package
//! says so) and tells customers whose quota is nearly used.

use crate::buy;
use crate::kit::{Get, conflict, find, invalid, must, patch, rupees, vals};
use crate::notify;
use crate::settings;
use portal_engine::calendar::add_days;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::{is_date, parse_date};
use serde::Deserialize;
use serde_json::json;

/// The last day of a month that starts on `start`.
pub fn month_end(start: &str) -> String {
    let Some((y, m, d)) = parse_date(start) else {
        return start.to_owned();
    };
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    let last = days_in(ny, nm);
    let same = format!("{ny:04}-{nm:02}-{:02}", d.min(last));
    add_days(&same, -1)
}

fn days_in(y: i64, m: u32) -> u32 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Subscribe {
    /// Id of the customer.
    pub customer: String,
    /// Id of the package.
    pub plan: String,
    /// First day (YYYY-MM-DD); today when left out.
    #[serde(default)]
    pub start: String,
    #[serde(default = "yes")]
    pub auto_renew: bool,
}

const fn yes() -> bool {
    true
}

pub async fn subscribe(
    records: &Records,
    org: &str,
    s: &Subscribe,
    who: &Actor,
) -> ApiResult<RecordView> {
    let c = must(records, org, "customers", &s.customer).await?;
    let plan = must(records, org, "plans", &s.plan).await?;
    if plan.values.contains_key("active") && !plan.yes("active") {
        return Err(invalid("plan", "This package is no longer sold."));
    }
    let start = if s.start.is_empty() {
        records.today(org).await
    } else {
        s.start.clone()
    };
    if !is_date(&start) {
        return Err(invalid("start", "Choose a day."));
    }
    let open = find(records, org, "subscriptions", json!({ "customer": c.id })).await?;
    let end = month_end(&start);
    if open.iter().any(|o| {
        matches!(o.s("status"), "active" | "used-up")
            && o.s("start") <= end.as_str()
            && start.as_str() <= o.s("end")
    }) {
        return Err(conflict(
            "This customer already has a package for these days.",
        ));
    }
    let new = Month {
        start: &start,
        carried: 0.0,
        renew: s.auto_renew,
        bought: None,
    };
    make(records, org, &c, &plan, &new, who).await
}

/// A month of a package that begins.
pub struct Month<'a> {
    pub start: &'a str,
    /// Pieces left of the month before.
    pub carried: f64,
    pub renew: bool,
    /// The purchase in the app that paid for it, and how much that was.
    pub bought: Option<(String, f64)>,
}

pub async fn make(
    records: &Records,
    org: &str,
    c: &RecordView,
    plan: &RecordView,
    month: &Month<'_>,
    who: &Actor,
) -> ApiResult<RecordView> {
    let start = month.start;
    let end = month_end(start);
    let v = vals(json!({
        "label": format!("{} · {} · {}", c.s("name"), plan.s("name"), &start[..7]), "customer": c.id, "plan": plan.id,
        "start": start, "end": end, "piecesUsed": 0, "kgUsed": 0, "piecesLeft": plan.f("pieces") + month.carried,
        "kgLeft": plan.f("kg"), "pickupsUsed": 0, "autoRenew": month.renew, "status": "active",
        "paid": month.bought.as_ref().map(|b| b.1),
    }));
    let source = month.bought.as_ref().map(|b| b.0.clone());
    records.create(org, "subscriptions", &v, source, who).await
}

pub async fn cancel(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let sub = must(records, org, "subscriptions", id).await?;
    if matches!(sub.s("status"), "ended" | "cancelled") {
        return Err(conflict("This package has already ended."));
    }
    patch(
        records,
        org,
        "subscriptions",
        id,
        &vals(json!({ "status": "cancelled", "autoRenew": false })),
        who,
    )
    .await
}

/// The day's round: ends, renews and warns. Answers how many were renewed.
pub async fn round(records: &Records, org: &str) -> ApiResult<usize> {
    let today = records.today(org).await;
    let who = Actor::person(notify::SYSTEM);
    let s = settings::load(records, org).await?;
    let mut renewed = 0;
    for sub in find(records, org, "subscriptions", json!({})).await? {
        if !matches!(sub.s("status"), "active" | "used-up") {
            continue;
        }
        if sub.s("end") < today.as_str() {
            patch(
                records,
                org,
                "subscriptions",
                &sub.id,
                &vals(json!({ "status": "ended" })),
                &who,
            )
            .await?;
            let (Some(c), Some(plan)) = (
                records.get(org, "customers", sub.s("customer")).await?,
                records.get(org, "plans", sub.s("plan")).await?,
            ) else {
                continue;
            };
            let carried = if plan.yes("carryOver") {
                sub.f("piecesLeft").max(0.0)
            } else {
                0.0
            };
            let start = add_days(sub.s("end"), 1);
            if !sub.yes("autoRenew") {
                carry(records, org, &sub, &start, carried, &who).await?;
                continue;
            }
            if plan.values.contains_key("active") && !plan.yes("active") {
                continue;
            }
            // A month paid in the app since the last round takes the place of the one that comes by itself.
            let paid = buy::packages(records, org, &c.id, &start).await?;
            if paid
                .iter()
                .any(|p| p.s("start") <= month_end(&start).as_str())
            {
                carry(records, org, &sub, &start, carried, &who).await?;
                continue;
            }
            let next = Month {
                start: &start,
                carried,
                renew: true,
                bought: None,
            };
            make(records, org, &c, &plan, &next, &who).await?;
            renewed += 1;
        } else if sub.s("status") == "active" {
            warn(records, org, &s, &sub).await?;
        }
    }
    Ok(renewed)
}

/// Unused pieces go into the next month of the same package when the customer already paid for it.
async fn carry(
    records: &Records,
    org: &str,
    ended: &RecordView,
    start: &str,
    pieces: f64,
    who: &Actor,
) -> ApiResult<()> {
    let next = json!({ "customer": ended.s("customer"), "plan": ended.s("plan"), "start": start });
    let next = find(records, org, "subscriptions", next).await?;
    let live = next.iter().find(|n| n.s("status") == "active");
    if let Some(n) = live.filter(|_| pieces > 0.0) {
        let more = vals(json!({ "piecesLeft": n.f("piecesLeft") + pieces }));
        patch(records, org, "subscriptions", &n.id, &more, who).await?;
    }
    Ok(())
}

/// Tells a customer once when a fifth or less of the quota is left.
async fn warn(
    records: &Records,
    org: &str,
    s: &settings::Settings,
    sub: &RecordView,
) -> ApiResult<()> {
    let plan = match records.get(org, "plans", sub.s("plan")).await? {
        Some(p) => p,
        None => return Ok(()),
    };
    let (left, all, unit) = if plan.f("pieces") > 0.0 {
        (sub.f("piecesLeft"), plan.f("pieces"), "pieces")
    } else {
        (sub.f("kgLeft"), plan.f("kg"), "kg")
    };
    if all <= 0.0 || left > all * 0.2 || left <= 0.0 {
        return Ok(());
    }
    let key = format!("{}:{}", sub.id, sub.s("start"));
    let first = records
        .db
        .collection::<mongodb::bson::Document>("_laundry_warned")
        .update_one(
            mongodb::bson::doc! { "_id": &key },
            mongodb::bson::doc! { "$setOnInsert": { "orgId": org } },
        )
        .upsert(true)
        .await?
        .upserted_id
        .is_some();
    if !first {
        return Ok(());
    }
    let Some(c) = records.get(org, "customers", sub.s("customer")).await? else {
        return Ok(());
    };
    let Some((channel, to)) = notify::channel(&c.values) else {
        return Ok(());
    };
    let text = format!(
        "only {} {unit} are left in your {} package until {}.",
        rupees(left),
        plan.s("name"),
        sub.s("end")
    );
    let Some((subject, body)) = notify::wording("quota", "", c.s("name"), "", &text) else {
        return Ok(());
    };
    if !s.notify_customers {
        return Ok(());
    }
    let to_key = if channel == "email" { "email" } else { "phone" };
    let v = vals(
        json!({ "subject": subject, to_key: to, "channel": channel, "kind": "quota", "body": body, "status": "queued" }),
    );
    records
        .create(org, "notices", &v, None, &Actor::person(notify::SYSTEM))
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_end_the_day_before() {
        assert_eq!(month_end("2027-01-15"), "2027-02-14");
        assert_eq!(month_end("2027-01-31"), "2027-02-27");
        assert_eq!(month_end("2028-01-31"), "2028-02-28");
        assert_eq!(month_end("2027-12-01"), "2027-12-31");
        assert_eq!(month_end("2027-03-01"), "2027-03-31");
        assert_eq!(month_end("2027-04-30"), "2027-05-29");
        assert_eq!(month_end("x"), "x");
        assert_eq!(days_in(2100, 2), 28);
        assert_eq!(days_in(2000, 2), 29);
    }
}
