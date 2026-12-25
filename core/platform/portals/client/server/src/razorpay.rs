//! Paying invoices online with Razorpay Payment Links: the same hosted page works from the web portal and the app.
//!
//! - The account comes from the Tech portal (platform admins): its `tech.payment-gateways.*` events carry the key id
//!   and the secrets sealed with `PAYMENTS_KEY`; [`remember`] keeps the newest in `_client_gateway`.
//! - `POST invoices/{id}/razorpay` makes (or reuses) a link for what is still due and answers its `url`.
//! - Razorpay marks the payment two ways, both signed and either one enough: the return to
//!   `GET /api/client/razorpay/return` (HMAC of the link, reference, status and payment with the key secret) and the
//!   webhook `POST /api/client/razorpay/webhook` (HMAC of the body with the webhook secret). [`record`] books the
//!   payment once, as a confirmed `razorpay` payment, and settles the invoice.

use crate::fmt::{number, text, today};
use crate::store::{Viewer, all, create, live, refuse, viewer};
use crate::work::{Ext, settle};
use crate::{Client, signals};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use mongodb::Database;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::seal::Sealer;
use serde_json::{Value, json};
use sha2::Sha256;
use std::collections::HashMap;

const GATEWAYS: &str = "_client_gateway";
const LINKS: &str = "_client_razorpay_links";
/// Must match the Tech portal's `payments::AAD`.
pub const AAD: &str = "dashapp-payments:razorpay";
/// Who books payments that Razorpay confirmed.
pub const ACTOR: &str = "razorpay@dashapp.cloud";
pub const BINDING: &str = "tech.payment-gateways.*";

/// The Razorpay account, opened.
#[derive(Debug, Clone, PartialEq)]
pub struct Gateway {
    pub key_id: String,
    pub mode: String,
    pub enabled: bool,
    pub key_secret: String,
    pub webhook_secret: String,
}

/// Razorpay's API (`RAZORPAY_API_URL` in tests: a local mock).
#[derive(Clone)]
pub struct Api {
    pub http: reqwest::Client,
    pub base: String,
}

impl Api {
    pub fn new(base: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(15))
                .user_agent("dashapp-client/1.0 (+https://dashapp.cloud)")
                .build()
                .unwrap_or_default(),
            base: base.into(),
        }
    }
}

// ---------- the account, from the Tech portal ----------

/// Keeps the newest Razorpay settings from a `tech.payment-gateways.*` event; anything else is not for here.
pub async fn remember(db: &Database, ev: &Envelope) -> Result<bool, String> {
    let Some(action) = ev.kind.strip_prefix("tech.payment-gateways.") else {
        return Ok(false);
    };
    let coll = db.collection::<Document>(GATEWAYS);
    if action == "deleted" {
        coll.delete_one(doc! { "_id": "razorpay" })
            .await
            .map_err(|e| e.to_string())?;
        return Ok(true);
    }
    let v = ev.data.get("values").cloned().unwrap_or(Value::Null);
    if v.get("provider").and_then(Value::as_str) != Some("razorpay") {
        return Ok(false);
    }
    let s = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    // Only a newer event replaces what is kept (events can arrive out of order). Compared as dates: RFC 3339
    // strings with trimmed fractions do not sort by time ("…:39.12Z" > "…:39.121Z"). A string `at` kept by an
    // earlier release is replaced, so it never blocks every later event.
    let at = mongodb::bson::DateTime::parse_rfc3339_str(&ev.occurred_at)
        .unwrap_or_else(|_| mongodb::bson::DateTime::now());
    coll.update_one(
        doc! { "_id": "razorpay", "$or": [
            { "at": { "$lte": at } }, { "at": { "$exists": false } }, { "at": { "$type": "string" } },
        ] },
        doc! { "$set": {
            "keyId": s("keyId"), "mode": s("mode"), "credentials": s("credentials"),
            "enabled": v.get("enabled").and_then(Value::as_bool).unwrap_or(false), "at": at,
        } },
    )
    .upsert(true)
    .await
    .map(|_| ())
    // A newer event is already kept: the filter missed it and the upsert hit its _id.
    .or_else(|e| if e.to_string().contains("E11000") { Ok(()) } else { Err(e) })
    .map_err(|e| e.to_string())?;
    Ok(true)
}

/// The account, when one is kept and its secrets open with `PAYMENTS_KEY`.
pub async fn gateway(db: &Database, sealer: Option<&Sealer>) -> ApiResult<Option<Gateway>> {
    let Some(sealer) = sealer else {
        return Ok(None);
    };
    let Some(d) = db
        .collection::<Document>(GATEWAYS)
        .find_one(doc! { "_id": "razorpay" })
        .await?
    else {
        return Ok(None);
    };
    let get = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
    let Some(creds) = URL_SAFE_NO_PAD
        .decode(get("credentials"))
        .ok()
        .and_then(|b| sealer.open(&b, AAD).ok())
    else {
        tracing::warn!("the Razorpay secrets do not open with PAYMENTS_KEY");
        return Ok(None);
    };
    let c = |k: &str| {
        creds
            .get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    Ok(Some(Gateway {
        key_id: get("keyId"),
        mode: get("mode"),
        enabled: d.get_bool("enabled").unwrap_or(false),
        key_secret: c("keySecret"),
        webhook_secret: c("webhookSecret"),
    }))
}

/// Can clients pay online now?
pub async fn usable(c: &Client, db: &Database) -> ApiResult<Option<Gateway>> {
    Ok(gateway(db, c.payments.as_deref())
        .await?
        .filter(|g| g.enabled && !g.key_id.is_empty() && !g.key_secret.is_empty()))
}

// ---------- signatures ----------

pub(crate) fn hmac_hex(secret: &str, message: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("any key length");
    mac.update(message);
    hex::encode(mac.finalize().into_bytes())
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0_u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// The return from a paid link: `payment_link_id|reference_id|status|payment_id`, signed with the key secret.
pub fn return_signature_ok(
    secret: &str,
    link: &str,
    reference: &str,
    status: &str,
    payment: &str,
    signature: &str,
) -> bool {
    !secret.is_empty()
        && same(
            &hmac_hex(
                secret,
                format!("{link}|{reference}|{status}|{payment}").as_bytes(),
            ),
            signature,
        )
}

/// A webhook: the raw body, signed with the webhook secret (`X-Razorpay-Signature`).
pub fn webhook_signature_ok(secret: &str, body: &[u8], signature: &str) -> bool {
    !secret.is_empty() && same(&hmac_hex(secret, body), signature)
}

// ---------- paying ----------

/// What is still due on an invoice, in paise: the amount less confirmed payments.
pub fn due_paise(amount: f64, confirmed: f64) -> i64 {
    (((amount - confirmed) * 100.0).round() as i64).max(0)
}

async fn confirmed(
    records: &portal_engine::records::Records,
    org: &str,
    invoice: &str,
) -> ApiResult<f64> {
    Ok(
        all(records, org, "payments", &[("invoice", json!(invoice))])
            .await?
            .iter()
            .filter(|p| text(&p.values, "status").as_deref() == Some("confirmed"))
            .filter_map(|p| number(&p.values, "amount"))
            .sum(),
    )
}

fn reference() -> String {
    portal_engine::seal::token(15)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { 'x' })
        .collect()
}

/// `POST invoices/{id}/razorpay`: a payment link for what is due (an unpaid one of the same amount is reused).
pub async fn pay(
    State(s): State<AppState>,
    Extension(c): Ext,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let v = viewer(&s, &headers, &org).await?;
    do_pay(&s, &c, &org, &v, &id).await.map(Json)
}

pub(crate) async fn do_pay(
    s: &AppState,
    c: &Client,
    org: &str,
    v: &Viewer,
    id: &str,
) -> ApiResult<Value> {
    v.require_manager()?;
    let inv = live(&s.records, org, "invoices", id).await?;
    let status = text(&inv.values, "status").unwrap_or_default();
    if !["issued", "payment-submitted"].contains(&status.as_str()) {
        return Err(refuse("This invoice is not waiting for a payment."));
    }
    let Some(g) = usable(c, &s.records.db).await? else {
        return Err(refuse(
            "Online payment is not available right now. Pay by bank transfer or UPI and report it.",
        ));
    };
    let amount = number(&inv.values, "amount").unwrap_or(0.0);
    let due = due_paise(amount, confirmed(&s.records, org, id).await?);
    if due < 100 {
        return Err(refuse("Nothing is left to pay on this invoice."));
    }
    let links = s.records.db.collection::<Document>(LINKS);
    if let Some(d) = links
        .find_one(doc! { "org": org, "invoice": id, "amount": due, "status": "created", "keyId": &g.key_id })
        .await?
        && let Ok(url) = d.get_str("url")
    {
        return Ok(json!({ "url": url, "reused": true }));
    }
    let reference = reference();
    let number_text = text(&inv.values, "number").unwrap_or_else(|| id.to_owned());
    let body = json!({
        "amount": due,
        "currency": s.records.currency(org),
        "accept_partial": false,
        "reference_id": reference,
        "description": format!("Invoice {number_text}: {}", text(&inv.values, "title").unwrap_or_default()).chars().take(2048).collect::<String>(),
        "customer": { "name": v.name, "email": v.email },
        "notify": { "sms": false, "email": false },
        "reminder_enable": false,
        "callback_url": format!("{}/api/client/razorpay/return", s.cfg.public_origin),
        "callback_method": "get",
        "notes": { "org": org, "invoice": id },
    });
    let res = c
        .razorpay
        .http
        .post(format!("{}/v1/payment_links", c.razorpay.base))
        .basic_auth(&g.key_id, Some(&g.key_secret))
        .json(&body)
        .send()
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, "Razorpay could not be reached");
            refuse("Razorpay could not be reached. Try again in a minute.")
        })?;
    let ok = res.status().is_success();
    let answer: Value = res.json().await.unwrap_or(Value::Null);
    let (Some(link), Some(url), true) = (answer["id"].as_str(), answer["short_url"].as_str(), ok)
    else {
        tracing::warn!(answer = %answer, "Razorpay refused the payment link");
        let why = answer["error"]["description"]
            .as_str()
            .unwrap_or("Razorpay refused the request.");
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            format!("Razorpay: {why}"),
        ));
    };
    links
        .insert_one(doc! {
            "_id": &reference, "org": org, "invoice": id, "amount": due, "link": link, "url": url,
            "status": "created", "keyId": &g.key_id, "by": &v.email, "createdAt": crate::work::now(),
        })
        .await?;
    Ok(json!({ "url": url, "reused": false }))
}

/// Books a Razorpay payment once (whichever of the return and the webhook comes first) and settles the invoice.
/// Answers the link's organization and invoice.
pub async fn record(
    c: &Client,
    s: &AppState,
    reference: &str,
    payment: &str,
    paise: Option<i64>,
) -> ApiResult<Option<(String, String)>> {
    let links = s.records.db.collection::<Document>(LINKS);
    let Some(link) = links.find_one(doc! { "_id": reference }).await? else {
        return Ok(None);
    };
    let org = link.get_str("org").unwrap_or_default().to_owned();
    let invoice = link.get_str("invoice").unwrap_or_default().to_owned();
    let won = links
        .update_one(
            doc! { "_id": reference, "status": { "$ne": "paid" } },
            doc! { "$set": { "status": "paid", "payment": payment, "paidAt": crate::work::now() } },
        )
        .await?
        .modified_count
        == 1;
    if won {
        let amount = paise.unwrap_or_else(|| link.get_i64("amount").unwrap_or(0)) as f64 / 100.0;
        create(
            &s.records,
            &org,
            "payments",
            serde_json::from_value(json!({
                "reference": payment, "invoice": invoice, "amount": amount, "method": "razorpay",
                "paidOn": today().to_string(), "status": "confirmed", "submittedBy": ACTOR,
            }))
            .unwrap_or_default(),
            ACTOR,
        )
        .await?;
        settle(&s.records, &org, &invoice, None, ACTOR).await?;
        signals::publish(
            &c.hub,
            &s.records.db,
            &org,
            "invoice.updated",
            json!({ "invoiceId": invoice }),
        )
        .await;
    }
    Ok(Some((org, invoice)))
}

fn redirect(to: &str) -> Response {
    match HeaderValue::from_str(to) {
        Ok(v) => (
            StatusCode::FOUND,
            [
                (header::LOCATION, v),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
        )
            .into_response(),
        Err(_) => StatusCode::BAD_REQUEST.into_response(),
    }
}

/// `GET /api/client/razorpay/return?razorpay_…`: Razorpay sends the payer back here; then on to the invoice.
pub async fn back(
    State(s): State<AppState>,
    Extension(c): Ext,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let get = |k: &str| q.get(k).map(String::as_str).unwrap_or_default();
    let (payment, link, reference, status, signature) = (
        get("razorpay_payment_id"),
        get("razorpay_payment_link_id"),
        get("razorpay_payment_link_reference_id"),
        get("razorpay_payment_link_status"),
        get("razorpay_signature"),
    );
    let home = format!("{}/", s.cfg.public_origin);
    let Ok(Some(g)) = gateway(&s.records.db, c.payments.as_deref()).await else {
        return redirect(&home);
    };
    let Ok(Some(d)) = s
        .records
        .db
        .collection::<Document>(LINKS)
        .find_one(doc! { "_id": reference })
        .await
    else {
        return redirect(&home);
    };
    let org = d.get_str("org").unwrap_or_default().to_owned();
    let invoice = d.get_str("invoice").unwrap_or_default().to_owned();
    let page = format!(
        "{}/o/{org}/payments?r=invoice/{invoice}",
        s.cfg.public_origin
    );
    if d.get_str("link").unwrap_or_default() != link
        || !return_signature_ok(&g.key_secret, link, reference, status, payment, signature)
    {
        tracing::warn!(reference, "a Razorpay return with a wrong signature");
        return redirect(&page);
    }
    if status == "paid"
        && let Err(e) = record(&c, &s, reference, payment, None).await
    {
        tracing::error!(error = %e.message, "could not book a Razorpay payment");
    }
    redirect(&page)
}

/// `POST /api/client/razorpay/webhook`: `payment_link.paid` books the payment; other events are acknowledged.
pub async fn webhook(
    State(s): State<AppState>,
    Extension(c): Ext,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let Some(g) = gateway(&s.records.db, c.payments.as_deref()).await? else {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "Payments are not set up.",
        ));
    };
    let signature = headers
        .get("x-razorpay-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if !webhook_signature_ok(&g.webhook_secret, &body, signature) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "Bad signature."));
    }
    let ev: Value =
        serde_json::from_slice(&body).map_err(|_| ApiError::bad_request("Not JSON."))?;
    if ev["event"] != "payment_link.paid" {
        return Ok(Json(json!({ "ok": true, "ignored": true })));
    }
    let link = &ev["payload"]["payment_link"]["entity"];
    let pay = &ev["payload"]["payment"]["entity"];
    let (Some(reference), Some(payment)) = (link["reference_id"].as_str(), pay["id"].as_str())
    else {
        return Err(ApiError::bad_request("No payment in the event."));
    };
    let booked = record(&c, &s, reference, payment, pay["amount"].as_i64()).await?;
    Ok(Json(json!({ "ok": true, "booked": booked.is_some() })))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn signatures_follow_razorpays_rules() {
        // HMAC-SHA256("plink_1|ref1|paid|pay_1", "secret"), as Razorpay computes it.
        let sig = hmac_hex("secret", b"plink_1|ref1|paid|pay_1");
        assert!(return_signature_ok(
            "secret", "plink_1", "ref1", "paid", "pay_1", &sig
        ));
        assert!(!return_signature_ok(
            "secret", "plink_1", "ref1", "paid", "pay_2", &sig
        ));
        assert!(
            !return_signature_ok("", "plink_1", "ref1", "paid", "pay_1", &sig),
            "no secret, no trust"
        );
        let body = br#"{"event":"payment_link.paid"}"#;
        let wsig = hmac_hex("hook", body);
        assert!(webhook_signature_ok("hook", body, &wsig));
        assert!(!webhook_signature_ok("hook", b"{}", &wsig));
        assert!(!webhook_signature_ok("hook", body, "short"));
        assert_eq!(
            hmac_hex("key", b"The quick brown fox jumps over the lazy dog"),
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
    }

    #[test]
    fn what_is_due_is_in_paise_and_never_negative() {
        assert_eq!(due_paise(59000.0, 0.0), 5_900_000);
        assert_eq!(due_paise(100.10, 50.05), 5005);
        assert_eq!(due_paise(10.0, 20.0), 0);
        let r = reference();
        assert_eq!(r.len(), 20);
        assert!(r.chars().all(|c| c.is_ascii_alphanumeric()));
    }
}
