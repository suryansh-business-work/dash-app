//! The person's salary structure as HR set it, and the days money comes: pay days for the calendar.

use crate::rules::{WorkRules, text};
use crate::store::{Me, every, exited, today, view, views};
use axum::response::Response;
use portal_engine::error::ApiResult;
use portal_engine::extension::{Draft, Via};
use portal_engine::files;
use portal_engine::payslip::{self, Payslip};
use portal_engine::records::RecordView;
use portal_engine::tenancy::org_name;
use serde_json::{Value, json};

const STRUCTURES: &str = "pay-structures";

/// HR's numbers arrive in full and are kept as their last four characters.
pub fn mask_numbers(draft: &mut Draft) {
    if draft.via != Via::Reaction {
        return;
    }
    for key in ["panMasked", "uanMasked"] {
        let full = draft.text(key).trim().to_owned();
        if !full.is_empty() && !full.starts_with('•') {
            let tail: String = full.chars().skip(full.chars().count().max(4) - 4).collect();
            draft
                .values
                .insert(key.into(), json!(format!("•••• {tail}")));
        }
    }
}

/// The structure that pays now, one that starts later, and those before, newest first.
pub async fn structure(me: &Me<'_>) -> ApiResult<Value> {
    let today = today(me.records, me.org).await;
    let mut all = me.mine(STRUCTURES).await?;
    all.retain(|r| r.values.get("removed").and_then(Value::as_bool) != Some(true));
    all.sort_by_key(|r| std::cmp::Reverse(text(&r.values, "effectiveFrom")));
    let (later, mut until_now): (Vec<RecordView>, Vec<RecordView>) = all
        .into_iter()
        .partition(|r| text(&r.values, "effectiveFrom").is_some_and(|d| d > today));
    let past = until_now.split_off(until_now.len().min(1));
    Ok(json!({
        "current": until_now.first().map(view),
        "next": later.last().map(view),
        "past": views(&past),
    }))
}

/// One of the person's own payslips as a PDF; another person's is "not found" for everyone, owners too.
pub async fn slip_pdf(me: &Me<'_>, id: &str) -> ApiResult<Response> {
    let slip = me.own_record("payslips", id, "Payslip not found").await?;
    let profile = me.profile().await?;
    let rules = every(me.records, me.org, "work-rules").await?;
    let set = |key| {
        let found = rules.first().and_then(|r| text(&r.values, key));
        found.unwrap_or_default()
    };
    let paper = Payslip {
        organization: &org_name(&me.records.db, me.org).await?,
        logo: payslip::logo(&me.records.db, me.org).await?,
        address: &set("payslipAddress"),
        contact: &set("payslipContact"),
        currency: &me.records.currency(me.org),
        salary: &slip.values,
        person: profile.as_ref().map(|p| &p.values),
        banner: "",
    };
    let (name, bytes) = paper.pdf()?;
    Ok(files::made(&name, "application/pdf", bytes))
}

/// The days of `month` on which a salary is paid to the person: the date of a released payslip, or the one HR's pay
/// calendar gives for a month that is not released yet (`expected`).
pub async fn days(
    me: &Me<'_>,
    profile: Option<&RecordView>,
    rules: &WorkRules,
    month: &str,
) -> ApiResult<Vec<Value>> {
    let slips = me.mine("payslips").await?;
    let mut out: Vec<Value> = slips
        .iter()
        .filter_map(|p| {
            let date = text(&p.values, "payOn").filter(|d| d.starts_with(month))?;
            let paid = text(&p.values, "payStatus").as_deref() == Some("paid");
            Some(json!({ "date": date, "month": text(&p.values, "month"), "status": if paid { "paid" } else { "scheduled" } }))
        })
        .collect();
    let Some(p) = profile.filter(|p| !exited(p)) else {
        return Ok(out);
    };
    if let Some((worked, date)) = rules.pay_dates_in(month) {
        let released = slips
            .iter()
            .any(|s| text(&s.values, "month").as_deref() == Some(worked.as_str()));
        let joined = text(&p.values, "joinDate")
            .is_none_or(|d| d.get(..7).is_none_or(|m| m <= worked.as_str()));
        let here = text(&p.values, "exitDate")
            .is_none_or(|d| d.get(..7).is_none_or(|m| m >= worked.as_str()));
        if !released && joined && here {
            out.push(json!({ "date": date, "month": worked, "status": "expected" }));
        }
    }
    out.sort_by(|a, b| a["date"].as_str().cmp(&b["date"].as_str()));
    Ok(out)
}
