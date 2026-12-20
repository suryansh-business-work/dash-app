//! The log of online payments for the shop's own people, and the clock that looks after the open ones.

use super::{COLL, HOUR, MINUTE, MISSING, OPEN, ORIGINAL, Try, close, find, one};
use crate::credit::CLOCK;
use crate::in_tx;
use crate::money;
use crate::orders::{self, Detail, steps};
use crate::own::{self, Find, read};
use crate::settings::{Refunds, Settings};
use crate::tx::{Stored, Tx};
use crate::util::{conflict, iso, now_ms};
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use serde_json::{Value, json};

/// What the list can be narrowed to.
const STATUSES: [&str; 6] = [
    "open",
    "paid",
    "failed",
    "review",
    "refunds",
    "refund-failed",
];
/// The most that one run of the clock handles for an organization.
const BATCH: i64 = 200;
/// The last word of the gateway is waited for this long after a page is over.
const GRACE: i64 = 5 * MINUTE;

impl Try {
    /// As the shop's people see it: amounts in whole units.
    pub fn json(&self) -> Value {
        let at = |ms: i64| (ms > 0).then(|| iso(DateTime::from_millis(ms)));
        json!({
            "id": self.id, "kind": self.kind, "order": self.order, "orderNumber": self.order_number,
            "name": self.name, "email": self.email, "amount": money::major(self.amount), "currency": self.currency,
            "status": self.status, "provider": self.provider, "payment": self.payment, "refund": self.refund,
            "method": self.method, "error": self.error, "back": money::major(self.back), "return": self.returned,
            "events": self.events, "createdAt": at(self.created_at), "updatedAt": at(self.updated_at),
            "endsAt": at(self.ends_at).filter(|_| self.kind == "payment"),
            "canAsk": self.waits(), "canRetry": self.kind == "refund" && self.status == "failed",
        })
    }

    /// The gateway has not said its last word.
    fn waits(&self) -> bool {
        let sent = ["waiting", "processing"].contains(&self.status.as_str());
        self.open() || (self.kind == "refund" && sent)
    }
}

/// Every try, the newest first, with how many of them need a look.
pub async fn list(records: &Records, org: &str, q: &Find) -> ApiResult<Value> {
    let with = |status: &str| match status {
        "open" => doc! { "orgId": org, "kind": "payment", "status": { "$in": OPEN.to_vec() } },
        "failed" => {
            doc! { "orgId": org, "kind": "payment", "status": { "$in": ["failed", "ended"] } }
        }
        "refunds" => doc! { "orgId": org, "kind": "refund" },
        "refund-failed" => doc! { "orgId": org, "kind": "refund", "status": "failed" },
        other => doc! { "orgId": org, "kind": "payment", "status": other },
    };
    let mut filter = match q.status(&STATUSES)? {
        Some(status) => with(status),
        None => doc! { "orgId": org },
    };
    let words = ["orderNumber", "name", "email", "payment", "refund"];
    q.words(&mut filter, &words);
    let sort = doc! { "createdAt": -1, "_id": 1 };
    let (items, total) = q.of::<Try>(records, COLL, filter, sort).await?;
    let all = records.db.collection::<Document>(COLL);
    let settings = Settings::of(records, org).await?;
    Ok(json!({
        "items": items.iter().map(Try::json).collect::<Vec<_>>(), "total": total,
        "open": all.count_documents(with("open")).await?, "review": all.count_documents(with("review")).await?,
        "refundFailed": all.count_documents(with("refund-failed")).await?, "on": settings.online.on,
    }))
}

pub async fn view(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    Ok(one(records, org, id).await?.json())
}

/// The tries of an order, and the most (minor units) that can go back through the gateway in one refund.
pub async fn of_order(
    records: &Records,
    org: &str,
    order: &str,
    d: &Detail,
    settings: &Settings,
) -> ApiResult<(Value, i64)> {
    let filter = doc! { "orgId": org, "order": order };
    let q = Find {
        page_size: Some(100),
        ..Find::default()
    };
    let sort = doc! { "createdAt": 1 };
    let (all, _) = q.of::<Try>(records, COLL, filter, sort).await?;
    let most = match settings.online.refunds {
        Refunds::Off => 0,
        _ => all.iter().map(Try::left).max().unwrap_or(0),
    };
    let shown = all.iter().map(Try::json).collect::<Vec<_>>();
    Ok((json!(shown), most.min(d.refundable(ORIGINAL))))
}

/// Asks the gateway how it stands. Not more than every ten seconds: somebody may press a button many times.
pub async fn ask_again(records: &Records, org: &str, id: &str, by: &Actor) -> ApiResult<Value> {
    let t: ApiResult<Try> = in_tx!(records, org, by, |tx| {
        let found = find(tx, doc! { "_id": id }).await?;
        let mut t = found.ok_or_else(|| ApiError::not_found(MISSING))?;
        if !t.waits() {
            return Err(conflict("The gateway has said its last word about this."));
        }
        if t.asked_at < now_ms() - 10_000 {
            again(tx, &mut t).await?;
        }
        Ok(t)
    });
    Ok(t?.json())
}

/// The same for the open page of an order, when a shopper comes back from it.
pub async fn ask_about(records: &Records, org: &str, order: &str, by: &Actor) -> ApiResult<()> {
    let open = doc! { "orgId": org, "live": order };
    for d in own::some(records, COLL, open, 1).await? {
        let t: Try = read(d)?;
        quietly(ask_again(records, org, &t.id, by).await)?;
    }
    Ok(())
}

async fn again(tx: &mut Tx<'_>, t: &mut Try) -> ApiResult<()> {
    let paid = match &t.of {
        Some(of) => find(tx, doc! { "_id": of }).await?.and_then(|p| p.payment),
        None => None,
    };
    t.send(tx, paid.as_deref()).await?;
    t.save(tx).await
}

/// Looks, on a clock, after what is open: asks about what got no answer, closes what is over and gives the products of
/// orders back that nobody paid.
pub async fn sweep(records: Records) -> Result<(), String> {
    own::every_shop(&records, |r, org| Box::pin(run(r, org))).await
}

async fn run(records: &Records, org: &str) -> ApiResult<()> {
    let clock = Actor::person(CLOCK);
    let now = now_ms();
    let before = |ms: i64| doc! { "$lt": now - ms };
    // No answer yet; a page that is over and was not asked about since; a refund that is on its way for long.
    let ask = doc! { "orgId": org, "$or": [
        { "kind": "payment", "status": "waiting", "askedAt": before(2 * MINUTE) },
        { "kind": "payment", "status": "authorised", "askedAt": before(10 * MINUTE) },
        { "kind": "payment", "status": "open", "endsAt": { "$lt": now }, "$expr": { "$lt": ["$askedAt", "$endsAt"] } },
        { "kind": "refund", "status": { "$in": ["waiting", "processing"] }, "askedAt": before(HOUR) },
    ] };
    for d in own::some(records, COLL, ask, BATCH).await? {
        let t: Try = read(d)?;
        quietly(ask_again(records, org, &t.id, &clock).await)?;
    }
    let over = doc! { "orgId": org, "kind": "payment", "status": { "$in": ["waiting", "open"] }, "endsAt": before(2 * GRACE) };
    for d in own::some(records, COLL, over, BATCH).await? {
        let t: Try = read(d)?;
        let closed: ApiResult<()> = in_tx!(records, org, &clock, |tx| close(tx, &t.order).await);
        closed?;
    }
    unpaid(records, org, &clock).await
}

/// Cancels the orders that waited for an online payment in vain. Money that is reserved at the gateway is waited for.
async fn unpaid(records: &Records, org: &str, clock: &Actor) -> ApiResult<()> {
    let late = doc! {
        "orgId": org, "deletedAt": Bson::Null, "detail.quiet": true, "values.status": "pending",
        "detail.payUntil": { "$lt": now_ms() - GRACE },
    };
    for o in own::some(records, orders::MODULE, late, BATCH).await? {
        let o = Stored::new(o);
        let reserved = doc! { "orgId": org, "live": o.id(), "status": "authorised", "endsAt": { "$gt": now_ms() - HOUR } };
        if !own::some(records, COLL, reserved, 1).await?.is_empty() {
            continue;
        }
        quietly(steps::not_paid(records, org, &o, clock).await)?;
    }
    Ok(())
}

/// What somebody else did in the same moment is no mistake.
fn quietly<T>(done: ApiResult<T>) -> ApiResult<()> {
    match done {
        Err(e) if e.status.is_server_error() => Err(e),
        _ => Ok(()),
    }
}
