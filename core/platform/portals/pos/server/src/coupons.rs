//! Coupons at the counter and on the table's page. Codes made in Marketing arrive as records by themselves (an event, not
//! a call); each may be limited to one outlet, or to a number of uses for each phone number, here. A coupon is shown to
//! guests on the table QR, or put on their orders by itself, when its record says so. A bill that carries a code uses it
//! up once; a bill voided gives the use back.

use crate::desk::{Desk, Values, bad, flag, major, minor, num, text};
use crate::orders;
use crate::pricing::CouponRule;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::records::RecordView;
use serde_json::{Value, json};

const MODULE: &str = "coupons";

fn reads(v: &Values) -> CouponRule {
    CouponRule {
        code: text(v, "code").to_owned(),
        percent: num(v, "discountPct"),
        min_bill: minor(num(v, "minOrder")),
        per_guest: num(v, "perGuest"),
    }
}

async fn named(d: &Desk<'_>, code: &str) -> ApiResult<Option<RecordView>> {
    let all = d.find(MODULE, doc! {}).await?;
    let same = |c: &RecordView| text(&c.values, "code").eq_ignore_ascii_case(code.trim());
    Ok(all.into_iter().find(same))
}

/// Why a coupon does not apply at `outlet` today, if it does not.
fn wrong(v: &Values, outlet: &str) -> Option<&'static str> {
    let today = crate::desk::now_iso();
    let today = &today[..10];
    let (from, until) = (text(v, "validFrom"), text(v, "validUntil"));
    let only = text(v, "outlet");
    let uses = num(v, "maxUses");
    if !flag(v, "active")
        || (!from.is_empty() && today < from)
        || (!until.is_empty() && today > until)
    {
        Some("This coupon is not valid today.")
    } else if !only.is_empty() && only != outlet {
        Some("This coupon does not work at this outlet.")
    } else if uses > 0.0 && num(v, "used") >= uses {
        Some("This coupon has been used up.")
    } else {
        None
    }
}

/// The coupon `code` names at `outlet`, or a reason in the `coupon` field why it does not apply. With a `phone` the uses
/// of that guest count too.
pub async fn rule(
    d: &Desk<'_>,
    code: &str,
    outlet: &str,
    phone: Option<&str>,
) -> ApiResult<Option<CouponRule>> {
    if code.trim().is_empty() {
        return Ok(None);
    }
    let Some(c) = named(d, code).await? else {
        return Err(bad("coupon", "There is no coupon with this code."));
    };
    if let Some(why) = wrong(&c.values, outlet) {
        return Err(bad("coupon", why));
    }
    let rule = reads(&c.values);
    if let Some(phone) = phone.filter(|_| rule.per_guest > 0.0) {
        if digits(phone).is_empty() {
            return Err(bad(
                "coupon",
                "This coupon is limited for each guest. Write the phone number first.",
            ));
        }
        if had(d, &rule.code, phone).await? >= rule.per_guest {
            return Err(bad(
                "coupon",
                "This phone number has used this coupon as often as it may.",
            ));
        }
    }
    Ok(Some(rule))
}

/// The coupon an order already carries: it stays as it was given, also when it has ended since.
pub async fn kept(d: &Desk<'_>, code: &str) -> ApiResult<Option<CouponRule>> {
    if code.is_empty() {
        return Ok(None);
    }
    Ok(named(d, code).await?.map(|c| reads(&c.values)))
}

/// The last ten digits of a phone number, so that one typed with and without its country code is the same.
fn digits(phone: &str) -> String {
    let all: Vec<char> = phone.chars().filter(char::is_ascii_digit).collect();
    all[all.len().saturating_sub(10)..].iter().collect()
}

/// How often a phone number used a code: on bills that stand, and on orders not billed yet.
#[allow(clippy::cast_precision_loss)]
async fn had(d: &Desk<'_>, code: &str, phone: &str) -> ApiResult<f64> {
    let me = digits(phone);
    let bills = doc! { "values.coupon": code, "values.status": { "$ne": "voided" } };
    let bills = d.find("sales", bills).await?;
    let open = doc! { "values.coupon": code, "values.status": { "$in": orders::LIVE.to_vec() } };
    let open = d.find(orders::MODULE, open).await?;
    let mine = |all: &[RecordView], key: &str| {
        let same = all.iter().filter(|r| digits(text(&r.values, key)) == me);
        same.count()
    };
    Ok((mine(&bills, "customerPhone") + mine(&open, "guestPhone")) as f64)
}

/// The coupons guests may see on the page of a table at `outlet`.
pub async fn for_guests(d: &Desk<'_>, outlet: &str) -> ApiResult<Vec<Value>> {
    let shown = d.find(MODULE, doc! { "values.onQr": true }).await?;
    let good = shown.iter().filter(|c| wrong(&c.values, outlet).is_none());
    let view = |c: &RecordView| {
        let (v, r) = (&c.values, reads(&c.values));
        json!({
            "code": r.code, "description": text(v, "description"), "percent": r.percent, "minBill": major(r.min_bill),
            "auto": flag(v, "auto"), "perGuest": r.per_guest,
        })
    };
    Ok(good.map(view).collect())
}

/// The best coupon that goes on a table QR order of `subtotal` by itself, for this guest.
pub async fn by_itself(
    d: &Desk<'_>,
    outlet: &str,
    phone: &str,
    subtotal: i64,
) -> ApiResult<String> {
    let mut best = CouponRule::default();
    for c in d.find(MODULE, doc! { "values.auto": true }).await? {
        let r = reads(&c.values);
        if r.percent <= best.percent || subtotal < r.min_bill {
            continue;
        }
        if rule(d, &r.code, outlet, Some(phone)).await.is_ok() {
            best = r;
        }
    }
    Ok(best.code)
}

/// Counts a use (or gives one back with `-1`).
pub async fn count(d: &Desk<'_>, code: &str, by: i64) -> ApiResult<()> {
    if code.is_empty() {
        return Ok(());
    }
    if let Some(c) = named(d, code).await? {
        d.r.coll(MODULE)
            .update_one(
                doc! { "_id": &c.id, "orgId": d.org },
                doc! { "$inc": { "values.used": by } },
            )
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::digits;

    #[test]
    fn a_phone_number_is_the_same_with_its_country_code() {
        assert_eq!(digits("+91 90000 00000"), digits("9000000000"));
        assert_eq!(digits("12"), "12");
    }
}
