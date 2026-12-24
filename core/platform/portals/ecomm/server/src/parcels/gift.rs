//! A courier takes gift cards on paper to somebody. The cards printed together go in one parcel, once each of them was
//! sold: until then their codes are worth nothing. The parcel is called like the cards' purchase (`GIFT-1001`) and keeps
//! where it goes itself. What happens to it stands in the history of the cards.

use super::shape::{Measure, Parcel, Size, chosen, rank, title};
use super::{Act, Book, COLL, open_to, receiver, shown};
use crate::giftcards::desk::{self, Paper};
use crate::in_tx;
use crate::money;
use crate::notices::{self, Letter};
use crate::orders::{self, Address};
use crate::own;
use crate::settings::Settings;
use crate::tx::Tx;
use crate::util::{Values, bad_field, conflict, now_iso};
use crate::warehouses;
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, Records};
use portal_engine::values::is_email;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A few cards in an envelope: grams and whole centimetres.
const USUAL: Size = Size {
    weight: 100,
    length: 22,
    width: 16,
    height: 1,
};

/// Where the cards go, with the size of the envelope.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Send {
    /// Only where it differs from a thin envelope.
    pub parcel: Measure,
    /// Who gets the cards: a name, a phone number and the whole address.
    pub address: Address,
    /// Who hears that they are on their way; empty for nobody.
    pub email: String,
}

/// Where a parcel of gift cards goes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct To {
    pub address: Address,
    pub email: String,
}

/// Whether the cards can be given to a courier now, or why not.
fn ready(cards: &Paper, settings: &Settings) -> ApiResult<()> {
    let why = if !settings.shipping.on {
        "Turn on booking couriers in the shop settings first."
    } else if cards.unsold {
        "Record the payment of every card first: until then their codes are worth nothing."
    } else if cards.count == 0 {
        "This order has no card on paper that can be sent."
    } else {
        return Ok(());
    };
    Err(conflict(why))
}

fn id(org: &str, purchase: &str) -> String {
    format!("{org}:{purchase}")
}

impl Parcel {
    /// The parcel of gift cards printed together, or a new one that nobody asked anything about.
    async fn gift(tx: &mut Tx<'_>, purchase: &str) -> ApiResult<Self> {
        let id = id(tx.org, purchase);
        let filter = doc! { "_id": &id, "orgId": tx.org };
        if let Some(d) = tx.find_one(COLL, filter).await? {
            return own::read(d);
        }
        // The courier knows parcels by number only: a gift must not be called like an order.
        let twin = doc! { "orgId": tx.org, "values.number": purchase };
        let taken = tx.find_one(orders::MODULE, twin).await?.is_some();
        Ok(Self {
            id,
            org_id: tx.org.to_owned(),
            order_id: purchase.to_owned(),
            n: 1,
            number: format!("{purchase}{}", if taken { "-G" } else { "" }),
            to: Some(To::default()),
            ..Self::default()
        })
    }
}

/// Asks the couriers what they want for taking the cards there. The answer comes a moment later.
pub async fn rates(
    records: &Records,
    org: &str,
    purchase: &str,
    input: &Send,
    actor: &Actor,
) -> ApiResult<()> {
    let settings = Settings::of(records, org).await?;
    let address = input.address.cleaned("address")?;
    let email = input.email.trim().to_lowercase();
    if !email.is_empty() && !is_email(&email) {
        return Err(bad_field("email", "Enter a full email address."));
    }
    let to = receiver(&Values::new(), &address)?;
    let size = input.parcel.over(USUAL)?;
    let (pickup, from) = warehouses::pickup(records, org, "", &settings).await?;
    in_tx!(records, org, actor, |tx| {
        let cards = desk::paper(tx, purchase).await?;
        ready(&cards, &settings)?;
        let mut p = Parcel::gift(tx, purchase).await?;
        p.free()?;
        (p.rates, p.size) = (None, size);
        p.to = Some(To {
            address: address.clone(),
            email: email.clone(),
        });
        let mut with = size.asked();
        with["toPostcode"] = to["postcode"].clone();
        with["fromPostcode"] = json!(from);
        with["pickup"] = json!(pickup);
        with["cod"] = json!(0);
        with["value"] = money::major(cards.worth);
        p.ask(tx, "rates", with).await
    })
}

/// Books the courier whose price was asked for. Once: until it is cancelled, the cards cannot be booked again.
pub async fn book(
    records: &Records,
    org: &str,
    purchase: &str,
    input: &Book,
    actor: &Actor,
) -> ApiResult<()> {
    let settings = Settings::of(records, org).await?;
    let ours = records.currency(org);
    let (pickup, _) = warehouses::pickup(records, org, "", &settings).await?;
    in_tx!(records, org, actor, |tx| {
        let cards = desk::paper(tx, purchase).await?;
        ready(&cards, &settings)?;
        let mut p = Parcel::gift(tx, purchase).await?;
        p.free()?;
        let rate = chosen(p.offer(0, &ours)?, input.courier.as_deref(), false)?.clone();
        let goal = p.to.clone().unwrap_or_default();
        let mut whom = Values::new();
        whom.insert("email".into(), json!(goal.email));
        // The courier's paper says what one card costs, so that all of them come to the declared value.
        let each = cards.worth / cards.count;
        let item = json!({
            "name": "Gift card", "sku": purchase, "hsn": "", "quantity": cards.count, "price": money::major(each), "tax": 0,
        });
        let mut with = p.size.asked();
        for (k, v) in [
            ("to", receiver(&whom, &goal.address)?),
            ("items", json!([item])),
            ("cod", json!(0)),
            ("value", money::major(cards.worth)),
            ("orderDate", json!(now_iso())),
            ("courier", json!(rate.courier)),
            ("pickup", json!(pickup)),
        ] {
            with[k] = v;
        }
        p.forget("asked");
        p.courier.clone_from(&rate.name);
        (p.price, p.currency) = (Some(rate.price), ours.clone());
        p.ask(tx, "book", with).await?;
        desk::say(tx, purchase, &format!("Asked a courier: {}", rate.name)).await
    })
}

/// Asks for a new label, where the parcel is, or to call the courier back.
pub async fn act(
    records: &Records,
    org: &str,
    purchase: &str,
    what: Act,
    actor: &Actor,
) -> ApiResult<()> {
    in_tx!(records, org, actor, |tx| {
        desk::paper(tx, purchase).await?;
        let mut p = Parcel::gift(tx, purchase).await?;
        open_to(&p, what, "This gift card order")?;
        p.answered_last()?;
        p.ask(tx, what.kind(), json!({})).await
    })
}

/// Writes the courier's news into the cards' history, and tells who has to know.
pub async fn tell(tx: &mut Tx<'_>, p: &Parcel, old: &Parcel, settings: &Settings) -> ApiResult<()> {
    let (title, words) = (title(&p.status), p.words());
    let text = format!("{title}: {words}");
    desk::say(tx, &p.order_id, text.trim_end_matches(": ")).await?;
    let goal = p.to.clone().unwrap_or_default();
    let on = rank(&p.status);
    if settings.page.emails && (2..=3).contains(&on) && rank(&old.status) < 2 {
        let line = |label: &str, t: &str| {
            if t.is_empty() {
                String::new()
            } else {
                format!("{label}: {t}")
            }
        };
        let letter = Letter {
            kind: "gift-card",
            subject: "Your gift card is on its way".into(),
            name: goal.address.name.clone(),
            lines: vec![
                "A courier brings it to you. Its code is on the card.".into(),
                line("Courier", &p.courier),
                line("Tracking number", &p.awb),
            ],
            button: Some(("Follow it", p.tracking_url.clone())).filter(|b| !b.1.is_empty()),
            ..Letter::default()
        };
        letter.send(tx, settings, &goal.email).await?;
    }
    if ["failed", "failed-delivery", "returning", "returned", "lost"].contains(&p.status.as_str()) {
        let subject = format!("Gift cards {}: {title}", p.order_id);
        notices::desk(tx, settings, subject, vec![words], "gift-cards/orders").await?;
    }
    Ok(())
}

/// The parcel as the desk of gift card orders shows it, with what can be done now.
pub async fn view(records: &Records, org: &str, purchase: &str, cards: &Paper) -> ApiResult<Value> {
    let settings = Settings::of(records, org).await?;
    let filter = doc! { "_id": id(org, purchase), "orgId": org };
    let found = own::some(records, COLL, filter, 1).await?;
    let p: Parcel = found
        .into_iter()
        .next()
        .map_or_else(|| Ok(Parcel::default()), own::read)?;
    let may = p.free().is_ok() && ready(cards, &settings).is_ok();
    let size = if p.size.weight > 0 { p.size } else { USUAL };
    let mut v = shown(&p, &settings, 0, may, size);
    v["number"] = json!(if p.number.is_empty() {
        purchase
    } else {
        &p.number
    });
    let goal = p.to.unwrap_or_default();
    v["to"] = json!(goal.address);
    v["email"] = json!(goal.email);
    Ok(v)
}
