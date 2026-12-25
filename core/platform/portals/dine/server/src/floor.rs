//! The tables of a restaurant: who sits where, what they ask for, and the QR code they order from.

use crate::kit::{Get, find, invalid, missing, must, now_ms, patch, random_code, stamp, vals};
use crate::menu;
use crate::orders::LIVE;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Value, json};

pub const CALLS: [&str; 3] = ["waiter", "bill", "water"];

/// The tables with their open orders and the reservations of the next three hours.
pub async fn floor(records: &Records, org: &str, branch: &str) -> ApiResult<Value> {
    let here = |mut f: Value| {
        if !branch.is_empty() {
            f["branch"] = json!(branch);
        }
        f
    };
    let tables = find(
        records,
        org,
        "tables",
        here(json!({ "active": { "$ne": false } })),
    )
    .await?;
    let open = json!({ "kind": "dine-in", "status": { "$in": LIVE } });
    let orders = find(records, org, "orders", here(open)).await?;
    let soon =
        json!({ "status": "booked", "startsAt": { "$lt": stamp(now_ms() + 3 * 3_600_000) } });
    let booked = find(records, org, "reservations", here(soon)).await?;
    let rows: Vec<Value> = tables
        .iter()
        .map(|t| {
            let mine: Vec<Value> = orders
                .iter()
                .filter(|o| o.s("table") == t.id)
                .map(|o| json!({ "id": o.id, "number": o.s("number"), "status": o.s("status"), "total": o.f("total"), "due": o.f("due"), "createdAt": o.created_at }))
                .collect();
            let next = booked.iter().find(|r| r.s("table") == t.id);
            let next = next.map(|r| json!({ "id": r.id, "name": r.s("name"), "startsAt": r.s("startsAt"), "guests": r.f("guests") }));
            json!({
                "id": t.id, "name": t.s("name"), "branch": t.s("branch"), "area": t.s("area"), "seats": t.f("seats"), "status": t.s("status"),
                "call": t.s("call"), "calledAt": t.s("calledAt"), "code": t.s("code"), "orders": mine, "next": next,
            })
        })
        .collect();
    Ok(json!({ "tables": rows }))
}

/// A table whose guests left: free once nobody else sits there, or to be cleaned first.
pub async fn left(
    records: &Records,
    org: &str,
    table: &str,
    clean: bool,
    who: &Actor,
) -> ApiResult<()> {
    let open = json!({ "table": table, "status": { "$in": LIVE } });
    if !find(records, org, "orders", open).await?.is_empty() {
        return Ok(());
    }
    let status = if clean { "cleaning" } else { "free" };
    let v = vals(json!({ "status": status, "call": null, "calledAt": null }));
    match records.get(org, "tables", table).await? {
        Some(t) if t.deleted_at.is_none() => patch(records, org, "tables", table, &v, who)
            .await
            .map(|_| ()),
        _ => Ok(()),
    }
}

/// The team says how a table stands.
pub async fn set(
    records: &Records,
    org: &str,
    table: &str,
    status: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    if !["free", "busy", "cleaning"].contains(&status) {
        return Err(invalid("status", "Choose free, busy or cleaning."));
    }
    let v = vals(json!({ "status": status }));
    patch(records, org, "tables", table, &v, who).await
}

/// Guests ask for something ("" when they got it).
pub async fn call(
    records: &Records,
    org: &str,
    table: &str,
    what: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    if !what.is_empty() && !CALLS.contains(&what) {
        return Err(invalid("what", "Choose waiter, bill or water."));
    }
    let v = if what.is_empty() {
        json!({ "call": null, "calledAt": null })
    } else {
        json!({ "call": what, "calledAt": stamp(now_ms()) })
    };
    patch(records, org, "tables", table, &vals(v), who).await
}

/// A new QR code; the old one stops working.
pub async fn renew(
    records: &Records,
    org: &str,
    table: &str,
    who: &Actor,
) -> ApiResult<RecordView> {
    let v = vals(json!({ "code": random_code(12) }));
    patch(records, org, "tables", table, &v, who).await
}

/// The table of a QR code.
pub async fn by_code(records: &Records, org: &str, code: &str) -> ApiResult<RecordView> {
    let found = if code.len() == 12 {
        find(records, org, "tables", json!({ "code": code })).await?
    } else {
        vec![]
    };
    match found.into_iter().next() {
        Some(t) if menu::on(&t, "active") => Ok(t),
        _ => Err(missing("This table")),
    }
}

/// The restaurant of a table.
pub async fn branch(records: &Records, org: &str, table: &RecordView) -> ApiResult<RecordView> {
    must(records, org, "branches", table.s("branch")).await
}
