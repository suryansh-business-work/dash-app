//! PayPal: orders as pages to pay on, their captures as payments, and refunds. The payer agrees at PayPal; the money moves
//! only when the order is captured here, so a page that was closed takes nothing. PayPal's posts are not taken in: an
//! open page is asked about every minute, and when the payer comes back.

use crate::gateway::{
    Answer, At, Done, Fail, Gateway, Kind, News, Order, Posted, Sent, call, list, look, now, taken,
};
use crate::http::{Req, truncate};
use crate::oauth::value_str;
use crate::storage::encode;
use serde_json::{Value, json};

pub struct PayPal;

/// How many decimals PayPal counts a currency with, and how many the smallest unit has.
fn decimals(currency: &str) -> (usize, usize) {
    match currency {
        "JPY" => (0, 0),
        "HUF" | "TWD" => (0, 2),
        _ => (2, 2),
    }
}

/// "12.50" of 1250. An amount PayPal cannot write is refused before anything is sent.
fn written(amount: i64, currency: &str) -> Done<Value> {
    let (shown, unit) = decimals(currency);
    let one = if unit == 2 { 100 } else { 1 };
    let (whole, rest) = (amount / one, amount % one);
    let value = match (shown, rest) {
        (0, 0) => whole.to_string(),
        (0, _) => {
            return Err(Fail::Unsent(format!(
                "PayPal takes whole {currency} only. Nothing was sent."
            )));
        }
        _ => format!("{whole}.{rest:02}"),
    };
    Ok(json!({ "currency_code": currency, "value": value }))
}

/// The amount of `{ currency_code, value }` in the smallest unit.
fn read(money: &Value) -> i64 {
    let value = value_str(&money["value"]);
    let (whole, rest) = value.split_once('.').unwrap_or((&value, ""));
    let unit = decimals(&value_str(&money["currency_code"])).1;
    let digits: String = whole
        .chars()
        .chain(rest.chars().chain("00".chars()).take(unit))
        .collect();
    digits.parse().unwrap_or(0)
}

fn base(at: At<'_>) -> &'static str {
    if at.conn.cfg("mode") == "test" {
        "https://api-m.sandbox.paypal.com"
    } else {
        "https://api-m.paypal.com"
    }
}

/// A short-lived token for the calls of one question. Without it nothing was asked yet.
async fn token(at: At<'_>) -> Done<String> {
    let url = at.ctx.url(&format!("{}/v1/oauth2/token", base(at)));
    let secret = at.conn.secret("client_secret");
    let req = at
        .ctx
        .http
        .post(url)
        .basic_auth(at.conn.cfg("client_id"), Some(secret))
        .form(&[("grant_type", "client_credentials")]);
    match call(req).await {
        Ok(v) => Ok(value_str(&v["access_token"])),
        Err(Fail::Refused(e)) => Err(Fail::Refused(e)),
        Err(e) => Err(Fail::Unsent(e.text().to_owned())),
    }
}

fn get(at: At<'_>, token: &str, path: &str) -> Req {
    let url = at.ctx.url(&format!("{}{path}", base(at)));
    at.ctx.http.get(url).bearer_auth(token)
}

/// Asked again with the same `once`, PayPal answers what it did the first time.
fn send(at: At<'_>, token: &str, path: &str, once: &str, body: &Value) -> Req {
    let url = at.ctx.url(&format!("{}{path}", base(at)));
    let req = at.ctx.http.post(url).bearer_auth(token);
    req.header("PayPal-Request-Id", once)
        .header("Prefer", "return=representation")
        .json(body)
}

/// The payments or refunds of an order.
fn parts<'a>(order: &'a Value, what: &'a str) -> impl Iterator<Item = &'a Value> {
    list(&order["purchase_units"]).flat_map(move |u| list(&u["payments"][what]))
}

/// The address behind one of the links of an answer.
fn link(v: &Value, rel: &[&str]) -> String {
    let mut links = list(&v["links"]);
    let found = links.find(|l| rel.contains(&value_str(&l["rel"]).as_str()));
    found.map(|l| value_str(&l["href"])).unwrap_or_default()
}

/// An order, as a page to pay on. Its payment is told as soon as there is one, also while PayPal still reviews it.
fn page(o: &Value) -> News {
    let took = parts(o, "captures").find(|c| {
        ["COMPLETED", "PENDING", "REFUNDED", "PARTIALLY_REFUNDED"]
            .contains(&value_str(&c["status"]).as_str())
    });
    let unit = &o["purchase_units"][0];
    News {
        kind: Kind::Checkout,
        id: value_str(&o["id"]),
        payment: took.map(|c| value_str(&c["id"])).unwrap_or_default(),
        request: value_str(&unit["custom_id"]),
        status: match value_str(&o["status"]).as_str() {
            "COMPLETED" if took.is_some() => "paid",
            "VOIDED" => "ended",
            _ => "open",
        },
        amount: read(&unit["amount"]),
        currency: value_str(&unit["amount"]["currency_code"]),
        url: link(o, &["payer-action", "approve"]),
        at: now(),
        ..News::default()
    }
}

/// "PENDING_REVIEW" in words.
fn why(v: &Value) -> String {
    value_str(&v["status_details"]["reason"])
        .replace('_', " ")
        .to_lowercase()
}

fn payment(c: &Value) -> News {
    let fee = &c["seller_receivable_breakdown"]["paypal_fee"];
    let status = match value_str(&c["status"]).as_str() {
        "COMPLETED" | "REFUNDED" | "PARTIALLY_REFUNDED" => "captured",
        "DECLINED" | "FAILED" => "failed",
        _ => "pending",
    };
    let error = match (status, why(c)) {
        ("captured", _) => String::new(),
        ("failed", e) if e.is_empty() => "PayPal declined the payment.".into(),
        ("pending", e) => format!("PayPal holds the payment for now: {e}."),
        (_, e) => e,
    };
    News {
        kind: Kind::Payment,
        id: value_str(&c["id"]),
        order: value_str(&c["supplementary_data"]["related_ids"]["order_id"]),
        request: value_str(&c["custom_id"]),
        status,
        amount: read(&c["amount"]),
        currency: value_str(&c["amount"]["currency_code"]),
        fee: fee.is_object().then(|| read(fee)),
        method: "paypal".into(),
        error,
        at: now(),
        ..News::default()
    }
}

fn refund(r: &Value, payment: &str) -> News {
    let status = match value_str(&r["status"]).as_str() {
        "COMPLETED" => "refunded",
        "FAILED" | "CANCELLED" => "failed",
        _ => "processing",
    };
    let error = match (status, why(r)) {
        ("failed", e) if e.is_empty() => "PayPal could not refund it.".into(),
        ("failed", e) => e,
        _ => String::new(),
    };
    News {
        kind: Kind::Refund,
        id: value_str(&r["id"]),
        payment: payment.to_owned(),
        request: value_str(&r["custom_id"]),
        status,
        amount: read(&r["amount"]),
        currency: value_str(&r["amount"]["currency_code"]),
        error,
        at: now(),
        ..News::default()
    }
}

/// How an order stands. One the payer agreed to is captured now: that is when the money moves.
async fn stands(at: At<'_>, token: &str, id: &str) -> Done<News> {
    let path = format!("/v2/checkout/orders/{}", encode(id));
    let Some(o) = look(get(at, token, &path)).await? else {
        // PayPal forgets an order nobody paid after some hours.
        return Ok(News {
            kind: Kind::Checkout,
            id: id.to_owned(),
            status: "expired",
            at: now(),
            ..News::default()
        });
    };
    if o["status"] != "APPROVED" {
        return Ok(page(&o));
    }
    let once = format!("capture-{id}");
    match call(send(
        at,
        token,
        &format!("{path}/capture"),
        &once,
        &json!({}),
    ))
    .await
    {
        Ok(done) => Ok(page(&done)),
        // The card behind it was declined: the payer can go back and choose another.
        Err(Fail::Refused(_)) => Ok(page(&o)),
        Err(e) => Err(e),
    }
}

impl Gateway for PayPal {
    fn posted(&self, _v: &Value) -> Posted {
        Posted::default()
    }

    fn posts(&self) -> bool {
        false
    }

    fn test<'a>(&'a self, at: At<'a>) -> Answer<'a, String> {
        Box::pin(async move {
            token(at).await?;
            Ok(if at.conn.cfg("mode") == "test" {
                "The keys work. This is the sandbox: no real money moves.".into()
            } else {
                "The keys work. Payments move real money.".into()
            })
        })
    }

    fn payment<'a>(&'a self, at: At<'a>, id: &'a str) -> Answer<'a, Option<News>> {
        Box::pin(async move {
            let token = token(at).await?;
            let path = format!("/v2/payments/captures/{}", encode(id));
            Ok(look(get(at, &token, &path)).await?.map(|c| payment(&c)))
        })
    }

    fn checkout<'a>(&'a self, at: At<'a>, o: &'a Order) -> Answer<'a, News> {
        Box::pin(async move {
            let amount = written(o.amount, &o.currency)?;
            let p = &o.page;
            let mut payer = json!({ "experience_context": {
                "return_url": p.back, "cancel_url": p.back, "user_action": "PAY_NOW", "shipping_preference": "NO_SHIPPING",
            } });
            if !p.email.is_empty() {
                payer["email_address"] = json!(p.email);
            }
            let body = json!({
                "intent": "CAPTURE", "payment_source": { "paypal": payer },
                "purchase_units": [{ "custom_id": o.id, "description": truncate(&p.title, 120), "amount": amount }],
            });
            let token = token(at).await?;
            let made = call(send(at, &token, "/v2/checkout/orders", &o.id, &body)).await?;
            let n = taken(page(&made))?;
            if n.url.is_empty() {
                return Err(Fail::Refused("PayPal gave no page to pay on.".into()));
            }
            Ok(News {
                until: p.until,
                ..n
            })
        })
    }

    /// PayPal has no way to close an order. It is not captured any more, so nobody can pay with it.
    fn close<'a>(&'a self, at: At<'a>, id: &'a str) -> Answer<'a, News> {
        Box::pin(async move {
            let token = token(at).await?;
            let path = format!("/v2/checkout/orders/{}", encode(id));
            let found = look(get(at, &token, &path)).await?;
            let n = found.map(|o| page(&o)).unwrap_or_default();
            Ok(News {
                kind: Kind::Checkout,
                id: id.to_owned(),
                status: if n.payment.is_empty() {
                    "ended"
                } else {
                    "paid"
                },
                at: now(),
                ..n
            })
        })
    }

    fn refund<'a>(&'a self, at: At<'a>, o: &'a Order) -> Answer<'a, News> {
        Box::pin(async move {
            let body = json!({ "amount": written(o.amount, &o.currency)?, "custom_id": o.id });
            let token = token(at).await?;
            let path = format!("/v2/payments/captures/{}/refund", encode(&o.payment));
            let made = call(send(at, &token, &path, &o.id, &body)).await?;
            taken(refund(&made, &o.payment))
        })
    }

    fn ask<'a>(&'a self, at: At<'a>, sent: Sent<'a>) -> Answer<'a, Option<News>> {
        let Sent { kind, order: o, id } = sent;
        Box::pin(async move {
            let token = token(at).await?;
            if kind == Kind::Checkout {
                // Without PayPal's id nobody got its page, and nothing is captured.
                return if id.is_empty() {
                    Ok(None)
                } else {
                    stands(at, &token, id).await.map(Some)
                };
            }
            if !id.is_empty() {
                let path = format!("/v2/payments/refunds/{}", encode(id));
                let found = look(get(at, &token, &path)).await?;
                return Ok(found.map(|r| refund(&r, &o.payment)));
            }
            // The order of the payment lists its refunds.
            let path = format!("/v2/payments/captures/{}", encode(&o.payment));
            let Some(c) = look(get(at, &token, &path)).await? else {
                return Ok(None);
            };
            let path = format!("/v2/checkout/orders/{}", encode(&payment(&c).order));
            let order = look(get(at, &token, &path)).await?.unwrap_or_default();
            let mut all = parts(&order, "refunds").map(|r| refund(r, &o.payment));
            Ok(all.find(|n| n.request == o.id))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_money_as_paypal_writes_it() {
        assert_eq!(written(1205, "USD").unwrap()["value"], "12.05");
        assert_eq!(written(500, "JPY").unwrap()["value"], "500");
        assert_eq!(written(50_000, "HUF").unwrap()["value"], "500");
        assert!(matches!(written(50_050, "HUF"), Err(Fail::Unsent(_))));
        for (value, currency, due) in [
            ("12.05", "USD", 1205),
            ("12.5", "USD", 1250),
            ("12", "EUR", 1200),
            ("500", "JPY", 500),
            ("500.00", "JPY", 500),
            ("500", "HUF", 50_000),
        ] {
            let money = json!({ "value": value, "currency_code": currency });
            assert_eq!(read(&money), due, "{value} {currency}");
        }
    }

    #[test]
    fn reads_what_became_of_money() {
        let held = json!({ "status": "PENDING", "status_details": { "reason": "PENDING_REVIEW" } });
        let n = payment(&held);
        assert_eq!(n.status, "pending");
        assert!(n.error.contains("pending review"));
        let no = payment(&json!({ "status": "DECLINED" }));
        assert_eq!(
            (no.status, no.error.as_str()),
            ("failed", "PayPal declined the payment.")
        );
        let odd = json!({ "status": "FAILED", "status_details": { "reason": "ECHECK" } });
        assert_eq!(payment(&odd).error, "echeck");
        assert_eq!(refund(&odd, "c").error, "echeck");
        let gone = refund(&json!({ "status": "CANCELLED" }), "c");
        assert_eq!(gone.error, "PayPal could not refund it.");
        assert_eq!(
            refund(&json!({ "status": "PENDING" }), "c").status,
            "processing"
        );
        assert_eq!(
            page(&json!({ "id": "o", "status": "VOIDED" })).status,
            "ended"
        );
    }
}
