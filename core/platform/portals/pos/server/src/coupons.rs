//! Coupons at the counter. Codes made in Marketing arrive as records by themselves (an event, not a call); each may be
//! limited to one outlet here. A bill that carries a code uses it up once; a bill voided gives the use back.

use crate::desk::{Desk, bad, flag, minor, num, text};
use crate::pricing::CouponRule;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;

const MODULE: &str = "coupons";

/// The coupon `code` names at `outlet`, or a reason in the `coupon` field why it does not apply.
pub async fn rule(d: &Desk<'_>, code: &str, outlet: &str) -> ApiResult<Option<CouponRule>> {
    let code = code.trim();
    if code.is_empty() {
        return Ok(None);
    }
    let all = d.find(MODULE, doc! {}).await?;
    let Some(c) = all
        .iter()
        .find(|c| text(&c.values, "code").eq_ignore_ascii_case(code))
    else {
        return Err(bad("coupon", "There is no coupon with this code."));
    };
    let v = &c.values;
    let today = crate::desk::now_iso();
    let today = &today[..10];
    let (from, until) = (text(v, "validFrom"), text(v, "validUntil"));
    let only = text(v, "outlet");
    let uses = num(v, "maxUses");
    if !flag(v, "active")
        || (!from.is_empty() && today < from)
        || (!until.is_empty() && today > until)
    {
        return Err(bad("coupon", "This coupon is not valid today."));
    }
    if !only.is_empty() && only != outlet {
        return Err(bad("coupon", "This coupon does not work at this outlet."));
    }
    if uses > 0.0 && num(v, "used") >= uses {
        return Err(bad("coupon", "This coupon has been used up."));
    }
    Ok(Some(CouponRule {
        code: text(v, "code").to_owned(),
        percent: num(v, "discountPct"),
        min_bill: minor(num(v, "minOrder")),
    }))
}

/// Counts a use (or gives one back with `-1`).
pub async fn count(d: &Desk<'_>, code: &str, by: i64) -> ApiResult<()> {
    if code.is_empty() {
        return Ok(());
    }
    let all = d.find(MODULE, doc! {}).await?;
    if let Some(c) = all.iter().find(|c| text(&c.values, "code") == code) {
        d.r.coll(MODULE)
            .update_one(
                doc! { "_id": &c.id, "orgId": d.org },
                doc! { "$inc": { "values.used": by } },
            )
            .await?;
    }
    Ok(())
}
