//! The points ledger. Every change is an entry with the balance after it; what was earned first is used first, and points
//! can end after a number of days. Rewards turn points into vouchers the team takes at the counter.

use crate::kit::{
    Get, conflict, find, invalid, locked, must, now_ms, patch, random_code, stamp, vals,
};
use crate::notify;
use crate::settings::Settings;
use portal_engine::calendar::add_days;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

/// Why points change.
pub struct Why<'a> {
    pub kind: &'a str,
    pub label: &'a str,
    /// What it is about (a timeline entry, a voucher, a birthday), so it happens once.
    pub about: &'a str,
}

fn lock(customer: &str) -> String {
    format!("points:{customer}")
}

/// Adds (or, below zero, takes) points. Taking never goes below nothing. Answers the points that really changed.
pub async fn change(
    records: &Records,
    org: &str,
    customer: &str,
    n: f64,
    why: &Why<'_>,
    expire_days: u32,
    who: &Actor,
) -> ApiResult<f64> {
    locked(
        records,
        org,
        &lock(customer),
        write(records, org, customer, n, why, expire_days, who),
    )
    .await
}

async fn write(
    records: &Records,
    org: &str,
    customer: &str,
    n: f64,
    why: &Why<'_>,
    expire_days: u32,
    who: &Actor,
) -> ApiResult<f64> {
    let c = must(records, org, "customers", customer).await?;
    let n = n.round().max(-c.f("points"));
    if n == 0.0 {
        return Ok(0.0);
    }
    if n < 0.0 {
        let mut open = find(records, org, "points", json!({ "customer": customer })).await?;
        open.retain(|e| e.f("left") > 0.0);
        // What was earned for the thing taken back goes first, then what ends first, then the oldest.
        let rank = |e: &RecordView| {
            (
                e.s("about") != why.about,
                e.s("expiresOn").is_empty(),
                e.s("expiresOn").to_owned(),
                e.created_at.clone(),
            )
        };
        open.sort_by_key(rank);
        let mut take = -n;
        for e in open {
            let part = take.min(e.f("left"));
            if part > 0.0 {
                patch(
                    records,
                    org,
                    "points",
                    &e.id,
                    &vals(json!({ "left": e.f("left") - part })),
                    who,
                )
                .await?;
                take -= part;
            }
        }
    }
    let until = (n > 0.0 && expire_days > 0).then_some(records.today(org).await);
    let entry = vals(json!({
        "label": why.label, "customer": customer, "kind": why.kind, "points": n, "balance": c.f("points") + n,
        "left": n.max(0.0), "about": why.about, "expiresOn": until.map(|d| add_days(&d, i64::from(expire_days))),
    }));
    records.create(org, "points", &entry, None, who).await?;
    patch(
        records,
        org,
        "customers",
        customer,
        &vals(json!({ "points": c.f("points") + n })),
        who,
    )
    .await?;
    Ok(n)
}

/// What a timeline entry earns: its amount when it counts. When that changes, the difference is given or taken back.
pub async fn earn(
    records: &Records,
    org: &str,
    s: &Settings,
    entry: &RecordView,
    who: &Actor,
) -> ApiResult<()> {
    let customer = entry.s("customer");
    let given: f64 = find(
        records,
        org,
        "points",
        json!({ "customer": customer, "about": entry.id }),
    )
    .await?
    .iter()
    .map(|e| e.f("points"))
    .sum();
    let earns = s.loyalty_on && s.earn_in.iter().any(|p| p == entry.s("portal"));
    let want = if entry.yes("counted") {
        (entry.f("amount") / s.spend_per_point).floor().max(0.0)
    } else {
        0.0
    };
    let more = want - given;
    // Rules that changed later never take back what a sale already earned.
    if more == 0.0 || (more > 0.0 && !earns) {
        return Ok(());
    }
    let kind = if more > 0.0 { "earned" } else { "taken-back" };
    let why = Why {
        kind,
        label: entry.s("title"),
        about: &entry.id,
    };
    change(records, org, customer, more, &why, s.expire_days, who).await?;
    Ok(())
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Give {
    /// Points to give, or below zero to take.
    pub points: f64,
    /// Why, as the customer sees it.
    pub reason: String,
}

/// Points given or taken by hand.
pub async fn give(
    records: &Records,
    org: &str,
    id: &str,
    g: &Give,
    s: &Settings,
    who: &Actor,
) -> ApiResult<RecordView> {
    if !g.points.is_finite() || g.points.round() == 0.0 || g.points.abs() > 1_000_000.0 {
        return Err(invalid("points", "Enter the points to give or take."));
    }
    let reason = g.reason.trim();
    if reason.is_empty() || reason.chars().count() > 200 {
        return Err(invalid("reason", "Say why, in up to 200 letters."));
    }
    let c = must(records, org, "customers", id).await?;
    if c.f("points") + g.points < 0.0 {
        return Err(invalid(
            "points",
            "The customer does not have so many points.",
        ));
    }
    let kind = if g.points > 0.0 {
        "given"
    } else {
        "taken-back"
    };
    change(
        records,
        org,
        id,
        g.points,
        &Why {
            kind,
            label: reason,
            about: "",
        },
        s.expire_days,
        who,
    )
    .await?;
    let after = must(records, org, "customers", id).await?;
    if g.points > 0.0 {
        notify::points(records, org, &after, g.points, reason).await?;
    }
    Ok(after)
}

/// A reward for points: a voucher with a code.
pub async fn redeem(
    records: &Records,
    org: &str,
    customer: &str,
    reward: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    let r = must(records, org, "rewards", reward).await?;
    if r.values.get("active") == Some(&json!(false)) {
        return Err(invalid("reward", "This reward is no longer offered."));
    }
    let voucher = locked(records, org, &lock(customer), async {
        let c = must(records, org, "customers", customer).await?;
        if c.f("points") < r.f("points") {
            return Err(conflict(format!("{} points are needed; there are {}.", r.f("points"), c.f("points"))));
        }
        let today = records.today(org).await;
        #[allow(clippy::cast_possible_truncation)]
        let days = r.f("days").max(1.0) as i64;
        let v = vals(json!({
            "code": random_code(8), "customer": customer, "reward": reward, "what": r.s("name"), "points": r.f("points"),
            "status": "ready", "until": add_days(&today, days),
        }));
        let made = records.create(org, "vouchers", &v, None, who).await?;
        let why = Why { kind: "used", label: r.s("name"), about: &made.id };
        write(records, org, customer, -r.f("points"), &why, 0, who).await?;
        Ok(made)
    })
    .await?;
    let c = must(records, org, "customers", customer).await?;
    notify::voucher(records, org, &c, &voucher).await?;
    Ok(voucher)
}

/// The team takes a voucher (`used`) or calls it off (`cancelled`), which gives its points back.
pub async fn settle(
    records: &Records,
    org: &str,
    code: &str,
    status: &str,
    s: &Settings,
    who: &Actor,
) -> ApiResult<RecordView> {
    if !["used", "cancelled"].contains(&status) {
        return Err(invalid("status", "Choose used or cancelled."));
    }
    let code = code.trim().to_uppercase();
    let found = find(records, org, "vouchers", json!({ "code": code }))
        .await?
        .into_iter()
        .next();
    let found = found.ok_or_else(|| invalid("code", "No voucher has this code."))?;
    let customer = found.s("customer").to_owned();
    locked(records, org, &lock(&customer), async {
        let v = must(records, org, "vouchers", &found.id).await?;
        if v.s("status") != "ready" || v.s("until") < records.today(org).await.as_str() {
            return Err(conflict("This voucher is used, cancelled or too old."));
        }
        if status == "cancelled" {
            let why = Why {
                kind: "given",
                label: v.s("what"),
                about: &v.id,
            };
            write(
                records,
                org,
                &customer,
                v.f("points"),
                &why,
                s.expire_days,
                who,
            )
            .await?;
        }
        let used = (status == "used").then(|| stamp(now_ms()));
        patch(
            records,
            org,
            "vouchers",
            &v.id,
            &vals(json!({ "status": status, "usedAt": used })),
            who,
        )
        .await
    })
    .await
}

/// Every hour: points and vouchers whose last day has passed.
pub async fn expire(records: &Records, org: &str, who: &Actor) -> ApiResult<()> {
    let today = records.today(org).await;
    for v in find(records, org, "vouchers", json!({ "status": "ready" })).await? {
        if v.s("until") < today.as_str() {
            patch(
                records,
                org,
                "vouchers",
                &v.id,
                &vals(json!({ "status": "ended" })),
                who,
            )
            .await?;
        }
    }
    let over = mongodb::bson::doc! {
        "orgId": org, "deletedAt": null, "values.left": { "$gt": 0 }, "values.expiresOn": { "$gt": "", "$lt": &today },
    };
    let mut rows = records
        .db
        .collection::<mongodb::bson::Document>("points")
        .find(over)
        .await?;
    while rows.advance().await? {
        let e = RecordView::from_doc(&rows.deserialize_current()?);
        let why = Why {
            kind: "expired",
            label: e.s("label"),
            about: &e.id,
        };
        locked(records, org, &lock(e.s("customer")), async {
            let left = must(records, org, "points", &e.id).await?.f("left");
            patch(records, org, "points", &e.id, &vals(json!({ "left": 0 })), who).await?;
            // The entry itself is empty now, so nothing else is used up for it.
            let c = must(records, org, "customers", e.s("customer")).await?;
            let n = left.min(c.f("points"));
            let entry = vals(json!({
                "label": why.label, "customer": c.id, "kind": why.kind, "points": -n, "balance": c.f("points") - n, "left": 0, "about": why.about,
            }));
            records.create(org, "points", &entry, None, who).await?;
            patch(records, org, "customers", &c.id, &vals(json!({ "points": c.f("points") - n })), who).await
        })
        .await?;
    }
    Ok(())
}

/// Every hour: tells customers of points that end within the days of the rules, once for each entry and all in one message.
pub async fn remind(records: &Records, org: &str, s: &Settings, who: &Actor) -> ApiResult<()> {
    if s.remind_days == 0 || !s.notify_customers {
        return Ok(());
    }
    let today = records.today(org).await;
    let soon = mongodb::bson::doc! {
        "orgId": org, "deletedAt": null, "values.left": { "$gt": 0 }, "values.remindedAt": null,
        "values.expiresOn": { "$gte": &today, "$lte": add_days(&today, i64::from(s.remind_days)) },
    };
    let points = records.db.collection::<mongodb::bson::Document>("points");
    let mut rows = points
        .find(soon)
        .sort(mongodb::bson::doc! { "values.expiresOn": 1 })
        .await?;
    let mut all: std::collections::BTreeMap<String, Vec<RecordView>> = Default::default();
    while rows.advance().await? {
        let e = RecordView::from_doc(&rows.deserialize_current()?);
        all.entry(e.s("customer").to_owned()).or_default().push(e);
    }
    for (customer, ending) in all {
        let c = records.get(org, "customers", &customer).await?;
        let Some(c) = c.filter(|c| c.deleted_at.is_none()) else {
            continue;
        };
        let n: f64 = ending.iter().map(|e| e.f("left")).sum();
        let until = portal_engine::calendar::day_label(ending[0].s("expiresOn"));
        // Someone who cannot be reached now is told when they can be.
        if !notify::ending(records, org, &c, n, &until).await? {
            continue;
        }
        let told = vals(json!({ "remindedAt": stamp(now_ms()) }));
        for e in ending {
            patch(records, org, "points", &e.id, &told, who).await?;
        }
    }
    Ok(())
}

/// For apps: a customer's rewards, with what they can afford.
pub async fn offers(records: &Records, org: &str, points: f64) -> ApiResult<Vec<Value>> {
    let mut all = find(records, org, "rewards", json!({})).await?;
    all.retain(|r| r.values.get("active") != Some(&json!(false)));
    all.sort_by(|a, b| a.f("points").total_cmp(&b.f("points")));
    let shown = all.iter().map(|r| json!({ "id": r.id, "name": r.s("name"), "description": r.s("description"), "points": r.f("points"), "enough": points >= r.f("points") }));
    Ok(shown.collect())
}
