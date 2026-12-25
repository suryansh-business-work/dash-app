//! The desk of gift card orders: the cards bought, given or printed together, as one order with its buyer, what it
//! cost, whether it is paid and how its cards reach their people: by email (a code goes out, now or on its day) or on
//! paper (printed by the shop, working once sold). An order's emailed cards can be sent again at once, each with a new
//! code.

use super::{COLL, Card, Event, TOGETHER, keep, send};
use crate::in_tx;
use crate::money;
use crate::own::{Find, read, write};
use crate::parcels::gift;
use crate::settings::Settings;
use crate::tx::Tx;
use crate::util::{conflict, iso, now_iso};
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use serde_json::{Map, Value, json};

/// How an order stands: waiting for its money, emails waiting for their day, every email sent, printed cards not sold
/// yet, sold on paper, cancelled, or cards that stand differently.
pub const STATUSES: [&str; 7] = [
    "waiting",
    "scheduled",
    "sent",
    "printed",
    "sold",
    "cancelled",
    "mixed",
];
/// The most cards the desk reads at once.
const MOST: i64 = 20_000;

/// How a card reaches its person: `email`, or `print` for a card on paper.
fn delivery(c: &Card) -> &'static str {
    if c.to_email.is_empty() {
        "print"
    } else {
        "email"
    }
}

/// Where the delivery of one card is.
fn delivered(c: &Card) -> &'static str {
    match (delivery(c), c.shown()) {
        (_, "waiting") => "waiting",
        (_, "cancelled") => "cancelled",
        ("email", "scheduled") => "scheduled",
        ("print", "printed") => "printed",
        ("print", _) => "sold",
        _ => "sent",
    }
}

fn card_json(c: &Card) -> Value {
    let mut j = c.json();
    j["delivery"] = json!(delivery(c));
    j["delivered"] = json!(delivered(c));
    j
}

/// One order of cards, with the cards of it oldest first.
struct Order(Vec<Card>);

impl Order {
    fn first(&self) -> &Card {
        &self.0[0]
    }

    fn status(&self) -> &'static str {
        let mut all = self.0.iter().map(delivered);
        let one = all.next().unwrap_or("mixed");
        if all.all(|s| s == one) { one } else { "mixed" }
    }

    fn delivery(&self) -> &'static str {
        let one = delivery(self.first());
        if self.0.iter().all(|c| delivery(c) == one) {
            one
        } else {
            "mixed"
        }
    }

    fn json(&self) -> Value {
        let c = self.first();
        let to: Vec<&str> = self
            .0
            .iter()
            .map(|c| {
                if c.to_name.is_empty() {
                    c.to_email.as_str()
                } else {
                    c.to_name.as_str()
                }
            })
            .filter(|t| !t.is_empty())
            .collect();
        json!({
            "id": c.purchase, "purchase": c.purchase, "createdAt": iso(c.created_at), "fromName": c.from_name, "fromEmail": c.from_email,
            "cards": self.0.len(), "amount": money::major(self.0.iter().map(|c| c.amount).sum()),
            "paid": self.0.iter().any(|c| c.method.is_some()), "method": c.method, "delivery": self.delivery(), "status": self.status(),
            "sendOn": c.send_on, "to": to.join(", "),
        })
    }

    fn matches(&self, q: &str) -> bool {
        let q = q.trim().to_lowercase();
        q.is_empty()
            || self.0.iter().any(|c| {
                [
                    &c.purchase,
                    &c.number,
                    &c.from_name,
                    &c.from_email,
                    &c.to_name,
                    &c.to_email,
                ]
                .iter()
                .any(|t| t.to_lowercase().contains(&q))
            })
    }
}

/// The cards on paper of one order, as far as sending them goes.
#[derive(Debug, Default)]
pub struct Paper {
    /// Those that were sold and can still be used.
    pub count: i64,
    /// What they are worth together, minor units.
    pub worth: i64,
    /// One of them was not paid yet.
    pub unsold: bool,
}

impl Paper {
    fn of(cards: &[Card]) -> Self {
        let mut out = Self::default();
        for c in cards.iter().filter(|c| delivery(c) == "print") {
            match c.shown() {
                "printed" => out.unsold = true,
                "active" => {
                    out.count += 1;
                    out.worth += c.amount;
                }
                _ => {}
            }
        }
        out
    }
}

const GONE: &str = "There is no such gift card order.";

/// The cards on paper of an order, inside a transaction.
pub async fn paper(tx: &mut Tx<'_>, purchase: &str) -> ApiResult<Paper> {
    let all = doc! { "orgId": tx.org, "purchase": purchase };
    let found = tx.find(COLL, all, doc! { "_id": 1 }, TOGETHER).await?;
    if found.is_empty() {
        return Err(ApiError::not_found(GONE));
    }
    let cards: Vec<Card> = found.into_iter().map(read).collect::<ApiResult<_>>()?;
    Ok(Paper::of(&cards))
}

/// Writes into the history of every card on paper of an order that is not cancelled.
pub async fn say(tx: &mut Tx<'_>, purchase: &str, text: &str) -> ApiResult<()> {
    let event = Event {
        at: now_iso(),
        by: tx.actor.email.clone(),
        text: text.to_owned(),
    };
    let event = write(&event)?;
    let all = doc! { "orgId": tx.org, "purchase": purchase, "toEmail": "", "status": { "$ne": "cancelled" } };
    for c in tx.find(COLL, all, doc! { "_id": 1 }, TOGETHER).await? {
        let one = doc! { "_id": c.get_str("_id").unwrap_or_default(), "orgId": tx.org };
        tx.update(COLL, one, doc! { "$push": { "events": event.clone() } })
            .await?;
    }
    Ok(())
}

/// Every order, newest first.
async fn orders(records: &Records, org: &str, purchase: Option<&str>) -> ApiResult<Vec<Order>> {
    let mut filter = doc! { "orgId": org };
    if let Some(p) = purchase {
        filter.insert("purchase", p);
    }
    let found = records
        .db
        .collection::<mongodb::bson::Document>(COLL)
        .find(filter)
        .sort(doc! { "createdAt": -1, "number": 1 })
        .limit(MOST)
        .await?;
    let docs: Vec<mongodb::bson::Document> = futures::TryStreamExt::try_collect(found).await?;
    let mut out: Vec<Order> = Vec::new();
    let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for d in docs {
        let c: Card = read(d)?;
        if let Some(i) = at.get(&c.purchase) {
            out[*i].0.push(c);
        } else {
            at.insert(c.purchase.clone(), out.len());
            out.push(Order(vec![c]));
        }
    }
    for o in &mut out {
        o.0.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then(a.number.len().cmp(&b.number.len()))
                .then(a.number.cmp(&b.number))
        });
    }
    Ok(out)
}

/// The orders of one status (all when empty), newest first, with how many each status has.
pub async fn list(records: &Records, org: &str, q: &Find) -> ApiResult<Value> {
    let status = q.status(&STATUSES)?;
    let all = orders(records, org, None).await?;
    let mut counts = Map::new();
    for s in STATUSES {
        counts.insert(
            s.into(),
            json!(all.iter().filter(|o| o.status() == s).count()),
        );
    }
    let wanted: Vec<&Order> = all
        .iter()
        .filter(|o| status.is_none_or(|s| o.status() == s) && o.matches(&q.q))
        .collect();
    let size = q.page_size.unwrap_or(25).clamp(1, 100);
    let skip = (q.page.unwrap_or(1).clamp(1, 100_000) - 1) * size;
    let items: Vec<Value> = wanted
        .iter()
        .skip(usize::try_from(skip).unwrap_or(0))
        .take(usize::try_from(size).unwrap_or(25))
        .map(|o| o.json())
        .collect();
    Ok(json!({ "items": items, "total": wanted.len(), "counts": counts }))
}

/// One order with its cards.
pub async fn view(records: &Records, org: &str, purchase: &str) -> ApiResult<Value> {
    let found = orders(records, org, Some(purchase)).await?;
    let o = found.first().ok_or_else(|| ApiError::not_found(GONE))?;
    let mut out = o.json();
    out["items"] = o.0.iter().map(card_json).collect();
    out["canResend"] = json!(
        o.0.iter()
            .any(|c| delivery(c) == "email" && c.shown() == "active")
    );
    // Only cards on paper go with a courier.
    out["parcel"] = if o.0.iter().any(|c| delivery(c) == "print") {
        gift::view(records, org, purchase, &Paper::of(&o.0)).await?
    } else {
        Value::Null
    };
    Ok(out)
}

/// Emails every card of the order that is sent and can still be used again, each with a new code; the old codes stop
/// working.
pub async fn resend(
    records: &Records,
    org: &str,
    purchase: &str,
    actor: &Actor,
) -> ApiResult<Value> {
    let settings = Settings::of(records, org).await?;
    let done: ApiResult<usize> = in_tx!(records, org, actor, |tx| {
        let all = doc! { "orgId": org, "purchase": purchase };
        let found = tx.find(COLL, all, doc! { "_id": 1 }, TOGETHER).await?;
        if found.is_empty() {
            return Err(ApiError::not_found(GONE));
        }
        let mut sent = 0;
        for d in found {
            let mut c: Card = read(d)?;
            if delivery(&c) != "email" || c.shown() != "active" {
                continue;
            }
            send(tx, &settings, &mut c).await?;
            keep(tx, &c, "active").await?;
            sent += 1;
        }
        if sent == 0 {
            return Err(conflict(
                "No card of this order was emailed and can still be used.",
            ));
        }
        Ok(sent)
    });
    let mut out = view(records, org, purchase).await?;
    out["resent"] = json!(done?);
    Ok(out)
}
