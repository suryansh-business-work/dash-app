//! Razorpay (payments, payment links as pages to pay on, refunds and settlements) and RazorpayX (payouts and checks of bank accounts). Each request
//! carries our own number of it, as idempotency key and in the notes, so it can be found again when its answer got
//! lost.

use crate::gateway::{
    Account, Answer, At, Done, Fail, Gateway, Kind, News, Order, Posted, Sent, Settled, Settlement,
    call, int, list, look, now, reference, taken,
};
use crate::http::Req;
use crate::oauth::value_str;
use crate::storage::encode;
use mongodb::bson::DateTime;
use serde_json::{Value, json};
use std::collections::HashMap;

const API: &str = "https://api.razorpay.com/v1";
const DAY: i64 = 86_400;
/// The most rows of a day's report in one answer.
const ROWS: usize = 1000;

pub struct Razorpay;
pub struct RazorpayX;

fn signed(at: At<'_>, req: Req) -> Req {
    let (key, secret) = (at.conn.cfg("key_id"), at.conn.secret("key_secret"));
    req.basic_auth(key, Some(secret))
}

fn get(at: At<'_>, path: &str) -> Req {
    signed(at, at.ctx.http.get(at.ctx.url(&format!("{API}{path}"))))
}

fn post(at: At<'_>, path: &str, body: &Value) -> Req {
    signed(at, at.ctx.http.post(at.ctx.url(&format!("{API}{path}")))).json(body)
}

/// The name, id and time of a post's event; `_event` is the id Razorpay sends in a header.
fn event_of(v: &Value) -> (String, String, i64) {
    (
        value_str(&v["event"]),
        value_str(&v["_event"]),
        int(&v["created_at"]) * 1000,
    )
}

fn entity<'a>(v: &'a Value, what: &str) -> &'a Value {
    &v["payload"][what]["entity"]
}

fn payment(p: &Value, at: i64) -> News {
    let bank = &p["acquirer_data"];
    News {
        kind: Kind::Payment,
        id: value_str(&p["id"]),
        order: value_str(&p["order_id"]),
        reference: reference(&p["notes"]),
        request: value_str(&p["notes"]["request"]),
        status: match value_str(&p["status"]).as_str() {
            "authorized" => "authorised",
            "captured" | "refunded" => "captured",
            "failed" => "failed",
            _ => "pending",
        },
        amount: int(&p["amount"]),
        currency: value_str(&p["currency"]),
        fee: p["fee"].as_i64(),
        tax: p["tax"].as_i64(),
        method: value_str(&p["method"]),
        error: value_str(&p["error_description"]),
        bank_reference: ["rrn", "upi_transaction_id", "bank_transaction_id"]
            .iter()
            .map(|k| value_str(&bank[*k]))
            .find(|s| !s.is_empty())
            .unwrap_or_default(),
        at,
        ..News::default()
    }
}

/// A payment link, as a page to pay on.
fn link(l: &Value, at: i64) -> News {
    let paid = list(&l["payments"]).find(|p| p["status"] == "captured");
    News {
        kind: Kind::Checkout,
        id: value_str(&l["id"]),
        order: value_str(&l["order_id"]),
        payment: paid.map_or_else(String::new, |p| value_str(&p["payment_id"])),
        reference: reference(&l["notes"]),
        request: value_str(&l["reference_id"]),
        status: match value_str(&l["status"]).as_str() {
            "paid" => "paid",
            "expired" => "expired",
            "cancelled" => "ended",
            _ => "open",
        },
        amount: int(&l["amount"]),
        currency: value_str(&l["currency"]),
        url: value_str(&l["short_url"]),
        until: int(&l["expire_by"]) * 1000,
        at,
        ..News::default()
    }
}

/// The payment that paid a link. Its own notes may be empty, so the link says which request it belongs to.
fn paid_link(v: &Value, at: i64) -> News {
    let of = link(entity(v, "payment_link"), at);
    News {
        reference: of.reference,
        request: of.request,
        ..payment(entity(v, "payment"), at)
    }
}

fn refund(r: &Value, at: i64) -> News {
    News {
        kind: Kind::Refund,
        id: value_str(&r["id"]),
        payment: value_str(&r["payment_id"]),
        reference: reference(&r["notes"]),
        request: value_str(&r["notes"]["request"]),
        status: match value_str(&r["status"]).as_str() {
            "processed" => "refunded",
            "failed" => "failed",
            _ => "processing",
        },
        amount: int(&r["amount"]),
        currency: value_str(&r["currency"]),
        error: if r["status"] == "failed" {
            "The gateway could not refund it.".into()
        } else {
            String::new()
        },
        bank_reference: value_str(&r["acquirer_data"]["arn"]),
        at,
        ..News::default()
    }
}

fn payout(p: &Value, at: i64) -> News {
    let status = match value_str(&p["status"]).as_str() {
        "processed" => "paid",
        "reversed" => "reversed",
        "cancelled" | "rejected" | "failed" | "expired" => "failed",
        _ => "processing",
    };
    let why = [&p["status_details"]["description"], &p["failure_reason"]]
        .into_iter()
        .map(value_str)
        .find(|s| !s.is_empty());
    News {
        kind: Kind::Payout,
        id: value_str(&p["id"]),
        reference: reference(&p["notes"]),
        request: value_str(&p["reference_id"]),
        status,
        amount: int(&p["amount"]),
        currency: value_str(&p["currency"]),
        fee: p["fees"].as_i64(),
        tax: p["tax"].as_i64(),
        bank_reference: value_str(&p["utr"]),
        error: if matches!(status, "failed" | "reversed") {
            why.unwrap_or_else(|| "The bank did not say why.".into())
        } else {
            String::new()
        },
        at,
        ..News::default()
    }
}

fn check(c: &Value, at: i64) -> News {
    let found = if c["validation_results"].is_object() {
        &c["validation_results"]
    } else {
        &c["results"]
    };
    let known = value_str(&found["account_status"]) == "active";
    let status = match value_str(&c["status"]).as_str() {
        "completed" if known => "verified",
        "completed" | "failed" => "failed",
        _ => "processing",
    };
    let said = value_str(&found["details"]);
    News {
        kind: Kind::Check,
        id: value_str(&c["id"]),
        reference: reference(&c["notes"]),
        request: value_str(&c["reference_id"]),
        status,
        name: value_str(&found["registered_name"]),
        error: match status {
            "failed" if said.is_empty() => "The bank does not know this account.".into(),
            "failed" => said,
            _ => String::new(),
        },
        at,
        ..News::default()
    }
}

/// Finds ours in a list of what the gateway has.
fn ours(v: &Value, o: &Order, read: fn(&Value, i64) -> News) -> Option<News> {
    let at = now();
    list(&v["items"])
        .map(|i| read(i, at))
        .find(|n| n.request == o.id)
}

/// The report of one day (days since 1970), `skip` rows in.
fn report_path(day: i64, skip: usize) -> String {
    let at = DateTime::from_millis(day * DAY * 1000)
        .try_to_rfc3339_string()
        .unwrap_or_default();
    let part = |r: std::ops::Range<usize>| at.get(r).unwrap_or_default().to_owned();
    format!(
        "/settlements/recon/combined?year={}&month={}&day={}&count={ROWS}&skip={skip}",
        part(0..4),
        part(5..7),
        part(8..10)
    )
}

/// The payments and refunds of one day, by the settlement they went with.
async fn report(at: At<'_>, day: i64, into: &mut HashMap<String, Settlement>) -> Done<()> {
    let mut skip = 0;
    loop {
        let v = call(get(at, &report_path(day, skip))).await?;
        let rows: Vec<&Value> = list(&v["items"]).collect();
        for r in &rows {
            let s = into.entry(value_str(&r["settlement_id"])).or_default();
            match value_str(&r["type"]).as_str() {
                "payment" => s.payments.push(Settled {
                    provider_payment_id: value_str(&r["entity_id"]),
                    amount: int(&r["amount"]),
                    fee: int(&r["fee"]),
                    tax: int(&r["tax"]),
                }),
                "refund" => s.refunds += int(&r["debit"]),
                _ => {}
            }
            s.currency = value_str(&r["currency"]);
        }
        if rows.len() < ROWS {
            return Ok(());
        }
        skip += ROWS;
    }
}

async fn settlements(at: At<'_>, since: i64, known: &[String]) -> Done<Vec<Settlement>> {
    let v = call(get(at, &format!("/settlements?from={since}&count=100"))).await?;
    let new: Vec<&Value> = list(&v["items"])
        .filter(|s| s["status"] == "processed" && !known.contains(&value_str(&s["id"])))
        .collect();
    // A settlement's day is the gateway's, which may already be the next one.
    let mut days: Vec<i64> = new
        .iter()
        .flat_map(|s| {
            let day = int(&s["created_at"]) / DAY;
            [day, day + 1]
        })
        .collect();
    days.sort_unstable();
    days.dedup();
    let mut parts = HashMap::new();
    for day in days {
        report(at, day, &mut parts).await?;
    }
    let out = new.iter().map(|s| {
        let id = value_str(&s["id"]);
        let part = parts.remove(&id).unwrap_or_default();
        let currency = Some(part.currency.clone()).filter(|c| !c.is_empty());
        Settlement {
            total: int(&s["amount"]),
            bank_reference: value_str(&s["utr"]),
            at: int(&s["created_at"]) * 1000,
            currency: currency.unwrap_or_else(|| "INR".into()),
            id,
            ..part
        }
    });
    Ok(out.collect())
}

/// Whether the keys move real money.
pub fn mode(key: &str, test: &str) -> String {
    if key.starts_with(test) {
        "The keys work. They are test keys: no real money moves.".into()
    } else {
        "The keys work. They are live: real money moves.".into()
    }
}

impl Gateway for Razorpay {
    fn posted(&self, v: &Value) -> Posted {
        let (event, id, at) = event_of(v);
        let news = match event.as_str() {
            "payment.authorized" | "payment.captured" | "payment.failed" => {
                Some(payment(entity(v, "payment"), at))
            }
            "payment_link.paid" => Some(paid_link(v, at)),
            e if e.starts_with("refund.") => Some(refund(entity(v, "refund"), at)),
            _ => None,
        };
        Posted {
            id,
            news: news.filter(|n| !n.id.is_empty()),
            settled: event == "settlement.processed",
        }
    }

    fn test<'a>(&'a self, at: At<'a>) -> Answer<'a, String> {
        Box::pin(async move {
            call(get(at, "/payments?count=1")).await?;
            Ok(mode(&at.conn.cfg("key_id"), "rzp_test_"))
        })
    }

    fn payment<'a>(&'a self, at: At<'a>, id: &'a str) -> Answer<'a, Option<News>> {
        Box::pin(async move {
            let found = look(get(at, &format!("/payments/{}", encode(id)))).await?;
            Ok(found.map(|p| payment(&p, now())))
        })
    }

    fn checkout<'a>(&'a self, at: At<'a>, o: &'a Order) -> Answer<'a, News> {
        Box::pin(async move {
            let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
            let p = &o.page;
            let body = json!({
                "amount": o.amount, "currency": o.currency, "accept_partial": false, "reference_id": o.id,
                "description": p.title, "expire_by": p.closes(16), "reminder_enable": false,
                "customer": { "name": some(&p.name), "email": some(&p.email), "contact": some(&p.phone) },
                "notify": { "sms": false, "email": false },
                "notes": { "request": o.id, "reference": o.reference },
                "callback_url": p.back, "callback_method": "get",
            });
            taken(link(&call(post(at, "/payment_links", &body)).await?, now()))
        })
    }

    fn close<'a>(&'a self, at: At<'a>, id: &'a str) -> Answer<'a, News> {
        Box::pin(async move {
            let path = format!("/payment_links/{}/cancel", encode(id));
            taken(link(&call(post(at, &path, &json!({}))).await?, now()))
        })
    }

    fn refund<'a>(&'a self, at: At<'a>, o: &'a Order) -> Answer<'a, News> {
        Box::pin(async move {
            let path = format!("/payments/{}/refund", encode(&o.payment));
            let body = json!({ "amount": o.amount, "speed": "normal", "receipt": o.id,
                "notes": { "request": o.id, "reference": o.reference } });
            let req = post(at, &path, &body).header("X-Refund-Idempotency", &o.id);
            taken(refund(&call(req).await?, now()))
        })
    }

    fn ask<'a>(&'a self, at: At<'a>, sent: Sent<'a>) -> Answer<'a, Option<News>> {
        let Sent { kind, order: o, id } = sent;
        Box::pin(async move {
            if kind == Kind::Checkout && id.is_empty() {
                let v = call(get(at, &format!("/payment_links?reference_id={}", o.id))).await?;
                let mut all = list(&v["payment_links"]).map(|l| link(l, now()));
                return Ok(all.find(|n| n.request == o.id));
            }
            if kind == Kind::Checkout {
                let found = look(get(at, &format!("/payment_links/{}", encode(id)))).await?;
                return Ok(found.map(|l| link(&l, now())));
            }
            if id.is_empty() {
                let path = format!("/payments/{}/refunds?count=100", encode(&o.payment));
                return Ok(ours(&call(get(at, &path)).await?, o, refund));
            }
            let found = look(get(at, &format!("/refunds/{id}"))).await?;
            Ok(found.map(|r| refund(&r, now())))
        })
    }

    fn settlements<'a>(
        &'a self,
        at: At<'a>,
        since: i64,
        known: &'a [String],
    ) -> Answer<'a, Vec<Settlement>> {
        Box::pin(settlements(at, since, known))
    }
}

/// The bank account or UPI id as RazorpayX takes it, and how the money goes.
fn fund_account(o: &Order) -> Done<(Value, &'static str)> {
    let refused = |why: &str| Err(Fail::Unsent(format!("{why} Nothing was sent.")));
    let a: &Account = &o.account;
    let mode = match a.method.as_str() {
        "upi" => "UPI",
        "imps" => "IMPS",
        "neft" => "NEFT",
        _ => return refused("RazorpayX pays Indian bank accounts and UPI ids only."),
    };
    if o.currency != "INR" {
        return refused("RazorpayX pays in rupees only.");
    }
    let name = if a.name.is_empty() {
        &a.holder
    } else {
        &a.name
    };
    let contact = json!({ "name": name.chars().take(50).collect::<String>(),
        "email": (!a.email.is_empty()).then_some(&a.email), "reference_id": o.id,
        "type": match o.purpose.as_str() { "salary" => "employee", "refund" => "customer", _ => "vendor" } });
    let to = if mode == "UPI" {
        json!({ "account_type": "vpa", "vpa": { "address": a.upi }, "contact": contact })
    } else {
        json!({ "account_type": "bank_account", "contact": contact,
            "bank_account": { "name": a.holder, "ifsc": a.code, "account_number": a.number } })
    };
    Ok((to, mode))
}

impl Gateway for RazorpayX {
    fn posted(&self, v: &Value) -> Posted {
        let (event, id, at) = event_of(v);
        let news = if event.starts_with("payout.") {
            Some(payout(entity(v, "payout"), at))
        } else if event.starts_with("fund_account.validation.") {
            Some(check(entity(v, "fund_account.validation"), at))
        } else {
            None
        };
        Posted {
            id,
            news: news.filter(|n| !n.id.is_empty()),
            settled: false,
        }
    }

    fn test<'a>(&'a self, at: At<'a>) -> Answer<'a, String> {
        Box::pin(async move {
            let account = encode(&at.conn.secret("account_number"));
            let path = format!("/payouts?count=1&account_number={account}");
            call(get(at, &path)).await?;
            Ok(mode(&at.conn.cfg("key_id"), "rzp_test_"))
        })
    }

    fn payout<'a>(&'a self, at: At<'a>, o: &'a Order) -> Answer<'a, News> {
        Box::pin(async move {
            let (to, mode) = fund_account(o)?;
            let purpose = match o.purpose.as_str() {
                p @ ("salary" | "refund") => p,
                _ => "payout",
            };
            // With too little in the account it is refused at once: one that waits for money is easily sent twice.
            let body = json!({ "account_number": at.conn.secret("account_number"), "amount": o.amount,
                "currency": o.currency, "mode": mode, "purpose": purpose, "fund_account": to,
                "queue_if_low_balance": false, "reference_id": o.id, "notes": { "reference": o.reference } });
            let req = post(at, "/payouts", &body).header("X-Payout-Idempotency", &o.id);
            taken(payout(&call(req).await?, now()))
        })
    }

    fn check<'a>(&'a self, at: At<'a>, o: &'a Order) -> Answer<'a, News> {
        Box::pin(async move {
            let (to, _) = fund_account(o)?;
            let body = json!({ "source_account_number": at.conn.secret("account_number"),
                "validation_type": "pennydrop", "reference_id": o.id, "fund_account": to,
                "notes": { "reference": o.reference } });
            let req = post(at, "/fund_accounts/validations", &body);
            taken(check(&call(req).await?, now()))
        })
    }

    fn ask<'a>(&'a self, at: At<'a>, sent: Sent<'a>) -> Answer<'a, Option<News>> {
        let Sent { kind, order: o, id } = sent;
        let (path, read): (&str, fn(&Value, i64) -> News) = if kind == Kind::Check {
            ("/fund_accounts/validations", check)
        } else {
            ("/payouts", payout)
        };
        Box::pin(async move {
            if id.is_empty() {
                let find = format!(
                    "{path}?account_number={}&reference_id={}&count=100",
                    encode(&at.conn.secret("account_number")),
                    o.id
                );
                return Ok(ours(&call(get(at, &find)).await?, o, read));
            }
            let found = look(get(at, &format!("{path}/{id}"))).await?;
            Ok(found.map(|p| read(&p, now())))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_state() {
        for (theirs, ours) in [
            ("created", "pending"),
            ("authorized", "authorised"),
            ("captured", "captured"),
            ("refunded", "captured"),
            ("failed", "failed"),
        ] {
            assert_eq!(payment(&json!({ "status": theirs }), 1).status, ours);
        }
        for (theirs, ours) in [
            ("created", "open"),
            ("partially_paid", "open"),
            ("paid", "paid"),
            ("expired", "expired"),
            ("cancelled", "ended"),
        ] {
            assert_eq!(link(&json!({ "status": theirs }), 1).status, ours);
        }
        for (theirs, ours) in [
            ("queued", "processing"),
            ("pending", "processing"),
            ("processed", "paid"),
            ("reversed", "reversed"),
            ("rejected", "failed"),
            ("cancelled", "failed"),
        ] {
            let p = payout(&json!({ "status": theirs }), 1);
            assert_eq!(p.status, ours);
            assert_eq!(p.error.is_empty(), matches!(ours, "processing" | "paid"));
        }
        let old = json!({ "status": "completed", "results": { "account_status": "active", "registered_name": "ASHA" } });
        assert_eq!(
            (check(&old, 1).status, check(&old, 1).name.as_str()),
            ("verified", "ASHA")
        );
        let no =
            json!({ "status": "completed", "validation_results": { "account_status": "invalid" } });
        assert_eq!(check(&no, 1).status, "failed");
        assert!(check(&no, 1).error.contains("does not know"));
        assert_eq!(
            check(&json!({ "status": "created" }), 1).status,
            "processing"
        );
    }

    #[test]
    fn pays_rupees_to_indian_accounts_only() {
        let o = |method: &str, currency: &str| Order {
            currency: currency.into(),
            account: Account {
                method: method.into(),
                ..Account::default()
            },
            ..Order::default()
        };
        assert_eq!(fund_account(&o("upi", "INR")).unwrap().1, "UPI");
        assert!(fund_account(&o("neft", "EUR")).is_err());
        assert!(fund_account(&o("iban", "INR")).is_err());
    }
}
