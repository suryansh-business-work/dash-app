//! Messages to guests and other people. The portal never sends anything itself: it writes a queued message and
//! Communications sends it through the organization's WhatsApp or email (`pos.notices.created`).

use crate::desk::{Desk, text, values};
use crate::rules::Rules;
use portal_engine::error::ApiResult;
use portal_engine::records::RecordView;
use serde_json::json;

pub const MODULE: &str = "notices";

/// The words a guest gets when their order moves to `kind`.
pub fn wording(kind: &str, shop: &str, number: &str, name: &str) -> Option<(String, String)> {
    let hi = if name.is_empty() {
        "Hello".to_owned()
    } else {
        format!("Hello {name}")
    };
    let at = if shop.is_empty() {
        String::new()
    } else {
        format!(" at {shop}")
    };
    let (subject, body) = match kind {
        "accepted" => (
            "Order taken",
            format!("{hi}, your order {number}{at} is taken and on its way to the kitchen."),
        ),
        "declined" => (
            "Order declined",
            format!(
                "{hi}, sorry: your order {number}{at} could not be taken. Please ask the staff."
            ),
        ),
        "ready" => (
            "Order ready",
            format!("{hi}, your order {number}{at} is ready."),
        ),
        "served" => (
            "Order served",
            format!("{hi}, your order {number}{at} is served. Enjoy!"),
        ),
        "billed" => (
            "Thank you",
            format!(
                "{hi}, thank you for your visit{at}. You can rate order {number} from the table QR."
            ),
        ),
        _ => return None,
    };
    Some((subject.to_owned(), body))
}

/// Tells the guest of an order that it moved, on WhatsApp, when the shop sends guests updates and the guest left a phone.
pub async fn guest(d: &Desk<'_>, order: &RecordView, kind: &str) -> ApiResult<()> {
    let phone = text(&order.values, "guestPhone").trim();
    if phone.is_empty() {
        return Ok(());
    }
    let rules = Rules::load(d).await?;
    if !rules.tell_guests {
        return Ok(());
    }
    let v = &order.values;
    let Some((subject, body)) = wording(kind, &rules.shop, text(v, "number"), text(v, "guestName"))
    else {
        return Ok(());
    };
    let n = values(json!({
        "subject": subject, "phone": phone, "channel": "whatsapp", "kind": kind, "order": order.id, "body": body, "status": "queued",
    }));
    d.make(MODULE, &n, None).await.map(drop)
}

/// Emails the party of an offer the one-time link that answers it.
pub async fn offer(d: &Desk<'_>, offer: &RecordView, url: &str) -> ApiResult<()> {
    let v = &offer.values;
    let shop = Rules::load(d).await?.shop;
    let from = if shop.is_empty() {
        "us".to_owned()
    } else {
        shop
    };
    let body = format!(
        "Hello {},\n\n{from} sends you an offer: {}.\n\nAccept or decline it here (the link works once): {url}\n",
        text(v, "party"),
        text(v, "title"),
    );
    let n = values(json!({
        "subject": format!("An offer from {from}: {}", text(v, "title")), "email": text(v, "partyEmail"), "channel": "email",
        "kind": "offer", "body": body, "status": "queued",
    }));
    d.make(MODULE, &n, None).await.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_every_change() {
        for kind in ["accepted", "declined", "ready", "served", "billed"] {
            let (subject, body) = wording(kind, "Cafe", "ORDER-00001", "Ida").unwrap();
            assert!(
                !subject.is_empty()
                    && body.contains("ORDER-00001")
                    && body.starts_with("Hello Ida"),
                "{kind}"
            );
        }
        assert!(
            wording("ready", "", "N", "")
                .unwrap()
                .1
                .starts_with("Hello, your order N is ready")
        );
        assert!(wording("lost", "", "", "").is_none());
    }
}
