//! Messages to visitors and to the team. Each one is a `notices` record, saved together with what it tells about; the
//! Communications portal sends it and reports back. A code or a private link is only in the event for Communications
//! (`secret: true`): the record here says that there was one.

use crate::bookings::{Booking, Detail};
use crate::cx::{Read, Tx, code, iso, now, values};
use crate::price;
use crate::setup::Setup;
use crate::upi;
use portal_engine::config::portal_url;
use portal_engine::error::ApiResult;
use portal_engine::links::token_hash;
use portal_engine::mail::{button, escape};
use portal_engine::values::is_email;
use serde_json::{Value, json};
use std::fmt::Write;

pub const MODULE: &str = "notices";
const KEPT: &str = "This message holds a code or a private link, so its text is not kept here.";
/// How many private links of one booking work at the same time: the newest ones.
const LINKS: usize = 20;

/// An address of the booking page.
pub fn page(org: &str, path: &str) -> String {
    format!("{}/p/{org}{path}", portal_url("bookings"))
}

/// A new private key: what goes into the link, and its hash, the only thing that is kept. The newest links work.
pub fn new_key(keys: &mut Vec<String>) -> String {
    let key = format!("{}{}", code(24), code(24));
    keys.push(token_hash(&key));
    let over = keys.len().saturating_sub(LINKS);
    keys.drain(..over);
    key
}

#[derive(Debug, Default)]
pub struct Letter {
    /// A value of the notice's `kind`.
    pub kind: &'static str,
    pub subject: String,
    /// Whom it greets.
    pub name: String,
    pub lines: Vec<String>,
    pub rows: Vec<(&'static str, String)>,
    /// The one thing to do next: a label and an address.
    pub link: Option<(&'static str, String)>,
    pub booking: String,
    /// It holds a code or a private link.
    pub secret: bool,
}

impl Letter {
    fn html(&self, setup: &Setup) -> String {
        let mut out = format!(
            "<div style=\"font:15px/1.6 Arial,sans-serif;max-width:580px\"><h2 style=\"font-size:17px\">{}</h2>",
            escape(&setup.name)
        );
        let hello = format!("Hello {}", self.name);
        let lines = std::iter::once(hello.trim_end()).chain(self.lines.iter().map(String::as_str));
        for line in lines.filter(|l| !l.is_empty()) {
            let _ = write!(out, "<p>{}</p>", escape(line).replace('\n', "<br>"));
        }
        if !self.rows.is_empty() {
            out += "<table role=\"presentation\" cellpadding=\"4\">";
            for (what, is) in self.rows.iter().filter(|r| !r.1.is_empty()) {
                let is = escape(is).replace('\n', "<br>");
                let _ = write!(
                    out,
                    "<tr valign=\"top\"><td><b>{what}</b></td><td>{is}</td></tr>"
                );
            }
            out += "</table>";
        }
        if let Some((label, url)) = &self.link {
            out += &button(label, url);
        }
        out + "</div>"
    }

    /// For WhatsApp: the same without any styling.
    fn plain(&self, setup: &Setup) -> String {
        let mut out = vec![format!("*{}*", setup.name), self.subject.clone()];
        out.extend(self.lines.iter().filter(|l| !l.is_empty()).cloned());
        out.extend(
            self.rows
                .iter()
                .filter(|r| !r.1.is_empty())
                .map(|(a, b)| format!("{a}: {b}")),
        );
        out.extend(
            self.link
                .iter()
                .map(|(label, url)| format!("{label}: {url}")),
        );
        out.join("\n")
    }

    async fn queue(
        &self,
        tx: &mut Tx<'_>,
        channel: &str,
        to: (&str, &str),
        body: String,
    ) -> ApiResult<()> {
        let booking = Some(&self.booking).filter(|b| !b.is_empty());
        let mut v = values(json!({
            "subject": self.subject.chars().take(300).collect::<String>(), "email": to.0, "phone": to.1, "channel": channel,
            "kind": self.kind, "booking": booking, "status": "queued", "body": if self.secret { KEPT } else { &body },
        }));
        let rec = tx.quiet_rec(MODULE, &v, &json!({})).await?;
        // Communications sends it, so it hears the whole text.
        v.insert("body".into(), body.into());
        if self.secret {
            v.insert("secret".into(), Value::Bool(true));
        }
        tx.tell(MODULE, "created", &rec, &v, &[]).await
    }

    /// Queues it by email, and on WhatsApp for someone who gave a number when the organization wants that.
    pub async fn send(
        &self,
        tx: &mut Tx<'_>,
        setup: &Setup,
        email: &str,
        phone: &str,
    ) -> ApiResult<()> {
        if is_email(email) {
            self.queue(tx, "email", (email, ""), self.html(setup))
                .await?;
        }
        if setup.settings.whatsapp && phone.starts_with('+') && self.kind != "code" {
            self.queue(tx, "whatsapp", ("", phone), self.plain(setup))
                .await?;
        }
        Ok(())
    }
}

/// What a booking is about, for a message.
pub fn facts(setup: &Setup, b: &Booking) -> Vec<(&'static str, String)> {
    let v = &b.rec.v;
    let zone = setup.zone_of(v.s("place"));
    let place = setup.place(v.s("place")).map(|p| {
        let parts = ["name", "address", "city"].map(|k| p.v.s(k).to_owned());
        parts
            .into_iter()
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    });
    let with = setup
        .resources
        .get(v.s("resource"))
        .map(|r| r.v.s("name").to_owned());
    let price = v.cents("price");
    vec![
        ("Number", v.s("number").to_owned()),
        ("What", v.s("what").to_owned()),
        ("Ticket", v.s("ticketType").to_owned()),
        ("When", Setup::when(&zone, v.at("startsAt"))),
        ("Where", place.unwrap_or_default()),
        ("With", with.unwrap_or_default()),
        ("People", v.n("guests").to_string()),
        (
            "Price",
            if price > 0 {
                setup.money(price)
            } else {
                String::new()
            },
        ),
        ("Cleaning fee", fee_in_price(setup, b)),
        (price::word(&setup.currency), taxed(setup, b)),
    ]
}

/// The part of the price that is the cleaning fee; empty without one.
pub fn fee_in_price(setup: &Setup, b: &Booking) -> String {
    match b.detail.fee {
        0 => String::new(),
        fee => format!("{} of the price", setup.money(fee)),
    }
}

/// The tax in the price of a booking, in words; empty without one.
pub fn taxed(setup: &Setup, b: &Booking) -> String {
    let tax = b.rec.v.cents("tax");
    if tax == 0 {
        return String::new();
    }
    let rate = b.rec.v.cents("taxRate");
    let rate = format!("{}.{:02}", rate / 100, rate % 100);
    let rate = rate.trim_end_matches('0').trim_end_matches('.').to_owned();
    format!("{} ({rate}%) in the price", setup.money(tax))
}

/// How to pay what is still owed.
fn paying(setup: &Setup, b: &Booking) -> (Vec<String>, Option<String>) {
    let owed = b.owed();
    if owed <= 0 {
        return (Vec::new(), None);
    }
    let until = Setup::when(&setup.zone_of(b.rec.v.s("place")), b.rec.v.at("holdUntil"));
    let mut lines = vec![
        format!(
            "Please pay {} by {until}. After that the place goes to somebody else.",
            setup.money(owed)
        ),
        setup.settings.pay_note.clone(),
    ];
    if !upi::code(setup, b).is_empty() {
        lines.push(format!(
            "You can pay by UPI to {}. Open your booking to scan the code, and enter the reference of your bank there.",
            setup.settings.upi_id
        ));
    }
    (lines, pay_link(setup, b))
}

/// The organization's payment link with this booking's number and sum in it.
pub fn pay_link(setup: &Setup, b: &Booking) -> Option<String> {
    let link = &setup.settings.pay_link;
    let owed = b.owed();
    let sum = format!("{}.{:02}", owed / 100, owed % 100);
    let filled = link
        .replace("{number}", b.rec.v.s("number"))
        .replace("{amount}", &sum);
    (owed > 0 && !link.is_empty()).then_some(filled)
}

/// Tells the visitor `kind` of news about their booking, with a new private link to it. Call it before the booking is
/// saved: the link's hash goes into `detail`. The letter is sent with [`Letter::send`] afterwards.
pub fn about(
    tx: &Tx<'_>,
    setup: &Setup,
    b: &mut Booking,
    kind: &'static str,
    mut lines: Vec<String>,
) -> Letter {
    let key = new_key(&mut b.detail.keys);
    let v = &b.rec.v;
    let number = v.s("number");
    let what = v.s("what");
    let subject = match kind {
        "booked" => format!("Booked: {what}"),
        "pending" if b.owed() > 0 => format!("Pay to keep your place: {what}"),
        "pending" => format!("We got your request: {what}"),
        "moved" => format!("New time: {what}"),
        "cancelled" => format!("Cancelled: {what}"),
        "payment" => format!("Payment for {number}"),
        "nudge" => format!("Do you still want to come? {what}"),
        "rating" => format!("How was it? {what}"),
        "reminder" => format!("Coming up: {what}"),
        _ => format!("About {number}: {what}"),
    };
    let owes = matches!(kind, "pending" | "nudge");
    if owes {
        let (how, link) = paying(setup, b);
        lines.extend(how);
        lines.extend(link.map(|l| format!("Pay here: {l}")));
    }
    if b.detail.wait_team && matches!(kind, "pending" | "moved") {
        lines.push("We look at it and tell you soon.".into());
    }
    if matches!(kind, "booked" | "reminder") {
        lines.extend([b.detail.prepare.clone()]);
        if !b.link().is_empty() {
            lines.push(format!("Join here: {}", b.link()));
        }
        if let Some(p) = setup.place(v.s("place")) {
            lines.extend([p.v.s("directions").to_owned(), p.v.s("map").to_owned()]);
        }
    }
    Letter {
        kind,
        subject,
        name: v.s("name").to_owned(),
        lines,
        rows: facts(setup, b),
        link: Some((
            if owes && setup.settings.pay_online && b.owed() > 0 && !b.detail.wait_team {
                "Pay, see or cancel it"
            } else if kind == "rating" {
                "Rate it"
            } else {
                "See, move or cancel it"
            },
            page(tx.cx.org, &format!("/my#{key}")),
        )),
        booking: b.rec.id.clone(),
        secret: true,
    }
}

/// Tells the person who is booked and the team's own address.
pub async fn team(
    tx: &mut Tx<'_>,
    setup: &Setup,
    b: &Booking,
    subject: &str,
    lines: Vec<String>,
) -> ApiResult<()> {
    let mut rows = facts(setup, b);
    rows.push(("Name", b.rec.v.s("name").to_owned()));
    rows.push(("Phone", b.rec.v.s("phone").to_owned()));
    rows.push(("Message", b.rec.v.s("note").to_owned()));
    let letter = Letter {
        kind: "team",
        subject: format!("{subject}: {}", b.rec.v.s("what")),
        lines,
        rows,
        link: Some((
            "Open the booking",
            format!(
                "{}/o/{}/bookings/{}",
                portal_url("bookings"),
                tx.cx.org,
                b.rec.id
            ),
        )),
        booking: b.rec.id.clone(),
        ..Letter::default()
    };
    let mut to: Vec<&str> = b
        .detail
        .crew
        .iter()
        .filter_map(|id| setup.resources.get(id))
        .map(|r| r.v.s("email"))
        .collect();
    to.push(&setup.settings.team_email);
    to.retain(|e| !e.is_empty() && *e != tx.cx.who.email);
    to.sort_unstable();
    to.dedup();
    for email in to {
        letter.send(tx, setup, email, "").await?;
    }
    Ok(())
}

/// One line of a booking's history.
pub fn note(detail: &mut Detail, by: &str, what: impl Into<String>) {
    let over = detail.log.len().saturating_sub(99);
    detail.log.drain(..over);
    detail.log.push(crate::bookings::Entry {
        at: iso(now()),
        by: by.to_owned(),
        what: what.into(),
    });
}
