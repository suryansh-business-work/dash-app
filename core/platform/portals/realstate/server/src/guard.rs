//! Rules for the records people edit on the generic pages, over MCP and in workflows. What decides money or who owns
//! a unit is never typed: a unit's status and hold, and a booking's figures, keep what the portal's actions set.

use crate::kit::{Cx, Read, Values, bad, refuse, rupees, today};
use crate::pricing::Base;
use crate::settings::Settings;
use crate::{plans, stock};
use mongodb::bson::doc;
use portal_engine::calendar::add_days;
use portal_engine::error::ApiResult;
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::records::{Actor, Records};
use portal_engine::tenancy;
use serde_json::{Value, json};

/// A unit's fields only the inventory actions set.
const UNIT_LOCKED: [&str; 7] = [
    "status",
    "heldBy",
    "holdFor",
    "holdUntil",
    "holdNote",
    "buyer",
    "booking",
];
/// A booking's fields people may change by hand: the home loan, the co-applicant, documents and notes.
const BOOKING_OPEN: [&str; 8] = [
    "loanStatus",
    "loanBank",
    "loanAmount",
    "loanReference",
    "loanContact",
    "applicant2",
    "documents",
    "notes",
];

async fn is_boss(records: &Records, draft: &Draft) -> ApiResult<bool> {
    if matches!(draft.via, Via::Reaction | Via::Mcp) {
        return Ok(true);
    }
    let members = tenancy::members(&records.db, &draft.org).await?;
    Ok(!members
        .iter()
        .any(|m| m.email == draft.actor && m.role == "member"))
}

fn keep(draft: &mut Draft, keys: &[&str]) {
    let Some(current) = draft.current.clone() else {
        for k in keys {
            draft.values.remove(*k);
        }
        return;
    };
    for k in keys {
        match current.values.get(*k) {
            Some(v) => draft.values.insert((*k).to_owned(), v.clone()),
            None => draft.values.remove(*k),
        };
    }
}

fn whole_in(v: &Values, field: &str, least: f64, most: f64) -> ApiResult<()> {
    match v.get(field).and_then(Value::as_f64) {
        Some(n) if n < least || n > most => {
            Err(bad(field, format!("Use a number from {least} to {most}.")))
        }
        _ => Ok(()),
    }
}

pub async fn check(records: &Records, draft: &mut Draft) -> ApiResult<()> {
    let boss = is_boss(records, draft).await?;
    let org = draft.org.clone();
    let cx = Cx {
        r: records,
        org: &org,
        who: Actor::person(&draft.actor),
        boss,
    };
    if draft.kind == WriteKind::Delete {
        return deleting(&cx, draft);
    }
    if draft.kind == WriteKind::Restore {
        return Ok(());
    }
    match draft.module.as_str() {
        "units" => unit(&cx, draft).await,
        "buyers" => buyer(&cx, draft).await,
        "visits" => visit(&cx, draft).await,
        "charges" => {
            let v = &draft.values;
            whole_in(v, "gstPercent", 0.0, 28.0)?;
            whole_in(v, "amount", 0.0, 1e12)?;
            if v.s("basis") == "percent" {
                whole_in(v, "amount", 0.0, 100.0)?;
            }
            Ok(())
        }
        "plans" => {
            let stages = plans::parse(draft.text("stages")).map_err(|e| bad("stages", e))?;
            draft
                .values
                .insert("stages".into(), json!(plans::tidy(&stages)));
            whole_in(&draft.values, "discountPercent", 0.0, 50.0)
        }
        "partners" => partner(&cx, draft),
        "bookings" => booking(draft),
        "projects" => {
            let v = &draft.values;
            for f in [
                "escrowPercent",
                "gstPercent",
                "stampDutyPercent",
                "registrationPercent",
                "forfeitPercent",
                "latePercent",
                "brokeragePercent",
                "brokerageAfterPercent",
            ] {
                whole_in(v, f, 0.0, 100.0)?;
            }
            Ok(())
        }
        "land" => {
            let v = &draft.values;
            if v.paise("paid") > v.paise("price") && v.paise("price") > 0 {
                return Err(bad("paid", "More than the price."));
            }
            whole_in(v, "ownerShare", 0.0, 100.0)
        }
        "works" => work(&cx, draft).await,
        "purchases" => purchase(&cx, draft).await,
        "leases" => lease(&cx, draft).await,
        "snags" => snag(&cx, draft).await,
        _ => Ok(()),
    }
}

fn deleting(cx: &Cx<'_>, draft: &Draft) -> ApiResult<()> {
    let Some(current) = &draft.current else {
        return Ok(());
    };
    match draft.module.as_str() {
        "units" if !matches!(current.values.s("status"), "available" | "blocked") => Err(refuse(
            "Only a unit that is available or not for sale can be deleted. Release or cancel it first.",
        )),
        "bookings" => Err(refuse(
            "A booking is never deleted. Cancel it from the booking page.",
        )),
        "partners" if !cx.boss => Err(portal_engine::error::ApiError::forbidden(
            "Only owners and admins can remove a channel partner.",
        )),
        _ => Ok(()),
    }
}

async fn unit(cx: &Cx<'_>, draft: &mut Draft) -> ApiResult<()> {
    if draft.kind == WriteKind::Create {
        let status = draft.text("status");
        if !matches!(status, "" | "available" | "blocked") {
            return Err(bad(
                "status",
                "A new unit is available or not for sale; the inventory actions do the rest.",
            ));
        }
        keep(draft, &UNIT_LOCKED[1..]);
    } else {
        keep(draft, &UNIT_LOCKED);
    }
    let v = &draft.values;
    whole_in(v, "floor", -10.0, 300.0)?;
    for f in [
        "carpetArea",
        "builtUpArea",
        "superArea",
        "plotArea",
        "parking",
    ] {
        whole_in(v, f, 0.0, 10_000_000.0)?;
    }
    let project = cx.get("projects", v.s("project")).await?;
    let towers = project.values.list("towers");
    if !towers.is_empty() && !towers.iter().any(|t| t == v.s("tower")) {
        return Err(bad(
            "tower",
            format!("Use one of the project's towers: {}.", towers.join(", ")),
        ));
    }
    let price = Base::of(&project.values, v).price();
    draft.values.insert("price".into(), rupees(price));
    Ok(())
}

async fn buyer(cx: &Cx<'_>, draft: &mut Draft) -> ApiResult<()> {
    let me = draft
        .current
        .as_ref()
        .map(|c| c.id.clone())
        .unwrap_or_default();
    for (field, what) in [("phone", "phone number"), ("email", "email")] {
        let given = draft.text(field).trim().to_owned();
        if given.is_empty() || given == draft.was(field) {
            continue;
        }
        let same = cx
            .find(
                "buyers",
                doc! { format!("values.{field}"): &given, "_id": { "$ne": &me } },
                doc! {},
            )
            .await?;
        if let Some(other) = same.first() {
            return Err(refuse(format!(
                "{} already has this {what}. Open that buyer instead.",
                other.values.s("name")
            )));
        }
    }
    let partner = draft.text("partner").to_owned();
    let was = draft.was("partner").to_owned();
    if partner == was {
        keep(draft, &["partnerSince"]);
        return Ok(());
    }
    if !partner.is_empty() {
        let p = cx.get("partners", &partner).await?;
        if p.values.s("status") != "approved" {
            return Err(bad("partner", "This channel partner is not approved yet."));
        }
    }
    let since = draft
        .current
        .as_ref()
        .map(|c| c.values.s("partnerSince").to_owned())
        .unwrap_or_default();
    if !was.is_empty() && !since.is_empty() {
        let s = Settings::load(cx).await?;
        let until = add_days(&since, s.lead_days);
        if until.as_str() > today().as_str() && !cx.boss {
            let owner = cx
                .opt("partners", &was)
                .await?
                .map(|p| p.values.s("name").to_owned())
                .unwrap_or_default();
            return Err(refuse(format!(
                "{owner} registered this buyer and keeps them until {until}. Owners and admins can change it."
            )));
        }
    }
    if partner.is_empty() {
        draft.values.insert("partnerSince".into(), Value::Null);
    } else {
        draft.values.insert("partnerSince".into(), json!(today()));
        if draft.text("origin").is_empty() {
            draft
                .values
                .insert("origin".into(), json!("channel-partner"));
        }
    }
    Ok(())
}

async fn visit(cx: &Cx<'_>, draft: &mut Draft) -> ApiResult<()> {
    let Some(buyer) = cx.opt("buyers", draft.text("buyer")).await? else {
        return Ok(());
    };
    if draft.text("partner").is_empty() && !buyer.values.s("partner").is_empty() {
        draft
            .values
            .insert("partner".into(), json!(buyer.values.s("partner")));
    }
    if draft.text("status") == "done" && matches!(buyer.values.s("stage"), "new" | "contacted") {
        let set = crate::kit::values(json!({ "stage": "site-visit" }));
        cx.save("buyers", &buyer, set).await?;
    }
    Ok(())
}

fn partner(cx: &Cx<'_>, draft: &mut Draft) -> ApiResult<()> {
    let status = draft.text("status").to_owned();
    let was = if draft.current.is_some() {
        draft.was("status").to_owned()
    } else {
        "applied".to_owned()
    };
    if status != was {
        cx.boss_only("approve or suspend a channel partner")?;
        if status == "approved" {
            draft.values.insert("approvedBy".into(), json!(cx.email()));
            draft.values.insert("approvedOn".into(), json!(today()));
        }
    } else {
        keep(draft, &["approvedBy", "approvedOn"]);
    }
    whole_in(&draft.values, "brokeragePercent", 0.0, 20.0)
}

fn booking(draft: &mut Draft) -> ApiResult<()> {
    if draft.kind == WriteKind::Create {
        return Err(refuse(
            "A booking is made from a cost sheet, on the Bookings page.",
        ));
    }
    let locked: Vec<String> = draft
        .current
        .as_ref()
        .map(|c| {
            c.values
                .keys()
                .chain(draft.values.keys())
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let locked: Vec<&str> = locked
        .iter()
        .map(String::as_str)
        .filter(|k| !BOOKING_OPEN.contains(k))
        .collect();
    keep(draft, &locked);
    let v = &draft.values;
    if v.paise("loanAmount") > v.paise("agreementValue") + v.paise("total") {
        return Err(bad("loanAmount", "More than the home costs."));
    }
    Ok(())
}

async fn work(cx: &Cx<'_>, draft: &mut Draft) -> ApiResult<()> {
    let v = &mut draft.values;
    whole_in(v, "quantity", 0.0, 1e12)?;
    whole_in(v, "done", 0.0, 1e12)?;
    whole_in(v, "progress", 0.0, 100.0)?;
    let project = cx.get("projects", v.s("project")).await?;
    let towers = project.values.list("towers");
    if !v.s("tower").is_empty() && !towers.is_empty() && !towers.iter().any(|t| t == v.s("tower")) {
        return Err(bad(
            "tower",
            format!("Use one of the project's towers: {}.", towers.join(", ")),
        ));
    }
    if v.f("quantity") > 0.0 {
        let amount = crate::kit::paise_of(v.f("quantity") * v.f("rate"));
        v.insert("amount".into(), rupees(amount));
        if v.get("done").is_some_and(|d| !d.is_null()) {
            let p = (v.f("done") / v.f("quantity") * 100.0).min(100.0);
            v.insert("progress".into(), json!((p * 10.0).round() / 10.0));
        }
    }
    if matches!(v.s("status"), "completed" | "certified") {
        v.insert("progress".into(), json!(100));
        if v.s("actualEnd").is_empty() {
            v.insert("actualEnd".into(), json!(today()));
        }
    }
    Ok(())
}

async fn purchase(cx: &Cx<'_>, draft: &mut Draft) -> ApiResult<()> {
    let kind = draft.text("kind").to_owned();
    let items = stock::parse(draft.text("items"), kind == "order").map_err(|e| bad("items", e))?;
    draft
        .values
        .insert("items".into(), json!(stock::tidy(&items)));
    let (amount, gst) = stock::sums(&items);
    for (k, n) in [("amount", amount), ("gst", gst), ("total", amount + gst)] {
        draft.values.insert(k.into(), rupees(n));
    }
    if draft.text("date").is_empty() {
        draft.values.insert("date".into(), json!(today()));
    }
    if draft.text("number").is_empty() {
        let prefix = match kind.as_str() {
            "receipt" => "GRN",
            "issue" => "MIN",
            "return" => "RTN",
            _ => "PO",
        };
        draft
            .values
            .insert("number".into(), json!(cx.number(prefix, "").await?));
    }
    let status = draft.text("status").to_owned();
    if kind != "order" {
        if status != "cancelled" {
            draft.values.insert("status".into(), json!("done"));
        }
        if matches!(kind.as_str(), "receipt" | "return") {
            let order = cx
                .get("purchases", draft.text("order"))
                .await
                .map_err(|_| bad("order", "Choose the purchase order."))?;
            if order.values.s("kind") != "order"
                || !matches!(
                    order.values.s("status"),
                    "approved" | "part-received" | "received"
                )
            {
                return Err(bad("order", "Choose an approved purchase order."));
            }
            draft
                .values
                .insert("vendor".into(), json!(order.values.s("vendor")));
        }
        if kind == "issue" && status != "cancelled" && draft.kind == WriteKind::Create {
            let here = stock::on_hand(cx, draft.text("project")).await?;
            for i in &items {
                let has = here.get(&i.material).copied().unwrap_or(0.0);
                if i.quantity > has + 1e-9 {
                    return Err(bad(
                        "items",
                        format!("Only {has} {} of {} at this site.", i.measure, i.material),
                    ));
                }
            }
        }
        return Ok(());
    }
    if status == draft.was("status") || draft.current.is_none() && status == "draft" {
        return Ok(());
    }
    let s = Settings::load(cx).await?;
    let big = crate::kit::paise_of(s.po_limit) < amount + gst;
    match status.as_str() {
        "approved" if big => {
            cx.boss_only("approve a purchase order above the limit in the settings")?
        }
        "approved" => {}
        "part-received" | "received" => {
            return Err(bad("status", "Goods received set this by themselves."));
        }
        _ => return Ok(()),
    }
    draft.values.insert("approvedBy".into(), json!(cx.email()));
    Ok(())
}

async fn lease(cx: &Cx<'_>, draft: &mut Draft) -> ApiResult<()> {
    let v = &draft.values;
    if v.s("end") <= v.s("start") {
        return Err(bad("end", "Use a day after the start."));
    }
    whole_in(v, "dueDay", 1.0, 28.0)?;
    whole_in(v, "escalation", 0.0, 100.0)?;
    let unit = cx.get("units", v.s("unit")).await?;
    let me = draft
        .current
        .as_ref()
        .map(|c| c.id.clone())
        .unwrap_or_default();
    if matches!(v.s("status"), "active" | "notice") {
        let others = cx
            .find("leases", doc! { "values.unit": &unit.id, "values.status": { "$in": ["active", "notice"] }, "_id": { "$ne": &me } }, doc! {})
            .await?;
        if let Some(o) = others.first() {
            return Err(refuse(format!(
                "{} already rents this unit.",
                o.values.s("tenant")
            )));
        }
    }
    draft
        .values
        .insert("project".into(), json!(unit.values.s("project")));
    Ok(())
}

async fn snag(cx: &Cx<'_>, draft: &mut Draft) -> ApiResult<()> {
    let unit = cx.get("units", draft.text("unit")).await?;
    draft
        .values
        .insert("project".into(), json!(unit.values.s("project")));
    if draft.text("booking").is_empty() && !unit.values.s("booking").is_empty() {
        draft
            .values
            .insert("booking".into(), json!(unit.values.s("booking")));
    }
    Ok(())
}
