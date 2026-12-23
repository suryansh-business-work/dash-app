//! After the sale: a bill voided, or money given back. Both need a manager's PIN, always, and both leave a record in
//! `refunds` that names the manager. A void works only while the bill's shift is open (the till is not yet counted);
//! after that the money goes back as a refund.

use crate::coupons;
use crate::desk::{Desk, Values, bad, major, minor, now_iso, num, refuse, text, values};
use crate::sales::{self, MODULE};
use crate::shifts;
use crate::staff::{self, Approval};
use portal_engine::error::ApiResult;
use portal_engine::records::RecordView;
use serde_json::{Value, json};

const REFUNDS: &str = "refunds";

fn limit_text(field: &str, text: &str, most: usize) -> ApiResult<()> {
    if text.chars().count() > most {
        return Err(bad(field, format!("Use at most {most} characters.")));
    }
    Ok(())
}

async fn reason_ok(d: &Desk<'_>, reason: &str) -> ApiResult<()> {
    let known = d.r.offered(d.org, REFUNDS, "reason");
    if reason.is_empty() || !known.iter().any(|k| k.0 == reason) {
        return Err(bad("reason", "Choose why."));
    }
    Ok(())
}

/// Writes down money that goes back (or a void) and returns what the page shows.
#[allow(clippy::too_many_arguments)]
async fn record(
    d: &Desk<'_>,
    sale: &RecordView,
    kind: &str,
    cents: i64,
    cash: i64,
    method: &str,
    reason: &str,
    note: &str,
    by: &str,
) -> ApiResult<RecordView> {
    let number = d
        .number(if kind == "void" { "VOID" } else { "REF" })
        .await?;
    let mut v: Values = values(json!({
        "number": number, "sale": sale.id, "kind": kind, "amount": major(cents), "reason": reason, "method": method,
        "cash": major(cash), "note": note, "approvedBy": by, "refundedAt": now_iso(),
    }));
    if let Some(s) = sale.values.get("shift").filter(|s| !s.is_null()) {
        v.insert("shift".into(), s.clone());
    }
    if let Some(c) = sale.values.get("cashier").filter(|s| !s.is_null()) {
        v.insert("cashier".into(), c.clone());
    }
    d.make(REFUNDS, &v, None).await
}

/// Voids a bill: all of it goes back, in the way it came.
pub async fn void(
    d: &Desk<'_>,
    id: &str,
    reason: &str,
    note: &str,
    approval: Option<&Approval>,
) -> ApiResult<Value> {
    let sale = sales::standing(d, id).await?;
    limit_text("note", note, 300)?;
    reason_ok(d, reason).await?;
    if num(&sale.values, "refunded") > 0.0 {
        return Err(refuse(
            "Part of this bill was given back already. Refund the rest instead.",
        ));
    }
    let shift = d.maybe("shifts", text(&sale.values, "shift")).await?;
    if shift.is_some_and(|s| text(&s.values, "status") != "open") {
        return Err(refuse(
            "This bill's shift is closed. Give the money back as a refund instead.",
        ));
    }
    let by = staff::approve(d, approval, "to void a bill").await?;
    let total = minor(num(&sale.values, "total"));
    let cash = minor(num(&sale.values, "cash"));
    record(d, &sale, "void", total, cash, "", reason, note, &by).await?;
    let set: Values = values(json!({ "status": "voided", "refunded": major(total) }));
    let saved = d.change(MODULE, &sale, set).await?;
    coupons::count(d, text(&sale.values, "coupon"), -1).await?;
    sales::shown(d, &saved).await
}

/// Gives `amount` of a bill back, as `method`. Cash comes out of the till of the open shift of the register.
pub async fn refund(
    d: &Desk<'_>,
    id: &str,
    amount: f64,
    method: &str,
    reason: &str,
    note: &str,
    approval: Option<&Approval>,
) -> ApiResult<Value> {
    let sale = sales::standing(d, id).await?;
    limit_text("note", note, 300)?;
    reason_ok(d, reason).await?;
    let cents = minor(amount);
    let left = minor(num(&sale.values, "total")) - minor(num(&sale.values, "refunded"));
    if cents <= 0 || cents > left {
        return Err(bad(
            "amount",
            format!("Give back more than 0 and at most {}.", d.money(left)),
        ));
    }
    if !d
        .r
        .offered(d.org, "sales", "paymentType")
        .iter()
        .any(|o| o.0 == method && o.0 != "split")
    {
        return Err(bad("method", "Choose how it goes back."));
    }
    let by = staff::approve(d, approval, "to give money back").await?;
    let register = text(&sale.values, "register").to_owned();
    let mut cash = 0;
    let mut shift_of = sale.clone();
    if method == "cash" {
        cash = cents;
        match shifts::open_on(d, &register).await? {
            Some(s) => {
                shift_of.values.insert("shift".into(), json!(s.id));
            }
            None => return Err(shifts::not_open()),
        }
    }
    record(
        d, &shift_of, "refund", cents, cash, method, reason, note, &by,
    )
    .await?;
    let given = minor(num(&sale.values, "refunded")) + cents;
    let status = if given >= minor(num(&sale.values, "total")) {
        "refunded"
    } else {
        "partly-refunded"
    };
    let set: Values = values(json!({ "status": status, "refunded": major(given) }));
    let saved = d.change(MODULE, &sale, set).await?;
    sales::shown(d, &saved).await
}
