//! Purchase orders: a draft, sent to the supplier, and received in one go or in parts. What comes in becomes stock.

use crate::kit::{
    Get, conflict, find, invalid, locked, must, next_in, notice, now_ms, patch, reach, rupees,
    stamp, vals,
};
use crate::stock::{self, Change, exact};
use crate::{contacts, invoices, settings};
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
    /// Tax in percent that comes on top of the price; empty for none.
    pub tax: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct NewOrder {
    pub supplier: String,
    /// What the prices are in, such as `USD`; empty for the organization's own currency.
    pub currency: String,
    /// What one unit of another currency is worth in the organization's own.
    pub rate: Option<f64>,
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
    let sent = invoices::of_order(records, org, id).await?;
    let all = |rows: &[RecordView]| rows.iter().map(RecordView::json).collect::<Vec<_>>();
    Ok(json!({ "order": order.json(), "lines": all(&lines), "invoices": all(&sent) }))
}

/// What one unit of the order's currency is worth in the organization's own.
pub fn rate_of(order: &RecordView) -> f64 {
    if order.f("rate") > 0.0 {
        order.f("rate")
    } else {
        1.0
    }
}

/// The currency of an order; those made before orders had one are in the organization's own.
pub fn currency_in(records: &Records, org: &str, order: &RecordView) -> String {
    match order.s("currency") {
        "" => records.currency(org),
        c => c.to_owned(),
    }
}

/// The currency of a new order, and what one unit of it is worth in the organization's own.
fn currency_of(records: &Records, org: &str, o: &NewOrder) -> ApiResult<(String, f64)> {
    let own = records.currency(org);
    let wanted = o.currency.trim().to_uppercase();
    if wanted.is_empty() || wanted == own {
        return Ok((own, 1.0));
    }
    if wanted.len() != 3 || !wanted.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(invalid("currency", "Use three letters, such as USD."));
    }
    match o.rate {
        Some(r) if r > 0.0 && r <= 1e6 => Ok((wanted, r)),
        _ => Err(invalid(
            "rate",
            "Write what one unit of this currency is worth in yours.",
        )),
    }
}

/// Nothing new goes to a supplier who is on hold.
fn open_for_orders(supplier: &RecordView) -> ApiResult<()> {
    if supplier.yes("onHold") {
        let why = "This supplier is on hold. Take the hold off first.";
        return Err(invalid("supplier", why));
    }
    Ok(())
}

pub async fn lines(records: &Records, org: &str, order: &str) -> ApiResult<Vec<RecordView>> {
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
    open_for_orders(&supplier)?;
    let (currency, rate) = currency_of(records, org, o)?;
    let store = if o.store.is_empty() {
        stock::main_store(records, org).await?
    } else {
        must(records, org, "stores", &o.store).await?
    };
    let mut ready = vec![];
    for (i, l) in o.lines.iter().enumerate() {
        let item = must(records, org, "items", &l.item).await?;
        let price = l.price.unwrap_or(item.f("cost") / rate);
        let tax = l.tax.unwrap_or(0.0);
        if exact(l.quantity) <= 0.0 || l.quantity > 1e9 || !(0.0..=1e7).contains(&price) {
            return Err(invalid(
                "lines",
                format!("Line {}: write how many, and the price of one.", i + 1),
            ));
        }
        if !(0.0..=100.0).contains(&tax) {
            let why = format!("Line {}: the tax is 0 to 100 percent.", i + 1);
            return Err(invalid("lines", why));
        }
        if o.lines[..i].iter().any(|x| x.item == l.item) {
            return Err(invalid(
                "lines",
                format!("{} is there twice.", item.s("name")),
            ));
        }
        ready.push((item, exact(l.quantity), rupees(price), tax));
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
    let net: f64 = ready.iter().map(|(_, q, p, _)| rupees(q * p)).sum();
    let tax: f64 = ready
        .iter()
        .map(|(_, q, p, t)| rupees(rupees(q * p) * t / 100.0))
        .sum();
    let number = format!(
        "PO{}",
        1000 + next_in(records, org, "purchase-orders").await?
    );
    let v = vals(json!({
        "number": number, "supplier": supplier.id, "supplierName": supplier.s("name"), "store": store.id, "status": "draft", "lines": ready.len(), "total": rupees(net + tax), "tax": rupees(tax), "currency": currency, "rate": rate, "received": 0, "expectedOn": expected, "note": o.note.trim(),
    }));
    let order = records
        .create(org, "purchase-orders", &v, None, who)
        .await?;
    for (item, quantity, price, tax) in &ready {
        let v = vals(
            json!({ "label": item.s("name"), "order": order.id, "item": item.id, "unit": item.s("unit"), "quantity": quantity, "received": 0, "price": price, "tax": tax, "total": rupees(quantity * price), "currency": currency }),
        );
        records.create(org, "purchase-lines", &v, None, who).await?;
    }
    Ok(order)
}

/// The lock of everything that changes an order or its invoices.
pub fn key(order: &str) -> String {
    format!("order:{order}")
}

/// The order goes to the supplier.
pub async fn send(records: &Records, org: &str, id: &str, who: &Actor) -> ApiResult<RecordView> {
    let order = locked(records, org, &key(id), async {
        let o = must(records, org, "purchase-orders", id).await?;
        if o.s("status") != "draft" {
            return Err(conflict("This order was sent already."));
        }
        open_for_orders(&must(records, org, "suppliers", o.s("supplier")).await?)?;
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
            if channel == "email"
                && !contacts::of_supplier(records, org, &supplier.id)
                    .await?
                    .is_empty()
            {
                body = format!(
                    "{body}\n\nSee it and confirm it here: {}",
                    contacts::link(org)
                );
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
        if o.s("booked") == "invoices" {
            return Err(conflict("An invoice of it is approved already."));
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
    /// What one cost in the end, without tax and in the currency of the order; empty for the price of the order.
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
        let rate = rate_of(&o);
        for (line, quantity, price) in &came {
            let c = Change { item: line.s("item"), store: o.s("store"), kind: "received", quantity: *quantity, cost: Some(rupees(price * rate)), order: id, note: o.s("number"), ..Change::default() };
            stock::change(records, org, &c, false, who).await?;
            let v = vals(json!({ "received": exact(line.f("received") + quantity) }));
            patch(records, org, "purchase-lines", &line.id, &v, who).await?;
            worth += quantity * price * rate * (1.0 + line.f("tax") / 100.0);
        }
        let all = lines(records, org, id).await?;
        let done = r.last || all.iter().all(|l| l.f("received") >= l.f("quantity"));
        let mut v = json!({ "status": if done { "received" } else { "partly" }, "received": rupees(worth) });
        if done {
            v["receivedOn"] = json!(records.today(org).await);
            // Finance books what came, unless it books the supplier's invoices.
            if o.s("booked").is_empty() && rupees(worth) > 0.0 {
                v["booked"] = json!("order");
            }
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
    let held = find(records, org, "suppliers", json!({ "onHold": true })).await?;
    let mut by: BTreeMap<String, Vec<NewLine>> = BTreeMap::new();
    for i in items {
        if i.s("supplier").is_empty()
            || held.iter().any(|s| s.id == i.s("supplier"))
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
            tax: None,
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
