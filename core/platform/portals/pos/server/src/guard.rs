//! Rules for the records people edit on the generic pages, over MCP and in workflows. Money and who did what are never
//! typed: bills, shifts, refunds, devices and offers change only through the counter's own actions; the PIN flag of a
//! staff member and the use count of a coupon keep what the counter set. A menu item's sizes, extras and hours must
//! read right; a table stands on the plan.

use crate::desk::{bad, num};
use crate::staff::keep_pin_flag;
use portal_engine::error::ApiResult;
use portal_engine::extension::{Draft, WriteKind};
use serde_json::json;

fn percent(draft: &Draft, field: &str) -> ApiResult<()> {
    if (0.0..=100.0).contains(&num(&draft.values, field)) {
        Ok(())
    } else {
        Err(bad(field, "Use a percent from 0 to 100."))
    }
}

pub fn check(draft: &mut Draft) -> ApiResult<()> {
    if matches!(draft.kind, WriteKind::Delete | WriteKind::Restore) {
        return Ok(());
    }
    match draft.module.as_str() {
        "staff" => keep_pin_flag(&mut draft.values, draft.current.as_ref()),
        "items" if num(&draft.values, "price") < 0.0 => {
            return Err(bad("price", "A price cannot be below zero."));
        }
        "items" => crate::menu::check_item(&draft.values)?,
        "tables" => {
            if !(0.0..=500.0).contains(&num(&draft.values, "seats")) {
                return Err(bad("seats", "Use 0 to 500 seats."));
            }
            for key in ["x", "y"] {
                let at = num(&draft.values, key).clamp(0.0, 100.0);
                draft.values.insert(key.into(), json!(at));
            }
        }
        "taxes" => percent(draft, "rate")?,
        "coupons" => {
            percent(draft, "discountPct")?;
            let used = draft
                .current
                .as_ref()
                .map_or(0.0, |c| num(&c.values, "used"));
            draft.values.insert("used".into(), json!(used));
        }
        _ => {}
    }
    Ok(())
}
