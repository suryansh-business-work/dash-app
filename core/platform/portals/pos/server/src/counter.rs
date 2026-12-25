//! What the counter loads before it sells, and what a cart would cost. The counter keeps the catalogue for the times
//! the connection drops.

use crate::coupons;
use crate::desk::{Desk, flag, num, text};
use crate::pricing::{CartIn, Catalogue, price};
use crate::rules::Rules;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use serde_json::{Value, json};

/// Items on sale, taxes, the rules, the payment types and the registers in use.
pub async fn catalog(d: &Desk<'_>) -> ApiResult<Value> {
    let items = d.find("items", doc! { "values.active": true }).await?;
    let items: Vec<Value> = items
        .iter()
        .map(|i| {
            let v = &i.values;
            json!({
                "id": i.id, "name": text(v, "name"), "sku": text(v, "sku"), "price": num(v, "price"), "unit": text(v, "unit"),
                "category": text(v, "category"), "tax": text(v, "tax"),
                "diet": text(v, "diet"), "soldOut": flag(v, "soldOut"),
            })
        })
        .collect();
    let taxes = d.find("taxes", doc! {}).await?;
    let taxes: Vec<Value> = taxes.iter().map(|t| json!({ "name": text(&t.values, "name"), "rate": num(&t.values, "rate"), "inclusive": flag(&t.values, "inclusive") })).collect();
    let registers = d.find("registers", doc! { "values.active": true }).await?;
    let registers: Vec<Value> = registers.iter().map(|r| json!({ "id": r.id, "name": text(&r.values, "name"), "outlet": text(&r.values, "outlet") })).collect();
    let kinds: Vec<String> =
        d.r.offered(d.org, "sales", "paymentType")
            .into_iter()
            .map(|o| o.0)
            .filter(|v| v != "split")
            .collect();
    Ok(json!({
        "items": items, "taxes": taxes, "registers": registers, "paymentTypes": kinds, "rules": Rules::load(d).await?.json(),
        "currency": d.currency(),
    }))
}

/// What a cart costs, with its discounts and tax. Saves nothing.
pub async fn quote(d: &Desk<'_>, cart: &CartIn, register: &str, trust: bool) -> ApiResult<Value> {
    let outlet = d
        .maybe("registers", register)
        .await?
        .map(|r| text(&r.values, "outlet").to_owned())
        .unwrap_or_default();
    let rule = coupons::rule(d, &cart.coupon, &outlet, None).await?;
    Ok(price(
        cart,
        &Catalogue::load(d).await?,
        &Rules::load(d).await?,
        rule.as_ref(),
        trust,
    )?
    .json())
}

/// The percent and smallest bill of a coupon at a register; an error names why it does not apply.
pub async fn coupon(d: &Desk<'_>, code: &str, register: &str) -> ApiResult<Value> {
    let outlet = d
        .maybe("registers", register)
        .await?
        .map(|r| text(&r.values, "outlet").to_owned())
        .unwrap_or_default();
    let rule = coupons::rule(d, code, &outlet, None).await?;
    Ok(rule.map_or(Value::Null, |c| json!({ "code": c.code, "percent": c.percent, "minBill": crate::desk::major(c.min_bill), "perGuest": c.per_guest })))
}
