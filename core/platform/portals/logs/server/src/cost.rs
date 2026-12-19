//! What a message cost: the organization's own prices by channel, kind of WhatsApp message and country (Settings),
//! written on the log when the message goes out. It stays as it was then: a later price is for later messages. Only a
//! kind that becomes known afterwards, when WhatsApp says what it bills, finds the price again.

use crate::find::MESSAGES;
use crate::settings;
use portal_engine::error::ApiResult;
use portal_engine::extension::{Draft, WriteKind};
use portal_engine::mcp::schemars;
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::json;

const CHANNELS: [&str; 4] = ["email", "sms", "otp", "whatsapp"];
/// What WhatsApp bills a message as; Integrations says it on each delivery.
const CATEGORIES: [&str; 4] = ["marketing", "utility", "authentication", "service"];
/// A message in one of these states left the provider, so it is charged.
const CHARGED: [&str; 4] = ["sent", "delivered", "read", "bounced"];
const MOST: f64 = 10_000.0;
const MAX_PRICES: usize = 200;

/// The price of one message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MessagePrice {
    /// email, sms, otp or whatsapp.
    pub channel: String,
    /// The calling code it is for, like 44. Empty for every country without a price of its own.
    #[serde(default)]
    pub country_code: String,
    /// Of whatsapp, the kind of message it is for: marketing, utility, authentication or service. Empty for every
    /// kind without a price of its own.
    #[serde(default)]
    pub category: String,
    /// In the currency of the organization.
    pub price: f64,
}

/// What is wrong with the prices, at `messagePrices.<row>.<field>`.
pub fn check(prices: &[MessagePrice], wrong: &mut FieldErrors) {
    if prices.len() > MAX_PRICES {
        wrong.insert(
            "messagePrices".into(),
            format!("At most {MAX_PRICES} prices."),
        );
    }
    for (i, p) in prices.iter().enumerate() {
        let mut say = |field: &str, why: &str| {
            wrong.insert(format!("messagePrices.{i}.{field}"), why.into());
        };
        let code = p.country_code.as_str();
        if !CHANNELS.contains(&p.channel.as_str()) {
            say("channel", "Choose a channel.");
        }
        if code.len() > 6 || !code.chars().all(|c| c.is_ascii_digit()) {
            say(
                "countryCode",
                "Only the digits of the calling code, like 44.",
            );
        } else if p.channel == "email" && !code.is_empty() {
            say("countryCode", "An email has no country. Leave it empty.");
        } else if prices[..i].iter().any(|o| {
            (&o.channel, &o.country_code, &o.category) == (&p.channel, &p.country_code, &p.category)
        }) {
            say("countryCode", "There is a price for this already.");
        }
        if !p.category.is_empty() {
            if p.channel != "whatsapp" {
                say("category", "Only WhatsApp messages have a kind.");
            } else if !CATEGORIES.contains(&p.category.as_str()) {
                say("category", "Choose a kind of message.");
            }
        }
        if !(0.0..=MOST).contains(&p.price) {
            say("price", "Use 0 to 10000.");
        }
    }
}

/// The price of one message of the kind `category` to `recipient`: the longest calling code that fits wins, and for
/// the same code the price of the kind. A number without its calling code (no +) only has the price of every country,
/// and a message whose kind nobody knows only those for every kind.
fn price_of(
    prices: &[MessagePrice],
    channel: &str,
    category: &str,
    recipient: &str,
) -> Option<f64> {
    let number: String = match recipient.trim().strip_prefix('+') {
        Some(rest) => rest.chars().filter(char::is_ascii_digit).collect(),
        None => String::new(),
    };
    prices
        .iter()
        .filter(|p| p.channel == channel && number.starts_with(&p.country_code))
        .filter(|p| p.category.is_empty() || p.category == category)
        .max_by_key(|p| (p.country_code.len(), p.category.len()))
        .map(|p| p.price)
}

/// Writes the cost on a message log that goes out. WhatsApp charges only what arrives: one that failed costs nothing.
pub async fn before_write(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    if draft.module != MESSAGES || !matches!(draft.kind, WriteKind::Create | WriteKind::Update) {
        return Ok(());
    }
    let known = draft.values.get("cost").is_some_and(|c| !c.is_null());
    let status = draft.text("status");
    let category = draft.text("category");
    let named = known && !category.is_empty() && category != draft.was("category");
    let cost = if known && status == "failed" && draft.text("channel") == "whatsapp" {
        Some(0.0)
    } else if (!known || named) && CHARGED.contains(&status) {
        let prices = settings::read(records, &draft.org).await?.message_prices;
        price_of(
            &prices,
            draft.text("channel"),
            category,
            draft.text("recipient"),
        )
    } else {
        None
    };
    if let Some(cost) = cost {
        draft.values.insert("cost".into(), json!(cost));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn price(channel: &str, code: &str, price: f64) -> MessagePrice {
        MessagePrice {
            channel: channel.into(),
            country_code: code.into(),
            category: String::new(),
            price,
        }
    }

    fn kind(category: &str, code: &str, amount: f64) -> MessagePrice {
        MessagePrice {
            category: category.into(),
            ..price("whatsapp", code, amount)
        }
    }

    #[test]
    fn a_kind_of_message_has_its_own_price() {
        let all = [
            price("whatsapp", "", 1.0),
            kind("marketing", "", 2.0),
            price("whatsapp", "44", 3.0),
            kind("utility", "44", 0.5),
        ];
        let of = |category, to| price_of(&all, "whatsapp", category, to);
        assert_eq!(of("marketing", "+1 212 555 0100"), Some(2.0));
        assert_eq!(of("utility", "+1 212 555 0100"), Some(1.0));
        assert_eq!(of("", "+1 212 555 0100"), Some(1.0), "the kind is unknown");
        assert_eq!(of("utility", "+44 20 7946 0000"), Some(0.5));
        let abroad = of("marketing", "+44 20 7946 0000");
        assert_eq!(abroad, Some(3.0), "the country counts first");
        assert_eq!(
            price_of(&all[1..2], "whatsapp", "", "+1 212 555 0100"),
            None
        );
    }

    #[test]
    fn the_longest_calling_code_wins() {
        let all = [
            price("sms", "", 0.5),
            price("sms", "1", 0.4),
            price("sms", "1868", 0.9),
            price("email", "", 0.001),
        ];
        let sms = |to| price_of(&all, "sms", "", to);
        assert_eq!(sms("+1 868 555 0100"), Some(0.9));
        assert_eq!(sms("+1 (212) 555-0100"), Some(0.4));
        assert_eq!(sms("+44 20 7946 0000"), Some(0.5));
        assert_eq!(sms("186 8555 0100"), Some(0.5), "no calling code");
        assert_eq!(price_of(&all, "email", "", "a@b.co"), Some(0.001));
        assert_eq!(price_of(&all, "whatsapp", "", "+1 212 555 0100"), None);
        assert_eq!(price_of(&all[1..3], "sms", "", "+44 20 7946 0000"), None);
    }

    #[test]
    fn prices_are_checked_at_their_row() {
        let mut wrong = FieldErrors::new();
        check(
            &[
                price("sms", "44", 1.0),
                price("sms", "", 0.0),
                price("whatsapp", "", 0.0),
                kind("service", "", 0.0),
            ],
            &mut wrong,
        );
        assert!(wrong.is_empty(), "{wrong:?}");
        check(
            &[
                price("fax", "", 1.0),
                price("sms", "+44", 1.0),
                price("email", "44", 1.0),
                price("otp", "", -1.0),
                price("otp", "", 2.0),
                kind("flowers", "", 2.0),
                MessagePrice {
                    category: "utility".into(),
                    ..price("sms", "", 2.0)
                },
                kind("utility", "", 2.0),
                kind("utility", "", 3.0),
            ],
            &mut wrong,
        );
        let keys: Vec<&String> = wrong.keys().collect();
        assert_eq!(
            keys,
            [
                "messagePrices.0.channel",
                "messagePrices.1.countryCode",
                "messagePrices.2.countryCode",
                "messagePrices.3.price",
                "messagePrices.4.countryCode",
                "messagePrices.5.category",
                "messagePrices.6.category",
                "messagePrices.8.countryCode"
            ]
        );
        let mut many = FieldErrors::new();
        let codes: Vec<MessagePrice> = (0..201)
            .map(|i| price("sms", &i.to_string(), 1.0))
            .collect();
        check(&codes, &mut many);
        assert!(many.contains_key("messagePrices"));
    }
}
