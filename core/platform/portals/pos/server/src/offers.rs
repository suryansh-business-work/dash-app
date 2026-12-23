//! Offers and counter-offers: a price put to somebody (a supplier, a customer, a landlord), their answer, and the
//! agreement as a PDF once both sides accept. Offers are written only here, so what was agreed cannot be edited later.
//! An offer can be sent to its party by email with a one-time signed link: they accept or decline it on that page,
//! without an account.

use crate::desk::{Desk, bad, minor, now_iso, num, refuse, text, values};
use crate::rules::Rules;
use portal_engine::error::ApiResult;
use portal_engine::pdf::{Column, Pdf, Row, or_print};
use portal_engine::records::RecordView;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

pub const MODULE: &str = "offers";
/// The kind of public page that answers an offer.
pub const ANSWER_PAGE: &str = "offer";
/// A link to answer works for two weeks.
const LINK_DAYS: u64 = 14;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct NewOffer {
    /// What the offer is for.
    pub title: String,
    /// A kind from the organization's list of offer kinds.
    pub kind: String,
    /// Who the offer is put to.
    pub party: String,
    pub party_email: String,
    /// The amount offered.
    pub amount: f64,
    pub terms: String,
    /// The last day it can be accepted, like 2026-12-31; empty for no limit.
    pub valid_until: String,
}

fn amount(value: f64) -> ApiResult<f64> {
    if value > 0.0 {
        Ok(value)
    } else {
        Err(bad("amount", "Enter an amount above 0."))
    }
}

pub async fn make(d: &Desk<'_>, n: &NewOffer) -> ApiResult<RecordView> {
    if n.title.trim().is_empty() {
        return Err(bad("title", "Say what the offer is for."));
    }
    if n.party.trim().is_empty() {
        return Err(bad("party", "Name who the offer is for."));
    }
    if !d
        .r
        .offered(d.org, MODULE, "kind")
        .iter()
        .any(|o| o.0 == n.kind)
    {
        return Err(bad("kind", "Choose one of the options."));
    }
    if !n.party_email.trim().is_empty() && !portal_engine::values::is_email(n.party_email.trim()) {
        return Err(bad("partyEmail", "Use an email address."));
    }
    let until = n.valid_until.trim();
    if !until.is_empty() && !(until.len() == 10 && until.as_bytes()[4] == b'-') {
        return Err(bad("validUntil", "Use a date like 2026-12-31."));
    }
    let v = values(json!({
        "title": n.title.trim(), "kind": n.kind, "party": n.party.trim(), "partyEmail": n.party_email.trim(), "amount": amount(n.amount)?,
        "terms": n.terms.trim(), "validUntil": until, "status": "draft",
    }));
    d.make(MODULE, &v, None).await
}

/// An offer that can still be answered: not accepted, declined or out of time.
async fn open(d: &Desk<'_>, id: &str) -> ApiResult<RecordView> {
    let o = d.get(MODULE, id).await?;
    if matches!(text(&o.values, "status"), "accepted" | "declined") {
        return Err(refuse("This offer was already answered."));
    }
    let until = text(&o.values, "validUntil");
    if !until.is_empty() && until < &now_iso()[..10] {
        return Err(refuse("This offer is no longer open."));
    }
    Ok(o)
}

/// The other side's price.
pub async fn counter(d: &Desk<'_>, id: &str, value: f64) -> ApiResult<RecordView> {
    let o = open(d, id).await?;
    d.change(
        MODULE,
        &o,
        values(json!({ "counterAmount": amount(value)?, "status": "countered" })),
    )
    .await
}

/// Our new price after a counter-offer: back to a draft with the counter cleared.
pub async fn revise(d: &Desk<'_>, id: &str, value: f64) -> ApiResult<RecordView> {
    let o = open(d, id).await?;
    d.change(
        MODULE,
        &o,
        values(json!({ "amount": amount(value)?, "counterAmount": null, "status": "draft" })),
    )
    .await
}

/// Agrees on the counter-offer when there is one, else on our price.
pub async fn accept(d: &Desk<'_>, id: &str) -> ApiResult<RecordView> {
    let o = open(d, id).await?;
    let agreed = if text(&o.values, "status") == "countered" {
        num(&o.values, "counterAmount")
    } else {
        num(&o.values, "amount")
    };
    d.change(
        MODULE,
        &o,
        values(json!({ "agreedAmount": agreed, "agreedAt": now_iso(), "status": "accepted" })),
    )
    .await
}

pub async fn decline(d: &Desk<'_>, id: &str) -> ApiResult<RecordView> {
    let o = open(d, id).await?;
    d.change(MODULE, &o, values(json!({ "status": "declined" })))
        .await
}

/// Emails the party a one-time link to accept or decline the offer, and answers the link (shown only now).
pub async fn send(d: &Desk<'_>, id: &str) -> ApiResult<serde_json::Value> {
    let o = open(d, id).await?;
    if text(&o.values, "partyEmail").is_empty() {
        return Err(bad(
            "partyEmail",
            "Add the email of who the offer is for first.",
        ));
    }
    let link = portal_engine::links::NewLink::new(ANSWER_PAGE, id, d.email())
        .max_uses(1)
        .expires_in(std::time::Duration::from_secs(LINK_DAYS * 86_400));
    let made = d.r.links().create(d.org, link).await?;
    let url = made.url.unwrap_or_default();
    crate::notify::offer(d, &o, &url).await?;
    Ok(json!({ "url": url, "expiresAt": made.expires_at }))
}

/// What the party sees on the page of their link.
pub async fn for_party(d: &Desk<'_>, id: &str) -> ApiResult<serde_json::Value> {
    let o = d.get(MODULE, id).await?;
    let v = &o.values;
    let kind =
        d.r.offered(d.org, MODULE, "kind")
            .into_iter()
            .find(|k| k.0 == text(v, "kind"))
            .map(|k| k.1)
            .unwrap_or_default();
    Ok(json!({
        "shop": Rules::load(d).await?.shop, "title": text(v, "title"), "kind": kind, "party": text(v, "party"),
        "amount": num(v, "amount"), "counterAmount": v.get("counterAmount").cloned().unwrap_or_default(), "terms": text(v, "terms"),
        "validUntil": text(v, "validUntil"), "status": text(v, "status"), "currency": d.currency(),
    }))
}

/// The agreement of an accepted offer.
pub async fn agreement(d: &Desk<'_>, id: &str) -> ApiResult<(String, Vec<u8>)> {
    let o = d.get(MODULE, id).await?;
    if text(&o.values, "status") != "accepted" {
        return Err(refuse(
            "An agreement exists only once the offer is accepted.",
        ));
    }
    let rules = Rules::load(d).await?;
    let v = &o.values;
    let mut pdf = Pdf::new();
    let head = [
        (rules.shop.clone(), true, 16.0),
        (rules.address.clone(), false, 10.0),
        (format!("Agreement: {}", text(v, "title")), true, 14.0),
    ];
    for (line, bold, size) in head.iter().filter(|h| !h.0.is_empty()) {
        or_print(pdf.line(line, *bold, *size), "agreement")?;
    }
    pdf.down(10.0);
    let cols = [
        Column {
            title: "",
            share: 0.35,
            right: false,
        },
        Column {
            title: "",
            share: 0.65,
            right: false,
        },
    ];
    let rows = [
        Row::new([
            "Between".into(),
            format!("{} and {}", rules.shop, text(v, "party")),
        ]),
        Row::new([
            "Kind".into(),
            d.r.offered(d.org, MODULE, "kind")
                .into_iter()
                .find(|k| k.0 == text(v, "kind"))
                .map_or_else(|| text(v, "kind").to_owned(), |k| k.1),
        ]),
        Row::new(["Offered".into(), d.money(minor(num(v, "amount")))]),
        Row::new([
            "Counter-offer".into(),
            if v.get("counterAmount").is_some_and(|c| !c.is_null()) {
                d.money(minor(num(v, "counterAmount")))
            } else {
                "none".into()
            },
        ]),
        Row::total([
            "Agreed amount".into(),
            d.money(minor(num(v, "agreedAmount"))),
        ]),
        Row::new([
            "Agreed on".into(),
            text(v, "agreedAt").get(..10).unwrap_or_default().to_owned(),
        ]),
    ];
    or_print(pdf.table(&cols, &rows, 11.0), "agreement")?;
    if !text(v, "terms").is_empty() {
        pdf.down(10.0);
        or_print(pdf.line("Terms", true, 12.0), "agreement")?;
        for para in text(v, "terms").lines().filter(|l| !l.trim().is_empty()) {
            or_print(pdf.line(para.trim(), false, 11.0), "agreement")?;
        }
    }
    pdf.down(30.0);
    or_print(
        pdf.line(
            &format!(
                "For {}: ____________________        For {}: ____________________",
                rules.shop,
                text(v, "party")
            ),
            false,
            10.0,
        ),
        "agreement",
    )?;
    let bytes = or_print(
        pdf.finish(&format!("Agreement of {}", text(v, "title")), ""),
        "agreement",
    )?;
    Ok((format!("agreement-{}.pdf", o.id), bytes))
}
