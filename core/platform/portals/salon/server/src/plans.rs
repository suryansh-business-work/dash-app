//! Packages (a number of sessions paid once) and memberships (a discount on every visit for some time): selling them,
//! what covers a service on a day, and ending them.

use crate::diary::LOCK;
use crate::kit::{Get, conflict, find, invalid, locked, must, patch, rupees, vals};
use crate::notify;
use crate::shop::on;
use crate::till::{METHODS, receive};
use portal_engine::calendar::add_days;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

/// The two kinds of plan: the module it is chosen from and the module of those sold.
pub const PACKAGE: (&str, &str) = ("package", "client-packages");
pub const MEMBERSHIP: (&str, &str) = ("membership", "client-memberships");

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Sell {
    /// Id of the client.
    pub client: String,
    /// Id of the package or membership.
    pub plan: String,
    /// How it was paid: cash, upi, card, online or other.
    pub method: String,
}

pub async fn sell(
    records: &Records,
    org: &str,
    (kind, sold): (&str, &str),
    s: &Sell,
    who: &Actor,
) -> ApiResult<RecordView> {
    if !METHODS.contains(&s.method.as_str()) {
        return Err(invalid("method", "Choose how it was paid."));
    }
    let client = must(records, org, "clients", &s.client).await?;
    let plan = must(records, org, &format!("{kind}s"), &s.plan).await?;
    if !on(&plan) {
        return Err(invalid("plan", "This is no longer sold."));
    }
    let from = records.today(org).await;
    let days = crate::shop::whole(plan.f("days")).max(1);
    let until = add_days(&from, days - 1);
    let mut v = vals(json!({
        "label": format!("{} · {}", client.s("name"), plan.s("name")), "client": client.id, kind: plan.id,
        "from": from, "until": until, "status": "active",
    }));
    v.extend(vals(if kind == "package" {
        let n = plan.f("sessions").max(1.0);
        json!({ "sessions": n, "left": n, "sessionValue": rupees(plan.f("price") / n) })
    } else {
        json!({ "discountPercent": plan.f("discountPercent"), "category": plan.values.get("category") })
    }));
    let made = records.create(org, sold, &v, None, who).await?;
    let label = made.s("label").to_owned();
    receive(
        records,
        org,
        &client,
        kind,
        "",
        &label,
        plan.f("price"),
        &s.method,
        who,
    )
    .await?;
    notify::plan(records, org, &client, kind, plan.s("name"), &until).await?;
    Ok(made)
}

pub async fn cancel(
    records: &Records,
    org: &str,
    (_, sold): (&str, &str),
    id: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    locked(records, org, LOCK, async {
        let p = must(records, org, sold, id).await?;
        if !matches!(p.s("status"), "active" | "used-up") {
            return Err(conflict("This has already ended."));
        }
        let gone = vals(json!({ "status": "cancelled" }));
        patch(records, org, sold, id, &gone, who).await
    })
    .await
}

/// The packages or memberships sold now, by name.
pub async fn on_sale(
    records: &Records,
    org: &str,
    (kind, _): (&str, &str),
) -> ApiResult<Vec<RecordView>> {
    let mut all = find(records, org, &format!("{kind}s"), json!({})).await?;
    all.retain(on);
    all.sort_by(|a, b| a.s("name").cmp(b.s("name")));
    Ok(all)
}

/// A client's plans that work on a day.
pub async fn active(
    records: &Records,
    org: &str,
    (_, sold): (&str, &str),
    client: &str,
    day: &str,
) -> ApiResult<Vec<RecordView>> {
    let mut all = find(
        records,
        org,
        sold,
        json!({ "client": client, "status": "active" }),
    )
    .await?;
    all.retain(|p| p.s("from") <= day && day <= p.s("until"));
    // What ends first is used first.
    all.sort_by(|a, b| a.s("until").cmp(b.s("until")));
    Ok(all)
}

/// Ends the packages and memberships whose last day has passed.
pub async fn expire(records: &Records, org: &str) -> ApiResult<()> {
    let today = records.today(org).await;
    let who = Actor::person("system@salon");
    for (_, sold) in [PACKAGE, MEMBERSHIP] {
        for p in find(records, org, sold, json!({ "status": "active" })).await? {
            if p.s("until") < today.as_str() {
                let ended = vals(json!({ "status": "ended" }));
                patch(records, org, sold, &p.id, &ended, &who).await?;
            }
        }
    }
    Ok(())
}
