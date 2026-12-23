//! Bills. A bill is made once, from a cart priced here, and is never edited: it is voided or given back (`after.rs`).
//! The counter sends an id of its own with every bill, so a bill sent twice (a bad network, an offline queue that
//! syncs) is the same bill. Over the discount limit a manager's PIN is needed, and that is checked here, not in the page.

use crate::coupons;
use crate::desk::{Desk, Values, bad, major, minor, now_iso, now_ms, refuse, text, values};
use crate::pricing::{CartIn, Catalogue, price};
use crate::rules::Rules;
use crate::shifts;
use crate::staff::{self, Approval};
use mongodb::bson::{self, Document};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::RecordView;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const MODULE: &str = "sales";

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Pay {
    /// A payment type of the organization: cash, card, upi ...
    #[serde(rename = "type")]
    pub kind: String,
    /// What is set against the bill.
    pub amount: f64,
    /// Cash handed over, when more than the amount: the rest is change.
    pub tendered: f64,
    /// A card slip or UPI reference.
    pub reference: String,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Customer {
    pub name: String,
    pub phone: String,
    pub email: String,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct NewSale {
    #[serde(flatten)]
    pub cart: CartIn,
    /// An id the counter made for this bill; the same id never makes a second bill.
    pub client_id: String,
    /// The register (id).
    pub register: String,
    pub payments: Vec<Pay>,
    pub customer: Customer,
    /// A manager's PIN, needed when the discount is over the limit.
    pub approval: Option<Approval>,
    /// The bill was made without a connection: it keeps the prices the customer saw.
    pub offline: bool,
    /// When it was sold (offline sales); now when empty or not believable.
    pub sold_at: String,
}

/// A bill as the pages and tools show it, with what is kept beside its values.
pub async fn shown(d: &Desk<'_>, rec: &RecordView) -> ApiResult<Value> {
    let detail = serde_json::to_value(d.detail(MODULE, &rec.id).await?).unwrap_or_default();
    Ok(json!({ "id": rec.id, "version": rec.version, "values": rec.values, "detail": detail }))
}

/// A time as records keep it, when it is within the past week and not in the future.
fn believable(at: &str) -> Option<String> {
    let ms = mongodb::bson::DateTime::parse_rfc3339_str(at)
        .ok()?
        .timestamp_millis();
    let now = now_ms();
    (ms <= now + 300_000 && ms >= now - 7 * 86_400_000).then(|| at.to_owned())
}

fn pays(d: &Desk<'_>, n: &NewSale, total: i64) -> ApiResult<(Vec<Value>, i64, i64, String)> {
    let known: Vec<String> =
        d.r.offered(d.org, MODULE, "paymentType")
            .into_iter()
            .map(|o| o.0)
            .filter(|v| v != "split")
            .collect();
    let (mut paid, mut cash, mut change) = (0, 0, 0);
    let mut kinds: Vec<&str> = Vec::new();
    let mut lines = Vec::new();
    for p in &n.payments {
        if !known.contains(&p.kind) {
            return Err(bad(
                "payments",
                format!("“{}” is not a way to pay here.", p.kind),
            ));
        }
        let amount = minor(p.amount);
        if amount <= 0 {
            return Err(bad("payments", "Every payment needs an amount above 0."));
        }
        let given = if p.tendered > 0.0 {
            minor(p.tendered)
        } else {
            amount
        };
        if given < amount || (given > amount && p.kind != "cash") {
            return Err(bad(
                "payments",
                "Only cash can be more than the amount, and never less.",
            ));
        }
        paid += amount;
        if p.kind == "cash" {
            cash += amount;
            change += given - amount;
        }
        if !kinds.contains(&p.kind.as_str()) {
            kinds.push(&p.kind);
        }
        lines.push(json!({ "type": p.kind, "amount": major(amount), "tendered": major(given), "reference": p.reference.trim() }));
    }
    if paid != total {
        return Err(bad(
            "payments",
            format!(
                "The payments come to {} and the bill to {}.",
                d.money(paid),
                d.money(total)
            ),
        ));
    }
    let kind = match kinds.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        _ => "split".to_owned(),
    };
    Ok((lines, cash, change, kind))
}

/// Makes a bill, or answers the one this `clientId` made before.
pub async fn sell(d: &Desk<'_>, n: &NewSale) -> ApiResult<Value> {
    let id = n.client_id.trim();
    if id.is_empty() || id.len() > 64 {
        return Err(bad(
            "clientId",
            "The counter must send an id of at most 64 characters with every bill.",
        ));
    }
    let source = format!("pos.sale:{id}");
    if let Some(done) = d.r.find_by_source(d.org, MODULE, &source).await? {
        let mut v = shown(d, &done).await?;
        v["replay"] = json!(true);
        return Ok(v);
    }
    let reg = d
        .maybe("registers", &n.register)
        .await?
        .filter(|r| r.values.get("active") != Some(&json!(false)));
    let Some(reg) = reg else {
        return Err(bad("register", "Choose a register that is in use."));
    };
    let rules = Rules::load(d).await?;
    let shift = match shifts::open_on(d, &n.register).await? {
        Some(s) => Some(s),
        None if n.offline => d
            .find(
                "shifts",
                mongodb::bson::doc! { "values.register": &n.register },
            )
            .await?
            .into_iter()
            .next(),
        None => None,
    };
    if shift.is_none() && rules.require_shift && !n.offline {
        return Err(shifts::not_open());
    }
    let outlet = text(&reg.values, "outlet").to_owned();
    let rule = coupons::rule(d, &n.cart.coupon, &outlet).await?;
    let priced = price(
        &n.cart,
        &Catalogue::load(d).await?,
        &rules,
        rule.as_ref(),
        n.offline,
    )?;
    let approved_by = if priced.over_limit {
        staff::approve(d, n.approval.as_ref(), "for a discount this big").await?
    } else {
        String::new()
    };
    if n.customer.email.trim().chars().count() > 0
        && !portal_engine::values::is_email(n.customer.email.trim())
    {
        return Err(bad("customer", "Use an email address."));
    }
    let (payments, cash, change, kind) = pays(d, n, priced.total)?;
    let who = shift
        .as_ref()
        .map(|s| text(&s.values, "staff").to_owned())
        .unwrap_or_default();
    let at = believable(&n.sold_at)
        .filter(|_| n.offline)
        .unwrap_or_else(now_iso);
    let items: Vec<String> = priced
        .lines
        .iter()
        .map(|l| format!("{} × {}", l.qty, l.name))
        .collect();
    let mut v: Values = values(json!({
        "number": d.number("BILL").await?, "clientId": id, "status": "completed", "register": n.register, "outlet": outlet,
        "soldAt": at, "customerName": n.customer.name.trim(), "customerPhone": n.customer.phone.trim(), "customerEmail": n.customer.email.trim(),
        "subtotal": major(priced.subtotal), "discount": major(priced.discount), "tax": major(priced.tax), "total": major(priced.total),
        "refunded": 0, "cash": major(cash), "paymentType": kind, "coupon": priced.coupon, "approvedBy": approved_by, "offline": n.offline,
        "items": items.join(", "),
    }));
    if let Some(s) = &shift {
        v.insert("shift".into(), json!(s.id));
        v.insert("cashier".into(), json!(who));
    }
    let made = match d.make(MODULE, &v, Some(source.clone())).await {
        Ok(made) => made,
        Err(e) => {
            return match d.r.find_by_source(d.org, MODULE, &source).await? {
                Some(done) => shown(d, &done).await.map(|mut s| {
                    s["replay"] = json!(true);
                    s
                }),
                None => Err(e),
            };
        }
    };
    let lines = serde_json::to_value(&priced.lines).unwrap_or_default();
    let detail = json!({ "lines": lines, "payments": payments, "change": major(change), "warnings": priced.warnings });
    let detail: Document = bson::to_document(&detail).map_err(|e| ApiError::internal(&e))?;
    d.put_detail(MODULE, &made.id, detail).await?;
    coupons::count(d, &priced.coupon, 1).await?;
    let mut out = shown(d, &made).await?;
    out["replay"] = json!(false);
    Ok(out)
}

/// A sale that stands and still has something to give back, or why it does not.
pub async fn standing(d: &Desk<'_>, id: &str) -> ApiResult<RecordView> {
    let sale = d.get(MODULE, id).await?;
    match text(&sale.values, "status") {
        "voided" => Err(refuse("This bill is already voided.")),
        "refunded" => Err(refuse("This bill was given back in full.")),
        _ => Ok(sale),
    }
}
