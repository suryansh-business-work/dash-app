//! A bill paid from a QR at the counter: the code opens the payment page of the gateway for exactly what the bill comes
//! to, where the customer pays by UPI or card. The bill is priced and kept when the code is made, and closes by itself
//! once Integrations hears that the money came, also when the counter was closed meanwhile.

use crate::activity;
use crate::desk::{Desk, major, refuse};
use crate::orders::{self, BillOrder};
use crate::pay::{self, Said, Wanted};
use crate::rules::Rules;
use crate::sales::{self, NewSale, Ready};
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

const COLL: &str = "_pos_qr";
const MISSING: &str = "This code does not exist any more.";

/// A code that is shown, kept until its bill is made.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    /// Our id of the page, as Integrations knows it.
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    /// waiting (for its page), open, paid, failed, ended, or review (money came that does not fit).
    pub status: String,
    pub url: String,
    pub cents: i64,
    bill: Ready,
    /// The food order the bill is of, and the lines it is for.
    order: String,
    lines: Vec<String>,
    /// The bill, once it is made.
    sale: String,
    at: DateTime,
}

impl Shown {
    fn json(&self) -> Value {
        json!({ "id": self.id, "status": self.status, "url": self.url, "amount": major(self.cents), "sale": self.sale })
    }

    fn over(&self) -> bool {
        matches!(self.status.as_str(), "paid" | "review")
    }
}

/// Codes are kept for a month; the bills they made stay.
pub async fn indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let month = Duration::from_secs(30 * 86_400);
    let options = IndexOptions::builder().expire_after(month).build();
    let old = IndexModel::builder()
        .keys(doc! { "at": 1 })
        .options(options);
    let codes = records.db.collection::<Document>(COLL);
    codes.create_index(old.build()).await.map(drop)
}

fn codes(d: &Desk<'_>) -> Collection<Shown> {
    d.r.db.collection(COLL)
}

pub async fn find(d: &Desk<'_>, id: &str) -> ApiResult<Option<Shown>> {
    let one = doc! { "_id": id, "orgId": d.org };
    Ok(codes(d).find_one(one).await?)
}

async fn save(d: &Desk<'_>, s: &Shown) -> ApiResult<()> {
    let one = doc! { "_id": &s.id, "orgId": d.org };
    codes(d).replace_one(one, s).await?;
    Ok(())
}

async fn show(d: &Desk<'_>, bill: Ready, order: &str, lines: Vec<String>) -> ApiResult<Value> {
    let rules = Rules::load(d).await?;
    if !rules.counter_qr {
        return Err(refuse(
            "Turn on payments by QR at the counter in Settings first.",
        ));
    }
    let cents = bill.priced.total;
    let shop = if rules.shop.is_empty() {
        "Bill".to_owned()
    } else {
        rules.shop
    };
    // Where the customer lands after paying: a page that says thank you.
    let back = format!("{}/paid", portal_engine::config::portal_url("pos"));
    let (name, phone) = bill.payer();
    let wanted = Wanted {
        reference: "Counter",
        title: &shop,
        name,
        phone,
        cents,
        back: &back,
    };
    let id = pay::page(d, &wanted).await?;
    let s = Shown {
        id: id.clone(),
        org_id: d.org.to_owned(),
        status: "waiting".into(),
        url: String::new(),
        cents,
        bill: bill.named(&format!("qr-{id}")),
        order: order.to_owned(),
        lines,
        sale: String::new(),
        at: DateTime::now(),
    };
    codes(d).insert_one(&s).await?;
    Ok(s.json())
}

/// A code for a cart of the counter.
pub async fn for_cart(d: &Desk<'_>, n: &NewSale) -> ApiResult<Value> {
    show(d, sales::ready(d, n).await?, "", Vec::new()).await
}

/// A code for what is left of a food order.
pub async fn for_order(d: &Desk<'_>, id: &str, b: &BillOrder) -> ApiResult<Value> {
    let (bill, lines) = orders::to_pay(d, id, b).await?;
    show(d, bill, id, lines).await
}

/// How a code stands, with its bill once it is paid.
pub async fn state(d: &Desk<'_>, id: &str) -> ApiResult<Value> {
    let s = find(d, id).await?;
    let s = s.ok_or_else(|| ApiError::not_found(MISSING))?;
    let mut v = s.json();
    if !s.sale.is_empty() {
        let bill = d.get(sales::MODULE, &s.sale).await?;
        v["sale"] = sales::shown(d, &bill).await?;
    }
    Ok(v)
}

/// Takes a code back: its page is closed. Money that came in the same moment still makes the bill.
pub async fn end(d: &Desk<'_>, id: &str) -> ApiResult<Value> {
    let s = find(d, id).await?;
    let mut s = s.ok_or_else(|| ApiError::not_found(MISSING))?;
    if matches!(s.status.as_str(), "waiting" | "open") {
        pay::send(d, id, json!({ "kind": "checkout-end" })).await?;
        s.status = "ended".into();
        s.url.clear();
        save(d, &s).await?;
    }
    Ok(s.json())
}

/// What Integrations says of a code's page. A payment of the right amount makes the bill.
pub async fn heard(d: &Desk<'_>, mut s: Shown, news: Said) -> ApiResult<()> {
    if s.over() {
        return Ok(());
    }
    let waits = matches!(s.status.as_str(), "waiting" | "open");
    s.url.clear();
    s.status = match news {
        Said::Open(url) if waits => {
            s.url = url;
            "open"
        }
        Said::Open(_) => return Ok(()),
        Said::Failed => "failed",
        Said::Ended => "ended",
        Said::Paid(paid, true) => {
            let sale = sales::sell_paid(d, &s.bill, &paid).await?;
            if !s.order.is_empty() {
                orders::billed(d, &s.order, &s.lines, &sale).await?;
            }
            sale["id"]
                .as_str()
                .unwrap_or_default()
                .clone_into(&mut s.sale);
            "paid"
        }
        Said::Paid(paid, false) => {
            let said = format!(
                "The gateway took a payment ({}) that is not what the QR at the counter asked for. Check it at the gateway.",
                paid.payment
            );
            activity::note(d, "sales", &said, "").await;
            "review"
        }
    }
    .into();
    save(d, &s).await
}
