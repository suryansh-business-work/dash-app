//! A courier fetches a return at the customer's door. The same parcel as one that goes out, kept under the return's id
//! and asked for with `book-return`: the way is from the customer to the warehouse its first product came from, and
//! nothing is paid at the door. News never takes the goods in or gives money back; people look at them first.

use super::shape::{Measure, Parcel, chosen, rank, size_of};
use super::{Act, Book, COLL, item, open_to, receiver, shown};
use crate::in_tx;
use crate::money;
use crate::notices;
use crate::orders::{self, Address, Detail as Order, Line};
use crate::own;
use crate::returns::{Detail, MISSING, MODULE};
use crate::settings::Settings;
use crate::tx::{self, Save, Stored, Tx};
use crate::util::{conflict, s};
use crate::warehouses;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

/// What a parcel with returned goods weighs, and where it is fetched.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Fetch {
    /// Only where it differs from the products and the settings.
    pub parcel: Measure,
    /// Where the courier fetches it, when that is not where the order was delivered.
    pub address: Option<Address>,
}

/// Where a return lies and where it goes.
struct Way {
    order: Stored,
    from: Address,
    lines: Vec<Line>,
    warehouse: String,
}

impl Way {
    async fn of(records: &Records, org: &str, r: &Stored, d: &Detail) -> ApiResult<Self> {
        let gone = "The order of this return no longer exists.";
        let order = tx::read(records, org, orders::MODULE, s(r.values(), "order"), gone).await?;
        let o: Order = order.detail()?;
        let mut lines = Vec::new();
        for l in o.lines {
            if let Some(back) = d.lines.iter().find(|x| x.variant == l.variant) {
                lines.push(Line {
                    quantity: back.quantity,
                    ..l
                });
            }
        }
        Ok(Self {
            from: d.from.clone().unwrap_or(o.delivery),
            warehouse: lines
                .first()
                .map(|l| l.warehouse.clone())
                .unwrap_or_default(),
            lines,
            order,
        })
    }
}

/// Whether a courier can be asked to fetch a return now, or why not.
fn ready(r: &Stored, d: &Detail, settings: &Settings) -> ApiResult<()> {
    let why = if !settings.shipping.on {
        "Turn on booking couriers in the shop settings first."
    } else if d.test {
        "The goods of a test order are not fetched."
    } else if s(r.values(), "status") != "approved" {
        "A courier fetches a return after it was approved and before the goods are here."
    } else {
        return Ok(());
    };
    Err(conflict(why))
}

impl Parcel {
    /// The parcel of a return, or a new one that nobody asked anything about.
    async fn back(tx: &mut Tx<'_>, r: &Stored) -> ApiResult<Self> {
        let filter = doc! { "_id": r.id(), "orgId": tx.org };
        if let Some(d) = tx.find_one(COLL, filter).await? {
            return own::read(d);
        }
        // The courier knows parcels by number only: a return must not be called like an order.
        let number = s(r.values(), "number");
        let twin = doc! { "orgId": tx.org, "values.number": number };
        let taken = tx.find_one(orders::MODULE, twin).await?.is_some();
        Ok(Self {
            id: r.id().to_owned(),
            org_id: tx.org.to_owned(),
            order_id: r.id().to_owned(),
            n: 1,
            number: format!("{number}{}", if taken { "-R" } else { "" }),
            back: true,
            ..Self::default()
        })
    }
}

/// Asks the couriers what they want for fetching a return. The answer comes a moment later.
pub async fn rates(
    records: &Records,
    org: &str,
    id: &str,
    input: &Fetch,
    actor: &Actor,
) -> ApiResult<Stored> {
    let settings = Settings::of(records, org).await?;
    let r = tx::read(records, org, MODULE, id, MISSING).await?;
    let mut way = Way::of(records, org, &r, &r.detail()?).await?;
    let other = input.address.as_ref().map(|a| a.cleaned("address"));
    let other = other.transpose()?.filter(|a| *a != way.from);
    if let Some(a) = &other {
        way.from = a.clone();
    }
    let from = receiver(way.order.values(), &way.from)?;
    let usual = size_of(records, org, &way.lines, &settings.shipping).await?;
    let size = input.parcel.over(usual)?;
    let (pickup, to) = warehouses::pickup(records, org, &way.warehouse, &settings).await?;
    in_tx!(records, org, actor, |tx| {
        let mut r = tx.live(MODULE, id, MISSING).await?;
        let mut d: Detail = r.detail()?;
        ready(&r, &d, &settings)?;
        let mut p = Parcel::back(tx, &r).await?;
        p.free()?;
        if other.is_some() {
            d.from.clone_from(&other);
            r = tx
                .save(MODULE, &r, r.values(), Some(&d), Save::Figure)
                .await?;
        }
        (p.rates, p.size, p.version) = (None, size, r.view.version);
        let mut with = size.asked();
        with["back"] = json!(true);
        with["fromPostcode"] = from["postcode"].clone();
        if !to.is_empty() {
            with["toPostcode"] = json!(to);
        }
        with["pickup"] = json!(pickup);
        with["value"] = money::major(d.worth());
        p.ask(tx, "rates", with).await?;
        Ok(r)
    })
}

/// Books the courier whose price was asked for. Once: until it is cancelled, the return cannot be booked again.
pub async fn book(
    records: &Records,
    org: &str,
    id: &str,
    input: &Book,
    actor: &Actor,
) -> ApiResult<Stored> {
    let settings = Settings::of(records, org).await?;
    let ours = records.currency(org);
    let r = tx::read(records, org, MODULE, id, MISSING).await?;
    let way = Way::of(records, org, &r, &r.detail()?).await?;
    let (pickup, _) = warehouses::pickup(records, org, &way.warehouse, &settings).await?;
    in_tx!(records, org, actor, |tx| {
        let r = tx.live(MODULE, id, MISSING).await?;
        let mut d: Detail = r.detail()?;
        ready(&r, &d, &settings)?;
        let from = d.from.as_ref().unwrap_or(&way.from);
        let from = receiver(way.order.values(), from)?;
        let mut p = Parcel::back(tx, &r).await?;
        p.free()?;
        let rate = chosen(
            p.offer(r.view.version, &ours)?,
            input.courier.as_deref(),
            false,
        )?
        .clone();
        let mut with = p.size.asked();
        for (k, v) in [
            ("from", from),
            ("items", way.lines.iter().map(item).collect()),
            ("value", money::major(d.worth())),
            ("orderDate", json!(r.view.created_at)),
            ("courier", json!(rate.courier)),
            ("pickup", json!(pickup)),
        ] {
            with[k] = v;
        }
        p.forget("asked");
        p.courier.clone_from(&rate.name);
        (p.price, p.currency) = (Some(rate.price), ours.clone());
        p.ask(tx, "book-return", with).await?;
        d.event(tx.actor, "parcel", "Asked a courier", &rate.name);
        tx.save(MODULE, &r, r.values(), Some(&d), Save::Figure)
            .await
    })
}

/// Asks for a new label, where the parcel is, or to call the courier back.
pub async fn act(
    records: &Records,
    org: &str,
    id: &str,
    what: Act,
    actor: &Actor,
) -> ApiResult<Stored> {
    in_tx!(records, org, actor, |tx| {
        let r = tx.live(MODULE, id, MISSING).await?;
        let mut p = Parcel::back(tx, &r).await?;
        open_to(&p, what, "This return")?;
        p.answered_last()?;
        p.ask(tx, what.kind(), json!({})).await?;
        Ok(r)
    })
}

/// Refuses while a courier has the goods of a return, or is being booked for them.
pub async fn none_comes(tx: &mut Tx<'_>, r: &Stored) -> ApiResult<()> {
    if Parcel::back(tx, r).await?.live() {
        let why = "A courier fetches these goods. Cancel the courier first.";
        return Err(conflict(why));
    }
    Ok(())
}

/// What the return's timeline says about a status.
pub fn title(status: &str) -> &'static str {
    match status {
        "booked" => "A courier fetches it",
        "picked-up" => "Fetched from the customer",
        "in-transit" => "On its way to the shop",
        "out-for-delivery" => "Arrives today",
        "delivered" => "Back at the shop: look at the goods",
        "cancelled" => "The courier was cancelled",
        "failed-delivery" => "The courier could not hand it over",
        "returning" | "returned" => "The courier takes it back to the customer",
        other => super::title(other),
    }
}

/// Brings a return up to date with its parcel: what its list shows, its timeline, and who has to know.
pub async fn tell(tx: &mut Tx<'_>, p: &Parcel, settings: &Settings) -> ApiResult<()> {
    let Some(r) = tx.maybe(MODULE, &p.order_id).await? else {
        return Ok(());
    };
    let mut d: Detail = r.detail()?;
    let mut values = r.values().clone();
    values.insert("pickup".into(), json!(p.status));
    let (title, words) = (title(&p.status), p.words());
    d.event(tx.actor, "parcel", title, &words);
    let saved = tx.save(MODULE, &r, &values, Some(&d), Save::Change).await?;
    if p.version == r.view.version {
        // Only how far the courier is changed: its prices still count.
        let mut p = p.clone();
        p.version = saved.view.version;
        p.save(tx).await?;
    }
    match p.status.as_str() {
        "booked" => notices::fetched(tx, settings, &saved, p).await,
        "delivered" | "failed-delivery" | "returning" | "returned" | "lost" | "failed" => {
            let subject = format!("Return {}: {title}", s(&values, "number"));
            let path = format!("returns/{}", r.id());
            notices::desk(tx, settings, subject, vec![words], &path).await
        }
        _ => Ok(()),
    }
}

/* ------------------------------- what is shown ----------------------------- */

async fn kept(records: &Records, org: &str, id: &str) -> ApiResult<Parcel> {
    let filter = doc! { "_id": id, "orgId": org };
    let found = own::some(records, COLL, filter, 1).await?;
    found
        .into_iter()
        .next()
        .map_or_else(|| Ok(Parcel::default()), own::read)
}

/// The parcel as the return's page and the tools show it, with what can be done now.
pub async fn view(records: &Records, org: &str, r: &Stored, d: &Detail) -> ApiResult<Value> {
    let settings = Settings::of(records, org).await?;
    let p = kept(records, org, r.id()).await?;
    let may = p.free().is_ok() && ready(r, d, &settings).is_ok();
    let (mut size, mut from, mut warehouse) = (p.size, Value::Null, None);
    if may {
        let way = Way::of(records, org, r, d).await?;
        if p.version != r.view.version {
            size = size_of(records, org, &way.lines, &settings.shipping).await?;
        }
        let names = warehouses::names(records, org).await?;
        warehouse = names.get(&way.warehouse).cloned();
        from = json!(way.from);
    }
    let mut v = shown(&p, &settings, r.view.version, may, size);
    v["number"] = json!(p.number);
    v["from"] = from;
    v["warehouse"] = json!(warehouse);
    Ok(v)
}

/// What the customer sees of the courier that fetches their return; nothing before one is booked.
pub async fn for_shopper(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let p = kept(records, org, id).await?;
    if rank(&p.status) == 0 {
        return Ok(Value::Null);
    }
    Ok(json!({
        "status": p.status, "courier": p.courier, "trackingNumber": p.awb, "trackingUrl": p.tracking_url,
        "labelUrl": p.label_url, "pickupAt": p.pickup_at, "eta": p.eta, "steps": p.steps,
    }))
}
