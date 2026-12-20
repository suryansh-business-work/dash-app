//! Store credit: money a customer has at the shop, from refunds, gift cards, friends or the shop itself. The log is only
//! ever added to; what is left is kept on the customer in the same transaction, so two orders at the same moment cannot
//! spend the same credit: the second one starts again on what the first one left.

use crate::customers::{self, Lot};
use crate::in_tx;
use crate::money::{self, Money};
use crate::own::{self, Find, rows, whole};
use crate::settings::Settings;
use crate::tx::{Save, Stored, Tx};
use crate::util::{bad_field, clean, day_in, iso, new_id, now_iso, s};
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const ENTRIES: &str = "_shop_credit";
/// The payment method that is store credit, also where an organization took it off its list.
pub const METHOD: &str = "store-credit";
pub const KINDS: [&str; 8] = [
    "given",
    "taken",
    "refund",
    "gift-card",
    "referral",
    "used",
    "given-back",
    "expired",
];
/// Who does what happens on a clock.
pub const CLOCK: &str = "shop@ecomm";

/// One line of the log. Nothing changes or deletes it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    customer: String,
    customer_name: String,
    /// One of [`KINDS`].
    kind: String,
    /// Minor units; what was taken has a minus.
    amount: i64,
    balance: i64,
    order: Option<String>,
    note: String,
    /// The last day given credit can be used.
    until: Option<String>,
    by: String,
    at: DateTime,
}

impl Entry {
    fn json(&self) -> Value {
        json!({
            "id": self.id, "customer": self.customer, "customerName": self.customer_name, "kind": self.kind,
            "amount": signed(self.amount), "balance": money::major(self.balance), "order": self.order,
            "note": self.note, "until": self.until, "by": self.by, "at": iso(self.at),
        })
    }
}

/// [`money::major`] with a minus kept.
fn signed(amount: i64) -> Value {
    let v = money::major(amount.abs());
    match (amount < 0, v.as_i64(), v.as_f64()) {
        (true, Some(n), _) => json!(-n),
        (true, None, Some(n)) => json!(-n),
        _ => v,
    }
}

/// Why credit changes.
#[derive(Debug, Clone, Copy, Default)]
pub struct Why<'a> {
    pub kind: &'a str,
    /// An order's or gift card's number.
    pub order: Option<&'a str>,
    pub note: &'a str,
}

/// What can be used today.
pub fn usable(lots: &[Lot], today: &str) -> i64 {
    lots.iter()
        .filter(|l| l.until.as_deref().is_none_or(|u| u >= today))
        .map(|l| l.left)
        .sum()
}

/// What a customer can pay with today.
pub fn of(c: &Stored) -> ApiResult<i64> {
    let d: customers::Detail = c.detail()?;
    Ok(usable(&d.lots, &now_iso()[..10]))
}

/// Takes `amount` from the lots, what is gone first at first. What is left of `amount` when they do not hold it.
fn spend(lots: &mut Vec<Lot>, mut amount: i64) -> i64 {
    lots.sort_by_key(|l| l.until.clone().unwrap_or_else(|| "9999".into()));
    for l in lots.iter_mut() {
        let part = l.left.min(amount);
        l.left -= part;
        amount -= part;
    }
    lots.retain(|l| l.left > 0);
    amount
}

/// Saves the customer's lots and writes the line of the log.
async fn keep(
    tx: &mut Tx<'_>,
    c: &Stored,
    d: &mut customers::Detail,
    amount: i64,
    why: &Why<'_>,
    until: Option<String>,
) -> ApiResult<i64> {
    d.credit = d.lots.iter().map(|l| l.left).sum();
    let entry = Entry {
        id: new_id(),
        org_id: tx.org.to_owned(),
        customer: c.id().to_owned(),
        customer_name: s(c.values(), "name").to_owned(),
        kind: why.kind.to_owned(),
        amount,
        balance: d.credit,
        order: why.order.map(str::to_owned),
        note: why.note.to_owned(),
        until,
        by: tx.actor.email.clone(),
        at: DateTime::now(),
    };
    tx.insert(ENTRIES, own::write(&entry)?).await?;
    let mut values = c.values().clone();
    values.insert("credit".into(), money::major(d.credit));
    tx.save(customers::MODULE, c, &values, Some(d), Save::Figure)
        .await?;
    Ok(d.credit)
}

/// Takes away what was not used in time. Answers how much.
async fn expire(tx: &mut Tx<'_>, id: &str) -> ApiResult<i64> {
    let c = tx.live(customers::MODULE, id, customers::MISSING).await?;
    let mut d: customers::Detail = c.detail()?;
    let today = now_iso()[..10].to_owned();
    let gone = d.lots.iter().map(|l| l.left).sum::<i64>() - usable(&d.lots, &today);
    if gone > 0 {
        d.lots
            .retain(|l| l.until.as_deref().is_none_or(|u| u >= today.as_str()));
        let why = Why {
            kind: "expired",
            note: "Not used in time",
            ..Why::default()
        };
        keep(tx, &c, &mut d, -gone, &why, None).await?;
    }
    Ok(gone)
}

/// Gives a customer credit until a day (None: for ever). Answers the new balance.
pub async fn give(
    tx: &mut Tx<'_>,
    id: &str,
    amount: i64,
    why: &Why<'_>,
    until: Option<String>,
) -> ApiResult<i64> {
    let c = tx.live(customers::MODULE, id, customers::MISSING).await?;
    let mut d: customers::Detail = c.detail()?;
    if d.credit.saturating_add(amount) > money::MAX {
        return Err(bad_field(
            "amount",
            "This is more credit than one customer can have.",
        ));
    }
    match d.lots.iter_mut().find(|l| l.until == until) {
        Some(l) => l.left += amount,
        None => d.lots.push(Lot {
            left: amount,
            until: until.clone(),
        }),
    }
    keep(tx, &c, &mut d, amount, why, until).await
}

/// Takes credit from a customer, never more than there is. Answers the new balance.
pub async fn take(tx: &mut Tx<'_>, id: &str, amount: i64, why: &Why<'_>) -> ApiResult<i64> {
    expire(tx, id).await?;
    let c = tx.live(customers::MODULE, id, customers::MISSING).await?;
    let mut d: customers::Detail = c.detail()?;
    if spend(&mut d.lots, amount) > 0 {
        return Err(too_much(&c, tx));
    }
    keep(tx, &c, &mut d, -amount, why, None).await
}

/// Says how much credit there is.
pub fn too_much(c: &Stored, tx: &Tx<'_>) -> ApiError {
    let there = money::shown(of(c).unwrap_or(0), &tx.records.currency(tx.org));
    bad_field("credit", format!("There is {there} of store credit."))
}

/// The day credit that is given today is gone.
pub fn until(settings: &Settings) -> Option<String> {
    (settings.credit.days > 0).then(|| day_in(settings.credit.days))
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Adjust {
    /// The customer's record id.
    pub customer: String,
    pub amount: Money,
    /// Take it away instead of giving it.
    pub take: bool,
    /// Why, for the log.
    pub note: String,
    /// The last day it can be used, like 2026-12-31. Left out: as the shop settings say.
    pub until: Option<String>,
}

/// Gives or takes credit by hand.
pub async fn adjust(
    records: &Records,
    org: &str,
    input: &Adjust,
    actor: &Actor,
) -> ApiResult<Value> {
    if input.amount.0 == 0 {
        return Err(bad_field("amount", "Enter an amount above 0."));
    }
    let note = clean(&input.note, 500, "note")?;
    if note.is_empty() {
        return Err(bad_field("note", "Say why the credit changes."));
    }
    let last = match input.until.as_deref().filter(|u| !u.is_empty()) {
        Some(u) => Some(day(u)?),
        None => until(&Settings::of(records, org).await?),
    };
    let why = Why {
        kind: if input.take { "taken" } else { "given" },
        note: &note,
        ..Why::default()
    };
    let balance = in_tx!(records, org, actor, |tx| {
        if input.take {
            take(tx, &input.customer, input.amount.0, &why).await
        } else {
            give(tx, &input.customer, input.amount.0, &why, last.clone()).await
        }
    })?;
    Ok(json!({ "customer": input.customer, "credit": money::major(balance) }))
}

/// A day from today on.
fn day(text: &str) -> ApiResult<String> {
    if portal_engine::values::is_date(text) && text >= day_in(0).as_str() {
        Ok(text.to_owned())
    } else {
        Err(bad_field("until", "Choose a day from today on."))
    }
}

/// The log with its figures: what customers have, and what moved in the last 30 days.
pub async fn list(records: &Records, org: &str, q: &Find) -> ApiResult<Value> {
    let mut filter = doc! { "orgId": org };
    if let Some(kind) = q.status(&KINDS)? {
        filter.insert("kind", kind);
    }
    if !q.customer.is_empty() {
        filter.insert("customer", &q.customer);
    }
    q.words(&mut filter, &["customerName", "order", "note"]);
    let newest = doc! { "at": -1, "_id": 1 };
    let (entries, total) = q.of::<Entry>(records, ENTRIES, filter, newest).await?;
    let held = rows(records, customers::MODULE, vec![
        doc! { "$match": { "orgId": org, "deletedAt": Bson::Null, "detail.credit": { "$gt": 0_i64 } } },
        doc! { "$group": { "_id": Bson::Null, "credit": { "$sum": "$detail.credit" }, "holders": { "$sum": 1_i64 } } },
    ])
    .await?;
    let since = crate::util::from_now(-30 * 86_400_000);
    let moved = rows(
        records,
        ENTRIES,
        vec![
            doc! { "$match": { "orgId": org, "at": { "$gte": since } } },
            doc! { "$group": { "_id": "$kind", "amount": { "$sum": "$amount" } } },
        ],
    )
    .await?;
    let empty = Document::new();
    let held = held.first().unwrap_or(&empty);
    let moved: serde_json::Map<String, Value> = moved
        .iter()
        .map(|d| {
            let kind = d.get_str("_id").unwrap_or_default().to_owned();
            (kind, signed(whole(d, "amount")))
        })
        .collect();
    Ok(json!({
        "items": entries.iter().map(Entry::json).collect::<Vec<_>>(), "total": total,
        "outstanding": money::major(whole(held, "credit")), "holders": whole(held, "holders"), "moved": moved,
    }))
}

/// Takes away, on a clock, what was not used in time.
pub async fn sweep(records: Records) -> Result<(), String> {
    let today = now_iso()[..10].to_owned();
    let late = doc! { "deletedAt": Bson::Null, "detail.lots.until": { "$lt": &today } };
    let found = crate::own::some(&records, customers::MODULE, late, 1000)
        .await
        .map_err(|e| e.message)?;
    let clock = Actor::person(CLOCK);
    let mut failed = None;
    for c in found {
        let (Ok(org), Ok(id)) = (c.get_str("orgId"), c.get_str("_id")) else {
            continue;
        };
        let done: ApiResult<i64> =
            async { in_tx!(&records, org, &clock, |tx| expire(tx, id).await) }.await;
        if let Err(e) = done {
            failed = Some(format!("{org}: {}", e.message));
        }
    }
    failed.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spends_what_is_gone_first_at_first() {
        let lot = |left, until: Option<&str>| Lot {
            left,
            until: until.map(str::to_owned),
        };
        let mut lots = vec![
            lot(100, None),
            lot(50, Some("2026-03-01")),
            lot(30, Some("2026-02-01")),
        ];
        assert_eq!(usable(&lots, "2026-02-02"), 150);
        assert_eq!(usable(&lots, "2026-01-01"), 180);
        assert_eq!(spend(&mut lots, 60), 0);
        assert_eq!(lots, [lot(20, Some("2026-03-01")), lot(100, None)]);
        assert_eq!(spend(&mut lots, 130), 10);
        assert!(lots.is_empty());
        assert_eq!(
            (signed(-500), signed(-505), signed(5)),
            (json!(-5), json!(-5.05), json!(0.05))
        );
    }

    #[test]
    fn credit_ends_on_a_day_to_come() {
        assert!(day(&day_in(0)).is_ok() && day("2999-12-31").is_ok());
        assert!(day("2020-01-01").is_err() && day("soon").is_err());
        assert_eq!(until(&Settings::default()), None);
    }
}
