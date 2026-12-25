//! After the sale: a bill voided, or money given back. Both need a manager's PIN, always, and both leave a record in
//! `refunds` that names the manager. A void works only while the bill's shift is open (the till is not yet counted);
//! after that the money goes back as a refund: an amount or chosen items, by hand as a payment type, or through the
//! gateway to the online payment it came from (`asks.rs`).

use crate::activity;
use crate::asks;
use crate::coupons;
use crate::desk::{Desk, Values, bad, major, minor, now_iso, num, refuse, text, values};
use crate::sales::{self, MODULE};
use crate::shifts;
use crate::staff::{self, Approval};
use mongodb::bson;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::RecordView;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const REFUNDS: &str = "refunds";

fn limit_text(field: &str, text: &str, most: usize) -> ApiResult<()> {
    if text.chars().count() > most {
        return Err(bad(field, format!("Use at most {most} characters.")));
    }
    Ok(())
}

pub fn reason_ok(d: &Desk<'_>, reason: &str) -> ApiResult<()> {
    let known = d.r.offered(d.org, REFUNDS, "reason");
    if reason.is_empty() || !known.iter().any(|k| k.0 == reason) {
        return Err(bad("reason", "Choose why."));
    }
    Ok(())
}

/// Money that went back: a refund or a void.
#[derive(Clone, Copy, Default)]
struct Back<'a> {
    kind: &'a str,
    cents: i64,
    cash: i64,
    method: &'a str,
    items: &'a str,
    reason: &'a str,
    note: &'a str,
    by: &'a str,
}

/// Writes down money that goes back (or a void) and returns what the page shows.
async fn record(d: &Desk<'_>, sale: &RecordView, back: &Back<'_>) -> ApiResult<RecordView> {
    let Back {
        kind,
        cents,
        cash,
        method,
        items,
        reason,
        note,
        by,
    } = *back;
    let number = d
        .number(if kind == "void" { "VOID" } else { "REF" })
        .await?;
    let mut v: Values = values(json!({
        "number": number, "sale": sale.id, "kind": kind, "amount": major(cents), "reason": reason, "method": method,
        "cash": major(cash), "note": note, "approvedBy": by, "refundedAt": now_iso(),
        "items": items,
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
    reason_ok(d, reason)?;
    if num(&sale.values, "refunded") + num(&sale.values, "refunding") > 0.0 {
        return Err(refuse(
            "Part of this bill was given back already. Refund the rest instead.",
        ));
    }
    if online_left(&detail_of(d, id).await?) > 0 {
        return Err(refuse(
            "This bill was paid online. Refund it to the online payment instead.",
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
    let back = Back {
        kind: "void",
        cents: total,
        cash,
        reason,
        note,
        by: &by,
        ..Back::default()
    };
    record(d, &sale, &back).await?;
    let set: Values = values(json!({ "status": "voided", "refunded": major(total) }));
    let saved = d.change(MODULE, &sale, set).await?;
    coupons::count(d, text(&sale.values, "coupon"), -1).await?;
    let said = format!("Voided {}, approved by {by}", text(&sale.values, "number"));
    activity::note(d, "refunds", &said, id).await;
    sales::shown(d, &saved).await
}

/// A part of a bill's line that goes back.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Take {
    /// The line's place on the bill, from 0.
    pub line: usize,
    pub qty: f64,
}

/// What goes back of a bill, how and why.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Give {
    /// The items that go back; their price with discount and tax is worked out. Empty: `amount` goes back.
    pub items: Vec<Take>,
    pub amount: f64,
    /// A payment type, or original: back to the online payment, through the gateway.
    pub method: String,
    pub reason: String,
    pub note: String,
}

/// The way of a refund that goes back to the online payment it came from.
pub const ORIGINAL: &str = "original";

/// What is kept beside a bill: its lines (in minor units) and payments.
pub async fn detail_of(d: &Desk<'_>, sale: &str) -> ApiResult<Value> {
    let detail = d.detail(MODULE, sale).await?;
    Ok(serde_json::to_value(detail).unwrap_or_default())
}

pub async fn keep_detail(d: &Desk<'_>, sale: &str, detail: &Value) -> ApiResult<()> {
    let detail = bson::to_document(detail).map_err(|e| ApiError::internal(&e))?;
    d.put_detail(MODULE, sale, detail).await
}

fn part(p: &Value, key: &str) -> f64 {
    p[key].as_f64().unwrap_or(0.0)
}

/// What of the online payment can still go back to it.
pub fn online_left(detail: &Value) -> i64 {
    let all = detail["payments"].as_array().into_iter().flatten();
    all.filter(|p| p["gateway"].is_string())
        .map(|p| minor(part(p, "amount")) - minor(part(p, "back")))
        .sum()
}

/// What goes back, worked out: how much, and the items as text.
pub struct Plan {
    pub cents: i64,
    pub items: String,
}

/// What `qty` of a line cost once `had` of it went back before, so that all of a line gives back exactly its price.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn worth(total: i64, of: f64, had: f64, qty: f64) -> i64 {
    let upto = |n: f64| (total as f64 * n / of).round() as i64;
    upto(had + qty) - upto(had)
}

/// Checks a refund against what is left of the bill, before anybody approves it.
pub fn plan(d: &Desk<'_>, sale: &RecordView, detail: &Value, g: &Give) -> ApiResult<Plan> {
    limit_text("note", &g.note, 300)?;
    reason_ok(d, &g.reason)?;
    let lines = detail["lines"].as_array().cloned().unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    let (mut cents, mut names) = (0, Vec::new());
    for t in &g.items {
        let Some(l) = lines.get(t.line).filter(|_| seen.insert(t.line)) else {
            return Err(bad("items", "Choose items of this bill, each once."));
        };
        let name = l["name"].as_str().unwrap_or_default();
        let (of, had) = (part(l, "qty"), part(l, "returned"));
        if !(t.qty > 0.0 && t.qty <= of - had + 1e-9) {
            let left = of - had;
            return Err(bad("items", format!("{left} of {name} can still go back.")));
        }
        cents += worth(l["total"].as_i64().unwrap_or(0), of, had, t.qty);
        names.push(format!("{} × {name}", t.qty));
    }
    if g.items.is_empty() {
        cents = minor(g.amount);
    }
    let v = &sale.values;
    let gone = minor(num(v, "refunded")) + minor(num(v, "refunding"));
    let left = minor(num(v, "total")) - gone;
    if cents <= 0 || cents > left {
        return Err(bad(
            "amount",
            format!("Give back more than 0 and at most {}.", d.money(left)),
        ));
    }
    if g.method == ORIGINAL {
        let most = online_left(detail);
        if most == 0 {
            return Err(bad(
                "method",
                "This bill has no online payment to go back to.",
            ));
        }
        if cents > most {
            let most = d.money(most);
            return Err(bad(
                "amount",
                format!("At most {most} can go back to the online payment."),
            ));
        }
    } else if !sales::kinds(d).contains(&g.method) {
        return Err(bad("method", "Choose how it goes back."));
    }
    Ok(Plan {
        cents,
        items: names.join(", "),
    })
}

/// Marks what goes back on the bill's lines and online payment; `sign` is -1 when it did not go back after all.
pub fn mark(detail: &mut Value, g: &Give, cents: i64, sign: f64) {
    for t in &g.items {
        if let Some(l) = detail["lines"].get_mut(t.line) {
            l["returned"] = json!((part(l, "returned") + sign * t.qty).max(0.0));
        }
    }
    let payments = detail["payments"].as_array_mut().into_iter().flatten();
    for p in payments.filter(|p| g.method == ORIGINAL && p["gateway"].is_string()) {
        p["back"] = json!((part(p, "back") + sign * major(cents)).max(0.0));
    }
}

/// Gives a part of a bill back, or all of it, with a manager's PIN.
pub async fn refund(
    d: &Desk<'_>,
    id: &str,
    g: &Give,
    approval: Option<&Approval>,
) -> ApiResult<Value> {
    let sale = sales::standing(d, id).await?;
    plan(d, &sale, &detail_of(d, id).await?, g)?;
    let by = staff::approve(d, approval, "to give money back").await?;
    if g.method == ORIGINAL {
        asks::to_gateway(d, &sale, g, &by, None).await?;
    } else {
        give(d, &sale, g, &by).await?;
    }
    sales::shown(d, &d.get(MODULE, id).await?).await
}

/// Gives money back by hand, as a payment type. Cash comes out of the till of the open shift of the register.
pub async fn give(d: &Desk<'_>, sale: &RecordView, g: &Give, by: &str) -> ApiResult<()> {
    let mut detail = detail_of(d, &sale.id).await?;
    let p = plan(d, sale, &detail, g)?;
    let mut till = sale.clone();
    let mut cash = 0;
    if g.method == "cash" {
        cash = p.cents;
        match shifts::open_on(d, text(&sale.values, "register")).await? {
            Some(s) => {
                till.values.insert("shift".into(), json!(s.id));
            }
            None => return Err(shifts::not_open()),
        }
    }
    // The bill is saved first: of two refunds at once, the second is refused.
    let set = after_giving(&sale.values, p.cents);
    d.change(MODULE, sale, set).await?;
    mark(&mut detail, g, p.cents, 1.0);
    keep_detail(d, &sale.id, &detail).await?;
    went_back(d, &till, g, &p, cash, by).await
}

/// The bill's fields once `cents` more went back.
pub fn after_giving(sale: &Values, cents: i64) -> Values {
    let given = minor(num(sale, "refunded")) + cents;
    let status = if given >= minor(num(sale, "total")) {
        "refunded"
    } else {
        "partly-refunded"
    };
    values(json!({ "status": status, "refunded": major(given) }))
}

/// Writes the refund and its line in the log.
pub async fn went_back(
    d: &Desk<'_>,
    sale: &RecordView,
    g: &Give,
    p: &Plan,
    cash: i64,
    by: &str,
) -> ApiResult<()> {
    let back = Back {
        kind: "refund",
        cents: p.cents,
        cash,
        method: &g.method,
        items: &p.items,
        reason: &g.reason,
        note: &g.note,
        by,
    };
    record(d, sale, &back).await?;
    let said = format!(
        "Gave {} of {} back, approved by {by}",
        d.money(p.cents),
        text(&sale.values, "number")
    );
    activity::note(d, "refunds", &said, &sale.id).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_gives_back_exactly_its_price() {
        let thirds = [
            worth(1000, 3.0, 0.0, 1.0),
            worth(1000, 3.0, 1.0, 1.0),
            worth(1000, 3.0, 2.0, 1.0),
        ];
        assert_eq!(thirds.iter().sum::<i64>(), 1000);
        assert_eq!(worth(1000, 3.0, 0.0, 3.0), 1000);
    }

    #[test]
    fn marks_what_went_back_and_takes_it_off_again() {
        let mut detail = json!({
            "lines": [{ "name": "Tea", "qty": 2, "total": 200 }],
            "payments": [{ "type": "upi", "amount": 2.0, "gateway": "pay_1", "back": 0.0 }, { "type": "cash", "amount": 1.0 }],
        });
        let g = Give {
            items: vec![Take { line: 0, qty: 1.0 }],
            method: ORIGINAL.into(),
            ..Give::default()
        };
        mark(&mut detail, &g, 100, 1.0);
        assert_eq!(online_left(&detail), 100);
        assert_eq!(detail["lines"][0]["returned"], 1.0);
        mark(&mut detail, &g, 100, -1.0);
        assert_eq!(online_left(&detail), 200);
        assert_eq!(detail["lines"][0]["returned"], 0.0);
    }
}
