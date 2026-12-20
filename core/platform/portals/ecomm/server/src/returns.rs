//! Returns: goods that come back from delivered orders, what goes back on the shelf and the money for them.

use crate::in_tx;
use crate::links;
use crate::money;
use crate::notices::{self, SHOPPER};
use crate::online;
use crate::orders::{self, Address, Detail as Order, steps};
use crate::parcels::back;
use crate::pricing::share;
use crate::settings::Settings;
use crate::stock::{self, Change, Why};
use crate::tx::{self, Save, Stored, Tx, checked, next_number, same_version};
use crate::util::{Values, bad_field, clean, conflict, millis, now_iso, opt, plural, s};
use mongodb::bson::{DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Records};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const MODULE: &str = "returns";
pub const MISSING: &str = "No such return.";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Line {
    pub product: String,
    pub variant: String,
    pub title: String,
    pub sku: String,
    pub image: Option<String>,
    pub quantity: i64,
    /// What these pieces cost the customer, minor units.
    pub amount: i64,
    /// Pieces put back on the shelf.
    pub restocked: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Detail {
    /// The customer wants store credit instead of the money.
    pub to_credit: bool,
    /// The order was only a test.
    pub test: bool,
    /// Where a courier fetches the goods, when that is not where the order was delivered.
    pub from: Option<Address>,
    pub lines: Vec<Line>,
    pub events: Vec<orders::Event>,
}

impl Detail {
    /// The most this return is worth: its pieces at what the customer paid for them.
    pub fn worth(&self) -> i64 {
        self.lines.iter().map(|l| l.amount).sum()
    }
    pub fn event(&mut self, by: &Actor, kind: &str, text: &str, note: &str) {
        self.events.push(orders::Event {
            at: now_iso(),
            kind: kind.to_owned(),
            text: text.to_owned(),
            note: note.to_owned(),
            by: by.email.clone(),
        });
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct LineInput {
    /// The variant's id or SKU, as ordered.
    pub variant: String,
    pub quantity: i64,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Input {
    /// The order's record id or number.
    pub order: String,
    pub lines: Vec<LineInput>,
    /// A value of the organization's "Return reasons" list.
    pub why: Option<String>,
    pub comments: String,
    /// Take the goods back although the days for returns are over (owners and admins).
    pub late: bool,
    /// The customer wants store credit instead of the money.
    pub to_credit: bool,
    /// Ids of up to 5 uploaded photos of what comes back.
    pub photos: Vec<String>,
}

/// The most photos of one return.
const PHOTOS: usize = 5;

/// Is it too late to return what this order delivered?
pub fn too_late(order: &Values, settings: &Settings) -> bool {
    settings.return_days > 0
        && opt(order, "deliveredAt")
            .and_then(millis)
            .is_some_and(|at| {
                DateTime::now().timestamp_millis() > at + settings.return_days * 86_400_000
            })
}

/// Opens a return for pieces of a delivered order.
pub async fn open(
    records: &Records,
    org: &str,
    input: &Input,
    manager: bool,
    actor: &Actor,
) -> ApiResult<Stored> {
    let settings = Settings::of(records, org).await?;
    if !settings.returns_on {
        return Err(conflict("The shop does not take returns."));
    }
    let comments = clean(&input.comments, 2000, "comments")?;
    if input.lines.is_empty() {
        return Err(bad_field("lines", "Choose what comes back."));
    }
    let order = orders::find(records, org, &input.order).await?;
    if s(order.values(), "status") != "delivered" {
        return Err(conflict("Only a delivered order can be returned."));
    }
    if too_late(order.values(), &settings) && !input.late {
        return Err(conflict(format!(
            "Goods can be returned within {} of delivery.",
            plural(settings.return_days, "day", "days")
        )));
    }
    if input.late && !manager {
        return Err(ApiError::forbidden(
            "Only the organization's owners and admins can take back goods this late.",
        ));
    }
    if input.photos.len() > PHOTOS {
        let why = format!("Add at most {PHOTOS} photos.");
        return Err(bad_field("photos", why));
    }
    let mut photos = Map::new();
    photos.insert("photos".into(), json!(input.photos));
    links::check(records, org, MODULE, &mut photos, None).await?;
    let mut number = String::new();
    in_tx!(records, org, actor, |tx| {
        let order = tx.live(orders::MODULE, order.id(), orders::MISSING).await?;
        let mut o: Order = order.detail()?;
        let before = counted(tx, order.id()).await?;
        let mut d = Detail {
            to_credit: input.to_credit,
            test: o.test,
            ..Detail::default()
        };
        for (i, l) in input.lines.iter().enumerate() {
            let problem = |m: String| bad_field(&format!("lines.{i}"), m);
            let Some(x) = o
                .lines
                .iter()
                .find(|x| x.variant == l.variant || x.sku == l.variant.trim().to_uppercase())
            else {
                return Err(problem("This product is not in the order.".into()));
            };
            if d.lines.iter().any(|y| y.variant == x.variant) {
                return Err(problem("This product is in the list twice.".into()));
            }
            if !x.returnable {
                return Err(problem(format!("{} cannot be returned.", x.title())));
            }
            let gone: i64 = before
                .iter()
                .filter(|y| y.variant == x.variant)
                .map(|y| y.quantity)
                .sum();
            let left = x.quantity - gone;
            if !(1..=left).contains(&l.quantity) {
                return Err(problem(if left == 0 {
                    format!("All of {} already came back.", x.title())
                } else {
                    format!("Return 1 to {left} of {}.", x.title())
                }));
            }
            d.lines.push(Line {
                product: x.product.clone(),
                variant: x.variant.clone(),
                title: x.title(),
                sku: x.sku.clone(),
                image: x.image.clone(),
                quantity: l.quantity,
                amount: share(x.total, x.quantity, gone, l.quantity),
                restocked: 0,
            });
        }
        if number.is_empty() {
            let n = next_number(records, org, MODULE).await?;
            number = format!("{}{n}", settings.return_prefix);
        }
        d.event(actor, "requested", "Return opened", &comments);
        let units: i64 = d.lines.iter().map(|l| l.quantity).sum();
        let items: Vec<String> = d
            .lines
            .iter()
            .map(|l| format!("{} x {} [{}]", l.quantity, l.title, l.sku))
            .collect();
        let items: String = items.join(", ").chars().take(9000).collect();
        let mut v = Map::new();
        for (k, x) in [
            ("number", json!(number)),
            ("status", json!("requested")),
            ("order", json!(order.id())),
            ("orderNumber", order.values()["number"].clone()),
            ("customerName", order.values()["customerName"].clone()),
            ("email", order.values()["email"].clone()),
            ("reason", json!(input.why)),
            ("units", json!(units)),
            ("items", json!(items)),
            ("refundAmount", money::major(d.worth())),
            ("restocked", json!(false)),
            ("comments", json!(comments)),
            ("photos", photos["photos"].clone()),
        ] {
            v.insert(k.into(), x);
        }
        let saved = tx.create(MODULE, &v, Some(&d), true).await?;
        // Written on the order too, so that two returns of the same pieces meet.
        o.event(
            tx,
            "return",
            &format!(
                "Return {number} opened for {}",
                plural(units, "piece", "pieces")
            ),
            "",
        );
        tx.save(
            orders::MODULE,
            &order,
            order.values(),
            Some(&o),
            Save::Figure,
        )
        .await?;
        notices::returned(tx, &settings, &saved, &d.events[0]).await?;
        if actor.email == SHOPPER {
            let subject = format!("{} asks for a return", s(saved.values(), "customerName"));
            let lines = vec![s(saved.values(), "items").to_owned(), comments.clone()];
            notices::team(tx, &settings, subject, lines, &order).await?;
        }
        Ok(saved)
    })
}

/// The pieces of an order that came back or are on their way.
async fn counted(tx: &mut Tx<'_>, order: &str) -> ApiResult<Vec<Line>> {
    let filter = doc! { "values.order": order, "values.status": { "$ne": "rejected" } };
    let mut out = Vec::new();
    for r in tx.all(MODULE, filter).await? {
        out.extend(r.detail::<Detail>()?.lines);
    }
    Ok(out)
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Step {
    /// The version read before changing it.
    pub version: Option<i64>,
    /// approved, rejected, received or closed (done without a refund).
    pub status: String,
    /// When received: what goes back on the shelf, pieces by variant id or SKU. Left out: everything.
    pub restock: Option<Vec<LineInput>>,
    pub note: String,
}

/// Approves, rejects, receives or closes a return.
pub async fn step(
    records: &Records,
    org: &str,
    id: &str,
    input: &Step,
    actor: &Actor,
) -> ApiResult<Stored> {
    let to = input.status.as_str();
    let from: &[&str] = match to {
        "approved" => &["requested"],
        "rejected" => &["requested", "approved"],
        "received" => &["requested", "approved"],
        "closed" => &["received"],
        _ => {
            return Err(bad_field(
                "status",
                "Choose approved, rejected, received or closed.",
            ));
        }
    };
    let note = clean(&input.note, 1000, "note")?;
    let settings = Settings::of(records, org).await?;
    in_tx!(records, org, actor, |tx| {
        let before = tx.live(MODULE, id, MISSING).await?;
        same_version(&before, input.version)?;
        let now = s(before.values(), "status").to_owned();
        if !from.contains(&now.as_str()) {
            return Err(conflict(format!("A return that is {now} cannot be {to}.")));
        }
        if to == "rejected" {
            back::none_comes(tx, &before).await?;
        }
        let mut d: Detail = before.detail()?;
        let mut values = before.values().clone();
        values.insert("status".into(), json!(to));
        let mut text = match to {
            "approved" => "Approved".to_owned(),
            "rejected" => "Rejected".to_owned(),
            "closed" => "Closed without a refund".to_owned(),
            _ => String::new(),
        };
        if to == "received" {
            let pieces = receive(&mut d, input.restock.as_deref())?;
            let number = s(&values, "orderNumber").to_owned();
            let why = Why {
                kind: "returned",
                order: Some(&number),
                note: opt(before.values(), "number"),
                ..Why::default()
            };
            let back: Vec<Change> = d
                .lines
                .iter()
                .map(|l| Change {
                    product: l.product.clone(),
                    variant: l.variant.clone(),
                    pieces: l.restocked,
                    sold: -l.quantity,
                })
                .collect();
            if !d.test {
                stock::shift(tx, &back, &why, &settings).await?;
            }
            values.insert("restocked".into(), json!(pieces > 0));
            values.insert("receivedAt".into(), json!(now_iso()));
            text = format!(
                "Received, {} back in stock",
                plural(pieces, "piece", "pieces")
            );
        }
        d.event(actor, to, &text, &note);
        let saved = tx
            .save(MODULE, &before, &values, Some(&d), Save::Change)
            .await?;
        if let Some(news) = d.events.last() {
            notices::returned(tx, &settings, &saved, news).await?;
        }
        Ok(saved)
    })
}

/// Marks what goes back on the shelf. Answers how many pieces.
fn receive(d: &mut Detail, restock: Option<&[LineInput]>) -> ApiResult<i64> {
    for l in &mut d.lines {
        l.restocked = if restock.is_none() { l.quantity } else { 0 };
    }
    for (i, r) in restock.unwrap_or_default().iter().enumerate() {
        let problem = |m: String| bad_field(&format!("restock.{i}"), m);
        let Some(l) = d
            .lines
            .iter_mut()
            .find(|l| l.variant == r.variant || l.sku == r.variant.trim().to_uppercase())
        else {
            return Err(problem("This product is not in the return.".into()));
        };
        if !(0..=l.quantity).contains(&r.quantity) {
            return Err(problem(format!("Enter 0 to {}.", l.quantity)));
        }
        l.restocked = r.quantity;
    }
    Ok(d.lines.iter().map(|l| l.restocked).sum())
}

/// Gives the money of a received return back; the order counts it. Without an amount, what the pieces cost the
/// customer, at most what is left of the order's money.
pub async fn refund(
    records: &Records,
    org: &str,
    id: &str,
    input: &steps::Refund,
    actor: &Actor,
) -> ApiResult<Stored> {
    steps::way_back(records, org, &input.method)?;
    in_tx!(records, org, actor, |tx| {
        let before = tx.live(MODULE, id, MISSING).await?;
        if s(before.values(), "status") != "received" {
            return Err(conflict(
                "The money goes back after the goods were received, and only once.",
            ));
        }
        let mut d: Detail = before.detail()?;
        let mut values = before.values().clone();
        let order = tx
            .live(
                orders::MODULE,
                s(&values, "order"),
                "The order of this return no longer exists.",
            )
            .await?;
        let mut o: Order = order.detail()?;
        let amount = input
            .amount
            .map_or_else(|| d.worth().min(o.refundable(&input.method)), |m| m.0);
        let order_values = order.values().clone();
        let sum = Some(money::Money(amount));
        steps::send_back(tx, &order, &order_values, &mut o, sum, input, Some(id)).await?;
        steps::keep(tx, &order, order_values, &o).await?;
        values.insert("status".into(), json!("refunded"));
        values.insert("refundAmount".into(), money::major(amount));
        values.insert("refundedAt".into(), json!(now_iso()));
        let text = if input.method == online::ORIGINAL {
            online::on_its_way(tx, amount)
        } else {
            steps::money_text(tx, "Gave back", amount, &input.method)
        };
        d.event(actor, "refunded", &text, &input.note);
        tx.save(MODULE, &before, &values, Some(&d), Save::Change)
            .await
    })
}

/// The gateway did not give the money of return `id` back (or, with `sent`, somebody sent it once more).
pub async fn money_moved(tx: &mut Tx<'_>, id: &str, sent: bool, note: &str) -> ApiResult<()> {
    let (from, to, text) = if sent {
        ("received", "refunded", "The money was sent back once more")
    } else {
        ("refunded", "received", "The money did not go back")
    };
    let Some(r) = tx.maybe(MODULE, id).await? else {
        return Ok(());
    };
    if s(r.values(), "status") != from {
        return Ok(());
    }
    let mut d: Detail = r.detail()?;
    let mut values = r.values().clone();
    values.insert("status".into(), json!(to));
    values.insert("refundedAt".into(), json!(sent.then(now_iso)));
    d.event(tx.actor, to, text, note);
    tx.save(MODULE, &r, &values, Some(&d), Save::Change).await?;
    Ok(())
}

/// A return as its page shows it.
pub async fn view(records: &Records, org: &str, r: &Stored) -> ApiResult<Value> {
    let d: Detail = r.detail()?;
    let values = checked(records, org, MODULE, r.values())?;
    let status = s(&values, "status");
    let waiting = matches!(status, "requested" | "approved");
    let (left, original) = match opt(&values, "order") {
        Some(id) => {
            let o = tx::read(records, org, orders::MODULE, id, orders::MISSING).await?;
            let o: Order = o.detail()?;
            let settings = Settings::of(records, org).await?;
            let (_, most) = online::of_order(records, org, id, &o, &settings).await?;
            (o.paid - o.refunded, most)
        }
        None => (0, 0),
    };
    let worth = d.worth().min(left.max(0));
    let lines: Vec<Value> = d
        .lines
        .iter()
        .map(|l| {
            json!({
                "product": l.product, "variant": l.variant, "title": l.title, "sku": l.sku, "image": l.image,
                "quantity": l.quantity, "amount": money::major(l.amount), "restocked": l.restocked,
            })
        })
        .collect();
    Ok(json!({
        "record": r.view.json(),
        "toCredit": d.to_credit,
        "lines": lines,
        "events": d.events,
        "parcel": back::view(records, org, r, &d).await?,
        "worth": money::major(worth),
        // It can go back through the gateway it was paid at.
        "toOriginal": original > 0 && original >= worth,
        "actions": {
            "approve": status == "requested",
            "reject": waiting,
            "receive": waiting,
            "refund": status == "received" && left > 0,
            "close": status == "received",
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detail() -> Detail {
        Detail {
            lines: vec![Line {
                variant: "v1".into(),
                sku: "A-1".into(),
                quantity: 3,
                ..Line::default()
            }],
            ..Detail::default()
        }
    }
    fn some(variant: &str, quantity: i64) -> Vec<LineInput> {
        vec![LineInput {
            variant: variant.into(),
            quantity,
        }]
    }

    #[test]
    fn puts_back_what_is_asked() {
        let mut d = detail();
        assert_eq!(receive(&mut d, None).unwrap(), 3);
        assert_eq!(receive(&mut d, Some(&[])).unwrap(), 0);
        assert_eq!(receive(&mut d, Some(&some("a-1", 2))).unwrap(), 2);
        assert!(receive(&mut d, Some(&some("a-1", 4))).is_err());
        assert!(receive(&mut d, Some(&some("b", 1))).is_err());
    }

    #[test]
    fn knows_when_it_is_too_late() {
        let order = |at: &str| json!({ "deliveredAt": at }).as_object().unwrap().clone();
        let mut settings = Settings::default();
        assert!(too_late(&order("2020-01-01T00:00:00Z"), &settings));
        assert!(!too_late(&order(&now_iso()), &settings));
        assert!(!too_late(&Map::new(), &settings));
        settings.return_days = 0;
        assert!(!too_late(&order("2020-01-01T00:00:00Z"), &settings));
    }
}
