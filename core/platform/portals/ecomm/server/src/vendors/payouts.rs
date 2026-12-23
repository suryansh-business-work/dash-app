//! What the shop pays its sellers. A payout gathers the delivered orders of one seller that no payout holds yet: the
//! money of the seller's lines, less the shop's commission (at the rates of the day each order was placed) and a fee
//! staff may take for the transfer. Each order is settled once: an order a live payout holds is not counted again, and
//! a cancelled payout lets its orders go back to what is owed.
//!
//! A new payout is told as `ecomm.vendor-payouts.created`, so Finance can pay it; what Finance then says of its payout
//! record (`finance.payouts.updated`, with this payout as its source) moves the status on. Staff may also write down
//! by hand that it is on its way, paid (with the bank's reference), failed or cancelled.

use super::{Event, Vendor};
use crate::in_tx;
use crate::money;
use crate::own::{self, Find, read, write};
use crate::util::{bad_field, clean, conflict, iso, millis, new_id, now_ms, s};
use mongodb::bson::{DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, Records};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

pub const COLL: &str = "_shop_vendor_payouts";
/// Which order of which seller a payout holds: one row each, so an order is never paid twice.
pub const SETTLED: &str = "_shop_vendor_settled";
/// The event Finance hears: `ecomm.vendor-payouts.created`.
const ASK: &str = "vendor-payouts";
/// What Finance says of the payout records it made from ours.
pub const EVENTS: [&str; 2] = ["finance.payouts.created", "finance.payouts.updated"];
const MISSING: &str = "There is no such payout.";
pub const PENDING: &str = "pending";
pub const PROCESSING: &str = "processing";
pub const PAID: &str = "paid";
pub const FAILED: &str = "failed";
pub const CANCELLED: &str = "cancelled";
pub const STATUSES: [&str; 5] = [PENDING, PROCESSING, PAID, FAILED, CANCELLED];
/// Who writes down what Finance said.
const FINANCE: &str = "finance@ecomm";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Part {
    id: String,
    number: String,
    at: i64,
    /// Minor units.
    sales: i64,
    commission: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Payout {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    number: String,
    vendor: String,
    vendor_name: String,
    /// Who gets the money: the seller's first login.
    payee_email: String,
    orders: Vec<Part>,
    /// Minor units: the seller's lines, the shop's commission, the fee and what is left to pay.
    sales: i64,
    commission: i64,
    fee: i64,
    net: i64,
    currency: String,
    /// The first and last order it holds.
    from: i64,
    until: i64,
    status: String,
    /// The bank's or Finance's reference of the transfer.
    reference: String,
    note: String,
    history: Vec<Event>,
    created_by: String,
    created_at: i64,
    paid_at: i64,
    /// The payout record Finance made of it.
    finance: String,
}

fn at(ms: i64) -> Value {
    if ms > 0 {
        json!(iso(DateTime::from_millis(ms)))
    } else {
        Value::Null
    }
}

impl Payout {
    pub fn json(&self) -> Value {
        let orders: Vec<Value> = self
            .orders
            .iter()
            .map(|o| {
                json!({ "id": o.id, "number": o.number, "at": at(o.at), "sales": money::major(o.sales),
                    "commission": money::major(o.commission), "payout": money::major(o.sales - o.commission) })
            })
            .collect();
        json!({
            "id": self.id, "number": self.number, "vendor": self.vendor, "vendorName": self.vendor_name, "payeeEmail": self.payee_email,
            "orders": orders, "count": self.orders.len(), "sales": money::major(self.sales), "commission": money::major(self.commission),
            "fee": money::major(self.fee), "net": money::major(self.net), "currency": self.currency, "from": at(self.from), "until": at(self.until),
            "status": self.status, "reference": self.reference, "note": self.note, "createdBy": self.created_by, "createdAt": at(self.created_at),
            "paidAt": at(self.paid_at), "finance": self.finance,
            "history": self.history.iter().rev().map(|e| json!({ "at": at(e.at), "by": e.by, "kind": e.kind, "text": e.text })).collect::<Vec<_>>(),
        })
    }

    fn note(&mut self, by: &str, kind: &str, text: impl Into<String>) {
        self.history.push(Event {
            at: now_ms(),
            by: by.to_owned(),
            kind: kind.to_owned(),
            text: text.into(),
        });
    }

    /// What Finance is told: the payee, the money and the time it is for.
    fn told(&self) -> Value {
        let day = |ms: i64| iso(DateTime::from_millis(ms))[..10].to_owned();
        json!({
            "number": self.number, "payee": self.vendor_name, "payeeEmail": self.payee_email, "vendor": self.vendor,
            "amount": money::major(self.net), "gross": money::major(self.sales), "commission": money::major(self.commission),
            "fee": money::major(self.fee), "currency": self.currency, "orders": self.orders.len(),
            "periodStart": day(self.from), "periodEnd": day(self.until), "status": self.status,
            "description": format!("Seller payout {} for {} orders", self.number, self.orders.len()),
        })
    }
}

/// The orders of a seller some live payout holds.
async fn held(records: &Records, org: &str, vendor: &str) -> ApiResult<HashSet<String>> {
    let rows = own::some(
        records,
        SETTLED,
        doc! { "orgId": org, "vendor": vendor },
        50_000,
    )
    .await?;
    Ok(rows
        .iter()
        .filter_map(|d| d.get_str("order").ok().map(str::to_owned))
        .collect())
}

/// The end of the day `day` (`YYYY-MM-DD`), or now when empty.
fn end_of(day: &str) -> ApiResult<i64> {
    let day = day.trim();
    if day.is_empty() {
        return Ok(now_ms());
    }
    millis(&format!("{day}T23:59:59.999Z"))
        .ok_or_else(|| bad_field("until", "Use a day like 2026-12-31."))
}

/// What a new payout of the seller would hold, ordered until `until`.
async fn due(
    records: &Records,
    org: &str,
    vendor: &str,
    until: &str,
) -> ApiResult<Vec<super::orders::Owed>> {
    let paid = held(records, org, vendor).await?;
    super::orders::owed(records, org, vendor, end_of(until)?, &paid).await
}

/// What the seller is owed now: the delivered orders no payout holds, with the money of each and in all.
pub async fn owed(records: &Records, org: &str, vendor: &str, until: &str) -> ApiResult<Value> {
    super::get(records, org, vendor).await?;
    let all = due(records, org, vendor, until).await?;
    let (sales, commission) = all
        .iter()
        .fold((0, 0), |(s, c), o| (s + o.sales, c + o.commission));
    let orders: Vec<Value> = all
        .iter()
        .map(|o| {
            json!({ "id": o.id, "number": o.number, "at": at(o.at), "sales": money::major(o.sales),
                "commission": money::major(o.commission), "payout": money::major(o.sales - o.commission) })
        })
        .collect();
    Ok(
        json!({ "orders": orders, "count": all.len(), "sales": money::major(sales), "commission": money::major(commission),
        "net": money::major(sales - commission) }),
    )
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct NewPayout {
    /// Only orders placed until the end of this day (`YYYY-MM-DD`); left empty, every delivered order.
    pub until: String,
    /// What the shop keeps for the transfer, in the shop's currency; 0 when left out.
    pub fee: Option<f64>,
    /// What the seller reads with it.
    pub note: String,
}

/// Pays a seller what is owed: every delivered order no payout holds yet, less the commission and the fee. Finance
/// hears of it.
pub async fn create(
    records: &Records,
    org: &str,
    vendor: &str,
    input: &NewPayout,
    actor: &Actor,
) -> ApiResult<Value> {
    let v: Vendor = super::get(records, org, vendor).await?;
    let note = clean(&input.note, 1000, "note")?;
    let fee = input.fee.unwrap_or(0.0);
    if !(0.0..=1e9).contains(&fee) {
        return Err(bad_field("fee", "Use 0 or more."));
    }
    let fee = (fee * 100.0).round() as i64;
    let all = due(records, org, vendor, &input.until).await?;
    if all.is_empty() {
        return Err(conflict(
            "Nothing is owed: no delivered order of this seller waits for a payout.",
        ));
    }
    let sales: i64 = all.iter().map(|o| o.sales).sum();
    let commission: i64 = all.iter().map(|o| o.commission).sum();
    let net = sales - commission - fee;
    if net <= 0 {
        return Err(bad_field(
            "fee",
            "The fee takes all of it: nothing would be left to pay.",
        ));
    }
    let number = format!(
        "SP-{}",
        crate::tx::next_number(records, org, "vendor-payouts").await?
    );
    let mut p = Payout {
        id: new_id(),
        org_id: org.to_owned(),
        number,
        vendor: v.id.clone(),
        vendor_name: v.name.clone(),
        payee_email: v.users.first().cloned().unwrap_or_default(),
        orders: all
            .iter()
            .map(|o| Part {
                id: o.id.clone(),
                number: o.number.clone(),
                at: o.at,
                sales: o.sales,
                commission: o.commission,
            })
            .collect(),
        sales,
        commission,
        fee,
        net,
        currency: records.currency(org),
        from: all.first().map_or(0, |o| o.at),
        until: all.last().map_or(0, |o| o.at),
        status: PENDING.into(),
        note,
        created_by: actor.email.clone(),
        created_at: now_ms(),
        ..Payout::default()
    };
    p.note(&actor.email, "created", "Made and sent to Finance");
    let made: ApiResult<()> = in_tx!(records, org, actor, |tx| {
        let ids: Vec<&String> = p.orders.iter().map(|o| &o.id).collect();
        let taken = doc! { "orgId": org, "vendor": vendor, "order": { "$in": ids } };
        if !tx.find(SETTLED, taken, doc! {}, 1).await?.is_empty() {
            return Err(conflict(
                "Another payout took some of these orders a moment ago. Look again.",
            ));
        }
        for o in &p.orders {
            let row = doc! { "_id": format!("{org}:{}:{vendor}", o.id), "orgId": org, "vendor": vendor, "order": &o.id, "payout": &p.id };
            tx.insert(SETTLED, row).await?;
        }
        tx.insert(COLL, write(&p)?).await?;
        tx.ask(ASK, &p.id, &p.told()).await
    });
    made?;
    Ok(p.json())
}

async fn one(records: &Records, org: &str, id: &str, vendor: Option<&str>) -> ApiResult<Payout> {
    let mut f = doc! { "_id": id, "orgId": org };
    if let Some(v) = vendor {
        f.insert("vendor", v);
    }
    let found = own::some(records, COLL, f, 1).await?.into_iter().next();
    read(found.ok_or_else(|| ApiError::not_found(MISSING))?)
}

/// One payout, for staff or for the seller it pays (`vendor`).
pub async fn show(
    records: &Records,
    org: &str,
    id: &str,
    vendor: Option<&str>,
) -> ApiResult<Value> {
    Ok(one(records, org, id, vendor).await?.json())
}

/// The payouts of one status (all when empty), of every seller or of one, newest first, with what each status counts.
pub async fn list(
    records: &Records,
    org: &str,
    find: &Find,
    vendor: Option<&str>,
) -> ApiResult<Value> {
    let filter = find.narrow(
        org,
        &STATUSES,
        vendor,
        &["number", "vendorName", "reference"],
    )?;
    let (items, total): (Vec<Payout>, u64) = find
        .of(records, COLL, filter, doc! { "createdAt": -1 })
        .await?;
    let mut counts = own::status_counts(records, COLL, org, &STATUSES).await?;
    if vendor.is_some() {
        counts.clear();
    }
    Ok(
        json!({ "items": items.iter().map(Payout::json).collect::<Vec<_>>(), "total": total, "counts": counts }),
    )
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Mark {
    /// `processing` (on its way), `paid`, `failed` or `cancelled` (its orders are owed again).
    pub status: String,
    /// The bank's reference of the transfer; needed for paid.
    pub reference: String,
    pub note: String,
}

/// Where a payout may go from where it is.
fn may(from: &str, to: &str) -> bool {
    match from {
        PENDING => [PROCESSING, PAID, FAILED, CANCELLED].contains(&to),
        PROCESSING => [PAID, FAILED].contains(&to),
        FAILED => [PROCESSING, PAID, CANCELLED].contains(&to),
        _ => false,
    }
}

/// Moves a payout on; cancelling lets its orders be paid by another one.
async fn move_on(
    records: &Records,
    org: &str,
    id: &str,
    input: &Mark,
    actor: &Actor,
    finance: Option<&str>,
) -> ApiResult<Payout> {
    let to = input.status.as_str();
    if !STATUSES.contains(&to) || to == PENDING {
        return Err(bad_field(
            "status",
            "Use processing, paid, failed or cancelled.",
        ));
    }
    let reference = clean(&input.reference, 120, "reference")?;
    let note = clean(&input.note, 1000, "note")?;
    if to == PAID && reference.is_empty() {
        return Err(bad_field(
            "reference",
            "Write the bank's reference of the transfer.",
        ));
    }
    in_tx!(records, org, actor, |tx| {
        let found = tx.find_one(COLL, doc! { "_id": id, "orgId": org }).await?;
        let mut p: Payout = read(found.ok_or_else(|| ApiError::not_found(MISSING))?)?;
        if !may(&p.status, to) {
            return Err(conflict(format!(
                "A payout that is {} cannot become {to}.",
                p.status
            )));
        }
        p.status = to.to_owned();
        if !reference.is_empty() {
            p.reference.clone_from(&reference);
        }
        if let Some(f) = finance {
            f.clone_into(&mut p.finance);
        }
        if to == PAID {
            p.paid_at = now_ms();
        }
        if to == CANCELLED {
            tx.remove(SETTLED, doc! { "orgId": org, "payout": id })
                .await?;
        }
        let text = match to {
            PROCESSING => "On its way",
            PAID => "Paid",
            FAILED => "The transfer failed",
            _ => "Cancelled: its orders are owed again",
        };
        let text = if note.is_empty() {
            text.to_owned()
        } else {
            format!("{text}: {note}")
        };
        p.note(&actor.email, to, text);
        let mut set = write(&p)?;
        set.remove("_id");
        tx.update(COLL, doc! { "_id": id, "orgId": org }, doc! { "$set": set })
            .await?;
        Ok(p)
    })
}

/// Staff write down what became of a payout.
pub async fn mark(
    records: &Records,
    org: &str,
    id: &str,
    input: &Mark,
    actor: &Actor,
) -> ApiResult<Value> {
    Ok(move_on(records, org, id, input, actor, None).await?.json())
}

/// What Finance says of the payout record it made from one of ours: approved or processing is on its way, then paid
/// or failed. Only Finance counts, and only for a payout of the organization it names.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let mine = format!("{}.{ASK}:", records.def.id);
    let source = ev.data.get("source").and_then(Value::as_str);
    let id = source.and_then(|s| s.strip_prefix(&mine));
    let values = ev.data.get("values").and_then(Value::as_object);
    let (Some(id), Some(v), "finance") = (id, values, ev.source.as_str()) else {
        return Ok(());
    };
    let to = match s(v, "status") {
        "approved" | "processing" | "in-wallet" => PROCESSING,
        "paid" => PAID,
        "failed" | "rejected" => FAILED,
        _ => return Ok(()),
    };
    let Ok(p) = one(records, &ev.org_id, id, None).await else {
        return Ok(());
    };
    if p.status == to || !may(&p.status, to) {
        return Ok(());
    }
    let finance = ev.data.get("id").and_then(Value::as_str);
    let reference = match (s(v, "payoutReference"), to) {
        (r, _) if !r.is_empty() => r.to_owned(),
        (_, PAID) => format!("Finance {}", finance.unwrap_or_default()),
        _ => String::new(),
    };
    let mark = Mark {
        status: to.into(),
        reference,
        note: format!("Finance says {}", s(v, "status")),
    };
    move_on(
        records,
        &ev.org_id,
        id,
        &mark,
        &Actor::person(FINANCE),
        finance,
    )
    .await
    .map(|_| ())
    .map_err(|e| e.message)
}
