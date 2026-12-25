//! What changes on an open order besides its lines: a party that takes another table, and an item taken off after it went
//! to the kitchen. The item needs a manager's yes and stays on the order, with who took it off and why.

use crate::activity;
use crate::after::reason_ok;
use crate::desk::{Desk, Values, bad, now_iso, refuse, text, values};
use crate::kitchen;
use crate::orders::{self, Order, OrderLine, Voided};
use crate::service;
use crate::staff::{self, Approval};
use portal_engine::error::{ApiError, ApiResult};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

/// Moves an open dine-in order, with its kitchen tickets, to another table.
pub async fn to_table(d: &Desk<'_>, id: &str, table: &str) -> ApiResult<Order> {
    let o = orders::live(d, id).await?;
    if text(&o.rec.values, "kind") != "dine-in" {
        return Err(refuse("Only a dine-in order has a table."));
    }
    let from = o.table().to_owned();
    if from == table {
        return Err(bad("table", "The order is at this table already."));
    }
    let to = d.maybe(service::TABLES, table).await?;
    let Some(to) = to.filter(|t| t.values.get("active") != Some(&json!(false))) else {
        return Err(bad("table", "Choose a table that is in use."));
    };
    let session = service::follow(d, &o.rec, &to).await?;
    let set = values(json!({ "table": to.id, "session": session }));
    let moved = orders::save(d, &o, set).await?;
    kitchen::to_table(d, id, &to.id).await?;
    service::vacated(d, &from, &to.id).await?;
    let said = format!(
        "Moved order {} to {}",
        text(&moved.rec.values, "number"),
        text(&to.values, "name")
    );
    activity::note(d, "orders", &said, id).await;
    Ok(moved)
}

/// What is taken off a line that went to the kitchen.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default)]
pub struct VoidLine {
    /// How many; all of the line when 0.
    pub qty: f64,
    /// A reason of the organization's list: wrong-bill, defective, changed-mind, overcharged or other.
    pub cause: String,
    pub note: String,
    /// A manager's staff id and PIN.
    pub approval: Option<Approval>,
}

/// Takes a sent line (or part of it) off the bill, with a manager's PIN. It stays on the order as voided, and the kitchen
/// reads on its ticket that it is not wanted.
pub async fn void_line(d: &Desk<'_>, id: &str, line: &str, v: &VoidLine) -> ApiResult<Order> {
    let mut o = orders::live(d, id).await?;
    let Some(at) = o.detail.lines.iter().position(|l| l.id == line) else {
        return Err(ApiError::not_found("There is no such line."));
    };
    let l = &o.detail.lines[at];
    if l.ticket.is_empty() {
        return Err(refuse("This line was not sent yet. Change it instead."));
    }
    if !l.due() {
        return Err(refuse("This line is billed or taken off already."));
    }
    o.not_paid("made smaller")?;
    let qty = if v.qty == 0.0 { l.qty } else { v.qty };
    if !(qty > 0.0 && qty <= l.qty) {
        return Err(bad("qty", format!("Take off from 1 to {}.", l.qty)));
    }
    if v.note.chars().count() > 300 {
        return Err(bad("note", "Use at most 300 characters."));
    }
    reason_ok(d, &v.cause)?;
    let by = staff::approve(d, v.approval.as_ref(), "to take off an item that was sent").await?;
    let off = OrderLine {
        id: orders::line_id(),
        qty,
        voided: Some(Voided {
            reason: v.cause.clone(),
            note: v.note.trim().to_owned(),
            by: d.email().to_owned(),
            approved_by: by.clone(),
            at: now_iso(),
        }),
        ..l.clone()
    };
    let left = l.qty - qty;
    if left > 0.0 {
        o.detail.lines[at].qty = left;
        o.detail.lines.insert(at + 1, off.clone());
    } else {
        o.detail.lines[at] = off.clone();
    }
    let done = orders::save(d, &o, Values::new()).await?;
    let gone = !done
        .detail
        .lines
        .iter()
        .any(|x| x.ticket == off.ticket && x.voided.is_none());
    kitchen::take_off(d, &off, gone).await?;
    let said = format!(
        "Took {qty} × {} off order {}, approved by {by}",
        off.name,
        text(&done.rec.values, "number")
    );
    activity::note(d, "orders", &said, id).await;
    Ok(done)
}
