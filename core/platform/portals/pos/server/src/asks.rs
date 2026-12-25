//! Refunds that take their time: one a cashier asks for and a manager answers later, and one that is on its way through
//! the gateway to the online payment it came from. Both are a row of `refund-requests`. Money at the gateway is taken off
//! what is left of the bill at once, so nobody gives it back twice; it counts as given back when Integrations says so,
//! and is put back when the gateway refuses.

use crate::activity;
use crate::after::{self, Give, Plan};
use crate::desk::{Desk, Values, bad, major, minor, now_iso, num, refuse, text, values};
use crate::pay;
use crate::sales;
use crate::staff::{self, Approval};
use mongodb::bson::{self, doc};
use portal_engine::checkout::units;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::RecordView;
use serde_json::{Value, json};

pub const MODULE: &str = "refund-requests";

/// What a request keeps beside its fields: what goes back, and our id of the refund at the gateway.
async fn keep(d: &Desk<'_>, id: &str, g: &Give, request: &str) -> ApiResult<()> {
    let give = bson::to_document(g).map_err(|e| ApiError::internal(&e))?;
    d.put_detail(MODULE, id, doc! { "give": give, "request": request })
        .await
}

async fn give_of(d: &Desk<'_>, id: &str) -> ApiResult<Give> {
    let detail = d.detail(MODULE, id).await?;
    let give = detail.get_document("give").cloned().unwrap_or_default();
    bson::from_document(give).map_err(|e| ApiError::internal(&e))
}

async fn write(
    d: &Desk<'_>,
    sale: &RecordView,
    g: &Give,
    p: &Plan,
    more: Value,
) -> ApiResult<RecordView> {
    let mut v = values(json!({
        "number": d.number("ASK").await?, "sale": sale.id, "bill": text(&sale.values, "number"), "amount": major(p.cents),
        "items": p.items, "method": g.method, "reason": g.reason, "note": g.note.trim(), "askedBy": d.email(), "askedAt": now_iso(),
    }));
    v.extend(values(more));
    d.make(MODULE, &v, None).await
}

fn view(r: &RecordView) -> Value {
    json!({ "id": r.id, "version": r.version, "values": r.values })
}

/// A cashier asks for a refund, for a manager to answer later. Nothing goes back yet.
pub async fn ask(d: &Desk<'_>, sale: &str, g: &Give) -> ApiResult<Value> {
    let bill = sales::standing(d, sale).await?;
    let p = after::plan(d, &bill, &after::detail_of(d, sale).await?, g)?;
    let open = doc! { "values.sale": sale, "values.status": "waiting" };
    if !d.find(MODULE, open).await?.is_empty() {
        return Err(refuse("A refund of this bill waits for a manager already."));
    }
    let r = write(d, &bill, g, &p, json!({ "status": "waiting" })).await?;
    keep(d, &r.id, g, "").await?;
    let said = format!(
        "Asked to give {} of {} back",
        d.money(p.cents),
        text(&bill.values, "number")
    );
    activity::note(d, "refunds", &said, sale).await;
    Ok(view(&r))
}

/// A manager says yes or no, with their PIN. A yes gives the money back now, if the bill still allows it.
pub async fn answer(
    d: &Desk<'_>,
    id: &str,
    yes: bool,
    note: &str,
    approval: Option<&Approval>,
) -> ApiResult<Value> {
    let r = d.get(MODULE, id).await?;
    if text(&r.values, "status") != "waiting" {
        return Err(refuse("This request was already answered."));
    }
    if note.chars().count() > 300 {
        return Err(bad("answer", "Use at most 300 characters."));
    }
    let by = staff::approve(d, approval, "to answer a refund request").await?;
    let mut set =
        values(json!({ "answeredBy": by, "answeredAt": now_iso(), "answer": note.trim() }));
    if !yes {
        set.insert("status".into(), json!("declined"));
        let said = format!("{by} declined the refund {}", text(&r.values, "number"));
        activity::note(d, "refunds", &said, text(&r.values, "sale")).await;
        return Ok(view(&d.change(MODULE, &r, set).await?));
    }
    let g = give_of(d, id).await?;
    let sale = sales::standing(d, text(&r.values, "sale")).await?;
    after::plan(d, &sale, &after::detail_of(d, &sale.id).await?, &g)?;
    if g.method == after::ORIGINAL {
        let r = d.change(MODULE, &r, set).await?;
        to_gateway(d, &sale, &g, &by, Some(&r)).await?;
    } else {
        after::give(d, &sale, &g, &by).await?;
        set.insert("status".into(), json!("done"));
        d.change(MODULE, &r, set).await?;
    }
    Ok(view(&d.get(MODULE, id).await?))
}

/// Sends a refund to the gateway the payment came through. `asked` is the request it answers, if a cashier made one.
pub async fn to_gateway(
    d: &Desk<'_>,
    sale: &RecordView,
    g: &Give,
    by: &str,
    asked: Option<&RecordView>,
) -> ApiResult<()> {
    let mut detail = after::detail_of(d, &sale.id).await?;
    let p = after::plan(d, sale, &detail, g)?;
    let currency = d.currency();
    let amount = units(p.cents, &currency)
        .ok_or_else(|| bad("amount", "This amount cannot go back online."))?;
    let payments = detail["payments"].as_array().into_iter().flatten();
    let payment = payments
        .filter_map(|x| x["gateway"].as_str())
        .next()
        .unwrap_or_default()
        .to_owned();
    // The bill is saved first: of two refunds at once, the second is refused.
    let going = minor(num(&sale.values, "refunding")) + p.cents;
    let set = values(json!({ "refunding": major(going) }));
    d.change(sales::MODULE, sale, set).await?;
    after::mark(&mut detail, g, p.cents, 1.0);
    after::keep_detail(d, &sale.id, &detail).await?;
    let sent = json!({ "status": "processing", "answeredBy": by, "answeredAt": now_iso() });
    let r = match asked {
        Some(r) => d.change(MODULE, r, values(sent)).await?,
        None => write(d, sale, g, &p, sent).await?,
    };
    let request = uuid::Uuid::new_v4().simple().to_string();
    keep(d, &r.id, g, &request).await?;
    let wanted = json!({
        "kind": "refund", "reference": text(&sale.values, "number"), "paymentId": payment, "amount": amount, "currency": currency,
    });
    pay::send(d, &request, wanted).await?;
    let said = format!(
        "Sent {} of {} back to its online payment, approved by {by}",
        d.money(p.cents),
        text(&sale.values, "number")
    );
    activity::note(d, "refunds", &said, &sale.id).await;
    Ok(())
}

/// What the gateway says of a refund of ours: it arrived, or it did not go.
pub async fn heard(d: &Desk<'_>, request: &str, v: &Value) -> ApiResult<()> {
    let mine = doc! { "detail.request": request, "values.status": "processing" };
    let Some(r) = d.find(MODULE, mine).await?.into_iter().next() else {
        return Ok(());
    };
    let arrived = match v["status"].as_str() {
        Some("refunded") => true,
        Some("failed") => false,
        _ => return Ok(()),
    };
    let g = give_of(d, &r.id).await?;
    let sale = d.get(sales::MODULE, text(&r.values, "sale")).await?;
    let cents = minor(num(&r.values, "amount"));
    let going = (minor(num(&sale.values, "refunding")) - cents).max(0);
    let mut set = if arrived {
        after::after_giving(&sale.values, cents)
    } else {
        Values::new()
    };
    set.insert("refunding".into(), json!(major(going)));
    d.change(sales::MODULE, &sale, set).await?;
    if arrived {
        d.change(MODULE, &r, values(json!({ "status": "done" })))
            .await?;
        let p = Plan {
            cents,
            items: text(&r.values, "items").to_owned(),
        };
        return after::went_back(d, &sale, &g, &p, 0, text(&r.values, "answeredBy")).await;
    }
    let mut detail = after::detail_of(d, &sale.id).await?;
    after::mark(&mut detail, &g, cents, -1.0);
    after::keep_detail(d, &sale.id, &detail).await?;
    let why = v["error"].as_str().unwrap_or("The gateway gave no reason.");
    let set = values(json!({ "status": "failed", "answer": why }));
    d.change(MODULE, &r, set).await?;
    let said = format!(
        "The gateway did not give {} of {} back: {why}",
        d.money(cents),
        text(&sale.values, "number")
    );
    activity::note(d, "refunds", &said, &sale.id).await;
    Ok(())
}
