//! Payment gateways and bank payouts behind one trait: what they post, pages people pay on, refunds, payouts, checks of a
//! bank account, what one payment is now, and what they settled. `payments.rs` decides what is asked and keeps what came of it; a
//! provider's own API is in its adapter (`razorpay.rs`, `stripe.rs`, `paypal.rs`).
//!
//! Amounts are whole numbers of the currency's smallest unit, as the gateways count them.

use crate::http::{Ctx, Req, json_or_error};
use crate::paypal::PayPal;
use crate::razorpay::{Razorpay, RazorpayX};
use crate::store::Conn;
use crate::stripe::Stripe;
use portal_engine::extension::BoxFuture;
use serde_json::{Value, json};
use std::time::Duration;

/// One call; a payout is one call.
const WAIT: Duration = Duration::from_secs(40);

/// Why a gateway did not do what it was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    /// It never left this server, so nothing is wrong with what was asked: it can be asked again.
    Unsent(String),
    /// It surely did not take it.
    Refused(String),
    /// Nobody knows whether it did: it is asked later, never sent again.
    Unsure(String),
}

impl Fail {
    pub fn text(&self) -> &str {
        match self {
            Self::Unsent(t) | Self::Refused(t) | Self::Unsure(t) => t,
        }
    }
}

pub type Done<T> = Result<T, Fail>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Payment,
    /// A page of the gateway somebody pays on.
    Checkout,
    Refund,
    Payout,
    Check,
}

impl Kind {
    /// What a portal writes in a request.
    pub fn read(text: &str) -> Option<Self> {
        match text {
            "checkout" => Some(Self::Checkout),
            "refund" => Some(Self::Refund),
            "payout" => Some(Self::Payout),
            "account-check" => Some(Self::Check),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Payment => "payment",
            Self::Checkout => "checkout",
            Self::Refund => "refund",
            Self::Payout => "payout",
            Self::Check => "account-check",
        }
    }

    /// The event that tells the portals.
    pub fn event(self) -> &'static str {
        match self {
            Self::Payment => "integrations.payments.updated",
            Self::Checkout => "integrations.checkouts.updated",
            Self::Refund => "integrations.refunds.updated",
            Self::Payout => "integrations.payouts.updated",
            Self::Check => "integrations.account-checks.updated",
        }
    }

    /// How far along a status is: news never takes it back. Of two equally far, the later one counts.
    pub fn rank(self, status: &str) -> i32 {
        match (self, status) {
            (_, "processing" | "authorised" | "open") | (Self::Payment, "failed") => 1,
            // A page that was closed may have been paid in that moment.
            (_, "reversed") | (Self::Checkout, "paid") => 3,
            (_, "captured" | "refunded" | "paid" | "verified" | "failed" | "expired" | "ended") => {
                2
            }
            _ => 0,
        }
    }

    /// Nothing more is expected.
    pub fn ended(self, status: &str) -> bool {
        self != Self::Payment && self.rank(status) >= 2
    }
}

/// What a gateway says of a payment, a refund, a payout or a check of an account.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct News {
    pub kind: Kind,
    /// The gateway's own id of it.
    pub id: String,
    /// The payment a refund belongs to.
    pub payment: String,
    pub order: String,
    /// What the asking portal calls it.
    pub reference: String,
    /// Our own number of the request it came from.
    pub request: String,
    /// authorised, captured or failed; processing, then refunded, paid or verified, failed or reversed; open, paid,
    /// expired or ended for a page. "pending" for a payment nobody finished, which is never told by itself.
    pub status: &'static str,
    pub amount: i64,
    pub currency: String,
    /// What the gateway keeps, its tax included.
    pub fee: Option<i64>,
    pub tax: Option<i64>,
    pub method: String,
    pub error: String,
    pub bank_reference: String,
    /// The name the bank has for an account.
    pub name: String,
    pub last4: String,
    /// Where somebody pays, and until when (milliseconds since 1970).
    pub url: String,
    pub until: i64,
    /// We refused it ourselves: the gateway never heard of it.
    pub unsent: bool,
    /// When it happened, in milliseconds since 1970.
    pub at: i64,
}

impl News {
    /// The values of its event.
    pub fn values(&self, provider: &str) -> Value {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        let iso = |ms: i64| {
            let at = mongodb::bson::DateTime::from_millis(ms);
            at.try_to_rfc3339_string().unwrap_or_default()
        };
        let at = iso(self.at);
        let mut v = json!({
            "provider": provider, "reference": some(&self.reference), "status": self.status,
            "error": some(&self.error), "occurredAt": at,
        });
        let more = match self.kind {
            Kind::Payment => json!({
                "providerPaymentId": self.id, "providerOrderId": some(&self.order), "amount": self.amount,
                "currency": self.currency, "fee": self.fee, "tax": self.tax, "method": some(&self.method),
                "bankReference": some(&self.bank_reference),
            }),
            Kind::Checkout => json!({
                "url": some(&self.url), "expiresAt": (self.until > 0).then(|| iso(self.until)),
                "amount": self.amount, "currency": self.currency, "providerPaymentId": some(&self.payment),
            }),
            Kind::Refund => json!({
                "providerRefundId": some(&self.id), "providerPaymentId": self.payment, "amount": self.amount,
                "currency": self.currency, "bankReference": some(&self.bank_reference),
            }),
            Kind::Payout => json!({
                "providerPayoutId": some(&self.id), "amount": self.amount, "currency": self.currency,
                "fee": self.fee, "tax": self.tax, "bankReference": some(&self.bank_reference),
            }),
            Kind::Check => json!({
                "providerCheckId": some(&self.id), "registeredName": some(&self.name), "last4": some(&self.last4),
            }),
        };
        if let (Some(v), Value::Object(more)) = (v.as_object_mut(), more) {
            v.extend(more);
            if self.unsent {
                v.insert("sent".into(), json!(false));
            }
        }
        v
    }
}

/// What one post of a gateway holds.
#[derive(Debug, Default, PartialEq)]
pub struct Posted {
    /// The gateway's id of the event: the same one is told once.
    pub id: String,
    pub news: Option<News>,
    /// Money went to the bank account: the settlements are read soon.
    pub settled: bool,
}

/// Where money goes to.
#[derive(Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default)]
pub struct Account {
    /// upi, imps, neft and the ways of other countries.
    pub method: String,
    pub holder: String,
    pub number: String,
    /// The bank's code (IFSC).
    pub code: String,
    pub upi: String,
    /// Who is paid, for the gateway's list of contacts.
    pub name: String,
    pub email: String,
}

impl Account {
    /// The last four characters, the most that is told about an account.
    pub fn last4(&self) -> String {
        let all = if self.number.is_empty() {
            &self.upi
        } else {
            &self.number
        };
        let n = all.chars().count();
        all.chars().skip(n.saturating_sub(4)).collect()
    }
}

/// What somebody sees who pays, and where they go on.
#[derive(Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Page {
    /// What is paid for.
    pub title: String,
    pub name: String,
    pub email: String,
    pub phone: String,
    /// A page of this platform.
    pub back: String,
    /// Nobody can pay after this: milliseconds since 1970.
    pub until: i64,
}

impl Page {
    /// When it closes, in seconds since 1970: between the least a gateway takes and a day.
    pub fn closes(&self, least_minutes: i64) -> i64 {
        let now = now() / 1000;
        (self.until / 1000).clamp(now + least_minutes * 60, now + 86_340)
    }
}

/// One thing to do, as a portal asked for it.
#[derive(Clone, Default)]
pub struct Order {
    /// Our number of the request, also the gateway's idempotency key: 32 letters and digits.
    pub id: String,
    pub reference: String,
    pub payment: String,
    pub amount: i64,
    pub currency: String,
    /// salary, refund or payout.
    pub purpose: String,
    pub account: Account,
    pub page: Page,
}

/// One payment of a settlement.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settled {
    pub provider_payment_id: String,
    pub amount: i64,
    pub fee: i64,
    pub tax: i64,
}

/// What a gateway sent to the bank at once.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settlement {
    pub id: String,
    pub payments: Vec<Settled>,
    /// Refunds taken off it.
    pub refunds: i64,
    pub total: i64,
    pub currency: String,
    pub bank_reference: String,
    pub at: i64,
}

/// The connection a gateway is asked through.
#[derive(Clone, Copy)]
pub struct At<'a> {
    pub ctx: &'a Ctx,
    pub conn: &'a Conn,
}

impl At<'_> {
    fn cannot<T>(&self, what: &str) -> Done<T> {
        Err(Fail::Unsent(format!(
            "{} {what} here. Nothing was sent.",
            self.conn.provider.name
        )))
    }
}

pub type Answer<'a, T> = BoxFuture<'a, Done<T>>;

pub trait Gateway: Send + Sync {
    /// Reads a post whose signature was right.
    fn posted(&self, v: &Value) -> Posted;

    /// Does it post news here, signed? One that does not is only asked.
    fn posts(&self) -> bool {
        true
    }

    /// A harmless call that proves the keys work.
    fn test<'a>(&'a self, at: At<'a>) -> Answer<'a, String>;

    /// What one payment is now; nothing when the gateway does not know it.
    fn payment<'a>(&'a self, at: At<'a>, _id: &'a str) -> Answer<'a, Option<News>> {
        Box::pin(async move { at.cannot("takes no payments") })
    }

    /// Opens a page to pay this order on.
    fn checkout<'a>(&'a self, at: At<'a>, _o: &'a Order) -> Answer<'a, News> {
        Box::pin(async move { at.cannot("takes no payments") })
    }

    /// Closes such a page, by the gateway's id of it.
    fn close<'a>(&'a self, at: At<'a>, _id: &'a str) -> Answer<'a, News> {
        Box::pin(async move { at.cannot("takes no payments") })
    }

    fn refund<'a>(&'a self, at: At<'a>, _o: &'a Order) -> Answer<'a, News> {
        Box::pin(async move { at.cannot("makes no refunds") })
    }

    fn payout<'a>(&'a self, at: At<'a>, _o: &'a Order) -> Answer<'a, News> {
        Box::pin(async move { at.cannot("pays nobody out") })
    }

    fn check<'a>(&'a self, at: At<'a>, _o: &'a Order) -> Answer<'a, News> {
        Box::pin(async move { at.cannot("checks no bank accounts") })
    }

    /// What became of something sent before: by the gateway's `id` when it gave one, else by our number of it.
    /// Nothing when the gateway never got it.
    fn ask<'a>(&'a self, at: At<'a>, sent: Sent<'a>) -> Answer<'a, Option<News>>;

    /// What went to the bank since a moment (seconds since 1970), without those `known` already.
    fn settlements<'a>(
        &'a self,
        _at: At<'a>,
        _since: i64,
        _known: &'a [String],
    ) -> Answer<'a, Vec<Settlement>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// Something sent before, as the gateway is asked about it; `id` is empty when it gave none.
#[derive(Clone, Copy)]
pub struct Sent<'a> {
    pub kind: Kind,
    pub order: &'a Order,
    pub id: &'a str,
}

/// The adapter of a provider that moves money.
pub fn of(provider: &str) -> Option<&'static dyn Gateway> {
    match provider {
        "razorpay" => Some(&Razorpay),
        "razorpayx" => Some(&RazorpayX),
        "stripe" => Some(&Stripe),
        "paypal" => Some(&PayPal),
        _ => None,
    }
}

pub async fn test(ctx: &Ctx, conn: &Conn) -> Result<String, String> {
    let g = of(&conn.provider.id).ok_or("This provider has no adapter.")?;
    let said = g.test(At { ctx, conn }).await;
    said.map_err(|e| e.text().to_owned())
}

/// Does this answer say that the request was surely not taken?
fn sure(status: u16) -> bool {
    (400..500).contains(&status) && !matches!(status, 408 | 409 | 425)
}

/// Sends one request; what a failure means for money is in [`Fail`].
pub async fn call(req: Req) -> Done<Value> {
    let res = req.timeout(WAIT).send().await.map_err(|e| {
        if e.not_sent() {
            Fail::Unsent(format!("Nothing was sent: {e}."))
        } else {
            Fail::Unsure(e.to_string())
        }
    })?;
    let status = res.status().as_u16();
    let v = json_or_error(res).await.map_err(|e| {
        if sure(status) {
            Fail::Refused(e)
        } else {
            Fail::Unsure(e)
        }
    })?;
    if v.is_object() {
        Ok(v)
    } else {
        Err(Fail::Unsure("the answer could not be read".into()))
    }
}

/// The same for a question about one thing: a 404 means that there is none.
pub async fn look(req: Req) -> Done<Option<Value>> {
    match call(req).await {
        Ok(v) => Ok(Some(v)),
        Err(Fail::Refused(e)) if e.starts_with("404 ") => Ok(None),
        Err(e) => Err(e),
    }
}

/// A taken request always has an id; without one the answer says nothing.
pub fn taken(n: News) -> Done<News> {
    if n.id.is_empty() {
        Err(Fail::Unsure("the answer has no id".into()))
    } else {
        Ok(n)
    }
}

pub fn int(v: &Value) -> i64 {
    v.as_i64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0)
}

pub fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

/// The portal's own number of something, as it was written down at the gateway.
pub fn reference(notes: &Value) -> String {
    ["reference", "order", "order_id", "invoice"]
        .iter()
        .map(|k| crate::oauth::value_str(&notes[*k]))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

pub fn now() -> i64 {
    mongodb::bson::DateTime::now().timestamp_millis()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_only_go_forward() {
        assert!(Kind::Payment.rank("captured") > Kind::Payment.rank("failed"));
        assert_eq!(
            Kind::Payment.rank("authorised"),
            Kind::Payment.rank("failed")
        );
        assert!(Kind::Payout.rank("reversed") > Kind::Payout.rank("paid"));
        assert!(Kind::Refund.rank("refunded") > Kind::Refund.rank("processing"));
        assert_eq!(Kind::Payment.rank("pending"), 0);
        assert!(Kind::Payout.ended("failed") && !Kind::Payout.ended("processing"));
        assert!(
            !Kind::Payment.ended("captured"),
            "a payment can be refunded"
        );
        assert!(Kind::Checkout.rank("paid") > Kind::Checkout.rank("ended"));
        assert!(Kind::Checkout.ended("expired") && !Kind::Checkout.ended("open"));
        for k in [Kind::Checkout, Kind::Refund, Kind::Payout, Kind::Check] {
            assert_eq!(Kind::read(k.id()), Some(k));
        }
        assert_eq!(Kind::read("payment"), None);
    }

    #[test]
    fn a_page_closes_when_the_gateway_allows_it() {
        let at = |minutes: i64| {
            let page = Page {
                until: now() + minutes * 60_000,
                ..Page::default()
            };
            (page.closes(16) - now() / 1000 + 30) / 60
        };
        assert_eq!((at(1), at(60), at(9999)), (16, 60, 1439));
    }

    #[test]
    fn an_account_is_told_by_its_last_four() {
        let a = Account {
            number: "123456789012".into(),
            ..Account::default()
        };
        assert_eq!(a.last4(), "9012");
        let u = Account {
            upi: "abc".into(),
            ..Account::default()
        };
        assert_eq!(u.last4(), "abc");
        assert!(sure(400) && sure(404) && !sure(409) && !sure(500) && !sure(200));
    }
}
