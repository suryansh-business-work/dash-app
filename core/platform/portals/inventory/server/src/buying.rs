//! Purchase orders: a draft, sent to the supplier, and received in one go or in parts. What comes in becomes stock.

use crate::kit::{
    Get, conflict, find, invalid, locked, must, next_in, notice, now_ms, patch, reach, rupees,
    stamp, vals,
};
use crate::settings;
use crate::stock::{self, Change, exact};
use portal_engine::calendar::{add_days, day_number};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct NewLine {
    pub item: String,
    pub quantity: f64,
    /// Empty for what the item cost until now.
    pub price: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct NewOrder {
    pub supplier: String,
    /// Where the goods come to; empty for the main store.
    pub store: String,
    /// `YYYY-MM-DD`; empty for the supplier's usual days.
    pub expected_on: String,
    pub note: String,
    pub lines: Vec<NewLine>,
}

pub async fn page(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let order = must(records, org, "purchase-orders", id).await?;
    let lines = lines(records, org, id).await?;
    Ok(
        json!({ "order": order.json(), "lines": lines.iter().map(RecordView::json).collect::<Vec<_>>() }),
    )
}

async fn lines(records: &Records, org: &str, order: &str) -> ApiResult<Vec<RecordView>> {
    find(records, org, "purchase-lines", json!({ "order": order })).await
}

pub async fn create(
    records: &Records,
    org: &str,
    o: &NewOrder,
    who: &Actor,
) -> ApiResult<RecordView> {
    if o.lines.is_empty() || o.lines.len() > 200 {
        return Err(invalid("lines", "Use 1 to 200 lines."));
    }
    if !o.expected_on.is_empty() && day_number(&o.expected_on).is_none() {
        return Err(invalid("expectedOn", "Use a day such as 2026-12-31."));
    }
    if o.note.chars().count() > 2000 {
        return Err(invalid("note", "Use up to 2000 letters."));
    }
    let supplier = must(records, org, "suppliers", &o.supplier).await?;
    let store = if o.store.is_empty() {
        stock::main_store(records, org).await?
    } else {
        must(records, org, "stores", &o.store).await?
    };
    let mut ready = vec![];
    for (i, l) in o.lines.iter().enumerate() {
        let item = must(records, org, "items", &l.item).await?;
        let price = l.price.unwrap_or(item.f("cost"));
        if exact(l.quantity) <= 0.0 || l.quantity > 1e9 || !(0.0..=1e7).contains(&price) {
            return Err(invalid(
                "lines",
                format!("Line {}: write how many, and the price of one.", i + 1),
            ));
        }
        if o.lines[..i].iter().any(|x| x.item == l.item) {
            return Err(invalid(
                "lines",
                format!("{} is there twice.", item.s("name")),
            ));
        }
        ready.push((item, exact(l.quantity), rupees(price)));
    }
    let today = records.today(org).await;
    let days = i64::try_from(
        supplier
            .values
            .get("days")
            .and_then(Value::as_u64)
            .unwrap_or(2),
    )
    .unwrap_or(2);
    let expected = if o.expected_on.is_empty() {
        add_days(&today, days)
    } else {
        o.expected_on.clone()
    };
    let total: f64 = ready.iter().map(|(_, q, p)| rupees(q * p)).sum();
    let number = format!(
        "PO{}",
        1000 + next_in(records, org, "purchase-orders").await?
    );
    let v = vals(json!({
        "number": number, "supplier": supplier.id, "supplierName": supplier.s("name"), "store": store.id, "status": "draft", "lines": ready.len(), "total": rupees(total), "received": 0, "expectedOn": expected, "note": o.note.trim(),
    }));
    let order = records
        .create(org, "purchase-orders", &v, None, who)
        .await?;
    for (item, quantity, price) in &ready {
        let v = vals(
            json!({ "label": item.s("name"), "order": order.id, "item": item.id, "unit": item.s("unit"), "quantity": quantity, "received": 0, "price": price, "total": rupees(quantity * price) }),
        );
        records.create(org, "purchase-lines", &v, None, who).await?;
    }
    Ok(order)
}

fn key(order: &str) -> String {
    format!("order:{order}")
}

/// The order goes to the supplier.
pub async fn send(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let order = locked(records, org, &key(id), async {
        let o = must(records, org, "purchase-orders", id).await?;
        if o.s("status") != "draft" {
            return Err(conflict("This order was sent already."));
        }
        let v = vals(json!({ "status": "sent", "sentAt": stamp(now_ms()) }));
        patch(records, org, "purchase-orders", id, &v, who).await
    })
    .await?;
    let supplier = must(records, org, "suppliers", order.s("supplier")).await?;
    if settings::load(records, org).await?.tell_suppliers {
        // A list is easier to read in a mail; a phone is the second choice.
        let mail = json!({ "email": supplier.s("email") });
        let to = reach(&vals(mail)).or_else(|| reach(&supplier.values));
        if let Some((channel, address)) = to {
            let store = must(records, org, "stores", order.s("store")).await?;
            let all: Vec<String> = lines(records, org, id)
                .await?
                .iter()
                .map(|l| format!("{} {} {}", l.f("quantity"), l.s("unit"), l.s("label")))
                .collect();
            let place = [store.s("name"), store.s("address")].join(", ");
            let mut body = format!(
                "Please deliver by {} to {}:\n{}",
                order.s("expectedOn"),
                place.trim_end_matches(", "),
                all.join("\n")
            );
            if !order.s("note").is_empty() {
                body = format!("{body}\n\n{}", order.s("note"));
            }
            let subject = format!("Purchase order {}", order.s("number"));
            notice(
                records,
                org,
                (channel, &address),
                "order",
                (&subject, &body),
                json!({ "order": id }),
            )
            .await?;
        }
    }
    Ok(order)
}

pub async fn cancel(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    locked(records, org, &key(id), async {
        let o = must(records, org, "purchase-orders", id).await?;
        if !["draft", "sent"].contains(&o.s("status")) {
            return Err(conflict("Something of it came already, or it is over."));
        }
        patch(
            records,
            org,
            "purchase-orders",
            id,
            &vals(json!({ "status": "cancelled" })),
            who,
        )
        .await
    })
    .await
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Came {
    /// Id of the line.
    pub line: String,
    pub quantity: f64,
    /// What one cost in the end; empty for the price of the order.
    pub price: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Receive {
    pub lines: Vec<Came>,
    /// The number on the supplier's bill.
    pub bill: String,
    /// Nothing more comes: the order is over, also when something is missing.
    pub last: bool,
}

/// Goods came in. More than was ordered is fine: it is there.
pub async fn receive(
    records: &Records,
    org: &str,
    id: &str,
    r: &Receive,
    who: &Actor,
) -> ApiResult<RecordView> {
    if r.bill.chars().count() > 100 {
        return Err(invalid("bill", "Use up to 100 letters."));
    }
    locked(records, org, &key(id), async {
        let o = must(records, org, "purchase-orders", id).await?;
        if !["sent", "partly"].contains(&o.s("status")) {
            return Err(conflict("Send the order first; a finished one takes no more goods."));
        }
        let all = lines(records, org, id).await?;
        let mut came = vec![];
        for c in &r.lines {
            let line = all.iter().find(|l| l.id == c.line).ok_or_else(|| invalid("lines", "A line is not on this order."))?;
            let price = c.price.unwrap_or(line.f("price"));
            if !(0.0..=1e9).contains(&c.quantity) || !(0.0..=1e7).contains(&price) {
                return Err(invalid("lines", format!("{}: write how many came, and the price of one.", line.s("label"))));
            }
            if exact(c.quantity) > 0.0 {
                came.push((line, exact(c.quantity), rupees(price)));
            }
        }
        if came.is_empty() && !r.last {
            return Err(invalid("lines", "Write what came."));
        }
        let mut worth = o.f("received");
        for (line, quantity, price) in &came {
            let c = Change { item: line.s("item"), store: o.s("store"), kind: "received", quantity: *quantity, cost: Some(*price), order: id, note: o.s("number"), ..Change::default() };
            stock::change(records, org, &c, false, who).await?;
            let v = vals(json!({ "received": exact(line.f("received") + quantity) }));
            patch(records, org, "purchase-lines", &line.id, &v, who).await?;
            worth += quantity * price;
        }
        let all = lines(records, org, id).await?;
        let done = r.last || all.iter().all(|l| l.f("received") >= l.f("quantity"));
        let mut v = json!({ "status": if done { "received" } else { "partly" }, "received": rupees(worth) });
        if done {
            v["receivedOn"] = json!(records.today(org).await);
        }
        if !r.bill.trim().is_empty() {
            v["bill"] = json!(r.bill.trim());
        }
        patch(records, org, "purchase-orders", id, &vals(v), who).await
    })
    .await
}

/// What runs low and is not on its way yet, by supplier: how much to order of each.
pub async fn suggest(records: &Records, org: &str) -> ApiResult<Vec<NewOrder>> {
    let open = json!({ "status": { "$in": ["draft", "sent", "partly"] } });
    let open = find(records, org, "purchase-orders", open).await?;
    let ids: Vec<&str> = open.iter().map(|o| o.id.as_str()).collect();
    let coming = find(
        records,
        org,
        "purchase-lines",
        json!({ "order": { "$in": ids } }),
    )
    .await?;
    let items = find(
        records,
        org,
        "items",
        json!({ "low": true, "active": { "$ne": false } }),
    )
    .await?;
    let mut by: BTreeMap<String, Vec<NewLine>> = BTreeMap::new();
    for i in items {
        if i.s("supplier").is_empty()
            || coming
                .iter()
                .any(|l| l.s("item") == i.id && l.f("received") < l.f("quantity"))
        {
            continue;
        }
        // Without a target: enough to be at twice the point where more is ordered.
        let to = if i.f("reorderTo") > i.f("reorderAt") {
            i.f("reorderTo")
        } else {
            i.f("reorderAt") * 2.0
        };
        let line = NewLine {
            quantity: exact(to - i.f("onHand")),
            price: Some(i.f("cost")),
            item: i.id.clone(),
        };
        by.entry(i.s("supplier").to_owned()).or_default().push(line);
    }
    let order = |(supplier, lines)| NewOrder {
        supplier,
        lines,
        ..NewOrder::default()
    };
    Ok(by.into_iter().map(order).collect())
}

/// Makes the drafts of [`suggest`]. Two people who press at once get them once.
pub async fn refill(records: &Records, org: &str, who: &Actor) -> ApiResult<Vec<RecordView>> {
    locked(records, org, "refill", async {
        let mut made = vec![];
        for o in suggest(records, org).await? {
            made.push(create(records, org, &o, who).await?);
        }
        Ok(made)
    })
    .await
}

/// Once a day: drafts for what runs low, and a message with the list, as the rules say.
pub async fn morning(records: &Records, org: &str) -> ApiResult<()> {
    let rules = settings::load(records, org).await?;
    let who = Actor::person("system@inventory");
    if rules.auto_order {
        refill(records, org, &who).await?;
    }
    if rules.low_email.is_empty() {
        return Ok(());
    }
    let low = find(
        records,
        org,
        "items",
        json!({ "low": true, "active": { "$ne": false } }),
    )
    .await?;
    if low.is_empty() {
        return Ok(());
    }
    let rows: Vec<String> = low
        .iter()
        .map(|i| format!("{}: {} {}", i.s("name"), i.f("onHand"), i.s("unit")))
        .collect();
    let subject = format!("{} items run low", rows.len());
    let subject = if rows.len() == 1 {
        "One item runs low"
    } else {
        &subject
    };
    notice(
        records,
        org,
        ("email", &rules.low_email),
        "low",
        (subject, &rows.join("\n")),
        json!({}),
    )
    .await
}
