//! The floor and the service: tables with their place on the plan and status, a visit from the moment a party sits down
//! until the table is cleared, calls of the guests (a waiter, the bill) and tasks of the staff (a table to clear).

use crate::desk::{Desk, bad, major, minor, now_iso, num, refuse, text, values};
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::NewLink;
use portal_engine::records::RecordView;
use serde_json::{Value, json};

pub const TABLES: &str = "tables";
pub const REQUESTS: &str = "requests";
pub const SESSIONS: &str = "sessions";
const STATUSES: [&str; 4] = ["free", "busy", "reserved", "cleaning"];
/// The kind of public page a table's QR opens.
pub const TABLE_PAGE: &str = "table";

/// The open visit at a table, or a new one; the table is busy from now.
pub async fn seat(d: &Desk<'_>, table: &RecordView, guests: f64) -> ApiResult<String> {
    if let Some(s) = open_visit(d, &table.id).await? {
        return Ok(s.id);
    }
    let v = values(json!({
        "title": format!("{} · {}", text(&table.values, "name"), &now_iso()[..16].replace('T', " ")), "table": table.id,
        "status": "open", "startedAt": now_iso(), "guests": guests.max(0.0), "orders": 0, "total": 0,
    }));
    let made = d.make(SESSIONS, &v, None).await?;
    if text(&table.values, "status") != "busy" {
        d.change(TABLES, table, values(json!({ "status": "busy" })))
            .await?;
    }
    Ok(made.id)
}

async fn open_visit(d: &Desk<'_>, table: &str) -> ApiResult<Option<RecordView>> {
    let found = d
        .find(
            SESSIONS,
            doc! { "values.table": table, "values.status": "open" },
        )
        .await?;
    Ok(found.into_iter().next())
}

/// Orders at a table that are not billed or cancelled.
pub async fn open_orders(d: &Desk<'_>, table: &str) -> ApiResult<Vec<RecordView>> {
    d.find(
        crate::orders::MODULE,
        doc! { "values.table": table, "values.status": { "$in": crate::orders::LIVE.to_vec() } },
    )
    .await
}

/// After an order of a table is billed: the visit counts it, and with nothing else open the table is to be cleared.
pub async fn billed(d: &Desk<'_>, order: &RecordView, total: i64) -> ApiResult<()> {
    let table = text(&order.values, "table");
    if table.is_empty() {
        return Ok(());
    }
    if let Some(s) = d.maybe(SESSIONS, text(&order.values, "session")).await? {
        let set = values(
            json!({ "orders": num(&s.values, "orders") + 1.0, "total": major(minor(num(&s.values, "total")) + total) }),
        );
        d.change(SESSIONS, &s, set).await?;
    }
    if open_orders(d, table).await?.is_empty() {
        let name = d
            .maybe(TABLES, table)
            .await?
            .map(|t| text(&t.values, "name").to_owned())
            .unwrap_or_default();
        task(
            d,
            table,
            "clear",
            &format!("Clear {name}"),
            "system",
            &order.id,
        )
        .await?;
    }
    Ok(())
}

/// After an order is cancelled: a visit with nothing billed and nothing open ends, and the table is free again.
pub async fn left(d: &Desk<'_>, order: &RecordView) -> ApiResult<()> {
    let table = text(&order.values, "table");
    if table.is_empty() || !open_orders(d, table).await?.is_empty() {
        return Ok(());
    }
    if let Some(s) = open_visit(d, table).await?
        && num(&s.values, "orders") == 0.0
    {
        free(d, table).await?;
    }
    Ok(())
}

/// The visit an order has at the table it moves to: the one that goes on there; or its own visit, which moves along when
/// the order was the last one open at its table; or a new one.
pub async fn follow(d: &Desk<'_>, order: &RecordView, to: &RecordView) -> ApiResult<String> {
    if let Some(s) = open_visit(d, &to.id).await? {
        return Ok(s.id);
    }
    let from = text(&order.values, "table");
    if open_orders(d, from).await?.len() < 2
        && let Some(s) = open_visit(d, from).await?
    {
        d.change(SESSIONS, &s, values(json!({ "table": to.id })))
            .await?;
        if text(&to.values, "status") != "busy" {
            d.change(TABLES, to, values(json!({ "status": "busy" })))
                .await?;
        }
        return Ok(s.id);
    }
    seat(d, to, num(&order.values, "guests")).await
}

/// After an order left `from` for `to`: with nothing else open there, the guests' calls go along and the table is free.
pub async fn vacated(d: &Desk<'_>, from: &str, to: &str) -> ApiResult<()> {
    if !open_orders(d, from).await?.is_empty() {
        return Ok(());
    }
    let calls =
        doc! { "values.table": from, "values.status": "open", "values.kind": { "$ne": "clear" } };
    for c in d.find(REQUESTS, calls).await? {
        d.change(REQUESTS, &c, values(json!({ "table": to })))
            .await?;
    }
    free(d, from).await
}

/// The table is free: its visit ends.
async fn free(d: &Desk<'_>, table: &str) -> ApiResult<()> {
    if let Some(s) = open_visit(d, table).await? {
        d.change(
            SESSIONS,
            &s,
            values(json!({ "status": "closed", "endedAt": now_iso() })),
        )
        .await?;
    }
    if let Some(t) = d.maybe(TABLES, table).await?
        && text(&t.values, "status") != "free"
    {
        d.change(TABLES, &t, values(json!({ "status": "free" })))
            .await?;
    }
    Ok(())
}

async fn task(
    d: &Desk<'_>,
    table: &str,
    kind: &str,
    title: &str,
    from: &str,
    order: &str,
) -> ApiResult<RecordView> {
    let same = d
        .find(
            REQUESTS,
            doc! { "values.table": table, "values.kind": kind, "values.status": "open" },
        )
        .await?;
    if let Some(open) = same.into_iter().next() {
        return Ok(open);
    }
    let v = values(
        json!({ "title": title, "kind": kind, "table": table, "order": order, "from": from, "status": "open" }),
    );
    d.make(REQUESTS, &v, None).await
}

/// A call from a guest at a table, or a task the staff set: the same open call of a table is not made twice.
pub async fn call(
    d: &Desk<'_>,
    table: &str,
    kind: &str,
    note: &str,
    from: &str,
) -> ApiResult<RecordView> {
    let Some(t) = d.maybe(TABLES, table).await? else {
        return Err(bad("table", "Choose a table."));
    };
    let kinds = d.r.offered(d.org, REQUESTS, "kind");
    let Some((_, label)) = kinds.into_iter().find(|k| k.0 == kind) else {
        return Err(bad("kind", "Choose one of the options."));
    };
    let rec = task(
        d,
        &t.id,
        kind,
        &format!("{label} · {}", text(&t.values, "name")),
        from,
        "",
    )
    .await?;
    let note: String = note.trim().chars().take(300).collect();
    if note.is_empty() || text(&rec.values, "note") == note {
        return Ok(rec);
    }
    d.change(REQUESTS, &rec, values(json!({ "note": note })))
        .await
}

/// A call answered or a task done. A table cleared is free again and its visit ends.
pub async fn done(d: &Desk<'_>, id: &str) -> ApiResult<RecordView> {
    let r = d.get(REQUESTS, id).await?;
    if text(&r.values, "status") == "done" {
        return Err(refuse("This was already done."));
    }
    let rec = d
        .change(
            REQUESTS,
            &r,
            values(json!({ "status": "done", "doneBy": d.email(), "doneAt": now_iso() })),
        )
        .await?;
    if text(&rec.values, "kind") == "clear"
        && open_orders(d, text(&rec.values, "table")).await?.is_empty()
    {
        free(d, text(&rec.values, "table")).await?;
    }
    Ok(rec)
}

/// Sets a table's status by hand; a table set free ends its visit, when nothing is open there.
pub async fn set_status(d: &Desk<'_>, id: &str, status: &str) -> ApiResult<RecordView> {
    if !STATUSES.contains(&status) {
        return Err(bad("status", "Choose free, busy, reserved or to clear."));
    }
    let t = d.get(TABLES, id).await?;
    if status == "free" {
        if !open_orders(d, id).await?.is_empty() {
            return Err(refuse("This table has orders that are not billed."));
        }
        free(d, id).await?;
        return d.get(TABLES, id).await;
    }
    d.change(TABLES, &t, values(json!({ "status": status })))
        .await
}

/// Where a table stands on the plan, in percent of its width and height.
pub async fn place(d: &Desk<'_>, id: &str, x: f64, y: f64) -> ApiResult<RecordView> {
    let t = d.get(TABLES, id).await?;
    let at = |n: f64| (n.clamp(0.0, 100.0) * 10.0).round() / 10.0;
    d.change(TABLES, &t, values(json!({ "x": at(x), "y": at(y) })))
        .await
}

/// The link of a table's QR: made the first time, and made anew (the old one stops working) when `renew`.
pub async fn qr(d: &Desk<'_>, id: &str, renew: bool) -> ApiResult<Value> {
    let t = d.get(TABLES, id).await?;
    let held = d.detail(TABLES, id).await?;
    if let (false, Ok(url)) = (renew, held.get_str("url")) {
        return Ok(json!({ "url": url, "table": text(&t.values, "name") }));
    }
    d.boss_only("make the QR of a table")?;
    if let Ok(old) = held.get_str("link") {
        // An old link that is gone already needs no revoking.
        if let Err(e) = d.r.links().revoke(d.org, old).await {
            tracing::warn!(org = %d.org, error = %e.message, "the old QR link of a table could not be revoked");
        }
    }
    let made =
        d.r.links()
            .create(d.org, NewLink::new(TABLE_PAGE, id, d.email()))
            .await?;
    let url = made
        .url
        .clone()
        .ok_or_else(|| ApiError::internal(&"the link has no address"))?;
    d.put_detail(TABLES, id, doc! { "link": &made.id, "url": &url })
        .await?;
    Ok(json!({ "url": url, "table": text(&t.values, "name") }))
}

/// The QR links of every table in use, to print in one go. Owners and admins make the ones that are missing; for others
/// `missing` names the tables without one.
pub async fn stickers(d: &Desk<'_>) -> ApiResult<Value> {
    let mut tables = d
        .find(TABLES, doc! { "values.active": { "$ne": false } })
        .await?;
    tables.sort_by(|a, b| text(&a.values, "name").cmp(text(&b.values, "name")));
    let (mut made, mut missing) = (Vec::new(), Vec::new());
    for t in &tables {
        let has = d.detail(TABLES, &t.id).await?.get_str("url").is_ok();
        if has || d.boss {
            made.push(qr(d, &t.id, false).await?);
        } else {
            missing.push(text(&t.values, "name").to_owned());
        }
    }
    let shop = crate::rules::Rules::load(d).await?.shop;
    Ok(json!({ "shop": shop, "tables": made, "missing": missing }))
}

/// The floor: the areas, every table with its status, open orders, calls and the visit now.
pub async fn floor(d: &Desk<'_>) -> ApiResult<Value> {
    let orders = d
        .find(
            crate::orders::MODULE,
            doc! { "values.status": { "$in": crate::orders::LIVE.to_vec() } },
        )
        .await?;
    let calls = d.find(REQUESTS, doc! { "values.status": "open" }).await?;
    let visits = d.find(SESSIONS, doc! { "values.status": "open" }).await?;
    let mut tables = d
        .find(TABLES, doc! { "values.active": { "$ne": false } })
        .await?;
    tables.sort_by(|a, b| text(&a.values, "name").cmp(text(&b.values, "name")));
    let shown: Vec<Value> = tables
        .iter()
        .map(|t| {
            let mine: Vec<&RecordView> = orders.iter().filter(|o| text(&o.values, "table") == t.id).collect();
            let due: f64 = mine.iter().map(|o| num(&o.values, "total")).sum();
            let since = visits.iter().find(|s| text(&s.values, "table") == t.id).map(|s| text(&s.values, "startedAt").to_owned());
            let asks: Vec<Value> = calls
                .iter()
                .filter(|c| text(&c.values, "table") == t.id)
                .map(|c| json!({ "id": c.id, "kind": text(&c.values, "kind"), "title": text(&c.values, "title"), "note": text(&c.values, "note") }))
                .collect();
            json!({
                "id": t.id, "version": t.version, "name": text(&t.values, "name"), "area": text(&t.values, "area"), "kind": text(&t.values, "kind"),
                "seats": num(&t.values, "seats"), "x": num(&t.values, "x"), "y": num(&t.values, "y"), "status": text(&t.values, "status"),
                "orders": mine.iter().map(|o| json!({ "id": o.id, "number": text(&o.values, "number"), "status": text(&o.values, "status"), "total": num(&o.values, "total") })).collect::<Vec<_>>(),
                "due": due, "since": since, "calls": asks,
            })
        })
        .collect();
    let areas: Vec<Value> =
        d.r.offered(d.org, TABLES, "area")
            .into_iter()
            .map(|(value, label)| json!({ "value": value, "label": label }))
            .collect();
    Ok(json!({ "areas": areas, "tables": shown }))
}
