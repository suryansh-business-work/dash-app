//! Bills put aside: a cashier parks the cart of one customer, serves the next, and takes the first one up again, at any
//! register. A held bill is only a cart: it is priced anew when it is taken up, and nothing is sold until it is charged.

use crate::activity;
use crate::counter;
use crate::desk::{Desk, bad, major, now_iso, refuse, text, values};
use crate::pricing::{CartIn, Catalogue, price};
use crate::rules::Rules;
use crate::sales::Customer;
use mongodb::bson::{self, doc};
use portal_engine::error::{ApiError, ApiResult};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MODULE: &str = "holds";
/// More bills than this are not put aside at once.
const MOST: usize = 100;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Held {
    #[serde(flatten)]
    pub cart: CartIn,
    pub register: String,
    pub customer: Customer,
    /// What to know the bill by, like "Blue shirt"; the customer's name when empty.
    pub label: String,
}

/// Puts a cart aside.
pub async fn hold(d: &Desk<'_>, h: &Held) -> ApiResult<Value> {
    let bare = CartIn {
        coupon: String::new(),
        ..h.cart.clone()
    };
    let (cat, rules) = (Catalogue::load(d).await?, Rules::load(d).await?);
    let priced = price(&bare, &cat, &rules, None, false)?;
    if d.find(MODULE, doc! { "values.status": "held" })
        .await?
        .len()
        >= MOST
    {
        return Err(refuse(
            "Too many bills are on hold. Take one up or discard it first.",
        ));
    }
    let label = [h.label.trim(), h.customer.name.trim()]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("Bill on hold");
    if label.chars().count() > 100 {
        return Err(bad("label", "Use at most 100 characters."));
    }
    let items: Vec<String> = priced
        .lines
        .iter()
        .map(|l| format!("{} × {}", l.qty, l.name))
        .collect();
    let v = values(json!({
        "number": d.number("HOLD").await?, "label": label, "register": h.register, "status": "held", "items": items.join(", "),
        "total": major(priced.total), "heldBy": d.email(), "heldAt": now_iso(),
    }));
    let rec = d.make(MODULE, &v, None).await?;
    let kept = bson::to_document(h).map_err(|e| ApiError::internal(&e))?;
    d.put_detail(MODULE, &rec.id, kept).await?;
    let said = format!("Put {} on hold: {label}", text(&rec.values, "number"));
    activity::note(d, "sales", &said, "").await;
    Ok(json!({ "id": rec.id, "values": rec.values }))
}

/// The bills on hold, the oldest first.
pub async fn list(d: &Desk<'_>) -> ApiResult<Value> {
    let mut held = d.find(MODULE, doc! { "values.status": "held" }).await?;
    held.reverse();
    let shown: Vec<Value> = held
        .iter()
        .map(|r| json!({ "id": r.id, "values": r.values }))
        .collect();
    Ok(json!({ "holds": shown }))
}

/// Takes a bill up again: answers its cart, once. With `discard` it is only taken off the list.
pub async fn take(d: &Desk<'_>, id: &str, discard: bool) -> ApiResult<Value> {
    let rec = d.get(MODULE, id).await?;
    if text(&rec.values, "status") != "held" {
        return Err(refuse("This bill was already taken up."));
    }
    let kept: Held = bson::from_document(d.detail(MODULE, id).await?).unwrap_or_default();
    let (status, said) = if discard {
        ("discarded", "Discarded")
    } else {
        ("resumed", "Took up")
    };
    d.change(MODULE, &rec, values(json!({ "status": status })))
        .await?;
    let said = format!("{said} {}", text(&rec.values, "number"));
    activity::note(d, "sales", &said, "").await;
    // A coupon that ended meanwhile is left out; the cashier sees the new total.
    let coupon = counter::coupon(d, &kept.cart.coupon, &kept.register).await;
    let discount = kept.cart.discount.as_ref();
    Ok(json!({
        "lines": kept.cart.lines, "discount": discount, "coupon": coupon.unwrap_or(Value::Null), "customer": kept.customer,
    }))
}
