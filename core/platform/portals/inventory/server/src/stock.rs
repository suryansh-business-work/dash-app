//! Stock: every change is a movement, and a movement changes the level of its store and the item's own totals. Nothing else
//! writes them, so the levels always add up to the movements.

use crate::kit::{Get, conflict, find, invalid, locked, missing, must, patch, rupees, vals};
use crate::settings;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

/// Kilograms and litres are kept to the gram.
pub fn exact(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// One change of stock. `quantity` is below zero for what goes out.
#[derive(Debug, Clone, Default)]
pub struct Change<'a> {
    pub item: &'a str,
    pub store: &'a str,
    pub kind: &'a str,
    pub quantity: f64,
    /// What one cost, for goods that come in; otherwise the item's own cost counts.
    pub cost: Option<f64>,
    pub note: &'a str,
    pub order: &'a str,
    /// The portal and record it comes from. The same record changes stock once.
    pub portal: &'a str,
    pub record: &'a str,
}

/// The store that is used when nothing else is said.
pub async fn main_store(records: &Records, org: &str) -> ApiResult<RecordView> {
    let stores = find(
        records,
        org,
        "stores",
        json!({ "active": { "$ne": false } }),
    )
    .await?;
    let main = stores.iter().position(|s| s.yes("main")).unwrap_or(0);
    stores
        .into_iter()
        .nth(main)
        .ok_or_else(|| missing("A store"))
}

async fn level(
    records: &Records,
    org: &str,
    item: &str,
    store: &str,
) -> ApiResult<Option<RecordView>> {
    let here = json!({ "item": item, "store": store });
    Ok(find(records, org, "stock-levels", here)
        .await?
        .into_iter()
        .next())
}

pub async fn on_hand(records: &Records, org: &str, item: &str, store: &str) -> ApiResult<f64> {
    Ok(level(records, org, item, store)
        .await?
        .map_or(0.0, |l| l.f("quantity")))
}

/// Makes a change. `None`: the same record changed the stock before.
pub async fn change(
    records: &Records,
    org: &str,
    c: &Change<'_>,
    strict: bool,
    who: &Actor,
) -> ApiResult<Option<RecordView>> {
    locked(
        records,
        org,
        &format!("item:{}", c.item),
        apply(records, org, c, strict, who),
    )
    .await
}

async fn apply(
    records: &Records,
    org: &str,
    c: &Change<'_>,
    strict: bool,
    who: &Actor,
) -> ApiResult<Option<RecordView>> {
    if !c.record.is_empty() {
        let same = json!({ "portal": c.portal, "record": c.record });
        if !find(records, org, "moves", same).await?.is_empty() {
            return Ok(None);
        }
    }
    let item = must(records, org, "items", c.item).await?;
    must(records, org, "stores", c.store).await?;
    let old = level(records, org, c.item, c.store).await?;
    let before = old.as_ref().map_or(0.0, |l| l.f("quantity"));
    let after = exact(before + c.quantity);
    if strict && c.quantity < 0.0 && after < 0.0 {
        return Err(conflict(format!(
            "Only {before} {} of {} are here.",
            item.s("unit"),
            item.s("name")
        )));
    }
    let cost = c.cost.unwrap_or(item.f("cost"));
    let day = records.today(org).await;
    let v = vals(json!({
        "label": item.s("name"), "item": item.id, "store": c.store, "kind": c.kind, "quantity": exact(c.quantity), "cost": rupees(cost), "worth": rupees(c.quantity.abs() * cost), "day": day,
        "note": c.note, "order": Some(c.order).filter(|o| !o.is_empty()), "portal": c.portal, "record": c.record,
    }));
    let made = records.create(org, "moves", &v, None, who).await?;
    let mut v =
        json!({ "label": item.s("name"), "item": item.id, "store": c.store, "quantity": after });
    if c.kind == "counted" {
        v["countedAt"] = json!(crate::kit::stamp(crate::kit::now_ms()));
    }
    match old {
        Some(l) => patch(records, org, "stock-levels", &l.id, &vals(v), who).await?,
        None => {
            records
                .create(org, "stock-levels", &vals(v), None, who)
                .await?
        }
    };
    total(records, org, &item, c, cost, who).await?;
    Ok(Some(made))
}

/// Counts the item's own totals again. What came in moves its cost to the average of what was paid.
async fn total(
    records: &Records,
    org: &str,
    item: &RecordView,
    c: &Change<'_>,
    cost: f64,
    who: &Actor,
) -> ApiResult<()> {
    let levels = find(records, org, "stock-levels", json!({ "item": item.id })).await?;
    let now = exact(levels.iter().map(|l| l.f("quantity")).sum());
    let before = exact(now - c.quantity).max(0.0);
    let average = if c.kind == "received" && c.quantity > 0.0 {
        rupees((before * item.f("cost") + c.quantity * cost) / (before + c.quantity))
    } else {
        item.f("cost")
    };
    let v = json!({ "onHand": now, "cost": average, "worth": rupees(now.max(0.0) * average), "low": low(item, now) });
    patch(records, org, "items", &item.id, &vals(v), who)
        .await
        .map(|_| ())
}

/// Whether so many of an item are few enough to order more.
pub fn low(item: &impl Get, on_hand: f64) -> bool {
    item.f("reorderAt") > 0.0 && on_hand < item.f("reorderAt")
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Move {
    pub item: String,
    /// Empty for the main store.
    pub store: String,
    /// received, used, sold, wasted or returned.
    pub kind: String,
    /// How much, always above zero.
    pub quantity: f64,
    /// What one cost, for goods received without a purchase order.
    pub cost: Option<f64>,
    pub note: String,
}

fn amount(q: f64) -> ApiResult<f64> {
    if exact(q) > 0.0 && q <= 1e9 {
        Ok(exact(q))
    } else {
        Err(invalid("quantity", "Write how much, above zero."))
    }
}

/// The team brings in or takes out stock by hand.
pub async fn by_hand(records: &Records, org: &str, m: &Move, who: &Actor) -> ApiResult<RecordView> {
    let quantity = amount(m.quantity)?;
    let sign = match m.kind.as_str() {
        "received" => 1.0,
        "used" | "sold" | "wasted" | "returned" => -1.0,
        _ => return Err(invalid("kind", "Choose what happened.")),
    };
    if m.kind == "wasted" && m.note.trim().is_empty() {
        return Err(invalid("note", "Say why it was wasted."));
    }
    if m.note.chars().count() > 500 {
        return Err(invalid("note", "Use up to 500 letters."));
    }
    if m.cost.is_some_and(|c| !(0.0..=1e7).contains(&c)) {
        return Err(invalid("cost", "Use 0 to 10000000."));
    }
    let store = if m.store.is_empty() {
        main_store(records, org).await?.id
    } else {
        m.store.clone()
    };
    let strict = !settings::load(records, org).await?.below_zero;
    let c = Change {
        item: &m.item,
        store: &store,
        kind: &m.kind,
        quantity: sign * quantity,
        cost: m.cost.filter(|_| sign > 0.0),
        note: m.note.trim(),
        ..Change::default()
    };
    let made = change(records, org, &c, strict, who).await?;
    made.ok_or_else(|| missing("The movement"))
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Transfer {
    pub item: String,
    /// The store it leaves.
    pub from: String,
    /// The store it goes to.
    pub to: String,
    pub quantity: f64,
    pub note: String,
}

/// Brings stock from one store to another.
pub async fn transfer(records: &Records, org: &str, t: &Transfer, who: &Actor) -> ApiResult<()> {
    let quantity = amount(t.quantity)?;
    if t.from == t.to {
        return Err(invalid("to", "Choose another store."));
    }
    // Both ends exist before anything moves.
    must(records, org, "stores", &t.to).await?;
    let strict = !settings::load(records, org).await?.below_zero;
    let out = Change {
        item: &t.item,
        store: &t.from,
        kind: "moved-out",
        quantity: -quantity,
        note: t.note.trim(),
        ..Change::default()
    };
    let into = Change {
        store: &t.to,
        kind: "moved-in",
        quantity,
        ..out.clone()
    };
    locked(records, org, &format!("item:{}", t.item), async {
        apply(records, org, &out, strict, who).await?;
        apply(records, org, &into, false, who).await.map(|_| ())
    })
    .await
}

/// The stock of a store (or of all): every item in use with what is there.
pub async fn list(records: &Records, org: &str, store: &str) -> ApiResult<Value> {
    let items = find(records, org, "items", json!({ "active": { "$ne": false } })).await?;
    let levels = if store.is_empty() {
        vec![]
    } else {
        find(records, org, "stock-levels", json!({ "store": store })).await?
    };
    let rows: Vec<Value> = items
        .iter()
        .map(|i| {
            let here = levels.iter().find(|l| l.s("item") == i.id);
            let quantity = if store.is_empty() { i.f("onHand") } else { here.map_or(0.0, |l| l.f("quantity")) };
            json!({
                "id": i.id, "name": i.s("name"), "sku": i.s("sku"), "barcode": i.s("barcode"), "category": i.s("category"), "unit": i.s("unit"), "quantity": quantity, "cost": i.f("cost"),
                "worth": rupees(quantity.max(0.0) * i.f("cost")), "low": i.yes("low"), "reorderAt": i.values.get("reorderAt"), "supplier": i.s("supplier"),
            })
        })
        .collect();
    Ok(json!({ "items": rows }))
}

/// One item: where it is, and what happened to it lately.
pub async fn page(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let item = must(records, org, "items", id).await?;
    let levels = find(records, org, "stock-levels", json!({ "item": id })).await?;
    let mut moves = find(records, org, "moves", json!({ "item": id })).await?;
    moves.reverse();
    moves.truncate(50);
    let json = |all: &[RecordView]| all.iter().map(RecordView::json).collect::<Vec<_>>();
    Ok(json!({ "item": item.json(), "levels": json(&levels), "moves": json(&moves) }))
}
