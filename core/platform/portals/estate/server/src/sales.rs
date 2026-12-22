//! A sale from the token to the keys. Booking claims the unit first, with the version it was read at, so a unit is
//! never sold twice; if anything after that fails, the unit goes back as it was. The payment plan becomes dues, the
//! token becomes the first receipt, and a channel partner's brokerage is written down.

use crate::kit::{
    Cx, Letter, Read, Values, bad, iso, now_ms, refuse, rupees, share, today, values,
};
use crate::ledger::{self, Receive};
use crate::plans;
use crate::quotes::{self, Detail as QuoteDetail};
use crate::settings::Settings;
use mongodb::bson::doc;
use portal_engine::calendar::add_days;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::pdf::{Pdf, or_print};
use portal_engine::records::RecordView;
use portal_engine::values::is_date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MODULE: &str = "bookings";

/// What a booking keeps beside its fields: the dates of its steps, the money split and its history.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Detail {
    pub allotted_on: String,
    pub agreement_on: String,
    pub registered_on: String,
    pub cancelled_on: String,
    pub keys_to: String,
    pub gst: i64,
    pub possession_charges: i64,
    pub stamp_duty: i64,
    pub registration: i64,
    pub brokerage_percent: f64,
    pub brokerage_paid_on: String,
    pub forfeited: i64,
    pub log: Vec<Step>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Step {
    pub at: String,
    pub by: String,
    pub what: String,
}

async fn log(cx: &Cx<'_>, id: &str, d: &mut Detail, what: impl Into<String>) -> ApiResult<()> {
    d.log.push(Step {
        at: iso(now_ms()),
        by: cx.email().to_owned(),
        what: what.into(),
    });
    cx.set_detail(MODULE, id, d).await
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Book {
    pub quote: String,
    pub token: Receive,
    pub applicant2: String,
}

/// The partner who owns the buyer now, and the brokerage percent of this sale.
async fn partner_of(
    cx: &Cx<'_>,
    buyer: &RecordView,
    project: &RecordView,
) -> ApiResult<Option<(String, f64)>> {
    let Some(p) = cx.opt("partners", buyer.values.s("partner")).await? else {
        return Ok(None);
    };
    if p.values.s("status") != "approved" {
        return Ok(None);
    }
    let s = Settings::load(cx).await?;
    let since = buyer.values.s("partnerSince");
    if !since.is_empty() && add_days(since, s.lead_days) < today() {
        return Ok(None);
    }
    let percent = if p
        .values
        .get("brokeragePercent")
        .is_some_and(Value::is_number)
    {
        p.values.f("brokeragePercent")
    } else {
        project.values.f("brokeragePercent")
    };
    Ok(Some((p.id, percent)))
}

/// Books the unit of a cost sheet for its buyer with the token paid.
pub async fn book(cx: &Cx<'_>, ask: &Book) -> ApiResult<RecordView> {
    let q = cx.get(quotes::MODULE, &ask.quote).await?;
    match q.values.s("status") {
        "draft" | "approved" | "sent" => {}
        "approval" => {
            return Err(refuse(
                "The discount on this cost sheet waits for an approval.",
            ));
        }
        other => {
            return Err(refuse(format!(
                "This cost sheet is {other}. Make a new one."
            )));
        }
    }
    if q.values.s("validUntil") < today().as_str() {
        return Err(refuse("This cost sheet has expired. Make a new one."));
    }
    let buyer = cx
        .get("buyers", q.values.s("buyer"))
        .await
        .map_err(|_| refuse("Choose the buyer on the cost sheet first."))?;
    let plan = cx
        .get("plans", q.values.s("plan"))
        .await
        .map_err(|_| refuse("Choose a payment plan on the cost sheet first."))?;
    let stages = plans::parse(plan.values.s("stages")).map_err(|e| bad("plan", e))?;
    if ask.token.amount <= 0.0 {
        return Err(bad("amount", "Write down the token received."));
    }
    let unit = cx.get("units", q.values.s("unit")).await?;
    let project = cx.get("projects", unit.values.s("project")).await?;
    let free = match unit.values.s("status") {
        "available" => true,
        "held" => unit.values.s("holdFor") == buyer.id,
        "reserved" => cx.boss,
        _ => false,
    };
    if !free {
        return Err(refuse(format!(
            "Unit {} is {} for somebody else.",
            unit.values.s("number"),
            unit.values.s("status")
        )));
    }
    let detail: QuoteDetail = cx.detail(quotes::MODULE, &q.id).await?;
    // The lock: of two people booking the same unit, only one saves this.
    let claim = values(
        json!({ "status": "booked", "buyer": buyer.id, "heldBy": Value::Null, "holdFor": Value::Null, "holdUntil": Value::Null, "holdNote": Value::Null }),
    );
    let claimed = cx.save("units", &unit, claim).await.map_err(|_| {
        refuse(format!(
            "Unit {} was taken a moment ago.",
            unit.values.s("number")
        ))
    })?;
    match finish(
        cx, ask, &q, &buyer, &plan, &stages, &claimed, &project, &detail,
    )
    .await
    {
        Ok(b) => Ok(b),
        Err(e) => {
            // Back as it was, so it can be sold.
            if let Ok(now) = cx.get("units", &unit.id).await {
                let mut back = unit.values.clone();
                back.retain(|k, _| {
                    [
                        "status",
                        "buyer",
                        "booking",
                        "heldBy",
                        "holdFor",
                        "holdUntil",
                        "holdNote",
                    ]
                    .contains(&k.as_str())
                });
                for k in [
                    "buyer",
                    "booking",
                    "heldBy",
                    "holdFor",
                    "holdUntil",
                    "holdNote",
                ] {
                    back.entry(k.to_owned()).or_insert(Value::Null);
                }
                let _ = cx.save("units", &now, back).await;
            }
            Err(e)
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn finish(
    cx: &Cx<'_>,
    ask: &Book,
    q: &RecordView,
    buyer: &RecordView,
    plan: &RecordView,
    stages: &[plans::Stage],
    unit: &RecordView,
    project: &RecordView,
    qd: &QuoteDetail,
) -> ApiResult<RecordView> {
    let sheet = &qd.sheet;
    let partner = partner_of(cx, buyer, project).await?;
    let total = sheet.agreement_value + sheet.gst + sheet.possession;
    let code = project.values.s("code");
    let mut v = values(json!({
        "number": cx.number("BK", code).await?, "unit": unit.id, "project": project.id, "buyer": buyer.id, "quote": q.id, "plan": plan.id,
        "status": "booked", "bookedOn": today(), "salesBy": cx.email(), "agreementValue": rupees(sheet.agreement_value), "total": rupees(total),
        "collected": 0, "outstanding": 0, "loanStatus": if buyer.values.on("loanNeeded") { "enquiry" } else { "none" },
        "brokerageStatus": "none", "brokerage": 0,
    }));
    if !ask.applicant2.trim().is_empty() {
        v.insert("applicant2".into(), json!(ask.applicant2.trim()));
    }
    let mut d = Detail {
        gst: sheet.gst,
        possession_charges: sheet.possession,
        stamp_duty: sheet.stamp_duty,
        registration: sheet.registration,
        ..Detail::default()
    };
    if let Some((id, percent)) = &partner {
        v.insert("partner".into(), json!(id));
        v.insert(
            "brokerage".into(),
            rupees(share(sheet.agreement_value, *percent)),
        );
        v.insert("brokerageStatus".into(), json!("accrued"));
        d.brokerage_percent = *percent;
    }
    let b = cx.create(MODULE, v).await?;
    log(
        cx,
        &b.id,
        &mut d,
        format!("Booked from cost sheet {}", q.values.s("number")),
    )
    .await?;
    let unit = cx.get("units", &unit.id).await?;
    cx.save("units", &unit, values(json!({ "booking": b.id })))
        .await?;
    let amounts = plans::split(sheet.agreement_value, stages);
    let taxes = plans::split(sheet.gst, stages);
    let base = values(
        json!({ "booking": b.id, "project": project.id, "unit": unit.id, "kind": "installment" }),
    );
    for (i, st) in stages.iter().enumerate() {
        let mut due = base.clone();
        due.extend(values(json!({ "title": st.name, "trigger": st.when, "percent": st.percent, "amount": rupees(amounts[i]), "gst": rupees(taxes[i]) })));
        match st.when.as_str() {
            "booking" => {
                due.insert("dueOn".into(), json!(today()));
            }
            "days" => {
                due.insert("dueOn".into(), json!(add_days(&today(), st.days)));
            }
            "stage" => {
                due.insert("stage".into(), json!(st.stage));
            }
            _ => {}
        }
        cx.create(ledger::DUES, ledger::due(due)).await?;
    }
    for line in sheet.lines.iter().filter(|l| l.part == "possession") {
        let mut due = base.clone();
        due.extend(values(json!({ "title": line.name, "kind": "possession", "trigger": "possession", "amount": rupees(line.amount), "gst": rupees(line.gst) })));
        cx.create(ledger::DUES, ledger::due(due)).await?;
    }
    let mut token = ask.token.clone();
    token.booking.clone_from(&b.id);
    token.lease.clear();
    if token.received_on.is_empty() {
        token.received_on = today();
    }
    ledger::receive(cx, &token).await?;
    cx.save(quotes::MODULE, q, values(json!({ "status": "booked" })))
        .await?;
    let buyer = cx.get("buyers", &buyer.id).await?;
    cx.save("buyers", &buyer, values(json!({ "stage": "booked" })))
        .await?;
    let s = Settings::load(cx).await?;
    let mut l = Letter::new(
        buyer.values.s("email"),
        "booking",
        format!("Booking {} confirmed", b.values.s("number")),
    );
    l.name = buyer.values.s("name").to_owned();
    l.booking.clone_from(&b.id);
    l.from = s.from();
    l = l
        .line(format!(
            "Thank you for booking unit {} in {}.",
            unit.values.s("number"),
            project.values.s("name")
        ))
        .row("Booking", b.values.s("number"))
        .row("Agreement value", cx.money(sheet.agreement_value))
        .row("Payment plan", plan.values.s("name"));
    cx.notify(&l).await?;
    let team = Letter::new(
        &s.team_email,
        "team",
        format!("New booking {}", b.values.s("number")),
    )
    .line(format!(
        "{} booked unit {} in {} for {}.",
        cx.email(),
        unit.values.s("number"),
        project.values.s("name"),
        buyer.values.s("name")
    ));
    cx.notify(&team).await?;
    ledger::settle(cx, &b.id).await
}

/// What a step of a booking needs.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Act {
    pub on: String,
    pub number: String,
    pub reason: String,
    /// What is kept on cancellation, in percent of the agreement value; the project's when left out.
    pub forfeit_percent: Option<f64>,
    pub keys_to: String,
}

fn day(a: &Act) -> ApiResult<String> {
    if a.on.is_empty() {
        return Ok(today());
    }
    if !is_date(&a.on) || a.on > today() {
        return Err(bad("on", "Use a day that has come."));
    }
    Ok(a.on.clone())
}

fn need(status: &str, from: &[&str], step: &str) -> ApiResult<()> {
    if from.contains(&status) {
        Ok(())
    } else {
        Err(refuse(format!(
            "A booking that is {status} cannot be {step}."
        )))
    }
}

async fn tell_buyer(
    cx: &Cx<'_>,
    b: &RecordView,
    kind: &'static str,
    subject: String,
    lines: &[String],
) -> ApiResult<()> {
    let Some(buyer) = cx.opt("buyers", b.values.s("buyer")).await? else {
        return Ok(());
    };
    let s = Settings::load(cx).await?;
    let mut l = Letter::new(buyer.values.s("email"), kind, subject);
    l.name = buyer.values.s("name").to_owned();
    l.booking.clone_from(&b.id);
    l.from = s.from();
    l.lines = lines.to_vec();
    cx.notify(&l).await
}

/// allot, agreement, register, possession, handover, cancel or brokerage-paid.
pub async fn step(cx: &Cx<'_>, id: &str, step: &str, a: &Act) -> ApiResult<RecordView> {
    let b = cx.get(MODULE, id).await?;
    let status = b.values.s("status").to_owned();
    let mut d: Detail = cx.detail(MODULE, id).await?;
    let project = cx.get("projects", b.values.s("project")).await?;
    let code = project.values.s("code").to_owned();
    let (set, said): (Values, String) = match step {
        "allot" => {
            need(&status, &["booked"], "allotted")?;
            d.allotted_on = day(a)?;
            let n = cx.number("AL", &code).await?;
            tell_buyer(
                cx,
                &b,
                "allotment",
                format!("Allotment letter {n}"),
                &[format!(
                    "Unit for booking {} is allotted to you under allotment {n}.",
                    b.values.s("number")
                )],
            )
            .await?;
            (
                values(json!({ "status": "allotted", "allotmentNumber": n })),
                "Allotted".into(),
            )
        }
        "agreement" => {
            need(&status, &["allotted"], "signed")?;
            d.agreement_on = day(a)?;
            (
                values(json!({ "status": "agreement" })),
                "Agreement signed".into(),
            )
        }
        "register" => {
            need(&status, &["agreement"], "registered")?;
            if a.number.trim().is_empty() {
                return Err(bad("number", "Write the sale deed number."));
            }
            d.registered_on = day(a)?;
            let unit = cx.get("units", b.values.s("unit")).await?;
            cx.save("units", &unit, values(json!({ "status": "sold" })))
                .await?;
            (
                values(json!({ "status": "registered", "registrationNumber": a.number.trim() })),
                format!("Sale deed {} registered", a.number.trim()),
            )
        }
        "possession" => {
            need(&status, &["agreement", "registered"], "offered possession")?;
            let s = Settings::load(cx).await?;
            let waiting = cx.find(ledger::DUES, doc! { "values.booking": id, "values.trigger": "possession", "values.status": "upcoming", "values.demandNumber": { "$in": [mongodb::bson::Bson::Null, ""] } }, doc! {}).await?;
            for due in &waiting {
                ledger::demand(cx, due, &s).await?;
            }
            tell_buyer(cx, &b, "possession", format!("Possession of your home, booking {}", b.values.s("number")), &[
                "Your home is ready. We have sent the demands that fall due at possession; once they are paid and the inspection is done, we hand over the keys.".to_owned(),
            ]).await?;
            (
                values(json!({ "status": "possession", "possessionOn": day(a)? })),
                "Possession offered".into(),
            )
        }
        "handover" => {
            need(&status, &["possession"], "handed over")?;
            let open = cx.find(ledger::DUES, doc! { "values.booking": id, "values.status": { "$in": ["upcoming", "due", "partly-paid"] } }, doc! {}).await?;
            let left: i64 = open.iter().map(|x| x.values.paise("balance")).sum();
            if left > 0 {
                return Err(refuse(format!("{} is still to be paid.", cx.money(left))));
            }
            let snags = cx.find("snags", doc! { "values.unit": b.values.s("unit"), "values.status": { "$in": ["open", "fixing", "fixed"] } }, doc! {}).await?;
            if !snags.is_empty() {
                return Err(refuse(format!(
                    "{} snags are not fixed and checked yet.",
                    snags.len()
                )));
            }
            if a.keys_to.trim().is_empty() {
                return Err(bad("keysTo", "Who took the keys?"));
            }
            d.keys_to = a.keys_to.trim().to_owned();
            let unit = cx.get("units", b.values.s("unit")).await?;
            cx.save("units", &unit, values(json!({ "status": "handed-over" })))
                .await?;
            tell_buyer(
                cx,
                &b,
                "possession",
                format!("Welcome home, booking {}", b.values.s("number")),
                &["The keys are handed over. Welcome home.".to_owned()],
            )
            .await?;
            (
                values(json!({ "status": "handed-over", "handedOverOn": day(a)? })),
                format!("Keys given to {}", d.keys_to),
            )
        }
        "cancel" => return cancel(cx, &b, &project, d, a).await,
        "brokerage-paid" => {
            cx.boss_only("mark brokerage paid")?;
            if b.values.s("brokerageStatus") != "due" {
                return Err(refuse("No brokerage is due on this booking."));
            }
            d.brokerage_paid_on = day(a)?;
            (
                values(json!({ "brokerageStatus": "paid" })),
                "Brokerage paid".into(),
            )
        }
        _ => return Err(ApiError::not_found("No such step.")),
    };
    let saved = cx.save(MODULE, &b, set).await?;
    log(cx, id, &mut d, said).await?;
    Ok(saved)
}

async fn cancel(
    cx: &Cx<'_>,
    b: &RecordView,
    project: &RecordView,
    mut d: Detail,
    a: &Act,
) -> ApiResult<RecordView> {
    cx.boss_only("cancel a booking")?;
    need(
        b.values.s("status"),
        &[
            "booked",
            "allotted",
            "agreement",
            "registered",
            "possession",
        ],
        "cancelled",
    )?;
    if a.reason.trim().is_empty() {
        return Err(bad("reason", "Say why it is cancelled."));
    }
    let percent = a
        .forfeit_percent
        .unwrap_or_else(|| project.values.f("forfeitPercent"));
    if !(0.0..=100.0).contains(&percent) {
        return Err(bad("forfeitPercent", "Use a percent from 0 to 100."));
    }
    let collected = b.values.paise("collected");
    d.forfeited = share(b.values.paise("agreementValue"), percent).min(collected);
    d.cancelled_on = today();
    cx.set_detail(MODULE, &b.id, &d).await?;
    for due in cx.find(ledger::DUES, doc! { "values.booking": &b.id, "values.status": { "$in": ["upcoming", "due", "partly-paid"] } }, doc! {}).await? {
        cx.save(ledger::DUES, &due, values(json!({ "status": "cancelled", "balance": 0 }))).await?;
    }
    let unit = cx.get("units", b.values.s("unit")).await?;
    cx.save(
        "units",
        &unit,
        values(json!({ "status": "available", "buyer": Value::Null, "booking": Value::Null })),
    )
    .await?;
    let brokerage = if b.values.s("brokerageStatus") == "paid" {
        "paid"
    } else if b.values.s("partner").is_empty() {
        "none"
    } else {
        "cancelled"
    };
    let set = values(
        json!({ "status": "cancelled", "cancelReason": a.reason.trim(), "brokerageStatus": brokerage, "outstanding": 0 }),
    );
    let saved = cx.save(MODULE, b, set).await?;
    if let Some(buyer) = cx.opt("buyers", b.values.s("buyer")).await? {
        cx.save(
            "buyers",
            &buyer,
            values(json!({ "stage": "lost", "lostReason": "cancelled" })),
        )
        .await?;
    }
    let said = format!(
        "Cancelled: {}. Kept {}",
        a.reason.trim(),
        cx.money(d.forfeited)
    );
    log(cx, &b.id, &mut d, said).await?;
    tell_buyer(cx, b, "cancellation", format!("Booking {} cancelled", b.values.s("number")), &[format!(
        "Your booking is cancelled. Of the {} paid, {} is kept as the agreement allows; we will return the rest.",
        cx.money(collected),
        cx.money(d.forfeited)
    )])
    .await?;
    ledger::settle(cx, &saved.id).await
}

/// Everything about a booking, for its page.
pub async fn full(cx: &Cx<'_>, id: &str) -> ApiResult<Value> {
    let b = cx.get(MODULE, id).await?;
    let d: Detail = cx.detail(MODULE, id).await?;
    let dues = cx
        .find(
            ledger::DUES,
            doc! { "values.booking": id },
            doc! { "createdAt": 1, "_id": 1 },
        )
        .await?;
    let receipts = cx
        .find(
            ledger::RECEIPTS,
            doc! { "values.booking": id },
            doc! { "values.receivedOn": 1, "createdAt": 1 },
        )
        .await?;
    let snags = cx
        .find(
            "snags",
            doc! { "values.unit": b.values.s("unit") },
            doc! { "createdAt": -1 },
        )
        .await?;
    let names = |r: Option<RecordView>, field: &str| {
        r.map(|x| json!({ "id": x.id, "name": x.values.s(field), "email": x.values.s("email"), "phone": x.values.s("phone") }))
    };
    let unit = cx.opt("units", b.values.s("unit")).await?;
    let project = cx.opt("projects", b.values.s("project")).await?;
    Ok(json!({
        "record": b, "detail": d,
        "unit": names(unit, "number"), "project": names(project, "name"),
        "buyer": names(cx.opt("buyers", b.values.s("buyer")).await?, "name"),
        "partner": names(cx.opt("partners", b.values.s("partner")).await?, "name"),
        "plan": names(cx.opt("plans", b.values.s("plan")).await?, "name"),
        "dues": dues, "receipts": receipts, "snags": snags,
    }))
}

/// The allotment letter as a PDF.
pub async fn allotment_pdf(cx: &Cx<'_>, id: &str) -> ApiResult<(String, Vec<u8>)> {
    let b = cx.get(MODULE, id).await?;
    let n = b.values.s("allotmentNumber").to_owned();
    if n.is_empty() {
        return Err(refuse("This booking is not allotted yet."));
    }
    let d: Detail = cx.detail(MODULE, id).await?;
    let s = Settings::load(cx).await?;
    let unit = cx.get("units", b.values.s("unit")).await?;
    let project = cx.get("projects", b.values.s("project")).await?;
    let buyer = cx.get("buyers", b.values.s("buyer")).await?;
    let mut doc = Pdf::new();
    let u = &unit.values;
    let area = crate::pricing::area(&project.values, u);
    let lines = [
        (s.company.clone(), true, 16.0),
        (s.address.clone(), false, 10.0),
        (format!("Allotment letter {n}"), true, 13.0),
        (format!("Date: {}", d.allotted_on), false, 11.0),
        (format!("To {}", buyer.values.s("name")), false, 11.0),
        (if b.values.s("applicant2").is_empty() { String::new() } else { format!("and {}", b.values.s("applicant2")) }, false, 11.0),
        (String::new(), false, 6.0),
        (format!(
            "We are pleased to allot you unit {} on floor {} of {}{}, {} sq ft, in {} (RERA {}), under booking {}.",
            u.s("number"), u.int("floor"),
            if u.s("tower").is_empty() { String::new() } else { format!("tower {} of ", u.s("tower")) },
            project.values.s("name"), area, project.values.s("city"), project.values.s("reraNumber"), b.values.s("number")
        ), false, 11.0),
        (format!("The agreement value is {}, plus GST of {} and the charges at possession of {}.", cx.money(b.values.paise("agreementValue")), cx.money(d.gst), cx.money(d.possession_charges)), false, 11.0),
        ("Payments follow the payment plan you chose; we send a demand letter before each one falls due.".to_owned(), false, 11.0),
        (String::new(), false, 6.0),
        (s.from(), true, 11.0),
    ];
    for (text, bold, size) in lines {
        if text.is_empty() {
            doc.down(size);
            continue;
        }
        or_print(doc.line(&text, bold, size), "allotment letter")?;
    }
    let bytes = or_print(doc.finish(&n, ""), "allotment letter")?;
    Ok((format!("{n}.pdf"), bytes))
}

/// The home loans being worked on, for the bank desk.
pub async fn loans(cx: &Cx<'_>) -> ApiResult<Value> {
    let list = cx
        .find(MODULE, doc! { "values.loanStatus": { "$nin": ["none", mongodb::bson::Bson::Null] }, "values.status": { "$ne": "cancelled" } }, doc! { "values.bookedOn": -1 })
        .await?;
    let mut rows = Vec::new();
    for b in &list {
        let v = &b.values;
        let buyer = cx
            .opt("buyers", v.s("buyer"))
            .await?
            .map(|x| x.values.s("name").to_owned())
            .unwrap_or_default();
        let unit = cx
            .opt("units", v.s("unit"))
            .await?
            .map(|x| x.values.s("number").to_owned())
            .unwrap_or_default();
        rows.push(json!({
            "id": b.id, "version": b.version, "number": v.s("number"), "buyer": buyer, "unit": unit, "loanStatus": v.s("loanStatus"), "loanBank": v.s("loanBank"),
            "loanAmount": v.f("loanAmount"), "loanDisbursed": v.f("loanDisbursed"), "loanReference": v.s("loanReference"), "loanContact": v.s("loanContact"),
            "agreementValue": v.f("agreementValue"), "outstanding": v.f("outstanding"),
        }));
    }
    Ok(json!({ "rows": rows }))
}

/// Homes on their way to the keys, and what holds each up.
pub async fn handovers(cx: &Cx<'_>, project: &str) -> ApiResult<Value> {
    let mut f = doc! { "values.status": { "$in": ["agreement", "registered", "possession", "handed-over"] } };
    if !project.is_empty() {
        f.insert("values.project", project);
    }
    let list = cx.find(MODULE, f, doc! { "values.number": 1 }).await?;
    let mut rows = Vec::new();
    for b in &list {
        let v = &b.values;
        let open = cx.find(ledger::DUES, doc! { "values.booking": &b.id, "values.status": { "$in": ["upcoming", "due", "partly-paid"] } }, doc! {}).await?;
        let left: i64 = open.iter().map(|x| x.values.paise("balance")).sum();
        let snags = cx.find("snags", doc! { "values.unit": v.s("unit"), "values.status": { "$in": ["open", "fixing", "fixed"] } }, doc! {}).await?;
        let mut blockers = Vec::new();
        if left > 0 {
            blockers.push(format!("{} to pay", cx.money(left)));
        }
        if !snags.is_empty() {
            blockers.push(format!("{} snags open", snags.len()));
        }
        if v.s("status") != "possession" && v.s("status") != "handed-over" {
            blockers.push("possession not offered".to_owned());
        }
        let buyer = cx
            .opt("buyers", v.s("buyer"))
            .await?
            .map(|x| x.values.s("name").to_owned())
            .unwrap_or_default();
        let unit = cx
            .opt("units", v.s("unit"))
            .await?
            .map(|x| x.values.s("number").to_owned())
            .unwrap_or_default();
        rows.push(json!({
            "id": b.id, "number": v.s("number"), "status": v.s("status"), "buyer": buyer, "unit": unit, "left": rupees(left), "snags": snags.len(),
            "possessionOn": v.s("possessionOn"), "handedOverOn": v.s("handedOverOn"), "ready": blockers.is_empty() && v.s("status") == "possession", "blockers": blockers,
        }));
    }
    Ok(json!({ "rows": rows }))
}
