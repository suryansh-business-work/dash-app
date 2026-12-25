//! Bills. A bill is made once, from a cart priced here, and is never edited: it is voided or given back (`after.rs`).
//! The counter sends an id of its own with every bill, so a bill sent twice (a bad network, an offline queue that
//! syncs) is the same bill. Over the discount limit a manager's PIN is needed, and that is checked here, not in the page.

use crate::activity;
use crate::coupons;
use crate::desk::{Desk, Values, bad, major, minor, now_iso, now_ms, refuse, text, values};
use crate::pricing::{CartIn, Catalogue, Priced, price};
use crate::rules::Rules;
use crate::shifts;
use crate::staff::{self, Approval};
use mongodb::bson::{self, Document};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::RecordView;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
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

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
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
    /// The coupon was given with the order: it is not checked again.
    #[serde(skip)]
    pub kept_coupon: bool,
    /// What the guest paid online for the order this bill is of.
    #[serde(skip)]
    pub online: Option<Online>,
}

/// A bill as the pages and tools show it, with what is kept beside its values.
pub async fn shown(d: &Desk<'_>, rec: &RecordView) -> ApiResult<Value> {
    let mut detail = serde_json::to_value(d.detail(MODULE, &rec.id).await?).unwrap_or_default();
    // Lines are kept in minor units; the pages take the currency's own.
    let lines = detail.get_mut("lines").and_then(Value::as_array_mut);
    for line in lines.into_iter().flatten() {
        for key in ["price", "gross", "discount", "tax", "total"] {
            line[key] = json!(major(line[key].as_i64().unwrap_or(0)));
        }
    }
    let back = major(crate::after::online_left(&detail));
    Ok(
        json!({ "id": rec.id, "version": rec.version, "values": rec.values, "detail": detail, "onlineLeft": back }),
    )
}

/// A time as records keep it, when it is within the past week and not in the future.
fn believable(at: &str) -> Option<String> {
    let ms = mongodb::bson::DateTime::parse_rfc3339_str(at)
        .ok()?
        .timestamp_millis();
    let now = now_ms();
    (ms <= now + 300_000 && ms >= now - 7 * 86_400_000).then(|| at.to_owned())
}

/// What was paid through the gateway before the bill was made: the payment there and how much of the bill it covers.
#[derive(Debug, Clone, Default)]
pub struct Online {
    pub payment: String,
    pub cents: i64,
    /// How it was paid, as the gateway calls it (upi, card ...).
    pub method: String,
}

/// The payment types bills can be paid with.
pub fn kinds(d: &Desk<'_>) -> Vec<String> {
    let known = d.r.offered(d.org, MODULE, "paymentType").into_iter();
    known.map(|o| o.0).filter(|v| v != "split").collect()
}

/// The payments of a bill of `total`.
#[derive(Default)]
struct Paid {
    lines: Vec<Value>,
    kinds: Vec<String>,
    sum: i64,
    cash: i64,
    change: i64,
}

impl Paid {
    fn count(&mut self, kind: &str, amount: i64) {
        self.sum += amount;
        if !self.kinds.iter().any(|k| k == kind) {
            self.kinds.push(kind.to_owned());
        }
    }

    /// The online part, under the payment type that fits how it was paid.
    fn online(&mut self, d: &Desk<'_>, o: &Online) {
        let offered = kinds(d);
        let kind = [o.method.as_str(), "upi"]
            .into_iter()
            .find(|k| offered.iter().any(|x| x == k))
            .or_else(|| offered.iter().map(String::as_str).find(|k| *k != "cash"))
            .unwrap_or("upi");
        self.count(kind, o.cents);
        let amount = major(o.cents);
        self.lines.push(json!({ "type": kind, "amount": amount, "tendered": amount, "reference": o.payment, "gateway": o.payment, "back": 0.0 }));
    }

    fn kind(&self) -> String {
        match self.kinds.as_slice() {
            [] => String::new(),
            [one] => one.clone(),
            _ => "split".to_owned(),
        }
    }
}

fn pays(d: &Desk<'_>, n: &NewSale, total: i64) -> ApiResult<Paid> {
    let known = kinds(d);
    let mut paid = Paid::default();
    if let Some(o) = &n.online {
        if o.cents > total {
            return Err(refuse(format!(
                "{} is paid online already, which is more than this bill. Take the discount off.",
                d.money(o.cents)
            )));
        }
        paid.online(d, o);
    }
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
        paid.count(&p.kind, amount);
        if p.kind == "cash" {
            paid.cash += amount;
            paid.change += given - amount;
        }
        paid.lines.push(json!({ "type": p.kind, "amount": major(amount), "tendered": major(given), "reference": p.reference.trim() }));
    }
    if paid.sum != total {
        return Err(bad(
            "payments",
            format!(
                "The payments come to {} and the bill to {}.",
                d.money(paid.sum),
                d.money(total)
            ),
        ));
    }
    Ok(paid)
}

/// A bill checked and priced, that only waits for its payment.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ready {
    client_id: String,
    register: String,
    outlet: String,
    shift: String,
    cashier: String,
    at: String,
    customer: Customer,
    approved_by: String,
    offline: bool,
    pub priced: Priced,
}

impl Ready {
    pub fn payer(&self) -> (&str, &str) {
        (self.customer.name.trim(), self.customer.phone.trim())
    }

    /// The bill under an id of its own.
    pub fn named(self, client_id: &str) -> Self {
        Self {
            client_id: client_id.to_owned(),
            ..self
        }
    }
}

fn source_of(client_id: &str) -> String {
    format!("pos.sale:{client_id}")
}

async fn made_before(d: &Desk<'_>, client_id: &str) -> ApiResult<Option<Value>> {
    let source = source_of(client_id);
    let Some(done) = d.r.find_by_source(d.org, MODULE, &source).await? else {
        return Ok(None);
    };
    let mut v = shown(d, &done).await?;
    v["replay"] = json!(true);
    Ok(Some(v))
}

/// Checks a bill (register, shift, coupon, prices, a manager's yes) without making it.
pub async fn ready(d: &Desk<'_>, n: &NewSale) -> ApiResult<Ready> {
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
    let rule = if n.kept_coupon {
        coupons::kept(d, &n.cart.coupon).await?
    } else {
        coupons::rule(d, &n.cart.coupon, &outlet, Some(&n.customer.phone)).await?
    };
    let priced = price(
        &n.cart,
        &Catalogue::load(d).await?,
        &rules,
        rule.as_ref(),
        n.offline,
    )?;
    let over = if n.kept_coupon {
        priced.cashier_over(&rules)
    } else {
        priced.over_limit
    };
    let approved_by = if over {
        staff::approve(d, n.approval.as_ref(), "for a discount this big").await?
    } else {
        String::new()
    };
    let email = n.customer.email.trim();
    if !email.is_empty() && !portal_engine::values::is_email(email) {
        return Err(bad("customer", "Use an email address."));
    }
    let of = |s: &RecordView, key: &str| text(&s.values, key).to_owned();
    Ok(Ready {
        client_id: n.client_id.trim().to_owned(),
        register: n.register.clone(),
        outlet,
        shift: shift.as_ref().map(|s| s.id.clone()).unwrap_or_default(),
        cashier: shift.as_ref().map(|s| of(s, "staff")).unwrap_or_default(),
        at: believable(&n.sold_at)
            .filter(|_| n.offline)
            .unwrap_or_default(),
        customer: n.customer.clone(),
        approved_by,
        offline: n.offline,
        priced,
    })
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
    if let Some(done) = made_before(d, id).await? {
        return Ok(done);
    }
    let r = ready(d, n).await?;
    let paid = pays(d, n, r.priced.total)?;
    write(d, &r, &paid).await
}

/// Makes the bill that waited for an online payment of its whole total.
pub async fn sell_paid(d: &Desk<'_>, r: &Ready, o: &Online) -> ApiResult<Value> {
    if let Some(done) = made_before(d, &r.client_id).await? {
        return Ok(done);
    }
    let mut paid = Paid::default();
    paid.online(d, o);
    write(d, r, &paid).await
}

async fn write(d: &Desk<'_>, r: &Ready, paid: &Paid) -> ApiResult<Value> {
    let priced = &r.priced;
    let items: Vec<String> = priced
        .lines
        .iter()
        .map(|l| format!("{} × {}", l.qty, l.name))
        .collect();
    let at = if r.at.is_empty() {
        now_iso()
    } else {
        r.at.clone()
    };
    let number = d.number("BILL").await?;
    let mut v: Values = values(json!({
        "number": number, "clientId": r.client_id, "status": "completed", "register": r.register, "outlet": r.outlet,
        "soldAt": at, "customerName": r.customer.name.trim(), "customerPhone": r.customer.phone.trim(), "customerEmail": r.customer.email.trim(),
        "subtotal": major(priced.subtotal), "discount": major(priced.discount), "tax": major(priced.tax), "total": major(priced.total),
        "refunded": 0, "refunding": 0, "cash": major(paid.cash), "paymentType": paid.kind(), "coupon": priced.coupon,
        "approvedBy": r.approved_by, "offline": r.offline, "items": items.join(", "),
    }));
    // Paid online as a whole: the books already have this money from the gateway, and know it by its id.
    if let [one] = paid.lines.as_slice()
        && one["gateway"].is_string()
    {
        v.insert("gatewayPayment".into(), one["gateway"].clone());
    }
    if !r.shift.is_empty() {
        v.insert("shift".into(), json!(r.shift));
        v.insert("cashier".into(), json!(r.cashier));
    }
    let made = match d.make(MODULE, &v, Some(source_of(&r.client_id))).await {
        Ok(made) => made,
        Err(e) => return made_before(d, &r.client_id).await?.ok_or(e),
    };
    let lines = serde_json::to_value(&priced.lines).unwrap_or_default();
    let detail = json!({ "lines": lines, "payments": paid.lines, "change": major(paid.change), "warnings": priced.warnings });
    let detail: Document = bson::to_document(&detail).map_err(|e| ApiError::internal(&e))?;
    d.put_detail(MODULE, &made.id, detail).await?;
    coupons::count(d, &priced.coupon, 1).await?;
    let said = format!("Made {number} of {}", d.money(priced.total));
    let said = if r.approved_by.is_empty() {
        said
    } else {
        format!("{said}; the discount was approved by {}", r.approved_by)
    };
    activity::note(d, "sales", &said, &made.id).await;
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
