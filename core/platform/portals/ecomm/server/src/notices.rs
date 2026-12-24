//! The shop's emails. Each is a `notices` record, queued in the same transaction as what it tells about; the
//! Communications portal sends it and reports back. Customers get emails only when the shop turned them on, and a
//! link in one leads to the order page, which asks who they are: no email holds a key to an order.

use crate::money;
use crate::orders::{Detail, Event};
use crate::parcels::Kept;
use crate::settings::Settings;
use crate::tx::{Stored, Tx};
use crate::util::{Values, now_ms, opt, plural, s};
use mongodb::bson::{Document, doc};
use portal_engine::config::portal_url;
use portal_engine::error::ApiResult;
use portal_engine::mail::{button, escape};
use portal_engine::records::Records;
use portal_engine::tenancy::ORGS;
use portal_engine::values::is_email;
use serde_json::{Map, Value, json};

pub const MODULE: &str = "notices";
/// Who does what a shopper does on the shop page.
pub const SHOPPER: &str = "shopper@ecomm";

/// What the shop is called: its own name, or the organization's.
pub async fn shop_name(records: &Records, org: &str, settings: &Settings) -> ApiResult<String> {
    if !settings.shop_name.is_empty() {
        return Ok(settings.shop_name.clone());
    }
    let found = records
        .db
        .collection::<Document>(ORGS)
        .find_one(doc! { "_id": org })
        .await?;
    Ok(found
        .and_then(|o| o.get_str("name").ok().map(str::to_owned))
        .unwrap_or_else(|| org.to_owned()))
}

/// An address of the shop page: `/p/{org}{path}`.
pub fn page_url(org: &str, path: &str) -> String {
    format!("{}/p/{org}{path}", portal_url("ecomm"))
}

/// How the timeline says that an order ended because its parcel came back.
pub const CLOSED: &str = "Closed: the parcel came back";

#[derive(Debug, Default)]
pub struct Letter {
    /// A value of the notice's `kind`.
    pub kind: &'static str,
    pub subject: String,
    /// Whom it greets; empty for nobody by name.
    pub name: String,
    pub lines: Vec<String>,
    /// What was ordered, and what it costs.
    pub rows: Vec<(String, String)>,
    /// Label and address of the one thing to do.
    pub button: Option<(&'static str, String)>,
    /// An address of the shop's own picture over the text.
    pub picture: Option<String>,
    /// The link that ends emails like this one.
    pub stop: Option<String>,
    /// The order's record id.
    pub order: Option<String>,
    /// The text holds a code or a private link: only Communications gets it, it is not kept here.
    pub secret: bool,
}

/// What is kept of an email with a code in it.
const HIDDEN: &str = "This email holds a code or a private link, so its text is not kept.";

impl Letter {
    fn html(&self, shop: &str) -> String {
        let p = |t: &str| format!("<p style=\"margin:0 0 12px\">{}</p>", escape(t));
        let mut out = format!(
            "<div style=\"font-family:Arial,sans-serif;font-size:15px;line-height:1.5;color:#1f2933;max-width:560px\">\
             <p style=\"margin:0 0 16px;font-weight:bold\">{}</p>",
            escape(shop)
        );
        if let Some(url) = &self.picture {
            out += &format!(
                "<img src=\"{}\" alt=\"\" style=\"display:block;max-width:100%;margin:0 0 16px\">",
                escape(url)
            );
        }
        out += &p(format!("Hello {}", self.name.trim()).trim_end());
        for line in self.lines.iter().filter(|l| !l.is_empty()) {
            out += &p(line);
        }
        if !self.rows.is_empty() {
            out += "<table role=\"presentation\" style=\"border-collapse:collapse;width:100%;margin:0 0 12px\">";
            for (what, amount) in &self.rows {
                out += &format!(
                    "<tr><td style=\"padding:4px 12px 4px 0\">{}</td><td style=\"padding:4px 0;text-align:right;white-space:nowrap\">{}</td></tr>",
                    escape(what),
                    escape(amount)
                );
            }
            out += "</table>";
        }
        if let Some((label, url)) = &self.button {
            out += &button(label, url);
        }
        if let Some(url) = &self.stop {
            out += &format!(
                "<p style=\"margin:16px 0 0;font-size:12px\"><a href=\"{}\">Do not remind me again</a></p>",
                escape(url)
            );
        }
        out + "</div>"
    }

    /// Queues the letter for `to`, with the change it tells about.
    pub async fn send(&self, tx: &mut Tx<'_>, settings: &Settings, to: &str) -> ApiResult<()> {
        if !is_email(to) {
            return Ok(());
        }
        let shop = shop_name(tx.records, tx.org, settings).await?;
        let mut v = Map::new();
        for (k, x) in [
            (
                "subject",
                json!(self.subject.chars().take(300).collect::<String>()),
            ),
            ("email", json!(to)),
            ("kind", json!(self.kind)),
            ("order", json!(self.order)),
            ("body", json!(self.html(&shop))),
            ("status", json!("queued")),
        ] {
            v.insert(k.into(), x);
        }
        if !self.secret {
            tx.create::<Value>(MODULE, &v, None, true).await?;
            return Ok(());
        }
        let mut kept = v.clone();
        kept.insert("body".into(), json!(HIDDEN));
        let stored = tx.create::<Value>(MODULE, &kept, None, false).await?;
        // Every portal that does not send it hears only that there was one.
        v.insert("secret".into(), json!(true));
        tx.announce(MODULE, &stored, v).await
    }
}

fn items(d: &Detail, currency: &str) -> Vec<(String, String)> {
    let shown = |n: i64| money::shown(n, currency);
    let mut rows: Vec<(String, String)> = d
        .lines
        .iter()
        .take(30)
        .map(|l| (format!("{} x {}", l.quantity, l.title()), shown(l.gross)))
        .collect();
    if d.lines.len() > 30 {
        rows.push((format!("and {} more", d.lines.len() - 30), String::new()));
    }
    let off = d.discount + d.points_worth;
    if off > 0 {
        rows.push(("Discount".into(), format!("- {}", shown(off))));
    }
    if d.online_off > 0 {
        let amount = format!("- {}", shown(d.online_off));
        rows.push(("Discount for paying online".into(), amount));
    }
    if d.shipping > 0 {
        rows.push((d.shipping_name.clone(), shown(d.shipping)));
    }
    if d.fee > 0 {
        rows.push(("Pay-on-delivery fee".into(), shown(d.fee)));
    }
    rows.push(("Total".into(), shown(d.total)));
    rows
}

/// Tells the customer what `news` (the newest events of the order) means for them.
pub async fn order(
    tx: &mut Tx<'_>,
    settings: &Settings,
    order: &Stored,
    d: &Detail,
    news: &[Event],
) -> ApiResult<()> {
    let v = order.values();
    let Some(to) = opt(v, "email").filter(|_| settings.page.emails) else {
        return Ok(());
    };
    let is = |kind: &str| news.iter().any(|e| e.kind == kind);
    let number = s(v, "number");
    let currency = tx.records.currency(tx.org);
    let mut letter = Letter {
        name: s(v, "customerName").to_owned(),
        order: Some(order.id().to_owned()),
        ..Letter::default()
    };
    let due = d.due(s(v, "status") == "cancelled");
    let owed = if due == 0 {
        String::new()
    } else if v.get("payOnDelivery") == Some(&json!(true)) {
        format!(
            "Please pay {} when it arrives.",
            money::shown(due, &currency)
        )
    } else {
        format!("{} is still to be paid.", money::shown(due, &currency))
    };
    if is("placed") {
        letter.kind = "placed";
        letter.subject = format!("We have your order {number}");
        letter.lines = vec!["Thank you for your order.".into(), owed];
        if due > 0 && v.get("payOnDelivery") != Some(&json!(true)) && settings.page.pay_later {
            letter.lines.push(settings.page.pay_note.clone());
        }
        letter.rows = items(d, &currency);
    } else if is("cancelled") {
        letter.kind = "cancelled";
        letter.subject = format!("Your order {number} was cancelled");
        let back = news.iter().any(|e| e.text.starts_with(CLOSED));
        letter.lines = vec![if back {
            "The parcel could not be delivered and came back to us, so your order was closed."
                .into()
        } else {
            "Your order was cancelled.".into()
        }];
    } else if is("shipped") {
        letter.kind = "shipped";
        let first = !news.iter().any(|e| e.text == "Tracking changed");
        letter.subject = if first {
            format!("Your order {number} is on its way")
        } else {
            format!("New tracking details for your order {number}")
        };
        letter.lines = vec![sent_with(tx, v), owed];
    } else if is("delivered") {
        letter.kind = "delivered";
        letter.subject = format!("Your order {number} was delivered");
        letter.lines = vec!["Your order was delivered. We hope you like it.".into()];
    } else if is("refund") {
        letter.kind = "refund";
        letter.subject = format!("Money back for your order {number}");
    } else if is("payment") {
        letter.kind = "payment";
        letter.subject = format!("We received your payment for order {number}");
        letter.lines = vec![owed];
    } else {
        return Ok(());
    }
    for e in news
        .iter()
        .filter(|e| ["payment", "refund", "refunding"].contains(&e.kind.as_str()))
    {
        letter
            .lines
            .insert(letter.lines.len().min(1), format!("{}.", e.text));
    }
    if settings.page.on {
        let path = format!("/track?order={}", link_part(number));
        letter.button = Some(("See your order", page_url(tx.org, &path)));
    }
    let to = to.to_owned();
    letter.send(tx, settings, &to).await
}

/// Tells the customer that the courier comes today.
pub async fn arriving(
    tx: &mut Tx<'_>,
    settings: &Settings,
    order: &Stored,
    due: i64,
) -> ApiResult<()> {
    let v = order.values();
    let Some(to) = opt(v, "email").filter(|_| settings.page.emails) else {
        return Ok(());
    };
    let subject = format!("Your order {} arrives today", s(v, "number"));
    let to = to.to_owned();
    let lines = vec!["The courier is on the way to you today.".into()];
    on_its_way(tx, settings, order, (&to, subject), lines, due).await
}

/// Tells the customer that the courier came and could not hand the parcel over.
pub async fn not_delivered(
    tx: &mut Tx<'_>,
    settings: &Settings,
    order: &Stored,
    due: i64,
) -> ApiResult<()> {
    let v = order.values();
    let Some(to) = opt(v, "email").filter(|_| settings.page.emails) else {
        return Ok(());
    };
    let subject = format!("We could not deliver your order {}", s(v, "number"));
    let to = to.to_owned();
    let lines = vec![
        "The courier tried to deliver your parcel today and could not hand it over.".into(),
        "Please keep your phone close, so that the courier can reach you for the next try. If the address or the day does not suit you, write to us.".into(),
    ];
    on_its_way(tx, settings, order, (&to, subject), lines, due).await
}

/// A letter about a parcel that is with the courier.
async fn on_its_way(
    tx: &mut Tx<'_>,
    settings: &Settings,
    order: &Stored,
    (to, subject): (&str, String),
    mut lines: Vec<String>,
    due: i64,
) -> ApiResult<()> {
    let v = order.values();
    if due > 0 {
        let owed = money::shown(due, &tx.records.currency(tx.org));
        lines.push(format!("Please have {owed} ready."));
    }
    let letter = Letter {
        kind: "shipped",
        subject,
        name: s(v, "customerName").to_owned(),
        lines,
        button: settings.page.on.then(|| {
            let path = format!("/track?order={}", link_part(s(v, "number")));
            ("See your order", page_url(tx.org, &path))
        }),
        order: Some(order.id().to_owned()),
        ..Letter::default()
    };
    letter.send(tx, settings, to).await
}

/// Asks the customer to pay an order the shop placed for them.
pub async fn to_pay(
    tx: &mut Tx<'_>,
    settings: &Settings,
    order: &Stored,
    d: &Detail,
) -> ApiResult<()> {
    let v = order.values();
    let (number, currency) = (s(v, "number"), tx.records.currency(tx.org));
    let path = format!("/track?order={}", link_part(number));
    let days = d.pay_until.map_or(0, |at| (at - now_ms()) / 86_400_000 + 1);
    let letter = Letter {
        kind: "subscription",
        subject: format!("Your order {number} waits for your payment"),
        name: s(v, "customerName").to_owned(),
        lines: vec![
            format!(
                "It is time for your subscription. Please pay {} online.",
                money::shown(d.due(false), &currency)
            ),
            format!(
                "We keep the products for you for {}.",
                plural(days, "day", "days")
            ),
        ],
        rows: items(d, &currency),
        button: Some(("Pay now", page_url(tx.org, &path))),
        order: Some(order.id().to_owned()),
        ..Letter::default()
    };
    letter.send(tx, settings, s(v, "email")).await
}

/// A number in an address: prefixes may hold a `/`.
fn link_part(number: &str) -> String {
    number.replace('/', "%2F")
}

/// `Sent with Own delivery, tracking number 123: https://…`
fn sent_with(tx: &Tx<'_>, v: &Values) -> String {
    let courier = opt(v, "courier").and_then(|c| {
        let all = tx.records.choices(tx.org, "orders", "courier");
        all.into_iter().find(|(k, _)| k == c).map(|(_, l)| l)
    });
    let mut text = match courier {
        Some(c) => format!("Your order was sent with {c}"),
        None => "Your order was sent".to_owned(),
    };
    if let Some(n) = opt(v, "trackingNumber") {
        text += &format!(", tracking number {n}");
    }
    match opt(v, "trackingUrl") {
        Some(url) => format!("{text}. Follow it at {url}"),
        None => text + ".",
    }
}

/// Tells the customer where their return stands.
pub async fn returned(
    tx: &mut Tx<'_>,
    settings: &Settings,
    r: &Stored,
    news: &Event,
) -> ApiResult<()> {
    let v = r.values();
    let Some(to) = opt(v, "email").filter(|_| settings.page.emails) else {
        return Ok(());
    };
    let (to, number, order) = (to.to_owned(), s(v, "number"), s(v, "orderNumber"));
    let (what, line) = match news.kind.as_str() {
        "requested" => (
            "was asked for",
            "We have your return and will look at it soon.",
        ),
        "approved" => (
            "was approved",
            if settings.shipping.on {
                "Your return was approved. When a courier fetches the goods, we write to you with the day; else please send them back."
            } else {
                "Your return was approved. Please send the goods back."
            },
        ),
        "rejected" => (
            "was not approved",
            "We cannot take these goods back. Please write to us if you have a question.",
        ),
        "received" => ("has arrived", "The goods you sent back have arrived."),
        _ => return Ok(()),
    };
    let letter = Letter {
        subject: format!("Your return {number} {what}"),
        lines: vec![line.into(), format!("It belongs to your order {order}.")],
        ..about_return(tx, settings, r)
    };
    letter.send(tx, settings, &to).await
}

/// What every letter about a return has.
fn about_return(tx: &Tx<'_>, settings: &Settings, r: &Stored) -> Letter {
    let v = r.values();
    let path = format!("/track?order={}", link_part(s(v, "orderNumber")));
    Letter {
        kind: "return",
        name: s(v, "customerName").to_owned(),
        rows: vec![(s(v, "items").to_owned(), String::new())],
        order: opt(v, "order").map(str::to_owned),
        button: settings
            .page
            .on
            .then(|| ("See your order", page_url(tx.org, &path))),
        ..Letter::default()
    }
}

/// Tells the customer that a courier fetches their return.
pub async fn fetched(tx: &mut Tx<'_>, settings: &Settings, r: &Stored, p: &Kept) -> ApiResult<()> {
    let v = r.values();
    let Some(to) = opt(v, "email").filter(|_| settings.page.emails) else {
        return Ok(());
    };
    let to = to.to_owned();
    let mut lines = vec![format!(
        "{} fetches the goods of your return. Please pack them and have them ready.",
        if p.courier.is_empty() {
            "A courier"
        } else {
            &p.courier
        }
    )];
    for (label, text) in [("Fetched on", &p.pickup_at), ("Tracking number", &p.awb)] {
        if !text.is_empty() {
            // A day is enough: couriers keep no hour.
            let text = text.split('T').next().unwrap_or(text);
            lines.push(format!("{label}: {text}"));
        }
    }
    let letter = Letter {
        subject: format!("A courier fetches your return {}", s(v, "number")),
        lines,
        ..about_return(tx, settings, r)
    };
    letter.send(tx, settings, &to).await
}

/// Tells the shop's team what happened at `path` of this portal.
pub async fn desk(
    tx: &mut Tx<'_>,
    settings: &Settings,
    subject: String,
    lines: Vec<String>,
    path: &str,
) -> ApiResult<()> {
    let letter = Letter {
        kind: "team",
        subject,
        lines,
        button: Some((
            "Open it",
            format!("{}/o/{}/{path}", portal_url("ecomm"), tx.org),
        )),
        ..Letter::default()
    };
    letter.send(tx, settings, &settings.page.team_email).await
}

/// Tells the shop's team what a shopper did.
pub async fn team(
    tx: &mut Tx<'_>,
    settings: &Settings,
    subject: String,
    lines: Vec<String>,
    order: &Stored,
) -> ApiResult<()> {
    let letter = Letter {
        kind: "team",
        subject,
        lines,
        button: Some((
            "Open the order",
            format!("{}/o/{}/orders/{}", portal_url("ecomm"), tx.org, order.id()),
        )),
        order: Some(order.id().to_owned()),
        ..Letter::default()
    };
    letter.send(tx, settings, &settings.page.team_email).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_safe_html() {
        let l = Letter {
            name: "<b>Asha".into(),
            lines: vec!["One & two".into(), String::new()],
            rows: vec![("1 x Mug".into(), "100".into())],
            button: Some(("Open", "https://x.example/?a=1&b=2".into())),
            picture: Some("https://x.example/a.png".into()),
            stop: Some("https://x.example/stop".into()),
            ..Letter::default()
        };
        let html = l.html("Mitra's");
        assert!(html.contains("Hello &lt;b&gt;Asha") && html.contains("One &amp; two"));
        assert!(html.contains("a=1&amp;b=2") && html.contains("<td"));
        assert_eq!(html.matches("<p ").count(), 6);
        assert!(
            html.contains("<img src=\"https://x.example/a.png\"")
                && html.contains("remind me again")
        );
        assert!(!Letter::default().html("X").contains("<table"));
        assert_eq!(link_part("A/1"), "A%2F1");
    }
}
