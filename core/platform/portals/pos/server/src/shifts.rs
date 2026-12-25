//! Shifts: a cashier opens a register with the cash in the drawer and closes it with the cash counted. What the drawer
//! should hold is what it opened with, plus the cash of the bills, less the cash given back. A shift keeps what the
//! opening checks found (`checks.rs`).

use crate::activity;
use crate::desk::{Desk, Values, bad, major, minor, now_iso, num, refuse, text};
use crate::staff::{self, Approval};
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::RecordView;
use serde_json::json;

pub const MODULE: &str = "shifts";

/// The open shift of a register, if there is one.
pub async fn open_on(d: &Desk<'_>, register: &str) -> ApiResult<Option<RecordView>> {
    let found = d
        .find(
            MODULE,
            doc! { "values.register": register, "values.status": "open" },
        )
        .await?;
    Ok(found.into_iter().next())
}

pub async fn open(
    d: &Desk<'_>,
    register: &str,
    staff_id: &str,
    pin: &str,
    opening: f64,
) -> ApiResult<RecordView> {
    let reg = d.maybe("registers", register).await?;
    let Some(reg) = reg.filter(|r| r.values.get("active") != Some(&json!(false))) else {
        return Err(bad("register", "Choose a register that is in use."));
    };
    if opening < 0.0 {
        return Err(bad(
            "openingCash",
            "The cash at the start cannot be below zero.",
        ));
    }
    let who = staff::check(d, staff_id, pin).await?;
    if open_on(d, register).await?.is_some() {
        return Err(refuse(
            "A shift is already open on this register. Close it first.",
        ));
    }
    let title = format!("{} · {}", text(&reg.values, "name"), &now_iso()[..10]);
    let checks = crate::checks::summary(&crate::checks::run(d, register, opening).await?);
    let v: Values = values_of(json!({
        "title": title, "register": register, "staff": who.id, "status": "open", "openedAt": now_iso(), "openingCash": opening,
        "checks": checks,
    }));
    let made = d.make(MODULE, &v, None).await?;
    let said = format!("Opened {title} for {}", text(&who.values, "name"));
    activity::note(d, "shifts", &said, &made.id).await;
    Ok(made)
}

fn values_of(v: serde_json::Value) -> Values {
    crate::desk::values(v)
}

/// What the drawer should hold now, in minor units.
pub async fn expected(d: &Desk<'_>, shift: &RecordView) -> ApiResult<i64> {
    let mut cents = minor(num(&shift.values, "openingCash"));
    for s in d.find("sales", doc! { "values.shift": &shift.id }).await? {
        cents += minor(num(&s.values, "cash"));
    }
    for r in d
        .find("refunds", doc! { "values.shift": &shift.id })
        .await?
    {
        cents -= minor(num(&r.values, "cash"));
    }
    Ok(cents)
}

/// Closes a shift with the cash counted. The cashier, owners and admins close it; for anybody else a manager's PIN does.
pub async fn close(
    d: &Desk<'_>,
    id: &str,
    counted: f64,
    note: &str,
    approval: Option<&Approval>,
) -> ApiResult<RecordView> {
    let shift = d.get(MODULE, id).await?;
    if text(&shift.values, "status") != "open" {
        return Err(refuse("This shift is already closed."));
    }
    if counted < 0.0 {
        return Err(bad("closingCash", "The cash counted cannot be below zero."));
    }
    if note.chars().count() > 300 {
        return Err(bad("note", "Use at most 300 characters."));
    }
    let owner = d.maybe(staff::MODULE, text(&shift.values, "staff")).await?;
    let own = owner.as_ref().is_some_and(|o| {
        !text(&o.values, "email").is_empty() && text(&o.values, "email") == d.email()
    });
    if !d.boss && !own {
        staff::approve(d, approval, "to close another cashier's shift").await?;
    }
    let want = expected(d, &shift).await?;
    let mut set = Values::new();
    for (k, v) in [
        ("status", json!("closed")),
        ("closedAt", json!(now_iso())),
        ("expectedCash", json!(major(want))),
        ("closingCash", json!(counted)),
        ("variance", json!(major(minor(counted) - want))),
        ("note", json!(note)),
    ] {
        set.insert(k.to_owned(), v);
    }
    let closed = d.change(MODULE, &shift, set).await?;
    let said = format!(
        "Closed {} with {} counted, {} expected",
        text(&closed.values, "title"),
        d.money(minor(counted)),
        d.money(want)
    );
    activity::note(d, "shifts", &said, id).await;
    Ok(closed)
}

/// A shift with what its drawer should hold, for the pages.
pub async fn shown(d: &Desk<'_>, shift: &RecordView) -> ApiResult<serde_json::Value> {
    let mut v = json!({ "id": shift.id, "version": shift.version, "values": shift.values });
    if text(&shift.values, "status") == "open" {
        v["expected"] = json!(major(expected(d, shift).await?));
    }
    Ok(v)
}

pub fn not_open() -> ApiError {
    refuse("Open a shift on this register first.")
}
