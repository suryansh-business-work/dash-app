//! Rules for the records the team edits directly: services, people and rooms, places, holidays, price rules,
//! cancellation rules and coupons.

use crate::bookings;
use crate::cx::{Cx, Read, Values, bad, iso, now, taken};
use crate::events;
use crate::zone::{minutes, zone};
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::records::{Actor, Records};
use portal_engine::tenancy;
use serde_json::{Value, json};

fn within(v: &Values, field: &str, least: i64, most: i64) -> ApiResult<()> {
    let Some(n) = v.get(field).and_then(Value::as_f64) else {
        return Ok(());
    };
    #[allow(clippy::cast_precision_loss)]
    let fits = n.fract() == 0.0 && n >= least as f64 && n <= most as f64;
    if fits {
        return Ok(());
    }
    Err(bad(
        field,
        format!("Use a whole number from {least} to {most}."),
    ))
}

fn in_order(v: &Values, from: &str, until: &str) -> ApiResult<()> {
    if !v.s(from).is_empty() && !v.s(until).is_empty() && v.s(until) < v.s(from) {
        return Err(bad(until, "Use a day after the first one."));
    }
    Ok(())
}

/// Does something to come still need it?
async fn needed(cx: Cx<'_>, module: &str, id: &str) -> ApiResult<bool> {
    let ahead = |status: &[&str], of: Vec<Document>| {
        let status: Vec<&str> = status.to_vec();
        doc! { "values.endsAt": { "$gt": iso(now()) }, "values.status": { "$in": status }, "$or": of }
    };
    let (booked, held) = match module {
        "services" => (doc! { "values.service": id }, None),
        "places" => (
            doc! { "values.place": id },
            Some(doc! { "values.place": id }),
        ),
        _ => (
            doc! { "detail.crew": id },
            Some(doc! { "$or": [{ "values.leader": id }, { "values.room": id }] }),
        ),
    };
    let booked = ahead(&["pending", "confirmed"], vec![booked]);
    if !cx.find(bookings::MODULE, booked, doc! {}).await?.is_empty() {
        return Ok(true);
    }
    let Some(held) = held else {
        return Ok(false);
    };
    let held = ahead(&["draft", "published"], vec![held]);
    Ok(!cx.find(events::MODULE, held, doc! {}).await?.is_empty())
}

/// Prices, refunds and discounts are for owners and admins.
async fn may_price(records: &Records, draft: &Draft) -> ApiResult<()> {
    if draft.via == Via::Reaction
        || !matches!(
            draft.module.as_str(),
            "price-rules" | "policies" | "coupons"
        )
    {
        return Ok(());
    }
    let members = tenancy::members(&records.db, &draft.org).await?;
    let plain = members
        .iter()
        .any(|m| m.email == draft.actor && m.role == "member");
    crate::staff::boss(!plain, "change prices and refunds")
}

pub async fn check(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    may_price(records, draft).await?;
    let who = Actor::person(&draft.actor);
    let org = draft.org.clone();
    let cx = Cx {
        r: records,
        org: &org,
        who: &who,
    };
    if draft.kind == WriteKind::Delete {
        let id = draft
            .current
            .as_ref()
            .map(|c| c.id.clone())
            .unwrap_or_default();
        let shared = matches!(draft.module.as_str(), "services" | "resources" | "places");
        if shared && needed(cx, &draft.module, &id).await? {
            return Err(taken(
                "Bookings to come still need this. Move or cancel them first, or switch it off.",
            ));
        }
        return Ok(());
    }
    let v = &mut draft.values;
    match draft.module.as_str() {
        "services" => {
            for (field, least, most) in [
                ("duration", 5, 1440),
                ("step", 5, 1440),
                ("before", 0, 480),
                ("after", 0, 480),
                ("seats", 1, 10_000),
                ("maxGuests", 1, 100),
                ("noticeHours", 0, 2160),
                ("daysAhead", 1, 365),
            ] {
                within(v, field, least, most)?;
            }
            crate::lengths::check(v)?;
            if v.n("maxGuests") > v.n("seats") {
                return Err(bad(
                    "maxGuests",
                    "One booking cannot have more people than there are places.",
                ));
            }
            if v.cents("fee") < 0 {
                return Err(bad("fee", "Use an amount from 0."));
            }
            if v.cents("deposit") > 0 && v.s("payment") != "before" {
                return Err(bad(
                    "deposit",
                    "A part is only paid before when people pay before.",
                ));
            }
        }
        "resources" => within(v, "seats", 1, 100_000)?,
        "places" if !v.s("timeZone").is_empty() => {
            zone(&records.db, v.s("timeZone")).await?;
        }
        "holidays" => in_order(v, "from", "until")?,
        "policies" => {
            for field in ["fullHours", "partHours", "changeHours"] {
                within(v, field, 0, 8760)?;
            }
            within(v, "partPercent", 0, 100)?;
            within(v, "moves", 0, 100)?;
            if v.n("partPercent") > 0 && v.n("partHours") >= v.n("fullHours") {
                return Err(bad("partHours", "Use fewer hours than for all money back."));
            }
        }
        "price-rules" => {
            in_order(v, "from", "until")?;
            let times = (minutes(v.s("fromTime")), minutes(v.s("untilTime")));
            if matches!(times, (Some(a), Some(b)) if a >= b) {
                return Err(bad("untilTime", "Use a time after the first one."));
            }
            let amount = v.cents("amount");
            if amount < 0 || (v.s("change") == "less" && amount > 10_000) {
                return Err(bad("amount", "Use a price from 0, or a percent up to 100."));
            }
        }
        "coupons" => {
            in_order(v, "validFrom", "validUntil")?;
            let code = v.s("code").trim().to_uppercase();
            v.insert("code".into(), code.into());
            if v.cents("discountPct") > 10_000 || v.cents("discountPct") < 0 {
                return Err(bad("discountPct", "Use a percent up to 100."));
            }
            // Counted here, never typed in.
            let used = draft.current.as_ref().map_or(0, |c| c.values.n("used"));
            v.insert("used".into(), json!(used));
        }
        _ => {}
    }
    Ok(())
}
