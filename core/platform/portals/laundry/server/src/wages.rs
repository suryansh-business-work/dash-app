//! Piece wages. Every stage a worker finishes is in the scan log; a wage sheet counts them per stage for a period and
//! pays the organization's rate for each (express pieces at the express factor), adds the rider's pickups and
//! deliveries, and takes off the re-work penalty for pieces quality sent back and what settled claims put on them.
//! An approved sheet reaches Finance as a payout (`laundry.wages.updated`); Finance paying it marks it paid.

use crate::flow;
use crate::kit::{Get, Values, conflict, find, invalid, must, patch, rupees, vals};
use crate::settings::{self, Settings};
use crate::trips;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_date;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// What one person did in a period.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tally {
    /// Per stage: (pieces, express pieces).
    pub stages: BTreeMap<String, (u32, u32)>,
    pub reworks: u32,
    pub stops: u32,
    pub deductions: f64,
}

/// What a tally earns under the organization's rules: (earned, deducted, breakdown lines).
pub fn earn(t: &Tally, s: &Settings) -> (f64, f64, Vec<String>) {
    let mut amount = 0.0;
    let mut lines = vec![];
    for (stage, (n, express)) in &t.stages {
        let rate = s.rate(stage);
        let plain = f64::from(n - express);
        let fast = f64::from(*express);
        let sum = rate * plain + rate * s.express_factor * fast;
        amount += sum;
        lines.push(format!(
            "{stage}: {n} pieces ({express} express) at {rate} = {:.2}",
            rupees(sum)
        ));
    }
    if t.stops > 0 {
        let sum = s.stop_rate * f64::from(t.stops);
        amount += sum;
        lines.push(format!(
            "pickups and deliveries: {} at {} = {:.2}",
            t.stops,
            s.stop_rate,
            rupees(sum)
        ));
    }
    let penalty = s.rework_penalty * f64::from(t.reworks);
    if t.reworks > 0 {
        lines.push(format!(
            "sent back by quality: {} at {} = -{:.2}",
            t.reworks,
            s.rework_penalty,
            rupees(penalty)
        ));
    }
    if t.deductions > 0.0 {
        lines.push(format!("claims: -{:.2}", rupees(t.deductions)));
    }
    (rupees(amount), rupees(penalty + t.deductions), lines)
}

/// Counts what everyone did from `from` to `until` (both days included, by the day of the scan in UTC).
pub async fn tally(
    records: &Records,
    org: &str,
    from: &str,
    until: &str,
) -> ApiResult<BTreeMap<String, Tally>> {
    let start = format!("{from}T00:00:00Z");
    let end = format!("{until}T23:59:59Z");
    let scans: Vec<Document> = records
        .db
        .collection::<Document>(flow::SCANS)
        .find(doc! { "orgId": org, "when": { "$gte": &start, "$lte": &end }, "$or": [{ "paid": true }, { "act": "rework" }] })
        .await?
        .try_collect()
        .await?;
    let mut out: BTreeMap<String, Tally> = BTreeMap::new();
    for d in &scans {
        let by = d.get_str("by").unwrap_or_default();
        if d.get_str("act").unwrap_or_default() == "rework" {
            // The penalty goes to whoever finished the piece's last processing stage.
            let item = d.get_str("item").unwrap_or_default();
            let at = d.get_i64("at").unwrap_or(0);
            if let Some(w) = last_maker(&scans, item, at) {
                out.entry(w).or_default().reworks += 1;
            }
            continue;
        }
        if by.is_empty() {
            continue;
        }
        let t = out.entry(by.to_owned()).or_default();
        let e = t
            .stages
            .entry(d.get_str("from").unwrap_or_default().to_owned())
            .or_default();
        e.0 += 1;
        e.1 += u32::from(d.get_bool("express").unwrap_or(false));
    }
    for (rider, n) in trips::stops_done(records, org, &start, &end).await? {
        out.entry(rider).or_default().stops += n;
    }
    let issues = find(records, org, "issues", json!({ "status": "settled" })).await?;
    for i in issues.iter().filter(|i| {
        i.f("deduction") > 0.0
            && i.updated_at.as_str() >= start.as_str()
            && i.updated_at.as_str() <= end.as_str()
    }) {
        out.entry(i.s("worker").to_owned()).or_default().deductions += i.f("deduction");
    }
    out.remove("");
    Ok(out)
}

fn last_maker(scans: &[Document], item: &str, before: i64) -> Option<String> {
    scans
        .iter()
        .filter(|d| {
            d.get_str("item").ok() == Some(item)
                && d.get_bool("paid").unwrap_or(false)
                && d.get_i64("at").unwrap_or(0) <= before
                && !matches!(
                    d.get_str("from").unwrap_or_default(),
                    "quality" | "packing" | "sorting"
                )
        })
        .max_by_key(|d| d.get_i64("at").unwrap_or(0))
        .and_then(|d| d.get_str("by").ok().map(str::to_owned))
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Period {
    /// First day, YYYY-MM-DD.
    pub from: String,
    /// Last day, YYYY-MM-DD.
    pub until: String,
}

/// Makes (or makes again) the draft wage sheets of a period; approved and paid sheets stay as they are.
pub async fn run(records: &Records, org: &str, p: &Period, who: &Actor) -> ApiResult<Value> {
    if !is_date(&p.from) || !is_date(&p.until) || p.from > p.until {
        return Err(invalid(
            "from",
            "Choose the first and last day of the period.",
        ));
    }
    let s = settings::load(records, org).await?;
    let tallies = tally(records, org, &p.from, &p.until).await?;
    let staff = find(records, org, "staff", json!({})).await?;
    let mut made = vec![];
    for (person, t) in &tallies {
        let (amount, deductions, lines) = earn(t, &s);
        let name = staff
            .iter()
            .find(|x| x.s("email") == person)
            .map_or(person.as_str(), |x| x.s("name"))
            .to_owned();
        let pieces: u32 = t.stages.values().map(|(n, _)| n).sum();
        let v = vals(json!({
            "label": format!("{name} {} to {}", p.from, p.until), "person": person, "name": name,
            "from": p.from, "until": p.until, "pieces": pieces, "reworks": t.reworks, "stops": t.stops,
            "amount": amount, "deductions": deductions, "net": rupees((amount - deductions).max(0.0)),
            "breakdown": lines.join("\n"), "status": "draft",
        }));
        let same = find(
            records,
            org,
            "wages",
            json!({ "person": person, "from": p.from, "until": p.until }),
        )
        .await?;
        let sheet = match same.first() {
            Some(old) if old.s("status") != "draft" => continue,
            Some(old) => patch(records, org, "wages", &old.id, &v, who).await?,
            None => records.create(org, "wages", &v, None, who).await?,
        };
        made.push(sheet.json());
    }
    Ok(json!({ "items": made, "total": made.len() }))
}

/// Approves a draft sheet: it goes to Finance to be paid.
pub async fn approve(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let w = must(records, org, "wages", id).await?;
    if w.s("status") != "draft" {
        return Err(conflict("Only a draft can be approved."));
    }
    portal_engine::tenancy::not_your_own(
        &records.db,
        org,
        &who.email,
        w.s("person"),
        "approve your own wages",
    )
    .await?;
    patch(
        records,
        org,
        "wages",
        id,
        &vals(json!({ "status": "approved" })),
        who,
    )
    .await
}

/// What a person earned so far today and in the last 30 days, for the worker app.
pub async fn mine(records: &Records, org: &str, email: &str) -> ApiResult<Values> {
    let today = records.today(org).await;
    let from = portal_engine::calendar::add_days(&today, -29);
    let s = settings::load(records, org).await?;
    let day = tally(records, org, &today, &today)
        .await?
        .remove(email)
        .unwrap_or_default();
    let month = tally(records, org, &from, &today)
        .await?
        .remove(email)
        .unwrap_or_default();
    let (d, dd, _) = earn(&day, &s);
    let (m, md, lines) = earn(&month, &s);
    Ok(vals(json!({
        "todayPieces": day.stages.values().map(|(n, _)| n).sum::<u32>(), "todayEarned": rupees(d - dd),
        "monthPieces": month.stages.values().map(|(n, _)| n).sum::<u32>(), "monthEarned": rupees(m - md),
        "stops": month.stops, "reworks": month.reworks, "breakdown": lines,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earns_by_the_piece() {
        let mut t = Tally::default();
        t.stages.insert("ironing".into(), (10, 2));
        t.stages.insert("washing".into(), (4, 0));
        t.stops = 3;
        t.reworks = 1;
        t.deductions = 20.0;
        let s = Settings::default();
        let (amount, deducted, lines) = earn(&t, &s);
        // ironing 8 × 3 + 2 × 4.5 = 33; washing 4 × 1 = 4; stops 3 × 15 = 45.
        assert!((amount - 82.0).abs() < 1e-9, "{amount}");
        assert!((deducted - 25.0).abs() < 1e-9);
        assert_eq!(lines.len(), 5);
        assert_eq!(earn(&Tally::default(), &s).0, 0.0);
    }

    #[test]
    fn rework_goes_to_the_maker() {
        let d = |by: &str, from: &str, at: i64, paid: bool| {
            doc! { "item": "i1", "by": by, "from": from, "at": at, "paid": paid }
        };
        let scans = vec![
            d("a", "washing", 1, true),
            d("b", "ironing", 2, true),
            d("c", "quality", 3, true),
            d("x", "ironing", 9, true),
        ];
        assert_eq!(last_maker(&scans, "i1", 4), Some("b".into()));
        assert_eq!(last_maker(&scans, "i2", 4), None);
    }
}
