//! Stripe: payments (payment intents), checkout sessions as pages to pay on, refunds and what Stripe paid to the organization's bank. Stripe's plain payouts
//! go to the organization's own bank only, so paying others out needs another provider.

use crate::gateway::{
    Answer, At, Done, Gateway, Kind, News, Order, Posted, Sent, Settled, Settlement, call, int,
    list, look, now, reference, taken,
};
use crate::http::Req;
use crate::oauth::value_str;
use crate::storage::encode;
use serde_json::Value;

const API: &str = "https://api.stripe.com/v1";
/// Hundreds of entries read of one payout to the bank, at most.
const PAGES: usize = 500;

pub struct Stripe;

fn signed(at: At<'_>, req: Req) -> Req {
    req.bearer_auth(at.conn.secret("secret_key"))
        .header("Stripe-Version", "2024-06-20")
}

fn get(at: At<'_>, path: &str) -> Req {
    signed(at, at.ctx.http.get(at.ctx.url(&format!("{API}{path}"))))
}

fn money(v: &Value) -> String {
    value_str(v).to_uppercase()
}

/// Stripe's fee of one payment, its tax included, and the tax in it.
fn fees(balance: &Value) -> (i64, i64) {
    let tax = list(&balance["fee_details"])
        .filter(|f| f["type"] == "tax")
        .map(|f| int(&f["amount"]))
        .sum();
    (int(&balance["fee"]), tax)
}

fn payment(p: &Value, at: i64) -> News {
    let charge = &p["latest_charge"];
    let balance = &charge["balance_transaction"];
    let known = balance.is_object().then(|| fees(balance));
    let error = value_str(&p["last_payment_error"]["message"]);
    let status = match value_str(&p["status"]).as_str() {
        "succeeded" => "captured",
        "requires_capture" => "authorised",
        "canceled" => "failed",
        "requires_payment_method" if !error.is_empty() => "failed",
        _ => "pending",
    };
    let amount = if status == "captured" {
        &p["amount_received"]
    } else {
        &p["amount"]
    };
    News {
        kind: Kind::Payment,
        id: value_str(&p["id"]),
        order: value_str(&p["metadata"]["order_id"]),
        reference: reference(&p["metadata"]),
        request: value_str(&p["metadata"]["request"]),
        status,
        amount: int(amount),
        currency: money(&p["currency"]),
        fee: known.map(|(fee, _)| fee),
        tax: known.map(|(_, tax)| tax),
        method: value_str(&charge["payment_method_details"]["type"]),
        error: match status {
            "failed" if error.is_empty() => "The payment was cancelled.".into(),
            "failed" => error,
            _ => String::new(),
        },
        at,
        ..News::default()
    }
}

/// A checkout session, as a page to pay on.
fn session(s: &Value, at: i64) -> News {
    let paid = s["status"] == "complete" && s["payment_status"] == "paid";
    News {
        kind: Kind::Checkout,
        id: value_str(&s["id"]),
        payment: if paid {
            value_str(&s["payment_intent"])
        } else {
            String::new()
        },
        reference: reference(&s["metadata"]),
        request: value_str(&s["metadata"]["request"]),
        status: if paid {
            "paid"
        } else if s["status"] == "expired" {
            "expired"
        } else {
            // Complete and not paid: the bank takes its time.
            "open"
        },
        amount: int(&s["amount_total"]),
        currency: money(&s["currency"]),
        url: value_str(&s["url"]),
        until: int(&s["expires_at"]) * 1000,
        at,
        ..News::default()
    }
}

fn refund(r: &Value, at: i64) -> News {
    let status = match value_str(&r["status"]).as_str() {
        "succeeded" => "refunded",
        "failed" | "canceled" => "failed",
        _ => "processing",
    };
    let why = value_str(&r["failure_reason"]).replace('_', " ");
    News {
        kind: Kind::Refund,
        id: value_str(&r["id"]),
        payment: value_str(&r["payment_intent"]),
        reference: reference(&r["metadata"]),
        request: value_str(&r["metadata"]["request"]),
        status,
        amount: int(&r["amount"]),
        currency: money(&r["currency"]),
        error: match status {
            "failed" if why.is_empty() => "The gateway could not refund it.".into(),
            "failed" => why,
            _ => String::new(),
        },
        bank_reference: value_str(&r["destination_details"]["card"]["reference"]),
        at,
        ..News::default()
    }
}

/// Adds one entry of Stripe's books to the settlement it went with.
fn entry(t: &Value, into: &mut Settlement) {
    match value_str(&t["type"]).as_str() {
        "charge" | "payment" => {
            let (fee, tax) = fees(t);
            let source = &t["source"];
            let intent = value_str(&source["payment_intent"]);
            into.payments.push(Settled {
                provider_payment_id: if intent.is_empty() {
                    value_str(&source["id"])
                } else {
                    intent
                },
                amount: int(&t["amount"]),
                fee,
                tax,
            });
        }
        "refund" | "payment_refund" => into.refunds -= int(&t["amount"]),
        _ => {}
    }
}

/// Every entry of one payout to the bank.
async fn settled(at: At<'_>, payout: &Value) -> Done<Settlement> {
    let mut out = Settlement {
        id: value_str(&payout["id"]),
        total: int(&payout["amount"]),
        currency: money(&payout["currency"]),
        bank_reference: value_str(&payout["trace_id"]["value"]),
        at: int(&payout["arrival_date"]) * 1000,
        ..Settlement::default()
    };
    let mut after = String::new();
    for _ in 0..PAGES {
        let path = format!(
            "/balance_transactions?payout={}&limit=100&expand[]=data.source{after}",
            out.id
        );
        let v = call(get(at, &path)).await?;
        for t in list(&v["data"]) {
            entry(t, &mut out);
        }
        let last = list(&v["data"]).last().map(|t| value_str(&t["id"]));
        match last.filter(|_| v["has_more"] == true) {
            Some(id) => after = format!("&starting_after={id}"),
            None => break,
        }
    }
    Ok(out)
}

impl Gateway for Stripe {
    fn posted(&self, v: &Value) -> Posted {
        let o = &v["data"]["object"];
        let at = int(&v["created"]) * 1000;
        let event = value_str(&v["type"]);
        let news = match event.as_str() {
            "payment_intent.succeeded"
            | "payment_intent.amount_capturable_updated"
            | "payment_intent.payment_failed"
            | "payment_intent.canceled" => Some(payment(o, at)),
            "refund.created" | "refund.updated" | "refund.failed" | "charge.refund.updated" => {
                Some(refund(o, at))
            }
            _ => None,
        };
        Posted {
            id: value_str(&v["id"]),
            news: news.filter(|n| !n.id.is_empty() && n.status != "pending"),
            settled: event == "payout.paid",
        }
    }

    fn test<'a>(&'a self, at: At<'a>) -> Answer<'a, String> {
        Box::pin(async move {
            call(get(at, "/balance")).await?;
            // A restricted key is "rk_test_…" where a full one is "sk_test_…".
            let key = at.conn.secret("secret_key").replacen("rk_", "sk_", 1);
            Ok(crate::razorpay::mode(&key, "sk_test_"))
        })
    }

    fn payment<'a>(&'a self, at: At<'a>, id: &'a str) -> Answer<'a, Option<News>> {
        Box::pin(async move {
            let path = format!(
                "/payment_intents/{}?expand[]=latest_charge.balance_transaction",
                encode(id)
            );
            Ok(look(get(at, &path)).await?.map(|p| payment(&p, now())))
        })
    }

    fn checkout<'a>(&'a self, at: At<'a>, o: &'a Order) -> Answer<'a, News> {
        Box::pin(async move {
            let p = &o.page;
            let (amount, closes) = (o.amount.to_string(), p.closes(31).to_string());
            let currency = o.currency.to_lowercase();
            let mut form = vec![
                ("mode", "payment"),
                ("success_url", p.back.as_str()),
                ("cancel_url", &p.back),
                ("expires_at", &closes),
                ("client_reference_id", &o.id),
                ("metadata[request]", &o.id),
                ("metadata[reference]", &o.reference),
                ("payment_intent_data[metadata][request]", &o.id),
                ("payment_intent_data[metadata][reference]", &o.reference),
                ("line_items[0][quantity]", "1"),
                ("line_items[0][price_data][currency]", &currency),
                ("line_items[0][price_data][unit_amount]", &amount),
                ("line_items[0][price_data][product_data][name]", &p.title),
            ];
            if !p.email.is_empty() {
                form.push(("customer_email", &p.email));
            }
            let url = at.ctx.url(&format!("{API}/checkout/sessions"));
            let req = signed(at, at.ctx.http.post(url))
                .header("Idempotency-Key", &o.id)
                .form(&form);
            taken(session(&call(req).await?, now()))
        })
    }

    fn close<'a>(&'a self, at: At<'a>, id: &'a str) -> Answer<'a, News> {
        Box::pin(async move {
            let path = format!("{API}/checkout/sessions/{}/expire", encode(id));
            let req = signed(at, at.ctx.http.post(at.ctx.url(&path)));
            taken(session(&call(req).await?, now()))
        })
    }

    fn refund<'a>(&'a self, at: At<'a>, o: &'a Order) -> Answer<'a, News> {
        Box::pin(async move {
            let req = signed(at, at.ctx.http.post(at.ctx.url(&format!("{API}/refunds"))))
                .header("Idempotency-Key", &o.id)
                .form(&[
                    ("payment_intent", o.payment.as_str()),
                    ("amount", &o.amount.to_string()),
                    ("metadata[request]", &o.id),
                    ("metadata[reference]", &o.reference),
                ]);
            taken(refund(&call(req).await?, now()))
        })
    }

    fn settlements<'a>(
        &'a self,
        at: At<'a>,
        since: i64,
        known: &'a [String],
    ) -> Answer<'a, Vec<Settlement>> {
        Box::pin(async move {
            let path = format!("/payouts?status=paid&limit=100&arrival_date[gte]={since}");
            let v = call(get(at, &path)).await?;
            let mut out = Vec::new();
            for p in list(&v["data"]).filter(|p| !known.contains(&value_str(&p["id"]))) {
                out.push(settled(at, p).await?);
            }
            Ok(out)
        })
    }

    fn ask<'a>(&'a self, at: At<'a>, sent: Sent<'a>) -> Answer<'a, Option<News>> {
        let Sent { kind, order: o, id } = sent;
        Box::pin(async move {
            if kind == Kind::Checkout && id.is_empty() {
                let v = call(get(at, "/checkout/sessions?limit=100")).await?;
                let mut all = list(&v["data"]).map(|s| session(s, now()));
                return Ok(all.find(|n| n.request == o.id));
            }
            if kind == Kind::Checkout {
                let found = look(get(at, &format!("/checkout/sessions/{}", encode(id)))).await?;
                return Ok(found.map(|s| session(&s, now())));
            }
            if id.is_empty() {
                let path = format!("/refunds?payment_intent={}&limit=100", encode(&o.payment));
                let v = call(get(at, &path)).await?;
                let mut all = list(&v["data"]).map(|r| refund(r, now()));
                return Ok(all.find(|n| n.request == o.id));
            }
            let found = look(get(at, &format!("/refunds/{id}"))).await?;
            Ok(found.map(|r| refund(&r, now())))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_payments_and_refunds() {
        let p = json!({ "id": "pi_1", "status": "succeeded", "amount": 500, "amount_received": 500, "currency": "usd",
            "metadata": { "order": "A-1" }, "latest_charge": { "payment_method_details": { "type": "card" },
            "balance_transaction": { "fee": 45, "fee_details": [{ "type": "stripe_fee", "amount": 40 }, { "type": "tax", "amount": 5 }] } } });
        let n = payment(&p, 7);
        assert_eq!((n.status, n.fee, n.tax), ("captured", Some(45), Some(5)));
        assert_eq!(
            (n.currency.as_str(), n.reference.as_str(), n.method.as_str()),
            ("USD", "A-1", "card")
        );
        let page = |status: &str, paid: &str| {
            let s = json!({ "status": status, "payment_status": paid, "payment_intent": "pi_1" });
            let n = session(&s, 1);
            (n.status, n.payment)
        };
        assert_eq!(page("complete", "paid"), ("paid", "pi_1".into()));
        assert_eq!(page("complete", "unpaid"), ("open", String::new()));
        assert_eq!(page("expired", "unpaid").0, "expired");
        let hold = payment(&json!({ "status": "requires_capture", "amount": 5 }), 1);
        assert_eq!(
            (hold.status, hold.amount, hold.fee),
            ("authorised", 5, None)
        );
        let no = json!({ "status": "requires_payment_method", "last_payment_error": { "message": "Declined" } });
        assert_eq!(
            (payment(&no, 1).status, payment(&no, 1).error.as_str()),
            ("failed", "Declined")
        );
        let new = json!({ "status": "requires_payment_method" });
        assert_eq!(payment(&new, 1).status, "pending");
        let gone = payment(&json!({ "status": "canceled" }), 1);
        assert!(gone.error.contains("cancelled"));
        let r = refund(
            &json!({ "status": "failed", "failure_reason": "expired_or_canceled_card" }),
            1,
        );
        assert_eq!(r.error, "expired or canceled card");
        assert_eq!(
            refund(&json!({ "status": "pending" }), 1).status,
            "processing"
        );
        let gone = refund(&json!({ "status": "canceled" }), 1);
        assert!(gone.error.contains("could not"));
    }
}
