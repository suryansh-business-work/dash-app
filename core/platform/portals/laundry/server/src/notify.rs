//! Messages to customers, riders and the team. The portal never sends anything itself: it writes a queued message
//! and Communications sends it through the organization's WhatsApp, SMS or email provider (`laundry.notices.*`).

use crate::kit::{Get, Values, vals};
use crate::settings::Settings;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::json;

pub const SYSTEM: &str = "system@laundry";

/// Where a customer hears about an order: WhatsApp when they have a phone and want it, else email.
pub fn channel(customer: &Values) -> Option<(&'static str, String)> {
    let phone = customer.s("phone");
    let wants = !matches!(
        customer.get("whatsapp"),
        Some(serde_json::Value::Bool(false))
    );
    if !phone.is_empty() && wants {
        return Some(("whatsapp", phone.to_owned()));
    }
    let email = customer.s("email");
    (!email.is_empty()).then(|| ("email", email.to_owned()))
}

/// The words a customer gets when their order moves to `kind`.
pub fn wording(
    kind: &str,
    number: &str,
    name: &str,
    link: &str,
    extra: &str,
) -> Option<(String, String)> {
    let hi = if name.is_empty() {
        "Hello".to_owned()
    } else {
        format!("Hello {name}")
    };
    let (subject, body) = match kind {
        "booked" => (
            "Pickup booked",
            format!("{hi}, your pickup {number} is booked{extra}. Track it: {link}"),
        ),
        "received" => (
            "Order received",
            format!("{hi}, we received order {number}{extra}. Track it: {link}"),
        ),
        "ready" => (
            "Order ready",
            format!("{hi}, order {number} is ready{extra}. Track it: {link}"),
        ),
        "out" => (
            "Out for delivery",
            format!("{hi}, order {number} is on its way{extra}. Track it: {link}"),
        ),
        "delivered" => (
            "Delivered",
            format!("{hi}, order {number} was delivered{extra}. Thank you!"),
        ),
        "issue" => (
            "About your order",
            format!("{hi}, about order {number}: {extra}. We will call you shortly."),
        ),
        "quota" => ("Your package", format!("{hi}, {extra}")),
        _ => return None,
    };
    Some((subject.to_owned(), body))
}

/// The customer's page of an order.
pub fn link(s: &Settings, org: &str, code: &str) -> String {
    if s.tracking_url.is_empty() {
        format!("https://laundry.dashapp.cloud/track/{org}/{code}")
    } else {
        format!("{}/{code}", s.tracking_url.trim_end_matches('/'))
    }
}

/// Tells the customer of an order that it moved, when the organization lets customers hear about orders.
pub async fn customer(
    records: &Records,
    org: &str,
    s: &Settings,
    order: &RecordView,
    kind: &str,
    extra: &str,
) -> ApiResult<()> {
    if !s.notify_customers {
        return Ok(());
    }
    let Some(c) = records.get(org, "customers", order.s("customer")).await? else {
        return Ok(());
    };
    let Some((channel, to)) = channel(&c.values) else {
        return Ok(());
    };
    let link = link(s, org, order.s("trackCode"));
    let Some((subject, body)) = wording(kind, order.s("number"), c.s("name"), &link, extra) else {
        return Ok(());
    };
    let to_key = if channel == "email" { "email" } else { "phone" };
    let v = vals(json!({
        "subject": subject, to_key: to, "channel": channel, "kind": kind, "order": order.id,
        "body": body, "status": "queued",
    }));
    records
        .create(org, "notices", &v, None, &Actor::person(SYSTEM))
        .await?;
    Ok(())
}

/// A mail to the address the organization set for alerts (low stock, breakdowns, claims).
pub async fn team(
    records: &Records,
    org: &str,
    s: &Settings,
    subject: &str,
    body: &str,
) -> ApiResult<()> {
    if s.alert_email.is_empty() {
        return Ok(());
    }
    let v = vals(json!({
        "subject": subject, "email": s.alert_email, "channel": "email", "kind": "team", "body": body,
        "status": "queued",
    }));
    records
        .create(org, "notices", &v, None, &Actor::person(SYSTEM))
        .await?;
    Ok(())
}

/// A sign-in code for the customer app, sent as a secret so only Communications reads it.
pub async fn code(
    records: &Records,
    org: &str,
    channel: &str,
    to: &str,
    code: &str,
) -> ApiResult<()> {
    let to_key = if channel == "email" { "email" } else { "phone" };
    let v = vals(json!({
        "subject": "Your sign-in code", to_key: to, "channel": channel, "kind": "code",
        "body": format!("{code} is your sign-in code. It works for 10 minutes. Never share it."),
        "status": "queued",
    }));
    records
        .create(org, "notices", &v, None, &Actor::person(SYSTEM))
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_how_and_what() {
        let c = vals(json!({ "phone": "+91 98765 43210", "email": "a@b.c" }));
        assert_eq!(
            channel(&c),
            Some(("whatsapp", "+91 98765 43210".to_owned()))
        );
        let c = vals(json!({ "phone": "+91 98765 43210", "email": "a@b.c", "whatsapp": false }));
        assert_eq!(channel(&c), Some(("email", "a@b.c".to_owned())));
        assert_eq!(channel(&vals(json!({}))), None);
        for k in [
            "booked",
            "received",
            "ready",
            "out",
            "delivered",
            "issue",
            "quota",
        ] {
            let (s, b) = wording(k, "AND-1", "Asha", "L", "").unwrap();
            assert!(!s.is_empty() && b.contains("Hello Asha"), "{k}");
        }
        assert!(
            wording("ready", "N", "", "L", "")
                .unwrap()
                .1
                .starts_with("Hello,")
        );
        assert!(wording("nope", "N", "", "L", "").is_none());
        let mut s = Settings::default();
        assert_eq!(
            link(&s, "acme", "C1"),
            "https://laundry.dashapp.cloud/track/acme/C1"
        );
        s.tracking_url = "https://x.in/t/".into();
        assert_eq!(link(&s, "acme", "C1"), "https://x.in/t/C1");
    }
}
