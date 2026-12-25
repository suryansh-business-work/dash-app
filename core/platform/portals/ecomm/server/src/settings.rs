//! How an organization's shop works: one document per organization, with defaults for what nobody chose yet.

use crate::money::{self, Money};
use crate::pictures;
use crate::util::{Values, bad_field, conflict};
use mongodb::bson::{self, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use portal_engine::values::{FieldErrors, is_email};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const COLL: &str = "_shop_settings";
/// What a product can be asked to have before it goes on sale (a price always).
pub const NEEDS: [&str; 7] = [
    "photo",
    "category",
    "description",
    "stock",
    "taxCode",
    "parcel",
    "warehouse",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Loyalty {
    pub on: bool,
    /// Minor units a customer spends for one point.
    pub spend_per_point: i64,
    /// Minor units one point is worth.
    pub point_value: i64,
    /// The fewest points used at once.
    pub min_points: i64,
    /// The most of an order points may pay, in percent.
    pub max_percent: i64,
}

impl Default for Loyalty {
    fn default() -> Self {
        Self {
            on: false,
            spend_per_point: 10_000,
            point_value: 100,
            min_points: 50,
            max_percent: 50,
        }
    }
}

/// The shop page shoppers open without signing in (`/p/{org}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[allow(clippy::struct_excessive_bools)]
pub struct ShopPage {
    pub on: bool,
    pub tagline: String,
    /// What search engines and messengers show of the shop: a title and a few words (empty: its name and tagline), and
    /// the id of a picture (empty: its logo).
    pub seo_title: String,
    pub seo_description: String,
    pub share_picture: String,
    /// A line over every page.
    pub announcement: String,
    pub whatsapp: String,
    pub social_links: Vec<String>,
    /// Shoppers may pay when the order arrives.
    pub cod: bool,
    /// What that costs on top, minor units.
    pub cod_fee: i64,
    /// Orders that may be paid on delivery; a most of 0 is any.
    pub cod_min: i64,
    pub cod_max: i64,
    /// Starts of postal codes where nobody can pay on delivery.
    pub cod_blocked: Vec<String>,
    /// Shoppers may order now and pay as `pay_note` says.
    pub pay_later: bool,
    pub pay_note: String,
    /// Days an order waits for that payment before it is cancelled; 0 is for ever.
    pub hold_days: i64,
    /// Shoppers may cancel what was not packed yet.
    pub may_cancel: bool,
    pub reviews: bool,
    /// Shoppers may ask for an email when something is back.
    pub alerts: bool,
    /// Customers get emails about their orders and returns.
    pub emails: bool,
    /// Who hears about orders and returns from the shop page.
    pub team_email: String,
    /// Orders are only for trying the shop out: nothing is sold and no stock moves.
    pub test: bool,
    /// Deliver only to the postal codes of the shop's own list.
    pub postcodes_only: bool,
    /// The tabs of the deals page: at least so many percent off.
    pub deals: Vec<i64>,
}

impl Default for ShopPage {
    fn default() -> Self {
        Self {
            on: false,
            tagline: String::new(),
            seo_title: String::new(),
            seo_description: String::new(),
            share_picture: String::new(),
            announcement: String::new(),
            whatsapp: String::new(),
            social_links: Vec::new(),
            cod: true,
            cod_fee: 0,
            cod_min: 0,
            cod_max: 0,
            cod_blocked: Vec::new(),
            pay_later: false,
            pay_note: String::new(),
            hold_days: 0,
            may_cancel: true,
            reviews: true,
            alerts: true,
            emails: false,
            team_email: String::new(),
            test: false,
            postcodes_only: false,
            deals: vec![10, 20, 30],
        }
    }
}

/// How money goes back through the payment gateway. Finance has the same three words.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Refunds {
    /// Not from here: somebody gives it back at the bank, or Finance does.
    Off,
    /// When somebody of the shop says so.
    #[default]
    Ask,
    /// Also by itself, when an order that was paid online is cancelled.
    Auto,
}

/// Orders paid online, through the gateway that is connected in Integrations, and codes that prove a phone number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Online {
    pub on: bool,
    /// Minutes an order waits for its payment before its products go back on the shelf.
    pub minutes: i64,
    pub refunds: Refunds,
    /// What an order costs less when it is paid online, in whole percent of its products.
    pub percent: i64,
    /// Who pays on delivery proves their phone number with a code by `sms` or `whatsapp`; empty for no code.
    pub code: String,
    /// The country code of phone numbers written without one, such as +1.
    pub country: String,
}

impl Default for Online {
    fn default() -> Self {
        Self {
            on: false,
            minutes: 30,
            refunds: Refunds::Ask,
            percent: 0,
            code: String::new(),
            country: String::new(),
        }
    }
}

/// Shoppers who sign in with a code from their email.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Accounts {
    pub on: bool,
    /// Who did not sign in may order too.
    pub guests: bool,
}

impl Default for Accounts {
    fn default() -> Self {
        Self {
            on: false,
            guests: true,
        }
    }
}

/// Money customers have at the shop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Credit {
    /// Customers may pay with it on the shop page.
    pub on: bool,
    /// Days until given credit is gone; 0 is never.
    pub days: i64,
}

impl Default for Credit {
    fn default() -> Self {
        Self { on: true, days: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Gifts {
    /// Shoppers may buy gift cards.
    pub on: bool,
    /// Amounts to choose from, minor units.
    pub amounts: Vec<i64>,
    /// The least and most for an amount of one's own; both 0: only the amounts above.
    pub min: i64,
    pub max: i64,
    /// Days a card counts; 0 is for ever.
    pub days: i64,
    /// The most cards bought at once.
    pub most: i64,
}

impl Default for Gifts {
    fn default() -> Self {
        Self {
            on: false,
            amounts: vec![50_000, 100_000, 200_000],
            min: 10_000,
            max: 1_000_000,
            days: 365,
            most: 5,
        }
    }
}

/// What somebody gets whose friend buys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Reward {
    #[default]
    Credit,
    Coupon,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Referrals {
    pub on: bool,
    pub reward: Reward,
    /// Store credit for a friend's first order, minor units.
    pub amount: i64,
    /// Or the code of a coupon.
    pub coupon: String,
    /// A coupon code the friend gets for the first order; empty for none.
    pub friend_coupon: String,
    /// What the products of that order must cost, minor units.
    pub min_order: i64,
    /// What a customer sends to friends; `{shop}`, `{code}` and `{link}` are filled in.
    pub message: String,
}

impl Default for Referrals {
    fn default() -> Self {
        Self {
            on: false,
            reward: Reward::Credit,
            amount: 10_000,
            coupon: String::new(),
            friend_coupon: String::new(),
            min_order: 0,
            message: String::new(),
        }
    }
}

/// Carts nobody ordered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Carts {
    /// Keep the carts of shoppers who gave their email.
    pub on: bool,
    /// Hours until the first email about it; 0 is only by hand.
    pub hours: i64,
    /// Hours from one email to the next, and the most emails about the same cart.
    pub again: i64,
    pub most: i64,
    /// A coupon code in that email; empty for none.
    pub coupon: String,
    /// Remind on the shop page of a cart nobody touched for `nudge_minutes`, for `nudge_seconds`.
    pub nudge: bool,
    pub nudge_minutes: i64,
    pub nudge_seconds: i64,
}

impl Default for Carts {
    fn default() -> Self {
        Self {
            on: false,
            hours: 4,
            again: 24,
            most: 1,
            coupon: String::new(),
            nudge: false,
            nudge_minutes: 10,
            nudge_seconds: 8,
        }
    }
}

/// Products shoppers get again every few weeks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Subscriptions {
    /// Shoppers may subscribe to the products that allow it.
    pub on: bool,
    /// How often it can come: every so many weeks.
    pub weeks: Vec<i64>,
    /// What a subscriber pays less, in whole percent.
    pub percent: i64,
}

impl Default for Subscriptions {
    fn default() -> Self {
        Self {
            on: false,
            weeks: vec![2, 4, 8],
            percent: 10,
        }
    }
}

/// The choices of how often something comes, each once and in order, or what is wrong with them.
pub fn clean_weeks(weeks: &[i64]) -> Result<Vec<i64>, String> {
    let mut weeks = weeks.to_vec();
    weeks.sort_unstable();
    weeks.dedup();
    if weeks.len() > 6 || weeks.iter().any(|w| !(1..=52).contains(w)) {
        return Err("Use at most 6 whole numbers from 1 to 52.".into());
    }
    Ok(weeks)
}

/// Parcels that couriers fetch. Integrations has the courier's account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shipping {
    /// Orders can be given to a courier here.
    pub on: bool,
    /// Grams of a product without a weight of its own.
    pub weight: i64,
    /// The box when products have no size of their own, in whole centimetres.
    pub length: i64,
    pub width: i64,
    pub height: i64,
    /// What the courier calls the pickup address; empty for the courier account's own.
    pub pickup: String,
    /// Where parcels start, when the courier's price should count from there.
    pub from: String,
}

impl Default for Shipping {
    fn default() -> Self {
        Self {
            on: false,
            weight: 500,
            length: 20,
            width: 15,
            height: 10,
            pickup: String::new(),
            from: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub version: i64,
    pub shop_name: String,
    pub legal_name: String,
    pub tax_number: String,
    pub address: String,
    pub email: String,
    pub phone: String,
    pub website: String,
    pub invoice_note: String,
    /// New orders are taken.
    pub open: bool,
    pub order_prefix: String,
    pub return_prefix: String,
    pub sku_prefix: String,
    /// Product prices already include tax.
    pub prices_include_tax: bool,
    /// Tax on shipping, in hundredths of a percent.
    pub shipping_tax: i64,
    /// Totals are rounded to whole units.
    pub round_total: bool,
    /// The low-stock level of products without their own.
    pub low_stock_at: i64,
    /// The least an order's items must cost, minor units.
    pub min_order: i64,
    /// The most pieces of one variant in an order.
    pub max_per_line: i64,
    pub restock_on_cancel: bool,
    pub returns_on: bool,
    /// Days after delivery; 0 is any time.
    pub return_days: i64,
    /// Which of [`NEEDS`] a product must have before it goes on sale.
    pub publish_needs: Vec<String>,
    pub loyalty: Loyalty,
    pub accounts: Accounts,
    pub credit: Credit,
    pub gifts: Gifts,
    pub referrals: Referrals,
    pub carts: Carts,
    pub subscriptions: Subscriptions,
    pub shipping: Shipping,
    pub online: Online,
    /// What shoppers see and may do on the shop's own page.
    pub page: ShopPage,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 0,
            shop_name: String::new(),
            legal_name: String::new(),
            tax_number: String::new(),
            address: String::new(),
            email: String::new(),
            phone: String::new(),
            website: String::new(),
            invoice_note: String::new(),
            open: true,
            order_prefix: "ORD-".into(),
            return_prefix: "RET-".into(),
            sku_prefix: "SKU-".into(),
            prices_include_tax: true,
            shipping_tax: 0,
            round_total: false,
            low_stock_at: 5,
            min_order: 0,
            max_per_line: 100,
            restock_on_cancel: true,
            returns_on: true,
            return_days: 14,
            publish_needs: vec!["photo".into(), "category".into()],
            loyalty: Loyalty::default(),
            accounts: Accounts::default(),
            credit: Credit::default(),
            gifts: Gifts::default(),
            referrals: Referrals::default(),
            carts: Carts::default(),
            subscriptions: Subscriptions::default(),
            shipping: Shipping::default(),
            online: Online::default(),
            page: ShopPage::default(),
        }
    }
}

/// What a caller changes; what is left out stays as it is.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Patch {
    /// The version read before changing; leave it out to save over whatever is there.
    pub version: Option<i64>,
    pub shop_name: Option<String>,
    pub legal_name: Option<String>,
    pub tax_number: Option<String>,
    pub address: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub website: Option<String>,
    pub invoice_note: Option<String>,
    /// New orders are taken.
    pub open: Option<bool>,
    pub order_prefix: Option<String>,
    pub return_prefix: Option<String>,
    pub sku_prefix: Option<String>,
    /// Product prices already include tax.
    pub prices_include_tax: Option<bool>,
    /// Tax on shipping in percent, up to two decimals.
    pub shipping_tax: Option<Money>,
    /// Round totals to whole units.
    pub round_total: Option<bool>,
    /// Low-stock level of products without their own.
    pub low_stock_at: Option<i64>,
    /// The least an order's items must cost.
    pub min_order: Option<Money>,
    /// The most pieces of one variant in an order.
    pub max_per_line: Option<i64>,
    pub restock_on_cancel: Option<bool>,
    pub returns_on: Option<bool>,
    /// Days after delivery goods may come back; 0 is any time.
    pub return_days: Option<i64>,
    /// What a product needs before it goes on sale: photo, category, description, stock.
    pub publish_needs: Option<Vec<String>>,
    /// Loyalty points are on.
    pub loyalty_on: Option<bool>,
    /// What a customer spends for one point.
    pub spend_per_point: Option<Money>,
    /// What one point is worth.
    pub point_value: Option<Money>,
    /// The fewest points used at once.
    pub min_points: Option<i64>,
    /// The most of an order points may pay, in percent.
    pub max_points_percent: Option<i64>,
    /// Shoppers may pay online. Integrations must have a payment gateway (Razorpay or Stripe).
    pub online_on: Option<bool>,
    /// Minutes an order waits for its online payment, 30 to 1440.
    pub online_minutes: Option<i64>,
    /// What an order costs less when it is paid online, in whole percent of its products, 0 to 50.
    pub online_percent: Option<i64>,
    /// Money back through the gateway: off, ask (when somebody of the shop says so) or auto (also when an order that
    /// was paid online is cancelled).
    pub online_refunds: Option<Refunds>,
    /// Who pays on delivery proves their phone number with a code: sms, whatsapp, or empty for no code.
    pub cod_code: Option<String>,
    /// The country code of phone numbers written without one, such as +1.
    pub phone_country: Option<String>,
    /// The shop page is open to everyone with its address.
    pub page_on: Option<bool>,
    pub tagline: Option<String>,
    /// The title of the shop's first page for search engines and messengers. Empty: the shop's name.
    pub seo_title: Option<String>,
    /// What they show under it. Empty: the tagline.
    pub seo_description: Option<String>,
    /// The id of an uploaded picture they show with a link to the shop. Empty: the logo.
    pub share_picture: Option<String>,
    /// The tabs of the deals page: up to 6 whole percentages from 1 to 99. Empty: no tabs.
    pub deal_steps: Option<Vec<i64>>,
    /// A line over every page of the shop.
    pub announcement: Option<String>,
    pub whatsapp: Option<String>,
    /// Addresses starting with https://, at most 8.
    pub social_links: Option<Vec<String>>,
    /// Shoppers may pay when the order arrives.
    pub cod_on: Option<bool>,
    /// The charge for paying on delivery, also on orders staff enter.
    pub cod_fee: Option<Money>,
    /// The least and most an order's items may cost to be paid on delivery on the shop page; a most of 0 is any.
    pub cod_min: Option<Money>,
    pub cod_max: Option<Money>,
    /// Starts of postal codes where nobody can pay on delivery.
    pub cod_blocked: Option<Vec<String>>,
    /// Shoppers may order now and pay later, as payNote says.
    pub pay_later_on: Option<bool>,
    /// How to pay: an account number, a payment link.
    pub pay_note: Option<String>,
    /// Days an order of the shop page waits for its payment before it is cancelled; 0 is for ever.
    pub hold_days: Option<i64>,
    /// Shoppers may cancel an order that was not packed yet.
    pub shoppers_cancel: Option<bool>,
    /// Shoppers may review what was delivered to them.
    pub reviews_on: Option<bool>,
    /// Shoppers may ask for an email when something is back in stock.
    pub stock_alerts_on: Option<bool>,
    /// Customers get emails about their orders and returns.
    pub customer_emails: Option<bool>,
    /// Who gets an email about orders and returns from the shop page.
    pub team_email: Option<String>,
    /// The shop page only takes orders for trying it out: nothing is sold and no stock moves.
    pub test_on: Option<bool>,
    /// Deliver only to the postal codes of the shop's own list.
    pub postcodes_only: Option<bool>,
    /// Shoppers may sign in with a code from their email. Communications must be able to send emails.
    pub accounts_on: Option<bool>,
    /// Who did not sign in may order too.
    pub guest_checkout: Option<bool>,
    /// Customers may pay with store credit on the shop page.
    pub credit_on: Option<bool>,
    /// Days until store credit the shop gives is gone; 0 is never.
    pub credit_days: Option<i64>,
    /// Shoppers may buy gift cards.
    pub gift_cards_on: Option<bool>,
    /// Up to 12 amounts to choose from.
    pub gift_amounts: Option<Vec<Money>>,
    /// The least and most for an amount of the buyer's own; both 0: only the amounts above.
    pub gift_min: Option<Money>,
    pub gift_max: Option<Money>,
    /// Days a gift card counts; 0 is for ever.
    pub gift_days: Option<i64>,
    /// The most gift cards bought at once.
    pub gift_most: Option<i64>,
    /// Customers get something when a friend they sent buys.
    pub referrals_on: Option<bool>,
    /// What they get: credit (store credit) or coupon (a code made in Marketing).
    pub referral_reward: Option<Reward>,
    pub referral_amount: Option<Money>,
    pub referral_coupon: Option<String>,
    /// A coupon code for the friend's first order.
    pub referral_friend_coupon: Option<String>,
    /// What the products of the friend's order must cost.
    pub referral_min_order: Option<Money>,
    /// What customers send to friends, with {shop}, {code} and {link}.
    pub referral_message: Option<String>,
    /// Keep the carts of shoppers who gave their email.
    pub carts_on: Option<bool>,
    /// Hours until the first email about a cart nobody ordered; 0 is only by hand.
    pub cart_hours: Option<i64>,
    /// Hours from one email about a cart to the next.
    pub cart_again_hours: Option<i64>,
    /// The most emails about the same cart.
    pub cart_most: Option<i64>,
    /// Remind on the shop page of what is in the cart.
    pub cart_nudge_on: Option<bool>,
    /// Minutes the cart is left alone before that, and the seconds it is shown.
    pub cart_nudge_minutes: Option<i64>,
    pub cart_nudge_seconds: Option<i64>,
    /// A coupon code in that email.
    pub cart_coupon: Option<String>,
    /// Shoppers may get a product again every few weeks for less. Needs accounts; each product says whether it can.
    pub subscriptions_on: Option<bool>,
    /// How often a subscription can come: up to 6 numbers of weeks, 1 to 52.
    pub subscription_weeks: Option<Vec<i64>>,
    /// What a subscriber pays less, in whole percent from 0 to 90. Subscriptions there are keep theirs.
    pub subscription_percent: Option<i64>,
    /// Give orders to a courier from the order page. Integrations needs a courier account for it.
    pub shipping_on: Option<bool>,
    /// Grams of a product without a weight of its own.
    pub parcel_weight: Option<i64>,
    /// The box for products without a size of their own, in whole centimetres.
    pub parcel_length: Option<i64>,
    pub parcel_width: Option<i64>,
    pub parcel_height: Option<i64>,
    /// What the courier calls the pickup address; empty for the courier account's own.
    pub pickup_name: Option<String>,
    /// The postal code parcels start from, for the courier's price; empty for the pickup address.
    pub pickup_postcode: Option<String>,
}

/// One whole number of the settings: its key, where it goes, what was sent, the least and the most.
type Number<'a> = (&'static str, &'a mut i64, Option<i64>, i64, i64);

impl Settings {
    pub async fn of(records: &Records, org: &str) -> ApiResult<Self> {
        let d = records
            .db
            .collection::<Document>(COLL)
            .find_one(doc! { "_id": org })
            .await?;
        d.map_or_else(
            || Ok(Self::default()),
            |d| bson::from_document(d).map_err(|e| ApiError::internal(&e)),
        )
    }

    /// As the pages and tools show it: amounts in whole units.
    pub fn json(&self) -> Value {
        let mut out = json!({
            "version": self.version,
            "shopName": self.shop_name, "legalName": self.legal_name, "taxNumber": self.tax_number,
            "address": self.address, "email": self.email, "phone": self.phone, "website": self.website,
            "invoiceNote": self.invoice_note, "open": self.open,
            "orderPrefix": self.order_prefix, "returnPrefix": self.return_prefix, "skuPrefix": self.sku_prefix,
            "pricesIncludeTax": self.prices_include_tax, "shippingTax": money::major(self.shipping_tax),
            "roundTotal": self.round_total, "lowStockAt": self.low_stock_at,
            "minOrder": money::major(self.min_order), "maxPerLine": self.max_per_line,
            "restockOnCancel": self.restock_on_cancel, "returnsOn": self.returns_on, "returnDays": self.return_days,
            "publishNeeds": self.publish_needs,
            "loyaltyOn": self.loyalty.on, "spendPerPoint": money::major(self.loyalty.spend_per_point),
            "pointValue": money::major(self.loyalty.point_value), "minPoints": self.loyalty.min_points,
            "maxPointsPercent": self.loyalty.max_percent,
        });
        let p = &self.page;
        let page = json!({
            "pageOn": p.on, "tagline": p.tagline, "seoTitle": p.seo_title, "seoDescription": p.seo_description, "sharePicture": p.share_picture, "dealSteps": p.deals, "announcement": p.announcement, "whatsapp": p.whatsapp,
            "socialLinks": p.social_links, "codOn": p.cod, "codFee": money::major(p.cod_fee),
            "codMin": money::major(p.cod_min), "codMax": money::major(p.cod_max), "codBlocked": p.cod_blocked,
            "payLaterOn": p.pay_later, "payNote": p.pay_note, "holdDays": p.hold_days,
            "shoppersCancel": p.may_cancel, "reviewsOn": p.reviews, "stockAlertsOn": p.alerts,
            "customerEmails": p.emails, "teamEmail": p.team_email,
            "testOn": p.test, "postcodesOnly": p.postcodes_only,
        });
        let (g, r) = (&self.gifts, &self.referrals);
        let programs = json!({
            "accountsOn": self.accounts.on, "guestCheckout": self.accounts.guests,
            "creditOn": self.credit.on, "creditDays": self.credit.days,
            "giftCardsOn": g.on, "giftAmounts": g.amounts.iter().map(|a| money::major(*a)).collect::<Vec<_>>(),
            "giftMin": money::major(g.min), "giftMax": money::major(g.max), "giftDays": g.days, "giftMost": g.most,
            "referralsOn": r.on, "referralReward": r.reward, "referralAmount": money::major(r.amount),
            "referralCoupon": r.coupon, "referralFriendCoupon": r.friend_coupon,
            "referralMinOrder": money::major(r.min_order), "referralMessage": r.message,
            "cartsOn": self.carts.on, "cartHours": self.carts.hours, "cartAgainHours": self.carts.again,
            "cartMost": self.carts.most, "cartCoupon": self.carts.coupon, "cartNudgeOn": self.carts.nudge,
            "cartNudgeMinutes": self.carts.nudge_minutes, "cartNudgeSeconds": self.carts.nudge_seconds,
            "subscriptionsOn": self.subscriptions.on, "subscriptionWeeks": self.subscriptions.weeks,
            "subscriptionPercent": self.subscriptions.percent,
        });
        let s = &self.shipping;
        let shipping = json!({
            "shippingOn": s.on, "parcelWeight": s.weight, "parcelLength": s.length, "parcelWidth": s.width,
            "parcelHeight": s.height, "pickupName": s.pickup, "pickupPostcode": s.from,
        });
        let o = &self.online;
        let online = json!({
            "onlineOn": o.on, "onlinePercent": o.percent, "onlineMinutes": o.minutes, "onlineRefunds": o.refunds, "codCode": o.code,
            "phoneCountry": o.country,
        });
        for (k, v) in [page, programs, shipping, online]
            .iter()
            .filter_map(Value::as_object)
            .flatten()
        {
            out[k] = v.clone();
        }
        out
    }

    /// Applies what `p` says about accounts, store credit, gift cards, friends, carts and subscriptions.
    fn programs(&mut self, p: &Patch, errors: &mut FieldErrors) {
        for (to, from) in [
            (&mut self.accounts.on, p.accounts_on),
            (&mut self.accounts.guests, p.guest_checkout),
            (&mut self.credit.on, p.credit_on),
            (&mut self.gifts.on, p.gift_cards_on),
            (&mut self.referrals.on, p.referrals_on),
            (&mut self.carts.on, p.carts_on),
            (&mut self.carts.nudge, p.cart_nudge_on),
            (&mut self.subscriptions.on, p.subscriptions_on),
            (&mut self.shipping.on, p.shipping_on),
            (&mut self.online.on, p.online_on),
            (&mut self.page.test, p.test_on),
            (&mut self.page.postcodes_only, p.postcodes_only),
        ] {
            *to = from.unwrap_or(*to);
        }
        self.online.refunds = p.online_refunds.unwrap_or(self.online.refunds);
        if let Some(code) = &p.cod_code {
            code.trim().clone_into(&mut self.online.code);
            if !["", "sms", "whatsapp"].contains(&self.online.code.as_str()) {
                errors.insert("codCode".into(), "Choose sms, whatsapp or no code.".into());
            }
        }
        if let Some(country) = &p.phone_country {
            let digits: String = country.chars().filter(char::is_ascii_digit).collect();
            if digits.len() > 4 || digits.is_empty() != country.trim().is_empty() {
                let why = "Enter a country code, such as +1.";
                errors.insert("phoneCountry".into(), why.into());
            }
            self.online.country = if digits.is_empty() {
                digits
            } else {
                format!("+{digits}")
            };
        }
        self.referrals.reward = p.referral_reward.unwrap_or(self.referrals.reward);
        let r = &mut self.referrals;
        for (key, to, from, max) in [
            ("referralCoupon", &mut r.coupon, &p.referral_coupon, 60),
            (
                "referralFriendCoupon",
                &mut r.friend_coupon,
                &p.referral_friend_coupon,
                60,
            ),
            ("referralMessage", &mut r.message, &p.referral_message, 500),
            ("cartCoupon", &mut self.carts.coupon, &p.cart_coupon, 60),
        ] {
            if let Some(t) = from {
                t.trim().clone_into(to);
                if key != "referralMessage" {
                    *to = to.to_uppercase();
                }
                if to.chars().count() > max {
                    errors.insert(key.into(), format!("Use at most {max} characters."));
                }
            }
        }
        let of = |m: Option<Money>| m.map(|m| m.0);
        let parcel = &mut self.shipping;
        let c = &mut self.carts;
        let numbers: [Number<'_>; 19] = [
            (
                "onlinePercent",
                &mut self.online.percent,
                p.online_percent,
                0,
                50,
            ),
            (
                "onlineMinutes",
                &mut self.online.minutes,
                p.online_minutes,
                30,
                1440,
            ),
            (
                "parcelWeight",
                &mut parcel.weight,
                p.parcel_weight,
                1,
                100_000,
            ),
            ("parcelLength", &mut parcel.length, p.parcel_length, 1, 300),
            ("parcelWidth", &mut parcel.width, p.parcel_width, 1, 300),
            ("parcelHeight", &mut parcel.height, p.parcel_height, 1, 300),
            ("creditDays", &mut self.credit.days, p.credit_days, 0, 3650),
            (
                "giftMin",
                &mut self.gifts.min,
                of(p.gift_min),
                0,
                money::MAX,
            ),
            (
                "giftMax",
                &mut self.gifts.max,
                of(p.gift_max),
                0,
                money::MAX,
            ),
            ("giftDays", &mut self.gifts.days, p.gift_days, 0, 3650),
            ("giftMost", &mut self.gifts.most, p.gift_most, 1, 50),
            (
                "referralAmount",
                &mut r.amount,
                of(p.referral_amount),
                1,
                money::MAX,
            ),
            (
                "referralMinOrder",
                &mut r.min_order,
                of(p.referral_min_order),
                0,
                money::MAX,
            ),
            (
                "subscriptionPercent",
                &mut self.subscriptions.percent,
                p.subscription_percent,
                0,
                90,
            ),
            ("cartHours", &mut c.hours, p.cart_hours, 0, 720),
            ("cartAgainHours", &mut c.again, p.cart_again_hours, 1, 720),
            ("cartMost", &mut c.most, p.cart_most, 1, 20),
            (
                "cartNudgeMinutes",
                &mut c.nudge_minutes,
                p.cart_nudge_minutes,
                1,
                1440,
            ),
            (
                "cartNudgeSeconds",
                &mut c.nudge_seconds,
                p.cart_nudge_seconds,
                3,
                60,
            ),
        ];
        for (key, to, from, min, max) in numbers {
            let Some(v) = from else { continue };
            if !(min..=max).contains(&v) {
                let why = match key {
                    "referralAmount" => "Enter an amount above 0.".to_owned(),
                    _ => format!("Enter a whole number from {min} to {max}."),
                };
                errors.insert(key.into(), why);
            }
            *to = v;
        }
        if let Some(amounts) = &p.gift_amounts {
            let mut amounts: Vec<i64> = amounts.iter().map(|a| a.0).collect();
            amounts.sort_unstable();
            amounts.dedup();
            if amounts.len() > 12 || amounts.first() == Some(&0) {
                let why = "Use at most 12 amounts above 0.";
                errors.insert("giftAmounts".into(), why.into());
            }
            self.gifts.amounts = amounts;
        }
        if let Some(weeks) = &p.subscription_weeks {
            match clean_weeks(weeks) {
                Ok(w) if !w.is_empty() => self.subscriptions.weeks = w,
                Ok(_) => {
                    drop(errors.insert("subscriptionWeeks".into(), "Give at least one.".into()))
                }
                Err(why) => drop(errors.insert("subscriptionWeeks".into(), why)),
            }
        }
        if self.gifts.max < self.gifts.min {
            let why = "Must be at least the smallest amount.";
            errors.insert("giftMax".into(), why.into());
        }
        if self.gifts.amounts.is_empty() && self.gifts.max == 0 {
            let why = "Give amounts to choose from, or a largest amount.";
            errors.insert("giftAmounts".into(), why.into());
        }
        if !self.accounts.guests && !self.accounts.on {
            let why = "Let shoppers sign in first, or nobody can order.";
            errors.insert("guestCheckout".into(), why.into());
        }
        if self.referrals.on && !self.accounts.on {
            let why = "Let shoppers sign in first: the reward goes to their account.";
            errors.insert("referralsOn".into(), why.into());
        }
        if self.subscriptions.on && !self.accounts.on {
            let why = "Let shoppers sign in first: a subscription belongs to their account.";
            errors.insert("subscriptionsOn".into(), why.into());
        }
        let by_coupon = self.referrals.on && self.referrals.reward == Reward::Coupon;
        if by_coupon && self.referrals.coupon.is_empty() {
            let why = "Enter the code of a coupon from Marketing.";
            errors.insert("referralCoupon".into(), why.into());
        }
    }

    /// These settings with `p` applied, or every problem by field.
    pub fn with(&self, p: Patch) -> ApiResult<Self> {
        let mut errors = FieldErrors::new();
        let mut n = self.clone();
        n.programs(&p, &mut errors);
        let mut text = |to: &mut String, from: Option<String>, key: &str, max: usize| {
            if let Some(t) = from {
                let t = t.trim().to_owned();
                if t.chars().count() > max {
                    errors.insert(key.into(), format!("Use at most {max} characters."));
                }
                *to = t;
            }
        };
        text(&mut n.shop_name, p.shop_name, "shopName", 120);
        text(&mut n.legal_name, p.legal_name, "legalName", 160);
        text(&mut n.tax_number, p.tax_number, "taxNumber", 60);
        text(&mut n.address, p.address, "address", 500);
        text(&mut n.email, p.email, "email", 254);
        text(&mut n.phone, p.phone, "phone", 40);
        text(&mut n.website, p.website, "website", 300);
        text(&mut n.invoice_note, p.invoice_note, "invoiceNote", 1000);
        text(&mut n.order_prefix, p.order_prefix, "orderPrefix", 10);
        text(&mut n.return_prefix, p.return_prefix, "returnPrefix", 10);
        text(&mut n.sku_prefix, p.sku_prefix, "skuPrefix", 10);
        let shipping = &mut n.shipping;
        text(&mut shipping.pickup, p.pickup_name, "pickupName", 60);
        text(&mut shipping.from, p.pickup_postcode, "pickupPostcode", 10);
        let page = &mut n.page;
        text(&mut page.tagline, p.tagline, "tagline", 160);
        text(&mut page.seo_title, p.seo_title, "seoTitle", 120);
        let about = &mut page.seo_description;
        text(about, p.seo_description, "seoDescription", 320);
        let picture = &mut page.share_picture;
        text(picture, p.share_picture, "sharePicture", 64);
        text(&mut page.announcement, p.announcement, "announcement", 200);
        text(&mut page.whatsapp, p.whatsapp, "whatsapp", 40);
        text(&mut page.pay_note, p.pay_note, "payNote", 1000);
        text(&mut page.team_email, p.team_email, "teamEmail", 254);
        if !page.team_email.is_empty() && !is_email(&page.team_email) {
            errors.insert("teamEmail".into(), "Enter a full email address.".into());
        }
        let digits = page.whatsapp.chars().filter(char::is_ascii_digit).count();
        if !page.whatsapp.is_empty() && !(7..=15).contains(&digits) {
            errors.insert(
                "whatsapp".into(),
                "Enter the whole number with its country code.".into(),
            );
        }
        if let Some(mut steps) = p.deal_steps {
            steps.sort_unstable();
            steps.dedup();
            if steps.len() > 6 || steps.iter().any(|n| !(1..=99).contains(n)) {
                let why = "Use at most 6 whole numbers from 1 to 99.";
                errors.insert("dealSteps".into(), why.into());
            }
            page.deals = steps;
        }
        if let Some(links) = p.social_links {
            page.social_links = tidy(&links);
            let fine = |l: &String| l.starts_with("https://") && l.len() <= 300;
            if page.social_links.len() > 8 || !page.social_links.iter().all(fine) {
                errors.insert(
                    "socialLinks".into(),
                    "Use at most 8 addresses that start with https://.".into(),
                );
            }
        }
        if let Some(starts) = p.cod_blocked {
            page.cod_blocked = tidy(&starts);
            if page.cod_blocked.len() > 500 || page.cod_blocked.iter().any(|c| c.len() > 20) {
                errors.insert(
                    "codBlocked".into(),
                    "Use at most 500 postal codes or their first digits.".into(),
                );
            }
        }
        if !n.email.is_empty() && !is_email(&n.email) {
            errors.insert("email".into(), "Enter a full email address.".into());
        }
        if !n.website.is_empty()
            && !n.website.starts_with("https://")
            && !n.website.starts_with("http://")
        {
            errors.insert(
                "website".into(),
                "Start the address with https:// or http://.".into(),
            );
        }
        for (key, prefix) in [
            ("orderPrefix", &mut n.order_prefix),
            ("returnPrefix", &mut n.return_prefix),
            ("skuPrefix", &mut n.sku_prefix),
        ] {
            *prefix = prefix.to_uppercase();
            if !prefix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '/'))
            {
                errors.insert(key.into(), "Use letters, digits, - and / only.".into());
            }
        }
        for (to, from) in [
            (&mut n.open, p.open),
            (&mut n.prices_include_tax, p.prices_include_tax),
            (&mut n.round_total, p.round_total),
            (&mut n.restock_on_cancel, p.restock_on_cancel),
            (&mut n.returns_on, p.returns_on),
            (&mut n.loyalty.on, p.loyalty_on),
            (&mut n.page.on, p.page_on),
            (&mut n.page.cod, p.cod_on),
            (&mut n.page.pay_later, p.pay_later_on),
            (&mut n.page.may_cancel, p.shoppers_cancel),
            (&mut n.page.reviews, p.reviews_on),
            (&mut n.page.alerts, p.stock_alerts_on),
            (&mut n.page.emails, p.customer_emails),
        ] {
            *to = from.unwrap_or(*to);
        }
        let amount = |m: Option<Money>| m.map(|m| m.0);
        for (key, to, from, min, max) in [
            (
                "shippingTax",
                &mut n.shipping_tax,
                amount(p.shipping_tax),
                0,
                10_000,
            ),
            (
                "lowStockAt",
                &mut n.low_stock_at,
                p.low_stock_at,
                0,
                100_000,
            ),
            (
                "minOrder",
                &mut n.min_order,
                amount(p.min_order),
                0,
                money::MAX,
            ),
            ("maxPerLine", &mut n.max_per_line, p.max_per_line, 1, 10_000),
            ("returnDays", &mut n.return_days, p.return_days, 0, 3650),
            (
                "spendPerPoint",
                &mut n.loyalty.spend_per_point,
                amount(p.spend_per_point),
                1,
                money::MAX,
            ),
            (
                "pointValue",
                &mut n.loyalty.point_value,
                amount(p.point_value),
                1,
                money::MAX,
            ),
            (
                "minPoints",
                &mut n.loyalty.min_points,
                p.min_points,
                0,
                1_000_000,
            ),
            (
                "maxPointsPercent",
                &mut n.loyalty.max_percent,
                p.max_points_percent,
                1,
                100,
            ),
            (
                "codFee",
                &mut n.page.cod_fee,
                amount(p.cod_fee),
                0,
                money::MAX,
            ),
            (
                "codMin",
                &mut n.page.cod_min,
                amount(p.cod_min),
                0,
                money::MAX,
            ),
            (
                "codMax",
                &mut n.page.cod_max,
                amount(p.cod_max),
                0,
                money::MAX,
            ),
            ("holdDays", &mut n.page.hold_days, p.hold_days, 0, 365),
        ] {
            if let Some(v) = from {
                if !(min..=max).contains(&v) {
                    let whole = !matches!(
                        key,
                        "shippingTax" | "minOrder" | "spendPerPoint" | "pointValue"
                    );
                    errors.insert(
                        key.into(),
                        if whole {
                            format!("Enter a whole number from {min} to {max}.")
                        } else if key == "shippingTax" {
                            "Enter a rate from 0 to 100.".into()
                        } else {
                            "Enter an amount above 0.".into()
                        },
                    );
                }
                *to = v;
            }
        }
        if n.page.cod_max > 0 && n.page.cod_max < n.page.cod_min {
            errors.insert(
                "codMax".into(),
                "Must be at least the smallest order, or 0 for any.".into(),
            );
        }
        if (n.page.pay_later || (n.gifts.on && !n.online.on)) && n.page.pay_note.is_empty() {
            errors.insert("payNote".into(), "Say how shoppers can pay.".into());
        }
        let pays = n.page.cod || n.page.pay_later || n.online.on;
        if n.page.on && !pays && !n.page.test {
            errors.insert(
                "codOn".into(),
                "Choose at least one way to pay for the shop page.".into(),
            );
        }
        if let Some(needs) = p.publish_needs {
            if needs.iter().any(|x| !NEEDS.contains(&x.as_str())) {
                errors.insert(
                    "publishNeeds".into(),
                    format!("Choose from {}.", NEEDS.join(", ")),
                );
            }
            n.publish_needs = NEEDS
                .iter()
                .filter(|x| needs.iter().any(|y| y == *x))
                .map(|x| (*x).to_owned())
                .collect();
        }
        if errors.is_empty() {
            Ok(n)
        } else {
            Err(ApiError::invalid(errors))
        }
    }

    /// Saves `p` over what is there.
    pub async fn save(records: &Records, org: &str, p: Patch, by: &str) -> ApiResult<Self> {
        let current = Self::of(records, org).await?;
        if p.version.is_some_and(|v| v != current.version) {
            return Err(ApiError::conflict(current.json()));
        }
        let mut next = current.with(p)?;
        let (was, picture) = (&current.page.share_picture, &next.page.share_picture);
        let other = was != picture;
        if other && !picture.is_empty() {
            pictures::keep(records, org, picture, "sharePicture").await?;
        }
        next.version = current.version + 1;
        let mut d = bson::to_document(&next).map_err(|e| ApiError::internal(&e))?;
        d.insert("updatedAt", DateTime::now());
        d.insert("updatedBy", by);
        let coll = records.db.collection::<Document>(COLL);
        let saved = if current.version == 0 {
            d.insert("_id", org);
            coll.insert_one(d).await.is_ok()
        } else {
            coll.replace_one(doc! { "_id": org, "version": current.version }, d)
                .await?
                .matched_count
                == 1
        };
        if saved {
            if other && !was.is_empty() {
                pictures::forget(records, org, std::slice::from_ref(was)).await?;
            }
            Ok(next)
        } else {
            Err(conflict(
                "Someone else changed the shop settings. Reload them and try again.",
            ))
        }
    }
}

/// Texts without blanks, each once.
fn tidy(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in list.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
        if !out.iter().any(|o| o == t) {
            out.push(t.to_owned());
        }
    }
    out
}

/// A percentage a record or caller holds, in hundredths of a percent: 18 → 1800, 12.5 → 1250.
pub fn percent(values: &Values, key: &str) -> ApiResult<i64> {
    money::of(values.get(key))
        .filter(|p| *p <= 10_000)
        .ok_or_else(|| bad_field(key, "Enter a rate from 0 to 100 with at most two decimals."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(v: Value) -> Patch {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn applies_what_is_given() {
        let s = Settings::default()
            .with(patch(json!({
                "shopName": " Mitra ", "orderPrefix": "web/", "shippingTax": 12.5, "minOrder": 99.5,
                "publishNeeds": ["parcel", "stock", "photo"], "loyaltyOn": true, "pointValue": 0.5
            })))
            .unwrap();
        assert_eq!(
            (s.shop_name.as_str(), s.order_prefix.as_str()),
            ("Mitra", "WEB/")
        );
        assert_eq!((s.shipping_tax, s.min_order), (1250, 9950));
        assert_eq!(s.publish_needs, ["photo", "stock", "parcel"]);
        assert!(s.loyalty.on && s.open);
        assert_eq!(s.loyalty.point_value, 50);
        assert_eq!(s.json()["shippingTax"], json!(12.5));
    }

    #[test]
    fn names_every_problem() {
        let e = Settings::default()
            .with(patch(json!({
                "shopName": "x".repeat(121), "email": "no", "website": "shop.example", "orderPrefix": "a b",
                "shippingTax": 101, "lowStockAt": -1, "maxPerLine": 0, "returnDays": 4000, "spendPerPoint": 0,
                "maxPointsPercent": 101, "publishNeeds": ["magic"]
            })))
            .unwrap_err();
        let fields = e.extra.unwrap().1;
        for k in [
            "shopName",
            "email",
            "website",
            "orderPrefix",
            "shippingTax",
            "lowStockAt",
            "maxPerLine",
            "returnDays",
            "spendPerPoint",
            "maxPointsPercent",
            "publishNeeds",
        ] {
            assert!(fields[k].is_string(), "{k}: {fields}");
        }
        assert_eq!(fields["shippingTax"], "Enter a rate from 0 to 100.");
        assert_eq!(fields["spendPerPoint"], "Enter an amount above 0.");
    }

    #[test]
    fn checks_the_shop_page() {
        let page = |v: Value| Settings::default().with(patch(v));
        let s = page(json!({
            "pageOn": true, "codFee": 49, "codMin": 100, "codMax": 5000, "codBlocked": ["7", " 7 ", ""],
            "socialLinks": ["https://social.example/shop"], "whatsapp": "+91 98765 43210",
            "payLaterOn": true, "payNote": "Send it to account 12.", "holdDays": 3, "teamEmail": "shop@example.com"
        }))
        .unwrap();
        assert!(s.page.on && s.page.cod && s.page.pay_later);
        assert_eq!((s.page.cod_fee, s.page.hold_days), (4900, 3));
        assert_eq!(s.json()["codBlocked"], json!(["7"]));
        assert_eq!(s.json()["codMax"], 5000);
        let problem = |v: Value, k: &str| {
            let fields = page(v).unwrap_err().extra.unwrap().1;
            assert!(fields[k].is_string(), "{k}: {fields}");
        };
        problem(json!({ "pageOn": true, "codOn": false }), "codOn");
        assert!(page(json!({ "pageOn": true, "codOn": false, "onlineOn": true })).is_ok());
        let o = page(
            json!({ "onlineRefunds": "auto", "codCode": "sms", "phoneCountry": "0 44", "onlineMinutes": 60 }),
        );
        let o = o.unwrap().json();
        assert_eq!(
            (&o["onlineRefunds"], &o["phoneCountry"]),
            (&json!("auto"), &json!("+044"))
        );
        problem(json!({ "onlineMinutes": 29 }), "onlineMinutes");
        problem(json!({ "onlinePercent": 51 }), "onlinePercent");
        problem(json!({ "codCode": "fax" }), "codCode");
        problem(json!({ "phoneCountry": "home" }), "phoneCountry");
        problem(json!({ "phoneCountry": "12345" }), "phoneCountry");
        problem(json!({ "payLaterOn": true }), "payNote");
        problem(json!({ "codMin": 10, "codMax": 5 }), "codMax");
        problem(json!({ "socialLinks": ["http://x"] }), "socialLinks");
        problem(json!({ "codBlocked": ["1".repeat(21)] }), "codBlocked");
        problem(json!({ "whatsapp": "call us" }), "whatsapp");
        problem(json!({ "teamEmail": "me" }), "teamEmail");
        problem(json!({ "holdDays": 366 }), "holdDays");
    }

    #[test]
    fn checks_the_programs() {
        let with = |v: Value| Settings::default().with(patch(v));
        let s = with(json!({
            "accountsOn": true, "guestCheckout": false, "creditDays": 90, "giftCardsOn": true,
            "giftAmounts": [20, 5.5, 20], "giftMin": 0, "giftMax": 0, "referralsOn": true, "referralReward": "coupon",
            "referralCoupon": " thanks10 ", "cartsOn": true, "cartHours": 0, "testOn": true, "postcodesOnly": true,
            "payNote": "Send it to account 12.", "subscriptionsOn": true, "dealSteps": [50, 25, 50], "subscriptionWeeks": [4, 1, 4],
        }))
        .unwrap();
        assert_eq!(s.subscriptions.weeks, [1, 4]);
        assert_eq!(s.page.deals, [25, 50]);
        assert_eq!(s.gifts.amounts, [550, 2000]);
        assert_eq!(s.referrals.coupon, "THANKS10");
        assert_eq!(s.credit.days, 90);
        assert!(s.page.test && s.page.postcodes_only && !s.accounts.guests);
        let j = s.json();
        assert_eq!(j["giftAmounts"], json!([5.5, 20]));
        assert_eq!(
            (&j["referralReward"], &j["testOn"]),
            (&json!("coupon"), &json!(true))
        );
        for (v, k) in [
            (json!({ "guestCheckout": false }), "guestCheckout"),
            (json!({ "referralsOn": true }), "referralsOn"),
            (json!({ "giftCardsOn": true }), "payNote"),
            (
                json!({ "accountsOn": true, "referralsOn": true, "referralReward": "coupon" }),
                "referralCoupon",
            ),
            (json!({ "referralAmount": 0 }), "referralAmount"),
            (
                json!({ "referralMessage": "x".repeat(501) }),
                "referralMessage",
            ),
            (json!({ "giftMost": 0 }), "giftMost"),
            (json!({ "giftAmounts": [0] }), "giftAmounts"),
            (
                json!({ "giftAmounts": [], "giftMin": 0, "giftMax": 0 }),
                "giftAmounts",
            ),
            (json!({ "giftMin": 10, "giftMax": 5 }), "giftMax"),
            (json!({ "cartHours": 721 }), "cartHours"),
            (json!({ "subscriptionsOn": true }), "subscriptionsOn"),
            (json!({ "dealSteps": [100] }), "dealSteps"),
            (json!({ "dealSteps": [1, 2, 3, 4, 5, 6, 7] }), "dealSteps"),
            (json!({ "subscriptionWeeks": [] }), "subscriptionWeeks"),
            (json!({ "subscriptionWeeks": [53] }), "subscriptionWeeks"),
            (json!({ "subscriptionPercent": 91 }), "subscriptionPercent"),
        ] {
            let fields = with(v).unwrap_err().extra.unwrap().1;
            assert!(fields[k].is_string(), "{k}: {fields}");
        }
    }

    #[test]
    fn checks_the_parcels() {
        let with = |v: Value| Settings::default().with(patch(v));
        let s = with(json!({
            "shippingOn": true, "parcelWeight": 750, "parcelLength": 30, "pickupName": " Main ", "pickupPostcode": "411001"
        }))
        .unwrap();
        let j = s.json();
        assert_eq!((s.shipping.weight, s.shipping.height), (750, 10));
        assert_eq!(
            (&j["shippingOn"], &j["parcelLength"], &j["pickupName"]),
            (&json!(true), &json!(30), &json!("Main"))
        );
        let no = json!({ "parcelWeight": 0, "parcelWidth": 301, "pickupPostcode": "1".repeat(11) });
        let fields = with(no).unwrap_err().extra.unwrap().1;
        for k in ["parcelWeight", "parcelWidth", "pickupPostcode"] {
            assert!(fields[k].is_string(), "{k}: {fields}");
        }
    }

    #[test]
    fn reads_percentages() {
        let v = json!({ "rate": 12.5, "high": 101 });
        let v = v.as_object().unwrap();
        assert_eq!(percent(v, "rate").unwrap(), 1250);
        assert!(percent(v, "high").is_err() && percent(v, "none").is_err());
    }
}
