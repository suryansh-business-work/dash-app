//! Gift cards paid online. Whoever ordered them gets a page of the shop's payment gateway, and once Integrations says the
//! money is there, the codes go out by themselves. The buyer is known by the key their browser made for the purchase; it
//! is in the link of their email too, and lets nobody do more than pay and see whether it is paid.

use super::{
    Actor, ApiError, ApiResult, COLL, Card, Letter, MISSING, Records, Settings, TOGETHER, Value,
    conflict, deliver, doc, in_tx, json, keep, money, own, page_url, portal_url, read, record,
    token_hash,
};
use crate::util::bad_field;
use portal_engine::checkout::{self, Ask, Paid};
use portal_engine::events::Envelope;

/// Who writes the money down.
const GATEWAY: &str = "online payment";
const METHOD: &str = "online-payment";

/// The shop page on which the purchase of this key is paid.
pub fn link(org: &str, key: &str) -> String {
    page_url(org, &format!("/gift-cards?pay={key}"))
}

/// The key a browser makes: random letters and digits.
pub fn fits(key: &str) -> bool {
    (32..=200).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric())
}

async fn cards(records: &Records, org: &str, purchase: &str) -> ApiResult<Vec<Card>> {
    let all = doc! { "orgId": org, "purchase": purchase };
    let found = own::some(records, COLL, all, TOGETHER).await?;
    found.into_iter().map(read).collect()
}

fn due(cards: &[Card]) -> i64 {
    let waits = cards.iter().filter(|c| c.status == "waiting");
    waits.map(|c| c.amount).sum()
}

/// How the payment of a purchase stands, for its buyer. With `ask`, a page to pay on is asked for when none is open.
/// `status` is `none`, `waiting`, `open`, `checking`, `paid`, `failed`, `ended` or `cancelled`.
pub async fn state(
    records: &Records,
    org: &str,
    settings: &Settings,
    key: &str,
    ask: bool,
) -> ApiResult<Value> {
    if !fits(key) {
        return Err(bad_field("key", "Open the link in your email again."));
    }
    let first = doc! { "orgId": org, "key": format!("{}:1", token_hash(key)) };
    let first = own::some(records, COLL, first, 1).await?.into_iter().next();
    let first: Card = read(first.ok_or_else(|| ApiError::not_found(MISSING))?)?;
    let purchase = first.purchase.as_str();
    let all = cards(records, org, purchase).await?;
    let left = due(&all);
    let answer = |status: &str, url: &str| {
        json!({
            "number": purchase, "total": money::major(if left > 0 { left } else { all.iter().map(|c| c.amount).sum() }),
            "status": status, "url": (!url.is_empty()).then_some(url), "online": settings.online.on,
            "payNote": settings.page.pay_note,
        })
    };
    if left == 0 {
        let paid = all.iter().any(|c| c.method.is_some());
        return Ok(answer(if paid { "paid" } else { "cancelled" }, ""));
    }
    let mut page = checkout::page(records, org, purchase).await?;
    let taken = |p: &Option<Value>| {
        let status = p.as_ref().and_then(|p| p["status"].as_str());
        matches!(status, Some("paid" | "review"))
    };
    if ask && !taken(&page) {
        if !settings.online.on {
            return Err(conflict("The shop takes no online payments now."));
        }
        let back = format!("{}&back=1", link(org, key));
        let title = format!("Gift cards {purchase}");
        #[allow(clippy::cast_precision_loss)]
        let wanted = Ask {
            about: purchase,
            reference: purchase,
            title: &title,
            name: &first.from_name,
            email: &first.from_email,
            back: &back,
            amount: left as f64 / 100.0,
            ..Ask::default()
        };
        checkout::ask(records, org, GATEWAY, wanted).await?;
        page = checkout::ready(records, org, purchase).await?;
    }
    let Some(page) = page else {
        return Ok(answer("none", ""));
    };
    let status = match page["status"].as_str().unwrap_or_default() {
        "paid" | "review" => "checking",
        other => other,
    };
    Ok(answer(status, page["url"].as_str().unwrap_or_default()))
}

/// Counts money for a purchase: its cards that wait are sent. The team hears of money no card waited for.
async fn settle(records: &Records, org: &str, paid: &Paid, reference: &str) -> ApiResult<()> {
    let settings = Settings::of(records, org).await?;
    #[allow(clippy::cast_possible_truncation)]
    let amount = (paid.amount * 100.0).round() as i64;
    let by = Actor::person(GATEWAY);
    in_tx!(records, org, &by, |tx| {
        let all = doc! { "orgId": org, "purchase": &paid.about };
        let found = tx.find(COLL, all, doc! { "_id": 1 }, TOGETHER).await?;
        let mut all = found
            .into_iter()
            .map(read)
            .collect::<ApiResult<Vec<Card>>>()?;
        let left = due(&all);
        let Some(first) = all.first().cloned() else {
            return Ok(());
        };
        for one in all.iter_mut().filter(|c| c.status == "waiting") {
            one.method = Some(METHOD.into());
            one.note(tx, "Paid online");
            deliver(tx, &settings, one).await?;
            keep(tx, one, "waiting").await?;
        }
        record(tx, &first, "payment", amount, METHOD, reference).await?;
        if amount <= left {
            return Ok(());
        }
        let over = money::shown(amount - left, &records.currency(org));
        let team = Letter {
            kind: "team",
            subject: format!("{over} too much was paid for {}", paid.about),
            lines: vec![
                "The online payment came after the gift cards were cancelled or paid another way."
                    .into(),
                format!(
                    "Give {over} back at your payment provider. Its number of the payment is {reference}."
                ),
            ],
            button: Some((
                "Open the gift cards",
                format!("{}/o/{org}/gift-cards", portal_url("ecomm")),
            )),
            ..Letter::default()
        };
        team.send(tx, &settings, &settings.page.team_email).await
    })
}

/// Integrations says something about a page or a payment; what is not about gift cards is left alone.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let Some(paid) = checkout::heard(records, ev).await? else {
        return Ok(());
    };
    let reference = ev.data["values"]["providerPaymentId"].as_str();
    let done = settle(records, &ev.org_id, &paid, reference.unwrap_or_default()).await;
    done.map_err(|e| e.message)
}

/// Sends, on a clock, the cards of purchases whose page is paid but which still wait: something went wrong just then.
pub async fn sweep(records: &Records) -> Result<(), String> {
    let waits = doc! { "status": "waiting", "key": { "$regex": ":1$" } };
    let found = own::some(records, COLL, waits, 1000).await;
    let mut failed = None;
    for d in found.map_err(|e| e.message)? {
        let done = async {
            let c: Card = read(d)?;
            let (org, about) = (c.org_id.as_str(), c.purchase);
            let page = checkout::page(records, org, &about).await?;
            if page.is_none_or(|p| p["status"] != "paid") {
                return Ok(());
            }
            // The payment may be being counted this moment.
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            #[allow(clippy::cast_precision_loss)]
            let amount = due(&cards(records, org, &about).await?) as f64 / 100.0;
            if amount > 0.0 {
                settle(
                    records,
                    org,
                    &Paid {
                        about,
                        amount,
                        payment: String::new(),
                    },
                    "",
                )
                .await?;
            }
            ApiResult::Ok(())
        };
        if let Err(e) = done.await {
            failed = Some(e.message);
        }
    }
    failed.map_or(Ok(()), Err)
}
