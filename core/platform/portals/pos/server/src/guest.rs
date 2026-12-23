//! Pages without sign-in, on public token links (`/s/<token>`). A table's QR opens the table's page: the menu, a cart
//! and the order sent from it, a call for a waiter or the bill, how the orders of the table stand, paying online and the
//! guest's stars. An offer's one-time link opens the offer, to accept or decline it once.

use crate::desk::{Desk, text};
use crate::offers;
use crate::orders::{self, NewOrder};
use crate::pricing::LineIn;
use crate::rules::Rules;
use crate::service;
use mongodb::bson::{DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::{PageCtx, PublicPage};
use portal_engine::ratelimit::Limit;
use portal_engine::records::Actor;
use serde::Deserialize;
use serde_json::{Value, json};

/// Orders of the last six hours show on a table's page.
const RECENT_MS: i64 = 6 * 3_600_000;

fn desk(ctx: &PageCtx, who: String) -> Desk<'_> {
    Desk {
        r: &ctx.records,
        org: &ctx.org,
        who: Actor::person(&who),
        boss: false,
    }
}

pub fn pages() -> Vec<PublicPage> {
    vec![
        PublicPage::new(service::TABLE_PAGE, |ctx: PageCtx| async move {
            table(&ctx).await
        })
        .on_submit(|ctx: PageCtx, body: Value| async move { at_table(&ctx, body).await })
        .limit(Limit::per_minute(30, 3000)),
        PublicPage::new(offers::ANSWER_PAGE, |ctx: PageCtx| async move {
            offers::for_party(&desk(&ctx, "party".into()), &ctx.link.subject).await
        })
        .on_submit(|ctx: PageCtx, body: Value| async move { answer(&ctx, &body).await }),
    ]
}

/// What the guest may ask for from the table: every call but the staff's own tasks.
fn calls(d: &Desk<'_>) -> Vec<Value> {
    d.r.offered(d.org, service::REQUESTS, "kind")
        .into_iter()
        .filter(|k| k.0 != "clear")
        .map(|(value, label)| json!({ "value": value, "label": label }))
        .collect()
}

async fn table(ctx: &PageCtx) -> ApiResult<Value> {
    let id = ctx.link.subject.clone();
    let d = desk(ctx, format!("table:{id}"));
    let t = d.get(service::TABLES, &id).await?;
    let rules = Rules::load(&d).await?;
    let ordering = rules.table_service && rules.qr_ordering;
    let since = DateTime::from_millis(crate::desk::now_ms() - RECENT_MS)
        .try_to_rfc3339_string()
        .unwrap_or_default();
    let mine = d
        .find(
            orders::MODULE,
            doc! { "values.table": &id, "values.placedAt": { "$gte": since } },
        )
        .await?;
    let mut shown = Vec::new();
    for o in mine
        .iter()
        .filter(|o| text(&o.values, "status") != "cancelled" || text(&o.values, "origin") == "qr")
    {
        let full = orders::load(&d, &o.id).await?;
        let v = &o.values;
        let lines: Vec<Value> = full
            .detail
            .lines
            .iter()
            .map(|l| json!({ "name": l.name, "qty": l.qty, "note": l.note }))
            .collect();
        shown.push(json!({
            "id": o.id, "number": text(v, "number"), "status": text(v, "status"), "total": v.get("total"), "payment": text(v, "payment"),
            "rating": v.get("rating"), "lines": lines, "pay": full.detail.pay.map(|p| json!({ "status": p.status, "url": p.url })),
        }));
    }
    let open: Vec<String> = d
        .find(
            service::REQUESTS,
            doc! { "values.table": &id, "values.status": "open" },
        )
        .await?
        .iter()
        .map(|r| text(&r.values, "kind").to_owned())
        .collect();
    Ok(json!({
        "shop": rules.shop, "table": { "id": id, "name": text(&t.values, "name") }, "ordering": ordering,
        "payOnline": ordering && rules.pay_online, "menu": if ordering { crate::menu::menu(&d, true).await? } else { Value::Null },
        "calls": calls(&d), "asked": open, "orders": shown, "currency": d.currency(),
    }))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Act {
    action: String,
    lines: Vec<LineIn>,
    name: String,
    phone: String,
    guests: f64,
    note: String,
    kind: String,
    order: String,
    rating: f64,
}

fn read<T: for<'a> Deserialize<'a>>(body: Value) -> ApiResult<T> {
    serde_json::from_value(body)
        .map_err(|e| ApiError::bad_request(format!("This is not understood: {e}")))
}

/// An order of this table.
async fn ours(d: &Desk<'_>, table: &str, order: &str) -> ApiResult<orders::Order> {
    let o = orders::load(d, order)
        .await
        .ok()
        .filter(|o| text(&o.rec.values, "table") == table);
    o.ok_or_else(|| ApiError::not_found("There is no such order at this table."))
}

/// What a guest does at a table: order, call, rate or pay.
async fn at_table(ctx: &PageCtx, body: Value) -> ApiResult<Value> {
    let id = ctx.link.subject.clone();
    let d = desk(ctx, format!("table:{id}"));
    let a: Act = read(body)?;
    match a.action.as_str() {
        "order" => {
            let rules = Rules::load(&d).await?;
            if !(rules.table_service && rules.qr_ordering) {
                return Err(crate::desk::refuse("Please order with the staff."));
            }
            if a.lines.len() > 50 {
                return Err(crate::desk::bad(
                    "lines",
                    "Order at most 50 lines at a time.",
                ));
            }
            let n = NewOrder {
                kind: "dine-in".into(),
                table: id.clone(),
                guest_name: a.name.chars().take(80).collect(),
                guest_phone: a.phone.chars().take(20).collect(),
                guests: a.guests.min(100.0),
                note: a.note.clone(),
                lines: a.lines,
                ..NewOrder::default()
            };
            let o = orders::open(&d, &n, "qr").await?;
            Ok(json!({ "order": o.rec.id, "number": text(&o.rec.values, "number") }))
        }
        "call" if a.kind != "clear" => {
            let r = service::call(&d, &id, &a.kind, &a.note, "guest").await?;
            Ok(json!({ "call": r.id }))
        }
        "rate" => {
            let o = ours(&d, &id, &a.order).await?;
            let rated = orders::rate(&d, &o.rec.id, a.rating, &a.note).await?;
            Ok(json!({ "rating": rated.rec.values.get("rating") }))
        }
        "pay" => {
            let rules = Rules::load(&d).await?;
            if !(rules.table_service && rules.qr_ordering && rules.pay_online) {
                return Err(crate::desk::refuse("Please pay at the counter."));
            }
            let o = ours(&d, &id, &a.order).await?;
            let back = d
                .detail(service::TABLES, &id)
                .await?
                .get_str("url")
                .unwrap_or_default()
                .to_owned();
            crate::pay::ask(&d, &o.rec.id, &back).await
        }
        _ => Err(ApiError::bad_request("Choose order, call, rate or pay.")),
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Answer {
    answer: String,
}

/// The party's answer to an offer, once.
async fn answer(ctx: &PageCtx, body: &Value) -> ApiResult<Value> {
    let a: Answer = read(body.clone())?;
    let d = desk(ctx, format!("party:{}", ctx.link.subject));
    let o = match a.answer.as_str() {
        "accept" => offers::accept(&d, &ctx.link.subject).await?,
        "decline" => offers::decline(&d, &ctx.link.subject).await?,
        _ => return Err(crate::desk::bad("answer", "Choose accept or decline.")),
    };
    Ok(json!({ "status": text(&o.values, "status") }))
}
