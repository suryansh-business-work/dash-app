//! Packages bought in the customer app. A purchase is written down, paid on a page of the organization's payment gateway
//! ([`portal_engine::checkout`]), and becomes a month of the package once the money is there: from today, or from the day
//! after the package the customer has now. A package bought in the app never renews by itself: each month is paid first.

use crate::kit::{Get, conflict, find, locked, missing, must, now_ms, patch, vals};
use crate::public::CUSTOMER;
use crate::subs::{self, Month};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::calendar::add_days;
use portal_engine::checkout::{self, Ask};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Value, json};

pub const COLL: &str = "_laundry_purchases";
/// A purchase not paid yet is taken up again for this long.
const SAME_MS: i64 = 30 * 60_000;
/// How long the clock looks for money that came for a purchase.
const LOOK_MS: i64 = 7 * 86_400_000;

pub fn sold(plan: &RecordView) -> bool {
    let on = !plan.values.contains_key("active") || plan.yes("active");
    on && plan.deleted_at.is_none() && plan.f("price") > 0.0
}

/// The packages of a customer that are not over, by their first day.
pub async fn packages(
    records: &Records,
    org: &str,
    customer: &str,
    today: &str,
) -> ApiResult<Vec<RecordView>> {
    let mut all = find(
        records,
        org,
        "subscriptions",
        json!({ "customer": customer }),
    )
    .await?;
    all.retain(|s| matches!(s.s("status"), "active" | "used-up") && s.s("end") >= today);
    all.sort_by(|a, b| a.s("start").cmp(b.s("start")));
    Ok(all)
}

/// The first day of a package bought now. One that is used up makes place at once.
pub fn first_day(packages: &[RecordView], today: &str) -> String {
    let last = packages.iter().filter(|s| !over(s, today));
    let last = last.map(|s| s.s("end")).max();
    last.map_or_else(|| today.to_owned(), |end| add_days(end, 1))
}

/// Nothing is left of the package of today.
fn over(s: &RecordView, today: &str) -> bool {
    s.s("status") == "used-up" && s.s("start") <= today
}

/// Writes a purchase down and asks for its page. Answers the purchase's id.
pub async fn begin(records: &Records, org: &str, c: &RecordView, plan: &str) -> ApiResult<String> {
    let plan = must(records, org, "plans", plan).await?;
    if !sold(&plan) {
        return Err(conflict("This package is not sold in the app."));
    }
    let price = plan.f("price");
    let coll = records.db.collection::<Document>(COLL);
    let same = doc! {
        "orgId": org, "customer": &c.id, "plan": &plan.id, "price": price, "done": false, "at": { "$gt": now_ms() - SAME_MS },
    };
    let open = coll.find_one(same).sort(doc! { "at": -1 }).await?;
    let mut id = open.map_or_else(String::new, |p| {
        p.get_str("_id").unwrap_or_default().to_owned()
    });
    let page = checkout::page(records, org, &id).await?;
    // Paid already: its package is on the way, and this is another one.
    if id.is_empty()
        || page.is_some_and(|p| matches!(p["status"].as_str(), Some("paid" | "review")))
    {
        id = uuid::Uuid::new_v4().simple().to_string();
        let row = doc! {
            "_id": &id, "orgId": org, "customer": &c.id, "plan": &plan.id, "price": price, "at": now_ms(), "done": false,
        };
        coll.insert_one(row).await?;
    }
    let ask = Ask {
        about: &id,
        reference: &format!("PKG-{}", id[..8].to_uppercase()),
        title: plan.s("name"),
        name: c.s("name"),
        phone: c.s("phone"),
        email: c.s("email"),
        back: &crate::public::paid_page(org),
        amount: price,
    };
    checkout::ask(records, org, CUSTOMER, ask).await?;
    Ok(id)
}

/// A purchase of this customer as its screen shows it: the package's name, the price, and how the payment stands.
pub async fn state(records: &Records, org: &str, c: &RecordView, id: &str) -> ApiResult<Value> {
    let mine = doc! { "_id": id, "orgId": org, "customer": &c.id };
    let coll = records.db.collection::<Document>(COLL);
    let p = coll.find_one(mine).await?;
    let p = p.ok_or_else(|| missing("The purchase"))?;
    let page = checkout::ready(records, org, id).await?;
    let plan = records
        .get(org, "plans", p.get_str("plan").unwrap_or_default())
        .await?;
    Ok(json!({
        "plan": plan.map_or_else(String::new, |x| x.s("name").to_owned()), "price": p.get_f64("price").unwrap_or(0.0),
        "page": page.unwrap_or_else(|| json!({ "status": "ended", "url": "" })),
    }))
}

/// What Integrations says about the page or the money of a purchase.
pub async fn heard(records: &Records, ev: &Envelope) -> Result<(), String> {
    match checkout::heard(records, ev).await? {
        Some(p) => fulfil(records, &ev.org_id, &p.about)
            .await
            .map_err(|e| e.message),
        None => Ok(()),
    }
}

/// Gives the customer what they paid for, once.
async fn fulfil(records: &Records, org: &str, id: &str) -> ApiResult<()> {
    let coll = records.db.collection::<Document>(COLL);
    let one = doc! { "_id": id, "orgId": org };
    let Some(p) = coll.find_one(one.clone()).await? else {
        return Ok(());
    };
    let of = |k: &str| p.get_str(k).unwrap_or_default();
    let who = Actor::person(CUSTOMER);
    let source = format!("{COLL}:{id}");
    let work = async {
        let made = doc! { "orgId": org, "source": &source };
        let there = records.coll("subscriptions").find_one(made).await?;
        if there.is_none() {
            let c = must(records, org, "customers", of("customer")).await?;
            let plan = must(records, org, "plans", of("plan")).await?;
            let today = records.today(org).await;
            let now = packages(records, org, &c.id, &today).await?;
            let start = first_day(&now, &today);
            for s in &now {
                // The paid month takes the place of the one that would have come by itself.
                let change = if over(s, &today) {
                    json!({ "status": "ended", "autoRenew": false })
                } else if s.yes("autoRenew") {
                    json!({ "autoRenew": false })
                } else {
                    continue;
                };
                patch(records, org, "subscriptions", &s.id, &vals(change), &who).await?;
            }
            let month = Month {
                start: &start,
                carried: 0.0,
                renew: false,
                bought: Some((source.clone(), p.get_f64("price").unwrap_or(0.0))),
            };
            subs::make(records, org, &c, &plan, &month, &who).await?;
        }
        coll.update_one(one, doc! { "$set": { "done": true } })
            .await?;
        Ok(())
    };
    locked(records, org, &format!("package:{}", of("customer")), work).await
}

/// Purchases whose money came while their package could not be made.
pub async fn finish(records: &Records, org: &str) -> ApiResult<()> {
    let open = doc! { "orgId": org, "done": false, "at": { "$gt": now_ms() - LOOK_MS } };
    let coll = records.db.collection::<Document>(COLL);
    let open: Vec<Document> = coll.find(open).await?.try_collect().await?;
    for p in open {
        let id = p.get_str("_id").unwrap_or_default();
        let page = checkout::page(records, org, id).await?;
        if page.is_some_and(|p| p["status"] == "paid") {
            fulfil(records, org, id).await?;
        }
    }
    Ok(())
}

/// The customer's own package no longer renews by itself.
pub async fn stop(records: &Records, org: &str, c: &RecordView, id: &str) -> ApiResult<()> {
    let s = must(records, org, "subscriptions", id).await?;
    if s.s("customer") != c.id {
        return Err(missing("The package"));
    }
    let who = Actor::person(CUSTOMER);
    let off = vals(json!({ "autoRenew": false }));
    patch(records, org, "subscriptions", id, &off, &who).await?;
    Ok(())
}
