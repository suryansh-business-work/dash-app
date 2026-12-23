//! Cost sheets: what a unit costs a buyer, worked out from the project's rules and price list, kept with every line,
//! sent to the buyer, and approved by an owner or admin when the discount is more than a sales person may give.

use crate::kit::{Cx, Letter, Read, refuse, today, values};
use crate::plans;
use crate::pricing::{Ask, Sheet};
use crate::settings::Settings;
use mongodb::bson::doc;
use portal_engine::calendar::add_days;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::pdf::{Column, Pdf, Row, or_print};
use portal_engine::records::RecordView;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MODULE: &str = "quotes";

/// What a cost sheet keeps beside its fields.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Detail {
    pub sheet: Sheet,
    pub ask: Ask,
}

/// Everything a sheet is worked out from.
pub struct Parts {
    pub unit: RecordView,
    pub project: RecordView,
    pub plan: Option<RecordView>,
    pub sheet: Sheet,
}

pub async fn parts(cx: &Cx<'_>, ask: &Ask) -> ApiResult<Parts> {
    let unit = cx.get("units", &ask.unit).await?;
    let project = cx.get("projects", unit.values.s("project")).await?;
    let plan = cx.opt("plans", &ask.plan).await?;
    if let Some(p) = &plan {
        let other = p.values.s("project");
        if !other.is_empty() && other != project.id {
            return Err(ApiError::invalid(
                [(
                    "plan".to_owned(),
                    "This plan is for another project.".to_owned(),
                )]
                .into(),
            ));
        }
    }
    let charges = cx
        .find(
            "charges",
            doc! { "values.project": &project.id },
            doc! { "values.name": 1 },
        )
        .await?;
    let discount = plan.as_ref().map_or(0.0, |p| p.values.f("discountPercent"));
    let sheet = Sheet::work_out(&project.values, &unit.values, &charges, discount, ask)?;
    Ok(Parts {
        unit,
        project,
        plan,
        sheet,
    })
}

fn rows_json(cx: &Cx<'_>, sheet: &Sheet) -> Value {
    let rows: Vec<Value> = sheet
        .rows()
        .into_iter()
        .map(|(what, n)| json!({ "what": what, "amount": n as f64 / 100.0, "text": cx.money(n) }))
        .collect();
    json!(rows)
}

/// What a sheet would say, without keeping it.
pub async fn preview(cx: &Cx<'_>, ask: &Ask) -> ApiResult<Value> {
    let p = parts(cx, ask).await?;
    let s = Settings::load(cx).await?;
    let mut out = Value::Object(p.sheet.fields());
    out["rows"] = rows_json(cx, &p.sheet);
    out["lines"] = json!(p.sheet.lines.iter().map(|l| json!({ "charge": l.charge, "name": l.name, "part": l.part, "optional": l.optional, "amount": l.amount as f64 / 100.0, "gst": l.gst as f64 / 100.0 })).collect::<Vec<_>>());
    out["discountPercent"] = json!((p.sheet.discount_percent() * 100.0).round() / 100.0);
    out["needsApproval"] = json!(p.sheet.discount_percent() > s.discount_limit && !cx.boss);
    out["unitStatus"] = json!(p.unit.values.s("status"));
    Ok(out)
}

/// Keeps a cost sheet. Above the discount members may give, it waits for an owner or admin.
pub async fn make(cx: &Cx<'_>, ask: &Ask) -> ApiResult<RecordView> {
    let p = parts(cx, ask).await?;
    if matches!(p.unit.values.s("status"), "booked" | "sold" | "handed-over") {
        return Err(refuse(format!(
            "Unit {} is already sold.",
            p.unit.values.s("number")
        )));
    }
    if let Some(plan) = &p.plan {
        plans::parse(plan.values.s("stages"))
            .map_err(|e| ApiError::invalid([("plan".to_owned(), e)].into()))?;
    }
    if !ask.buyer.is_empty() {
        cx.get("buyers", &ask.buyer).await?;
    }
    let s = Settings::load(cx).await?;
    let approval = p.sheet.discount_percent() > s.discount_limit && !cx.boss;
    if p.sheet.discount > 0 && ask.discount_reason.trim().is_empty() {
        return Err(ApiError::invalid(
            [(
                "discountReason".to_owned(),
                "Say why there is a discount.".to_owned(),
            )]
            .into(),
        ));
    }
    let mut v = p.sheet.fields();
    v.extend(values(json!({
        "number": cx.number("CS", p.project.values.s("code")).await?, "unit": p.unit.id, "project": p.project.id,
        "status": if approval { "approval" } else { "draft" }, "validUntil": add_days(&today(), s.quote_days), "preparedBy": cx.email(),
        "discountReason": ask.discount_reason.trim(),
    })));
    for (k, id) in [("buyer", &ask.buyer), ("plan", &ask.plan)] {
        if !id.is_empty() {
            v.insert(k.into(), json!(id));
        }
    }
    let q = cx.create(MODULE, v).await?;
    cx.set_detail(
        MODULE,
        &q.id,
        &Detail {
            sheet: p.sheet,
            ask: ask.clone(),
        },
    )
    .await?;
    if approval {
        let l = Letter::new(&s.team_email, "team", format!("Discount to approve on {}", q.values.s("number")))
            .line(format!("{} gave a discount above the limit on unit {}. Approve or refuse it on the cost sheet page.", cx.email(), p.unit.values.s("number")))
            .row("Discount", q.values.f("discount").to_string());
        cx.notify(&l).await?;
    }
    Ok(q)
}

/// A cost sheet with its lines, for its page.
pub async fn full(cx: &Cx<'_>, id: &str) -> ApiResult<Value> {
    let q = cx.get(MODULE, id).await?;
    let d: Detail = cx.detail(MODULE, id).await?;
    let unit = cx.opt("units", q.values.s("unit")).await?;
    let buyer = cx.opt("buyers", q.values.s("buyer")).await?;
    Ok(json!({
        "record": q, "rows": rows_json(cx, &d.sheet), "ask": d.ask,
        "unit": unit.map(|u| json!({ "id": u.id, "number": u.values.s("number"), "status": u.values.s("status"), "holdFor": u.values.s("holdFor") })),
        "buyer": buyer.map(|b| json!({ "id": b.id, "name": b.values.s("name"), "email": b.values.s("email") })),
    }))
}

/// send, approve or reject.
pub async fn step(cx: &Cx<'_>, id: &str, step: &str) -> ApiResult<RecordView> {
    let q = cx.get(MODULE, id).await?;
    let status = q.values.s("status").to_owned();
    let set = match step {
        "approve" | "reject" => {
            cx.boss_only("decide on a discount")?;
            if status != "approval" {
                return Err(refuse("This cost sheet does not wait for an approval."));
            }
            let to = if step == "approve" {
                "approved"
            } else {
                "rejected"
            };
            values(json!({ "status": to, "approvedBy": cx.email() }))
        }
        "send" => {
            if !matches!(status.as_str(), "draft" | "approved" | "sent") {
                return Err(refuse("Only a draft or approved cost sheet can be sent."));
            }
            let buyer = cx
                .get("buyers", q.values.s("buyer"))
                .await
                .map_err(|_| refuse("Choose a buyer on the cost sheet first."))?;
            if buyer.values.s("email").is_empty() {
                return Err(refuse("The buyer has no email address."));
            }
            let d: Detail = cx.detail(MODULE, id).await?;
            let s = Settings::load(cx).await?;
            let unit = cx.get("units", q.values.s("unit")).await?;
            let mut l = Letter::new(
                buyer.values.s("email"),
                "cost-sheet",
                format!("Cost sheet for unit {}", unit.values.s("number")),
            );
            l.name = buyer.values.s("name").to_owned();
            l.from = s.from();
            l = l.line(format!(
                "Here is what unit {} costs, valid until {}.",
                unit.values.s("number"),
                q.values.s("validUntil")
            ));
            for (what, n) in d.sheet.rows() {
                l = l.row(&what, cx.money(n));
            }
            cx.notify(&l).await?;
            values(json!({ "status": "sent" }))
        }
        _ => return Err(ApiError::not_found("No such step.")),
    };
    cx.save(MODULE, &q, set).await
}

/// The cost sheet as a PDF to hand over.
pub async fn pdf(cx: &Cx<'_>, id: &str) -> ApiResult<(String, Vec<u8>)> {
    let q = cx.get(MODULE, id).await?;
    let d: Detail = cx.detail(MODULE, id).await?;
    let s = Settings::load(cx).await?;
    let unit = cx.get("units", q.values.s("unit")).await?;
    let project = cx.get("projects", unit.values.s("project")).await?;
    let buyer = cx.opt("buyers", q.values.s("buyer")).await?;
    let mut doc = Pdf::new();
    let head = [
        (
            if s.company.is_empty() {
                project.values.s("name").to_owned()
            } else {
                s.company.clone()
            },
            true,
            16.0,
        ),
        (s.address.clone(), false, 10.0),
        (format!("Cost sheet {}", q.values.s("number")), true, 13.0),
        (
            format!(
                "{} · unit {} · {} sq ft",
                project.values.s("name"),
                unit.values.s("number"),
                d.sheet.area
            ),
            false,
            11.0,
        ),
        (
            buyer
                .map(|b| format!("For {}", b.values.s("name")))
                .unwrap_or_default(),
            false,
            11.0,
        ),
        (
            format!("Valid until {}", q.values.s("validUntil")),
            false,
            11.0,
        ),
    ];
    for (text, bold, size) in head.iter().filter(|h| !h.0.is_empty()) {
        or_print(doc.line(text, *bold, *size), "cost sheet")?;
    }
    if !project.values.s("reraNumber").is_empty() {
        or_print(
            doc.line(
                &format!("RERA registration {}", project.values.s("reraNumber")),
                false,
                10.0,
            ),
            "cost sheet",
        )?;
    }
    doc.down(8.0);
    let cols = [
        Column {
            title: "What",
            share: 0.68,
            right: false,
        },
        Column {
            title: "Amount",
            share: 0.32,
            right: true,
        },
    ];
    let rows: Vec<Row> = d
        .sheet
        .rows()
        .into_iter()
        .map(|(what, n)| {
            let strong = matches!(what.as_str(), "Agreement value" | "All in");
            if strong {
                Row::total([what, cx.money(n)])
            } else {
                Row::new([what, cx.money(n)])
            }
        })
        .collect();
    or_print(doc.table(&cols, &rows, 10.5), "cost sheet")?;
    doc.down(10.0);
    or_print(doc.line("Stamp duty and registration are paid to the government at registration and may change with its rates.", false, 9.0), "cost sheet")?;
    let bytes = or_print(doc.finish(q.values.s("number"), &s.from()), "cost sheet")?;
    Ok((format!("{}.pdf", q.values.s("number")), bytes))
}

/// Cost sheets past their day that were never booked.
pub async fn expire(cx: &Cx<'_>) -> ApiResult<usize> {
    let old = cx
        .find(MODULE, doc! { "values.status": { "$in": ["draft", "approval", "approved", "sent"] }, "values.validUntil": { "$lt": today() } }, doc! {})
        .await?;
    let mut n = 0;
    for q in old {
        if cx
            .save(MODULE, &q, values(json!({ "status": "expired" })))
            .await
            .is_ok()
        {
            n += 1;
        }
    }
    Ok(n)
}
