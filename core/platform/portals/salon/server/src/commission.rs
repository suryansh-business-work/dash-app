//! Commission sheets: what each person earned from the services they finished in a period, with their tips. An approved
//! sheet reaches Finance as a payout (`salon.commissions.updated`); Finance paying it marks it paid.

use crate::diary::query;
use crate::kit::{Get, conflict, find, invalid, locked, must, patch, rupees, vals};
use crate::shop::Shop;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_date;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Period {
    /// First day, YYYY-MM-DD.
    pub from: String,
    /// Last day, YYYY-MM-DD.
    pub until: String,
}

/// Makes (or makes again) the draft sheets of a period. Someone whose approved or paid sheet shares a day with it is left
/// out (`skipped`), so nothing is paid twice.
pub async fn run(records: &Records, org: &str, p: &Period, who: &Actor) -> ApiResult<Value> {
    if !is_date(&p.from) || !is_date(&p.until) || p.from > p.until {
        return Err(invalid(
            "from",
            "Choose the first and last day of the period.",
        ));
    }
    locked(records, org, "commission", async {
        let shop = Shop::load(records, org).await?;
        let done = doc! { "values.status": "done", "values.doneOn": { "$gte": &p.from, "$lte": &p.until } };
        let mut each: BTreeMap<String, Vec<RecordView>> = BTreeMap::new();
        for l in query(records, org, "visits", done).await? {
            each.entry(l.s("staff").to_owned()).or_default().push(l);
        }
        let sheets = find(records, org, "commissions", json!({})).await?;
        let (mut made, mut skipped) = (vec![], vec![]);
        for (staff, lines) in &each {
            let Some(person) = shop.person(staff) else {
                continue;
            };
            let mine = || sheets.iter().filter(|s| s.s("staff") == staff);
            let shares = |s: &RecordView| s.s("from") <= p.until.as_str() && p.from.as_str() <= s.s("until");
            if mine().any(|s| s.s("status") != "draft" && shares(s)) {
                skipped.push(person.s("name").to_owned());
                continue;
            }
            let v = sheet(person, lines, p);
            let same = mine().find(|s| s.s("from") == p.from && s.s("until") == p.until);
            let made_now = match same {
                Some(old) => patch(records, org, "commissions", &old.id, &v, who).await?,
                None => records.create(org, "commissions", &v, None, who).await?,
            };
            made.push(made_now.json());
        }
        Ok(json!({ "total": made.len(), "items": made, "skipped": skipped }))
    })
    .await
}

fn sheet(person: &RecordView, lines: &[RecordView], p: &Period) -> crate::kit::Values {
    let sum = |key: &str| rupees(lines.iter().map(|l| l.f(key)).sum());
    let (amount, tips) = (sum("commission"), sum("tip"));
    let mut by: BTreeMap<&str, (u32, f64)> = BTreeMap::new();
    for l in lines {
        let e = by.entry(l.s("what")).or_default();
        e.0 += 1;
        e.1 += l.f("commission");
    }
    let text: Vec<String> = by
        .iter()
        .map(|(what, (n, earned))| format!("{what}: {n} × = {:.2}", rupees(*earned)))
        .collect();
    vals(json!({
        "label": format!("{} {} to {}", person.s("name"), p.from, p.until), "staff": person.id, "person": person.s("email"),
        "name": person.s("name"), "from": p.from, "until": p.until, "services": lines.len(), "sales": sum("net"),
        "amount": amount, "tips": tips, "net": rupees(amount + tips), "breakdown": text.join("\n"), "status": "draft",
    }))
}

/// Approves a draft sheet: it goes to Finance to be paid.
pub async fn approve(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    locked(records, org, "commission", async {
        let s = must(records, org, "commissions", id).await?;
        if s.s("status") != "draft" {
            return Err(conflict("Only a draft can be approved."));
        }
        if s.s("person").is_empty() {
            return Err(conflict(
                "Give this team member an email first, then work the sheet out again.",
            ));
        }
        let own = "approve your own commission";
        portal_engine::tenancy::not_your_own(&records.db, org, &who.email, s.s("person"), own)
            .await?;
        // Finance pays what is owed: a sheet of nothing is simply closed.
        let status = if s.f("net") > 0.0 { "approved" } else { "paid" };
        patch(
            records,
            org,
            "commissions",
            id,
            &vals(json!({ "status": status })),
            who,
        )
        .await
    })
    .await
}
