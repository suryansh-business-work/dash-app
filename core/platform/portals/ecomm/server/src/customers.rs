//! Customers of the shop, what they bought, their addresses and their loyalty points. Points change only here, together with a line in
//! the log, and never go below zero.

use crate::activity;
use crate::bags;
use crate::credit;
use crate::in_tx;
use crate::money;
use crate::orders::Address;
use crate::own::{Find, rows, whole};
use crate::passwords;
use crate::settings::Settings;
use crate::tx::{self, Save, Stored, Tx, checked, same_version};
use crate::util::{Values, bad_field, clean, conflict, day_in, from_now, int, opt, s};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, Records};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const MODULE: &str = "customers";
pub const MISSING: &str = "No such customer.";
const POINTS: &str = "loyalty-entries";
const EDITABLE: [&str; 12] = [
    "name",
    "email",
    "phone",
    "line1",
    "line2",
    "city",
    "region",
    "postalCode",
    "country",
    "tags",
    "note",
    "marketing",
];

/// Store credit that can be used until the same day.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lot {
    /// Minor units.
    pub left: i64,
    /// The last day, None for ever.
    pub until: Option<String>,
}

/// An address a customer keeps in their account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Saved {
    pub id: String,
    /// Home, Office.
    pub label: String,
    pub address: Address,
    /// The one the checkout starts with.
    pub main: bool,
}

/// What the shop keeps of a customer besides the plain fields.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Detail {
    /// All store credit, minor units: the sum of `lots`.
    pub credit: i64,
    pub lots: Vec<Lot>,
    pub addresses: Vec<Saved>,
    /// What friends type in to say who sent them.
    pub code: Option<String>,
    /// Their id in the Customers portal, once they signed in to the shop's app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Input {
    /// The version read before changing it.
    pub version: Option<i64>,
    /// name, email, phone, line1, line2, city, region, postalCode, country, tags, note, marketing (agreed to offers).
    pub values: Map<String, Value>,
}

/// The customer with this email, or this phone number when there is no email.
pub async fn known(tx: &mut Tx<'_>, email: &str, phone: &str) -> ApiResult<Option<Stored>> {
    let mut filter = doc! { "orgId": tx.org, "deletedAt": Bson::Null };
    if !email.is_empty() {
        filter.insert("values.email", email);
    } else if !phone.is_empty() {
        filter.insert("values.phone", phone);
    } else {
        return Ok(None);
    }
    Ok(tx.find_one(MODULE, filter).await?.map(Stored::new))
}

pub async fn save(
    records: &Records,
    org: &str,
    id: Option<&str>,
    input: &Input,
    actor: &Actor,
) -> ApiResult<Stored> {
    if let Some(k) = input
        .values
        .keys()
        .find(|k| !EDITABLE.contains(&k.as_str()))
    {
        return Err(bad_field(
            k,
            "The shop works this out; it cannot be set here.",
        ));
    }
    in_tx!(records, org, actor, |tx| {
        let before = match id {
            Some(id) => Some(tx.live(MODULE, id, MISSING).await?),
            None => None,
        };
        if let Some(b) = &before {
            same_version(b, input.version)?;
        }
        let mut values = before
            .as_ref()
            .map(|b| b.values().clone())
            .unwrap_or_default();
        values.extend(input.values.clone());
        let mut values = checked(records, org, MODULE, &values)?;
        let email = s(&values, "email").to_lowercase();
        if !email.is_empty() {
            let other = known(tx, &email, "").await?;
            if other.is_some_and(|o| Some(o.id()) != id) {
                return Err(bad_field(
                    "email",
                    "Another customer already uses this email.",
                ));
            }
            values.insert("email".into(), json!(email));
        }
        match &before {
            Some(b) => {
                tx.save::<Value>(MODULE, b, &values, None, Save::Change)
                    .await
            }
            None => tx.create::<Value>(MODULE, &values, None, true).await,
        }
    })
}

/// Deletes a customer who never ordered.
pub async fn delete(records: &Records, org: &str, id: &str, actor: &Actor) -> ApiResult<()> {
    in_tx!(records, org, actor, |tx| {
        let c = tx.live(MODULE, id, MISSING).await?;
        if !tx
            .all("orders", doc! { "values.customer": id })
            .await?
            .is_empty()
        {
            return Err(conflict(
                "This customer has orders, so their record stays with them.",
            ));
        }
        if c.detail::<Detail>()?.credit > 0 {
            return Err(conflict("This customer still has store credit."));
        }
        bags::forget(tx, id).await?;
        passwords::forget(tx, id).await?;
        tx.delete(MODULE, &c).await
    })
}

/// Who buys: a known customer, or the details of someone who may be new.
#[derive(Debug, Clone, Default)]
pub struct Who<'a> {
    pub id: Option<&'a str>,
    pub name: &'a str,
    pub email: &'a str,
    pub phone: &'a str,
    /// `line1`, `city`, … for a new customer.
    pub address: Values,
}

/// The customer an order belongs to; someone new with an email or phone number is added. None for a passer-by.
pub async fn for_order(tx: &mut Tx<'_>, who: &Who<'_>) -> ApiResult<Option<Stored>> {
    if let Some(id) = who.id {
        let found = tx.maybe(MODULE, id).await?;
        return match found {
            Some(c) => Ok(Some(c)),
            None => Err(bad_field("customer", "Choose an existing customer.")),
        };
    }
    if let Some(c) = known(tx, who.email, who.phone).await? {
        return Ok(Some(c));
    }
    if who.email.is_empty() && who.phone.is_empty() {
        return Ok(None);
    }
    let mut v = who.address.clone();
    v.insert("name".into(), json!(who.name));
    v.insert("email".into(), json!(who.email));
    v.insert("phone".into(), json!(who.phone));
    Ok(Some(tx.create::<Value>(MODULE, &v, None, true).await?))
}

/// Counts a customer's orders again after one of them changed.
pub async fn recount(tx: &mut Tx<'_>, id: &str) -> ApiResult<()> {
    let Some(c) = tx.maybe(MODULE, id).await? else {
        return Ok(());
    };
    let orders = tx
        .all(
            "orders",
            doc! { "values.customer": id, "values.status": { "$ne": "cancelled" } },
        )
        .await?;
    let spent: i64 = orders
        .iter()
        .map(|o| {
            let of = |k| money::of(o.values().get(k)).unwrap_or(0);
            (of("total") - of("refunded")).max(0)
        })
        .sum();
    let mut values = c.values().clone();
    values.insert("orders".into(), json!(orders.len()));
    values.insert("spent".into(), money::major(spent));
    values.insert(
        "lastOrderAt".into(),
        json!(orders.first().map(|o| &o.view.created_at)),
    );
    tx.save::<Value>(MODULE, &c, &values, None, Save::Figure)
        .await?;
    Ok(())
}

/// Adds (or takes, with a minus) points and writes it down. Answers the new balance.
pub async fn points(
    tx: &mut Tx<'_>,
    id: &str,
    kind: &str,
    points: i64,
    order: Option<&str>,
    note: &str,
) -> ApiResult<i64> {
    let c = tx.live(MODULE, id, MISSING).await?;
    let balance = int(c.values(), "points") + points;
    if balance < 0 {
        return Err(conflict(format!(
            "{} has only {} points.",
            s(c.values(), "name"),
            int(c.values(), "points")
        )));
    }
    let mut v = Map::new();
    v.insert("customerName".into(), c.values()["name"].clone());
    v.insert("customer".into(), json!(id));
    v.insert("kind".into(), json!(kind));
    v.insert("points".into(), json!(points));
    v.insert("balance".into(), json!(balance));
    v.insert("orderNumber".into(), json!(order));
    v.insert("note".into(), json!(note));
    tx.create::<Value>(POINTS, &v, None, true).await?;
    let mut values = c.values().clone();
    values.insert("points".into(), json!(balance));
    tx.save::<Value>(MODULE, &c, &values, None, Save::Figure)
        .await?;
    Ok(balance)
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Adjust {
    /// The customer's record id.
    pub customer: String,
    /// Points to add, or to take with a minus.
    pub points: i64,
    /// Why, for the customer's points history.
    pub note: String,
}

/// Gives or takes points by hand.
pub async fn adjust(
    records: &Records,
    org: &str,
    input: &Adjust,
    actor: &Actor,
) -> ApiResult<Value> {
    if input.points == 0 || input.points.abs() > 1_000_000 {
        return Err(bad_field(
            "points",
            "Enter the points to add, or to take with a minus.",
        ));
    }
    let note = clean(&input.note, 500, "note")?;
    if note.is_empty() {
        return Err(bad_field("note", "Say why the points change."));
    }
    let balance = in_tx!(records, org, actor, |tx| {
        points(tx, &input.customer, "adjusted", input.points, None, &note).await
    })?;
    Ok(json!({ "customer": input.customer, "points": balance }))
}

/// The newest records of `module` that belong to a customer.
async fn latest(
    records: &Records,
    org: &str,
    module: &str,
    matching: Document,
) -> ApiResult<Vec<Value>> {
    let mut filter = doc! { "orgId": org, "deletedAt": Bson::Null };
    filter.extend(matching);
    let docs: Vec<Document> = records
        .coll(module)
        .find(filter)
        .sort(doc! { "createdAt": -1 })
        .limit(50)
        .await?
        .try_collect()
        .await?;
    Ok(docs
        .into_iter()
        .map(|d| Stored::new(d).view.json())
        .collect())
}

/// A customer as their page shows them: the record, orders, returns, reviews and points.
pub async fn view(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let c = tx::read(records, org, MODULE, id, MISSING).await?;
    let settings = Settings::of(records, org).await?;
    let orders = latest(records, org, "orders", doc! { "values.customer": id }).await?;
    let numbers: Vec<&str> = orders.iter().filter_map(|o| o["id"].as_str()).collect();
    let returns = latest(
        records,
        org,
        "returns",
        doc! { "values.order": { "$in": numbers } },
    )
    .await?;
    let reviews = match opt(c.values(), "email") {
        Some(email) => latest(records, org, "reviews", doc! { "values.email": email }).await?,
        None => Vec::new(),
    };
    let d: Detail = c.detail()?;
    let theirs = Find {
        customer: id.to_owned(),
        page_size: Some(50),
        ..Find::default()
    };
    Ok(json!({
        "record": c.view.json(),
        "credit": money::major(credit::of(&c)?),
        "creditLog": credit::list(records, org, &theirs).await?["items"],
        "addresses": d.addresses,
        "orders": orders,
        "returns": returns,
        "reviews": reviews,
        "points": latest(records, org, POINTS, doc! { "values.customer": id }).await?,
        "pointsWorth": money::major(int(c.values(), "points") * settings.loyalty.point_value),
        "loyaltyOn": settings.loyalty.on,
    }))
}

/// How the points program does: what is outstanding, what moved in the last 30 days and who has the most.
pub async fn loyalty(records: &Records, org: &str) -> ApiResult<Value> {
    let settings = Settings::of(records, org).await?;
    let held: Vec<Document> = records
        .coll(MODULE)
        .aggregate([
            doc! { "$match": { "orgId": org, "deletedAt": Bson::Null, "values.points": { "$gt": 0 } } },
            doc! { "$group": { "_id": Bson::Null, "points": { "$sum": { "$toLong": "$values.points" } }, "members": { "$sum": 1_i64 } } },
        ])
        .await?
        .try_collect()
        .await?;
    let since = DateTime::from_millis(DateTime::now().timestamp_millis() - 30 * 86_400_000);
    let moved: Vec<Document> = records
        .coll(POINTS)
        .aggregate([
            doc! { "$match": { "orgId": org, "deletedAt": Bson::Null, "createdAt": { "$gte": since } } },
            doc! { "$group": { "_id": "$values.kind", "points": { "$sum": { "$toLong": "$values.points" } } } },
        ])
        .await?
        .try_collect()
        .await?;
    let top: Vec<Document> = records
        .coll(MODULE)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.points": { "$gt": 0 } })
        .sort(doc! { "values.points": -1, "values.name": 1 })
        .limit(10)
        .await?
        .try_collect()
        .await?;
    let total = |k: &str| held.first().and_then(|d| d.get_i64(k).ok()).unwrap_or(0);
    let of = |kind: &str| {
        moved
            .iter()
            .find(|d| d.get_str("_id") == Ok(kind))
            .and_then(|d| d.get_i64("points").ok())
            .unwrap_or(0)
    };
    let worth = total("points").saturating_mul(settings.loyalty.point_value);
    Ok(json!({
        "programs": programs(records, org, &settings, worth).await?,
        "on": settings.loyalty.on,
        "members": total("members"),
        "outstanding": total("points"),
        "worth": money::major(worth),
        "earned": of("earned"),
        "used": -of("used"),
        "givenBack": of("given-back"),
        "takenBack": -of("taken-back"),
        "adjusted": of("adjusted"),
        "top": top.into_iter().map(|d| Stored::new(d).view.json()).collect::<Vec<_>>(),
    }))
}

/// What the shop owes its customers in points, store credit and gift cards, month by month, with what to look at.
async fn programs(
    records: &Records,
    org: &str,
    settings: &Settings,
    points: i64,
) -> ApiResult<Value> {
    let moved = |kind: &str| doc! { "$sum": { "$cond": [{ "$eq": ["$values.kind", kind] }, { "$toLong": "$values.points" }, 0_i64] } };
    let here = doc! { "orgId": org, "deletedAt": Bson::Null };
    let by_month = doc! { "earned": moved("earned"), "used": moved("used") };
    let by_month = activity::months(records, POINTS, here.clone(), "createdAt", by_month).await?;
    let sums = |field: &str| doc! { "$group": { "_id": Bson::Null, "amount": { "$sum": field }, "n": { "$sum": 1_i64 } } };
    let one = async |coll: &str, matching: Document, field: &str| -> ApiResult<(i64, i64)> {
        let found = rows(
            records,
            coll,
            vec![doc! { "$match": matching }, sums(field)],
        )
        .await?;
        let of = |k: &str| found.first().map_or(0, |d| whole(d, k));
        Ok((of("amount"), of("n")))
    };
    let mut held = here.clone();
    held.insert("detail.credit", doc! { "$gt": 0_i64 });
    let (credit, holders) = one(MODULE, held, "$detail.credit").await?;
    let today = doc! { "$type": "string", "$lt": day_in(0) };
    let cards = doc! { "orgId": org, "status": { "$in": ["active", "scheduled"] }, "$nor": [{ "until": today }] };
    let (cards, card_count) = one(crate::giftcards::COLL, cards, "$amount").await?;
    let mut sold = here;
    sold.extend(doc! { "createdAt": { "$gte": from_now(-30 * 86_400_000) }, "values.status": { "$ne": "cancelled" }, "detail.test": { "$ne": true } });
    let (sales, _) = one("orders", sold, "$detail.total").await?;
    let owed = points.saturating_add(credit).saturating_add(cards);
    let (earned, used) = by_month.iter().fold((0, 0), |(e, u), (_, d)| {
        (e + whole(d, "earned"), u - whole(d, "used"))
    });
    let currency = records.currency(org);
    let mut look: Vec<(&str, String)> = Vec::new();
    if owed > sales && owed > 0 {
        let (owed, sales) = (
            money::shown(owed, &currency),
            money::shown(sales, &currency),
        );
        look.push(("warning", format!("Customers can still spend {owed}. That is more than the last 30 days of sales ({sales}).")));
    }
    if earned > 0 && used * 10 < earned {
        look.push(("warning", "Less than one point in ten was used in the last 12 months. Remind customers of their points, or ask for fewer of them.".into()));
    }
    if settings.loyalty.on && earned == 0 {
        look.push(("info", "Nobody earned points yet. They come with the first delivered and paid order of a known customer.".into()));
    }
    if !settings.loyalty.on {
        look.push((
            "info",
            "Points are turned off: nobody earns or uses them. The settings turn them on.".into(),
        ));
    }
    if !settings.referrals.on {
        look.push((
            "info",
            "The referral program is off. Customers who bring friends could earn store credit."
                .into(),
        ));
    }
    if look.is_empty() {
        look.push((
            "good",
            "Points are earned and used, and what is owed is well within the sales.".into(),
        ));
    }
    Ok(json!({
        "months": by_month.iter().map(|(month, d)| json!({ "month": month, "earned": whole(d, "earned"), "used": -whole(d, "used") })).collect::<Vec<_>>(),
        "credit": money::major(credit), "creditHolders": holders,
        "giftCards": money::major(cards), "giftCardCount": card_count, "owed": money::major(owed),
        "insights": look.iter().map(|(tone, text)| json!({ "tone": tone, "text": text })).collect::<Vec<_>>(),
    }))
}

/// The points some money earns.
pub fn earned_for(spent: i64, settings: &Settings) -> i64 {
    if settings.loyalty.on {
        spent.max(0) / settings.loyalty.spend_per_point.max(1)
    } else {
        0
    }
}

/// What `points` pay of an order whose items cost `items`, or why they cannot be used.
pub fn worth(points: i64, balance: i64, items: i64, settings: &Settings) -> ApiResult<i64> {
    let l = &settings.loyalty;
    let no = |m: String| Err(bad_field("points", m));
    if points == 0 {
        return Ok(0);
    }
    if !l.on {
        return no("Loyalty points are turned off.".into());
    }
    if points < 0 || points < l.min_points {
        return no(format!("Use at least {} points.", l.min_points.max(1)));
    }
    if points > balance {
        return no(format!("The customer has {balance} points."));
    }
    let value = points.saturating_mul(l.point_value);
    let most = money::mul_div(items, l.max_percent, 100);
    if value > most {
        return no(format!(
            "At most {} points can be used on this order.",
            most / l.point_value.max(1)
        ));
    }
    Ok(value)
}

/// The most points of `balance` that can pay for items costing `items`; none when they are too few for the shop.
pub fn most_points(balance: i64, items: i64, settings: &Settings) -> i64 {
    let l = &settings.loyalty;
    if !l.on {
        return 0;
    }
    let fits = money::mul_div(items, l.max_percent, 100) / l.point_value.max(1);
    let most = balance.min(fits);
    if most < l.min_points.max(1) { 0 } else { most }
}

/// The customer whose points are used, or the problem of nobody being chosen.
pub fn needed(c: Option<&Stored>) -> ApiResult<&Stored> {
    c.ok_or_else(|| bad_field("points", "Choose the customer whose points are used."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn works_out_points() {
        let mut settings = Settings::default();
        assert_eq!(earned_for(100_000, &settings), 0);
        let refused = |r: ApiResult<i64>| {
            let e = r.unwrap_err();
            e.extra.unwrap().1["points"].as_str().unwrap().to_owned()
        };
        assert!(refused(worth(50, 100, 100_000, &settings)).contains("turned off"));
        settings.loyalty.on = true;
        assert_eq!(earned_for(105_000, &settings), 10);
        assert_eq!(earned_for(-5, &settings), 0);
        assert_eq!(worth(0, 0, 0, &settings).unwrap(), 0);
        assert_eq!(worth(60, 100, 100_000, &settings).unwrap(), 6000);
        assert!(refused(worth(10, 100, 100_000, &settings)).contains("at least 50"));
        assert!(refused(worth(101, 100, 100_000, &settings)).contains("has 100"));
        assert!(refused(worth(60, 100, 10_000, &settings)).contains("At most 50"));
        assert_eq!(most_points(100, 100_000, &settings), 100);
        assert_eq!(most_points(100, 10_000, &settings), 50);
        assert_eq!(most_points(100, 9_000, &settings), 0);
        assert_eq!(most_points(49, 100_000, &settings), 0);
        settings.loyalty.on = false;
        assert_eq!(most_points(100, 100_000, &settings), 0);
        assert!(needed(None).is_err());
    }
}
