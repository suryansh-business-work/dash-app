//! What an order is made of besides its plain fields, and what callers send for one. Stored amounts are minor units.

use crate::coupons::Rules;
use crate::credit;
use crate::money::{self, Money};
use crate::stock::Change;
use crate::util::{Values, clean, iso, plural};
use mongodb::bson::DateTime;
use portal_engine::error::ApiResult;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Address {
    pub name: String,
    pub phone: String,
    pub line1: String,
    pub line2: String,
    pub city: String,
    /// State or region.
    pub region: String,
    pub postal_code: String,
    pub country: String,
}

impl Address {
    /// Trimmed; `at` names the address in problems (`delivery.city`).
    pub fn cleaned(&self, at: &str) -> ApiResult<Self> {
        let c = |t: &str, k: &str| clean(t, 200, &format!("{at}.{k}"));
        Ok(Self {
            name: c(&self.name, "name")?,
            phone: c(&self.phone, "phone")?,
            line1: c(&self.line1, "line1")?,
            line2: c(&self.line2, "line2")?,
            city: c(&self.city, "city")?,
            region: c(&self.region, "region")?,
            postal_code: c(&self.postal_code, "postalCode")?,
            country: c(&self.country, "country")?,
        })
    }

    /// The address fields of a customer's record.
    pub fn values(&self) -> Values {
        let mut v = Map::new();
        for (k, t) in [
            ("line1", &self.line1),
            ("line2", &self.line2),
            ("city", &self.city),
            ("region", &self.region),
            ("postalCode", &self.postal_code),
            ("country", &self.country),
        ] {
            v.insert(k.into(), json!(t));
        }
        v
    }
}

/// One product of an order, as it was when it was ordered.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Line {
    pub product: String,
    pub variant: String,
    pub name: String,
    /// The variant in words: `M / Blue`.
    pub options: String,
    pub sku: String,
    pub image: Option<String>,
    pub quantity: i64,
    pub price: i64,
    pub cost: Option<i64>,
    pub weight: i64,
    pub tax_name: String,
    pub tax_code: String,
    /// Hundredths of a percent.
    pub tax_rate: i64,
    pub gross: i64,
    /// Its share of the discount and points.
    pub off: i64,
    pub tax: i64,
    pub total: i64,
    pub returnable: bool,
    /// Where it lies; empty for a shop without warehouses.
    pub warehouse: String,
}

impl Line {
    pub fn title(&self) -> String {
        if self.options.is_empty() {
            self.name.clone()
        } else {
            format!("{} ({})", self.name, self.options)
        }
    }

    /// `pieces` of this line leaving (minus) or coming back; they count against the product's sales.
    pub fn change(&self, pieces: i64) -> Change {
        Change {
            product: self.product.clone(),
            variant: self.variant.clone(),
            pieces,
            sold: -pieces,
        }
    }

    fn json(&self) -> Value {
        json!({
            "product": self.product, "variant": self.variant, "name": self.name, "options": self.options,
            "title": self.title(), "sku": self.sku, "image": self.image, "quantity": self.quantity,
            "price": money::major(self.price), "taxName": self.tax_name, "taxCode": self.tax_code,
            "taxRate": money::major(self.tax_rate), "gross": money::major(self.gross), "off": money::major(self.off),
            "tax": money::major(self.tax), "total": money::major(self.total), "returnable": self.returnable,
        })
    }
}

/// One line of an order's timeline.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Event {
    pub at: String,
    /// placed, changed, payment, refund, refunding, packed, shipped, delivered, cancelled, return, parcel, note.
    pub kind: String,
    pub text: String,
    pub note: String,
    pub by: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DiscountKind {
    #[default]
    Amount,
    Percent,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Detail {
    pub lines: Vec<Line>,
    pub delivery: Address,
    /// None: the same as the delivery address.
    pub billing: Option<Address>,
    pub discount_kind: DiscountKind,
    /// Minor units, or hundredths of a percent.
    pub discount_value: i64,
    pub shipping_rate: Option<String>,
    pub shipping_name: String,
    pub shipping: i64,
    /// The charge for paying on delivery.
    pub fee: i64,
    /// Paid on delivery when it was priced.
    pub cod: bool,
    /// The tax on shipping and the fee.
    pub shipping_tax: i64,
    pub shipping_tax_rate: i64,
    pub inclusive: bool,
    /// The coupon's record id and code.
    pub coupon: Option<String>,
    pub coupon_code: String,
    /// What the coupon counted for when the order was placed.
    pub coupon_rules: Rules,
    /// Placed on the shop page.
    pub web: bool,
    /// The hash of the key the shopper's browser got: who has the key placed the order.
    pub key: Option<String>,
    pub points_used: i64,
    pub points_worth: i64,
    /// What was taken off for paying online: percent, and minor units.
    pub online_percent: i64,
    pub online_off: i64,
    pub points_earned: i64,
    /// Earned points taken back after refunds.
    pub points_taken: i64,
    pub subtotal: i64,
    pub discount: i64,
    pub tax: i64,
    pub round_off: i64,
    pub total: i64,
    pub paid: i64,
    pub refunded: i64,
    /// What of `paid` was store credit, and what of `refunded` became store credit.
    pub credit_used: i64,
    pub credit_back: i64,
    /// The subscription it belongs to.
    pub subscription: Option<String>,
    /// Only for trying the shop out: no stock, no money, no customer.
    pub test: bool,
    /// Waits for its online payment: until then nobody but the shopper and the shop knows it.
    pub quiet: bool,
    /// Until when it waits, in milliseconds.
    pub pay_until: Option<i64>,
    /// The shop ordered it by itself, for a subscription.
    pub renewal: bool,
    /// What of `refunded` is on its way through the gateway and did not arrive yet.
    pub refunding: i64,
    pub events: Vec<Event>,
}

impl Detail {
    /// What the customer still has to pay. Money given back before everything was paid is due again.
    pub fn due(&self, cancelled: bool) -> i64 {
        if cancelled || self.paid >= self.total {
            0
        } else {
            self.total - self.paid + self.refunded
        }
    }

    /// The most that can go back this way now: what was paid with store credit only goes back as store credit.
    pub fn refundable(&self, method: &str) -> i64 {
        let left = self.paid - self.refunded;
        if method == credit::METHOD {
            return left;
        }
        let money = (self.paid - self.credit_used) - (self.refunded - self.credit_back);
        left.min(money).max(0)
    }

    pub fn payment_status(&self) -> &'static str {
        if self.refunded > 0 {
            if self.refunded >= self.paid {
                "refunded"
            } else {
                "partly-refunded"
            }
        } else if self.paid >= self.total {
            "paid"
        } else if self.paid > 0 {
            "partly-paid"
        } else {
            "unpaid"
        }
    }

    /// Tax by rate, as invoices list it: `{ name, rate, taxable, tax }`.
    fn taxes(&self) -> Vec<Value> {
        let mut rows: Vec<(String, i64, i64, i64)> = Vec::new();
        let lines = self
            .lines
            .iter()
            .map(|l| (l.tax_name.clone(), l.tax_rate, l.gross - l.off, l.tax));
        let shipping = (
            if self.fee > 0 {
                "Shipping and fee"
            } else {
                "Shipping"
            }
            .to_owned(),
            self.shipping_tax_rate,
            self.shipping + self.fee,
            self.shipping_tax,
        );
        for (name, rate, amount, tax) in lines.chain([shipping]) {
            if tax == 0 {
                continue;
            }
            let base = if self.inclusive { amount - tax } else { amount };
            match rows.iter_mut().find(|r| r.0 == name && r.1 == rate) {
                Some(r) => {
                    r.2 += base;
                    r.3 += tax;
                }
                None => rows.push((name, rate, base, tax)),
            }
        }
        rows.into_iter()
            .map(|(name, rate, base, tax)| {
                json!({ "name": name, "rate": money::major(rate), "taxable": money::major(base), "tax": money::major(tax) })
            })
            .collect()
    }

    /// Everything but the record itself, amounts in whole units.
    pub fn json(&self) -> Value {
        json!({
            "lines": self.lines.iter().map(Line::json).collect::<Vec<_>>(),
            "delivery": self.delivery, "billing": self.billing,
            "discountKind": self.discount_kind, "discountValue": money::major(self.discount_value),
            "shippingRate": self.shipping_rate, "shippingName": self.shipping_name,
            "shippingTax": money::major(self.shipping_tax),
            "pricesIncludeTax": self.inclusive, "taxes": self.taxes(),
            "pointsUsed": self.points_used, "pointsWorth": money::major(self.points_worth),
            "onlineOff": money::major(self.online_off),
            "pointsEarned": self.points_earned - self.points_taken,
            "subtotal": money::major(self.subtotal), "discount": money::major(self.discount),
            "shipping": money::major(self.shipping), "fee": money::major(self.fee),
            "coupon": self.coupon.as_ref().map(|_| &self.coupon_code), "fromShopPage": self.web, "tax": money::major(self.tax),
            "roundOff": json!({ "minus": self.round_off < 0, "amount": money::major(self.round_off.abs()) }),
            "total": money::major(self.total), "creditUsed": money::major(self.credit_used),
            "refundableMoney": money::major(self.refundable("")), "test": self.test,
            "subscription": self.subscription, "events": self.events, "refunding": money::major(self.refunding),
            "waitsUntil": self.pay_until.filter(|_| self.quiet).map(|at| iso(DateTime::from_millis(at))),
        })
    }
}

/// Writes what the lines and money say into the plain fields the lists show.
pub fn put_figures(values: &mut Values, d: &Detail) {
    let cancelled = values.get("status").and_then(Value::as_str) == Some("cancelled");
    let units: i64 = d.lines.iter().map(|l| l.quantity).sum();
    let mut items = String::new();
    for (i, l) in d.lines.iter().enumerate() {
        let one = format!("{} x {} [{}]", l.quantity, l.title(), l.sku);
        if items.chars().count() + one.chars().count() > 9000 {
            let more = i64::try_from(d.lines.len() - i).unwrap_or(0);
            items.push_str(&format!(", and {}", plural(more, "more", "more")));
            break;
        }
        if i > 0 {
            items.push_str(", ");
        }
        items.push_str(&one);
    }
    for (k, v) in [
        ("paymentStatus", json!(d.payment_status())),
        ("units", json!(units)),
        ("items", json!(items)),
        ("subtotal", money::major(d.subtotal)),
        (
            "discount",
            money::major(d.discount + d.points_worth + d.online_off),
        ),
        ("shipping", money::major(d.shipping)),
        ("fee", money::major(d.fee)),
        ("tax", money::major(d.tax)),
        ("total", money::major(d.total)),
        ("paid", money::major(d.paid)),
        ("refunded", money::major(d.refunded)),
        ("due", money::major(d.due(cancelled))),
        ("test", json!(d.test)),
    ] {
        values.insert(k.into(), v);
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct LineInput {
    /// The variant's id or SKU.
    pub variant: String,
    pub quantity: i64,
    /// Another price for one piece than the product's own.
    pub price: Option<Money>,
}

/// A payment that came with the order, for all of it.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Payment {
    /// A value of the organization's "Payment methods" list.
    pub method: String,
    /// The payment's number at the bank or provider.
    pub reference: String,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Input {
    /// When changing an order: the version read before.
    pub version: Option<i64>,
    /// The record id of a known customer. Left out, the email or phone number finds or adds one.
    pub customer: Option<String>,
    pub name: String,
    pub email: String,
    pub phone: String,
    pub lines: Vec<LineInput>,
    pub delivery: Address,
    /// Left out: the same as the delivery address.
    pub billing: Option<Address>,
    /// A value of the organization's "Sales channels" list.
    pub channel: Option<String>,
    /// Paid when it arrives: the order can be sent before it is paid.
    pub pay_on_delivery: bool,
    /// Paid online before it counts: the discount for that is taken off.
    #[serde(skip)]
    pub pay_online: bool,
    /// The charge for paying on delivery; left out, the shop's own.
    pub fee: Option<Money>,
    /// A coupon code: it is checked and its percentage is taken off, instead of the discount below.
    pub coupon: String,
    pub discount_kind: DiscountKind,
    /// An amount, or a percentage of the items when discountKind is percent.
    pub discount: Money,
    pub discount_code: String,
    /// The id of a shipping rate that fits the order (the quote lists them).
    pub shipping_rate: Option<String>,
    /// Or a shipping charge of your own.
    pub shipping: Option<Money>,
    /// Loyalty points of the customer to pay with.
    pub points: i64,
    /// Store credit of the customer to pay with; `customer` must be given.
    pub credit: Money,
    /// The order's number in another system. Two orders cannot have the same one.
    pub reference: String,
    /// What the customer asked for.
    pub note: String,
    pub payment: Option<Payment>,
    /// The shopper pays online before anybody hears of the order: until when it waits, in milliseconds.
    #[serde(skip)]
    pub pay_until: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Contact {
    /// The version read before changing it.
    pub version: Option<i64>,
    pub name: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub note: Option<String>,
    pub delivery: Option<Address>,
    /// An empty address: the same as the delivery address.
    pub billing: Option<Address>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detail(total: i64, paid: i64, refunded: i64) -> Detail {
        Detail {
            total,
            paid,
            refunded,
            ..Detail::default()
        }
    }

    #[test]
    fn knows_what_is_due() {
        for (total, paid, refunded, status, due) in [
            (100, 0, 0, "unpaid", 100),
            (100, 40, 0, "partly-paid", 60),
            (100, 100, 0, "paid", 0),
            (0, 0, 0, "paid", 0),
            (100, 40, 40, "refunded", 100),
            (100, 100, 30, "partly-refunded", 0),
            (100, 100, 100, "refunded", 0),
        ] {
            let d = detail(total, paid, refunded);
            assert_eq!((d.payment_status(), d.due(false)), (status, due));
            assert_eq!(d.due(true), 0);
        }
    }

    #[test]
    fn credit_goes_back_as_credit() {
        let mut d = detail(100, 100, 0);
        d.credit_used = 40;
        assert_eq!(
            (d.refundable("card"), d.refundable(credit::METHOD)),
            (60, 100)
        );
        (d.refunded, d.credit_back) = (50, 50);
        assert_eq!(
            (d.refundable("card"), d.refundable(credit::METHOD)),
            (50, 50)
        );
        (d.refunded, d.credit_back) = (60, 0);
        assert_eq!(
            (d.refundable("card"), d.refundable(credit::METHOD)),
            (0, 40)
        );
    }

    #[test]
    fn keeps_the_list_of_items_short() {
        let line = Line {
            name: "x".repeat(400),
            options: "M".into(),
            sku: "A".into(),
            quantity: 2,
            ..Line::default()
        };
        let d = Detail {
            lines: vec![line; 100],
            ..Detail::default()
        };
        let mut v = Map::new();
        put_figures(&mut v, &d);
        let items = v["items"].as_str().unwrap();
        assert!(
            items.chars().count() < 10_000 && items.ends_with("more"),
            "{items}"
        );
        assert_eq!(v["units"], 200);
    }

    #[test]
    fn sums_tax_by_rate() {
        let line = |name: &str, rate, gross, tax| Line {
            tax_name: name.into(),
            tax_rate: rate,
            gross,
            tax,
            ..Line::default()
        };
        let d = Detail {
            lines: vec![
                line("GST 12", 1200, 11_200, 1200),
                line("GST 12", 1200, 1120, 120),
                line("", 0, 500, 0),
            ],
            shipping: 118,
            shipping_tax: 18,
            shipping_tax_rate: 1800,
            inclusive: true,
            ..Detail::default()
        };
        assert_eq!(
            json!(d.taxes()),
            json!([
                { "name": "GST 12", "rate": 12, "taxable": 110, "tax": 13.2 },
                { "name": "Shipping", "rate": 18, "taxable": 1, "tax": 0.18 }
            ])
        );
    }
}
