//! Money owed and money received. A due is demanded with a letter, reminded, and paid by receipts that are set against
//! the oldest dues first; what is left waits as an advance for the next ones. A bounced cheque gives its money back to
//! the dues it paid. A booking's totals and its partner's brokerage follow from its receipts.

use crate::kit::{Cx, Letter, Read, Values, bad, refuse, rupees, share, today, values};
use crate::settings::Settings;
use mongodb::bson::{Document, doc};
use portal_engine::calendar::{add_days, calendar_days};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::pdf::{Column, Pdf, Row, or_print};
use portal_engine::records::RecordView;
use portal_engine::values::is_date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const DUES: &str = "dues";
pub const RECEIPTS: &str = "receipts";
const OPEN: [&str; 3] = ["upcoming", "due", "partly-paid"];
const MODES: [&str; 9] = [
    "cheque", "neft", "rtgs", "imps", "upi", "dd", "cash", "card", "loan",
];

/// Where a due stands from what was paid and whether it was asked for.
pub fn status_of(v: &Values) -> &'static str {
    match v.s("status") {
        "waived" => return "waived",
        "cancelled" => return "cancelled",
        _ => {}
    }
    let (total, paid) = (v.paise("total"), v.paise("paid"));
    if total > 0 && paid >= total {
        return "paid";
    }
    let due_on = v.s("dueOn");
    let asked =
        !v.s("demandNumber").is_empty() || (!due_on.is_empty() && due_on <= today().as_str());
    match (asked, paid > 0) {
        (true, true) => "partly-paid",
        (true, false) => "due",
        _ => "upcoming",
    }
}

/// A new due's values with its total, balance and status.
pub fn due(mut v: Values) -> Values {
    let total = v.paise("amount") + v.paise("gst");
    v.insert("total".into(), rupees(total));
    v.insert("paid".into(), rupees(0));
    v.insert("balance".into(), rupees(total));
    v.insert("reminders".into(), json!(0));
    v.insert("status".into(), json!(status_of(&v)));
    v
}

/// The due with `paid` paise paid.
async fn pay(cx: &Cx<'_>, d: &RecordView, paid: i64) -> ApiResult<RecordView> {
    let mut v = d.values.clone();
    v.insert("paid".into(), rupees(paid));
    v.insert("balance".into(), rupees((v.paise("total") - paid).max(0)));
    let status = status_of(&v);
    v.insert("status".into(), json!(status));
    cx.save(DUES, d, v).await
}

/// Whom a due is owed by: (email, name, booking id).
async fn payer(cx: &Cx<'_>, d: &Values) -> ApiResult<(String, String, String)> {
    if let Some(b) = cx.opt("bookings", d.s("booking")).await? {
        let buyer = cx.opt("buyers", b.values.s("buyer")).await?;
        let (email, name) = buyer
            .map(|x| {
                (
                    x.values.s("email").to_owned(),
                    x.values.s("name").to_owned(),
                )
            })
            .unwrap_or_default();
        return Ok((email, name, b.id));
    }
    if let Some(l) = cx.opt("leases", d.s("lease")).await? {
        return Ok((
            l.values.s("tenantEmail").to_owned(),
            l.values.s("tenant").to_owned(),
            String::new(),
        ));
    }
    Ok(Default::default())
}

async fn code_of(cx: &Cx<'_>, project: &str) -> ApiResult<String> {
    Ok(cx
        .opt("projects", project)
        .await?
        .map(|p| p.values.s("code").to_owned())
        .unwrap_or_default())
}

/// Asks for a due with a demand letter: it is due `demand_days` from today unless it already had a day.
pub async fn demand(cx: &Cx<'_>, d: &RecordView, s: &Settings) -> ApiResult<RecordView> {
    if !OPEN.contains(&d.values.s("status")) {
        return Err(refuse("This due is paid, waived or cancelled."));
    }
    if !d.values.s("demandNumber").is_empty() {
        return Err(refuse("This due was already demanded."));
    }
    let mut v = d.values.clone();
    let code = code_of(cx, v.s("project")).await?;
    let fixed = matches!(v.s("trigger"), "days" | "date" | "booking") && !v.s("dueOn").is_empty();
    if !fixed {
        v.insert("dueOn".into(), json!(add_days(&today(), s.demand_days)));
    }
    v.insert("demandNumber".into(), json!(cx.number("DL", &code).await?));
    v.insert("demandedOn".into(), json!(today()));
    let status = status_of(&v);
    v.insert("status".into(), json!(status));
    let saved = cx.save(DUES, d, v).await?;
    let (email, name, booking) = payer(cx, &saved.values).await?;
    let sv = &saved.values;
    let mut l = Letter::new(
        &email,
        if sv.s("kind") == "rent" {
            "rent"
        } else {
            "demand"
        },
        format!("Payment due: {}", sv.s("title")),
    );
    l.name = name;
    l.booking.clone_from(&booking);
    l.from = s.from();
    l = l
        .line(format!(
            "Demand letter {}: please pay {} by {}.",
            sv.s("demandNumber"),
            cx.money(sv.paise("balance")),
            sv.s("dueOn")
        ))
        .row("For", sv.s("title"))
        .row("Amount", cx.money(sv.paise("amount")))
        .row(
            "GST",
            if sv.paise("gst") > 0 {
                cx.money(sv.paise("gst"))
            } else {
                String::new()
            },
        )
        .row(
            "Already paid",
            if sv.paise("paid") > 0 {
                cx.money(sv.paise("paid"))
            } else {
                String::new()
            },
        )
        .row("To pay", cx.money(sv.paise("balance")))
        .row("Due on", sv.s("dueOn"));
    cx.notify(&l).await?;
    if !booking.is_empty() {
        settle(cx, &booking).await?;
    }
    Ok(saved)
}

/// Waives what is left of a due.
pub async fn waive(cx: &Cx<'_>, id: &str, reason: &str) -> ApiResult<RecordView> {
    cx.boss_only("waive a due")?;
    let d = cx.get(DUES, id).await?;
    if !OPEN.contains(&d.values.s("status")) {
        return Err(refuse("This due is paid, waived or cancelled."));
    }
    if reason.trim().is_empty() {
        return Err(bad("reason", "Say why it is waived."));
    }
    let set = values(json!({ "status": "waived", "balance": 0, "note": reason.trim() }));
    let saved = cx.save(DUES, &d, set).await?;
    if !saved.values.s("booking").is_empty() {
        settle(cx, saved.values.s("booking")).await?;
    }
    Ok(saved)
}

/// Money received.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Receive {
    pub booking: String,
    pub lease: String,
    pub amount: f64,
    pub tds: f64,
    pub received_on: String,
    pub mode: String,
    pub reference: String,
    pub bank: String,
    pub account: String,
    pub note: String,
}

/// How a receipt was set against dues.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Spread {
    pub parts: Vec<(String, i64)>,
    /// What waits for the next dues.
    pub left: i64,
}

/// Sets `amount` paise against the open dues of a booking or lease: demanded ones by their day, then the next ones.
async fn spread(cx: &Cx<'_>, field: &str, owner: &str, amount: i64) -> ApiResult<Spread> {
    let open = cx
        .find(
            DUES,
            doc! { format!("values.{field}"): owner, "values.status": { "$in": OPEN.to_vec() } },
            doc! { "createdAt": 1, "_id": 1 },
        )
        .await?;
    let (mut asked, mut later): (Vec<RecordView>, Vec<RecordView>) = open
        .into_iter()
        .partition(|d| d.values.s("status") != "upcoming");
    asked.sort_by(|a, b| a.values.s("dueOn").cmp(b.values.s("dueOn")));
    later.sort_by_key(|d| {
        (
            d.values.s("dueOn").is_empty(),
            d.values.s("dueOn").to_owned(),
        )
    });
    let mut out = Spread {
        parts: Vec::new(),
        left: amount,
    };
    for d in asked.iter().chain(&later) {
        if out.left == 0 {
            break;
        }
        let take = out.left.min(d.values.paise("balance"));
        if take <= 0 {
            continue;
        }
        pay(cx, d, d.values.paise("paid") + take).await?;
        out.parts.push((d.id.clone(), take));
        out.left -= take;
    }
    Ok(out)
}

/// Writes down money received, sets it against the dues and sends a receipt.
pub async fn receive(cx: &Cx<'_>, r: &Receive) -> ApiResult<RecordView> {
    let (field, owner) = match (r.booking.is_empty(), r.lease.is_empty()) {
        (false, true) => ("booking", r.booking.as_str()),
        (true, false) => ("lease", r.lease.as_str()),
        _ => return Err(bad("booking", "Choose the booking or the lease it pays.")),
    };
    let rec = cx
        .get(
            if field == "booking" {
                "bookings"
            } else {
                "leases"
            },
            owner,
        )
        .await?;
    if field == "booking" && rec.values.s("status") == "cancelled" {
        return Err(refuse("This booking is cancelled."));
    }
    if r.amount <= 0.0 || r.tds < 0.0 {
        return Err(bad("amount", "Use an amount above 0."));
    }
    if !MODES.contains(&r.mode.as_str()) {
        return Err(bad("mode", "Choose how it was paid."));
    }
    if !is_date(&r.received_on) || r.received_on > today() {
        return Err(bad("receivedOn", "Use a day that has come."));
    }
    let project = rec.values.s("project").to_owned();
    let code = code_of(cx, &project).await?;
    let mut v = values(json!({
        "number": cx.number("RC", &code).await?, field: owner, "amount": r.amount, "receivedOn": r.received_on, "mode": r.mode,
        "account": if r.account == "escrow" { "escrow" } else { "collection" },
        "status": if matches!(r.mode.as_str(), "cheque" | "dd") { "received" } else { "cleared" },
    }));
    for (k, x) in [
        ("reference", &r.reference),
        ("bank", &r.bank),
        ("note", &r.note),
        ("project", &project),
    ] {
        if !x.trim().is_empty() {
            v.insert(k.into(), json!(x.trim()));
        }
    }
    if r.tds > 0.0 {
        v.insert("tds".into(), json!(r.tds));
    }
    let receipt = cx.create(RECEIPTS, v).await?;
    let paid = receipt.values.paise("amount") + receipt.values.paise("tds");
    let s = spread(cx, field, owner, paid).await?;
    cx.set_detail(RECEIPTS, &receipt.id, &s).await?;
    if field == "booking" {
        settle(cx, owner).await?;
    }
    let (email, name, booking) = match field {
        "booking" => payer(cx, &values(json!({ "booking": owner }))).await?,
        _ => payer(cx, &values(json!({ "lease": owner }))).await?,
    };
    let settings = Settings::load(cx).await?;
    let mut l = Letter::new(
        &email,
        "receipt",
        format!("Receipt {}", receipt.values.s("number")),
    );
    l.name = name;
    l.booking = booking;
    l.from = settings.from();
    l = l
        .line(format!("Thank you. We received {}.", cx.money(paid)))
        .row("Receipt", receipt.values.s("number"))
        .row("Received on", receipt.values.s("receivedOn"))
        .row("Reference", receipt.values.s("reference"));
    cx.notify(&l).await?;
    Ok(receipt)
}

/// clear or bounce a receipt.
pub async fn receipt_step(cx: &Cx<'_>, id: &str, step: &str) -> ApiResult<RecordView> {
    let r = cx.get(RECEIPTS, id).await?;
    let status = r.values.s("status").to_owned();
    match step {
        "clear" if status == "received" => {
            cx.save(RECEIPTS, &r, values(json!({ "status": "cleared" })))
                .await
        }
        "bounce"
            if matches!(status.as_str(), "received" | "cleared")
                && matches!(r.values.s("mode"), "cheque" | "dd") =>
        {
            let s: Spread = cx.detail(RECEIPTS, id).await?;
            for (due_id, amount) in &s.parts {
                let d = cx.get(DUES, due_id).await?;
                pay(cx, &d, (d.values.paise("paid") - amount).max(0)).await?;
            }
            cx.set_detail(RECEIPTS, id, &Spread::default()).await?;
            let saved = cx
                .save(RECEIPTS, &r, values(json!({ "status": "bounced" })))
                .await?;
            let booking = r.values.s("booking").to_owned();
            if !booking.is_empty() {
                settle(cx, &booking).await?;
            }
            let field = if booking.is_empty() {
                "lease"
            } else {
                "booking"
            };
            let (email, name, b) = payer(cx, &values(json!({ field: r.values.s(field) }))).await?;
            let mut l = Letter::new(
                &email,
                "bounce",
                format!("Payment {} did not go through", r.values.s("reference")),
            );
            l.name = name;
            l.booking = b;
            l = l.line(format!("Your payment of {} with reference {} was returned by the bank. Please pay it again.", cx.money(r.values.paise("amount")), r.values.s("reference")));
            cx.notify(&l).await?;
            Ok(saved)
        }
        "clear" | "bounce" => Err(refuse(if step == "clear" {
            "Only a receipt waiting to clear can be cleared."
        } else {
            "Only a cheque or draft that was not bounced can bounce."
        })),
        _ => Err(ApiError::not_found("No such step.")),
    }
}

/// Money given back on a cancelled booking.
pub async fn refund(cx: &Cx<'_>, booking: &str, r: &Receive) -> ApiResult<RecordView> {
    cx.boss_only("give money back")?;
    let b = cx.get("bookings", booking).await?;
    if b.values.s("status") != "cancelled" {
        return Err(refuse("Money is given back once a booking is cancelled."));
    }
    if r.amount <= 0.0 || crate::kit::paise_of(r.amount) > b.values.paise("refundDue") {
        return Err(bad(
            "amount",
            format!(
                "Use an amount above 0, at most {}.",
                cx.money(b.values.paise("refundDue"))
            ),
        ));
    }
    if !MODES.contains(&r.mode.as_str()) || !is_date(&r.received_on) {
        return Err(bad("mode", "Say how and when it was paid."));
    }
    let code = code_of(cx, b.values.s("project")).await?;
    let v = values(json!({
        "number": cx.number("RF", &code).await?, "booking": b.id, "project": b.values.s("project"), "amount": r.amount, "receivedOn": r.received_on,
        "mode": r.mode, "reference": r.reference.trim(), "status": "refund", "account": "collection",
    }));
    let saved = cx.create(RECEIPTS, v).await?;
    settle(cx, booking).await?;
    Ok(saved)
}

/// What a booking's cancellation kept, from its detail.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Kept {
    forfeited: i64,
}

/// Works out a booking's totals again from its receipts and dues, and tells when its partner's brokerage falls due.
pub async fn settle(cx: &Cx<'_>, booking: &str) -> ApiResult<RecordView> {
    let b = cx.get("bookings", booking).await?;
    let receipts = cx
        .find(RECEIPTS, doc! { "values.booking": booking }, doc! {})
        .await?;
    let (mut collected, mut loan, mut refunded) = (0, 0, 0);
    for r in &receipts {
        let v = &r.values;
        match v.s("status") {
            "received" | "cleared" => {
                collected += v.paise("amount") + v.paise("tds");
                if v.s("mode") == "loan" {
                    loan += v.paise("amount");
                }
            }
            "refund" => refunded += v.paise("amount"),
            _ => {}
        }
    }
    let dues = cx
        .find(
            DUES,
            doc! { "values.booking": booking, "values.status": { "$in": ["due", "partly-paid"] } },
            doc! {},
        )
        .await?;
    let outstanding: i64 = dues.iter().map(|d| d.values.paise("balance")).sum();
    let mut set = values(
        json!({ "collected": rupees(collected), "outstanding": rupees(outstanding), "loanDisbursed": rupees(loan) }),
    );
    if b.values.s("status") == "cancelled" {
        let kept: Kept = cx.detail("bookings", booking).await?;
        set.insert(
            "refundDue".into(),
            rupees((collected - kept.forfeited - refunded).max(0)),
        );
    }
    let mut tell = None;
    if b.values.s("brokerageStatus") == "accrued" {
        let project = cx.get("projects", b.values.s("project")).await?;
        if collected
            >= share(
                b.values.paise("agreementValue"),
                project.values.f("brokerageAfterPercent"),
            )
        {
            set.insert("brokerageStatus".into(), json!("due"));
            tell = Some(project);
        }
    }
    let saved = cx.save("bookings", &b, set).await?;
    if let Some(project) = tell {
        let s = Settings::load(cx).await?;
        let partner = cx
            .opt("partners", b.values.s("partner"))
            .await?
            .map(|p| p.values.s("name").to_owned())
            .unwrap_or_default();
        let l = Letter::new(
            &s.team_email,
            "team",
            format!("Brokerage due on {}", b.values.s("number")),
        )
        .line(format!(
            "{partner}'s brokerage on booking {} in {} is due now.",
            b.values.s("number"),
            project.values.s("name")
        ))
        .row("Brokerage", cx.money(b.values.paise("brokerage")));
        cx.notify(&l).await?;
    }
    Ok(saved)
}

fn bucket(days: i64) -> &'static str {
    match days {
        ..=30 => "0-30",
        31..=60 => "31-60",
        61..=90 => "61-90",
        _ => "90+",
    }
}

/// Money of the organization or one project: what is due, how late, what came in, the RERA account and who owes most.
pub async fn collections(cx: &Cx<'_>, project: &str) -> ApiResult<Value> {
    let scope = |mut d: Document| {
        if !project.is_empty() {
            d.insert("values.project", project);
        }
        d
    };
    let now = today();
    let open = cx
        .find(
            DUES,
            scope(doc! { "values.status": { "$in": OPEN.to_vec() } }),
            doc! { "values.dueOn": 1 },
        )
        .await?;
    let (mut due_now, mut overdue, mut next30) = (0_i64, 0_i64, 0_i64);
    let mut buckets: BTreeMap<&str, i64> = ["0-30", "31-60", "61-90", "90+"]
        .into_iter()
        .map(|b| (b, 0))
        .collect();
    let mut late: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    let soon = add_days(&now, 30);
    let mut ready = 0;
    for d in &open {
        let v = &d.values;
        let bal = v.paise("balance");
        if v.s("status") == "upcoming" {
            if !v.s("dueOn").is_empty() && v.s("dueOn") <= soon.as_str() {
                next30 += bal;
                ready += 1;
            }
            continue;
        }
        due_now += bal;
        if !v.s("dueOn").is_empty() && v.s("dueOn") < now.as_str() {
            overdue += bal;
            let days = calendar_days(v.s("dueOn"), &now);
            *buckets.entry(bucket(days)).or_default() += bal;
            if !v.s("booking").is_empty() {
                let e = late.entry(v.s("booking").to_owned()).or_default();
                e.0 += bal;
                e.1 = e.1.max(days);
            }
        }
    }
    let month = &now[..7];
    let receipts = cx
        .find(
            RECEIPTS,
            scope(doc! { "values.status": { "$in": ["received", "cleared"] } }),
            doc! { "values.receivedOn": -1 },
        )
        .await?;
    let this_month: i64 = receipts
        .iter()
        .filter(|r| r.values.s("receivedOn").starts_with(month))
        .map(|r| r.values.paise("amount") + r.values.paise("tds"))
        .sum();
    let projects = cx
        .find(
            "projects",
            if project.is_empty() {
                doc! {}
            } else {
                doc! { "_id": project }
            },
            doc! { "values.name": 1 },
        )
        .await?;
    let mut escrow = Vec::new();
    for p in &projects {
        let mine: Vec<&RecordView> = receipts
            .iter()
            .filter(|r| r.values.s("project") == p.id)
            .collect();
        let total: i64 = mine.iter().map(|r| r.values.paise("amount")).sum();
        if total == 0 {
            continue;
        }
        let kept: i64 = mine
            .iter()
            .filter(|r| r.values.s("account") == "escrow")
            .map(|r| r.values.paise("amount"))
            .sum();
        let percent = if p.values.get("escrowPercent").is_some_and(Value::is_number) {
            p.values.f("escrowPercent")
        } else {
            70.0
        };
        let required = share(total, percent);
        escrow.push(json!({ "project": p.id, "name": p.values.s("name"), "collected": rupees(total), "inEscrow": rupees(kept), "required": rupees(required), "short": rupees((required - kept).max(0)) }));
    }
    let mut worst: Vec<(String, (i64, i64))> = late.into_iter().collect();
    worst.sort_by_key(|w| std::cmp::Reverse(w.1.0));
    let mut defaulters = Vec::new();
    for (id, (bal, days)) in worst.into_iter().take(20) {
        if let Some(b) = cx.opt("bookings", &id).await? {
            let buyer = cx
                .opt("buyers", b.values.s("buyer"))
                .await?
                .map(|x| x.values.s("name").to_owned())
                .unwrap_or_default();
            defaulters.push(json!({ "booking": id, "number": b.values.s("number"), "buyer": buyer, "overdue": rupees(bal), "days": days }));
        }
    }
    let recent: Vec<&RecordView> = receipts.iter().take(10).collect();
    Ok(json!({
        "dueNow": rupees(due_now), "overdue": rupees(overdue), "next30": rupees(next30), "toDemand": ready, "collectedThisMonth": rupees(this_month),
        "buckets": buckets.into_iter().map(|(k, v)| json!({ "days": k, "amount": rupees(v) })).collect::<Vec<_>>(),
        "escrow": escrow, "defaulters": defaulters, "recent": recent,
    }))
}

/// A demand letter or a receipt as a PDF.
pub async fn pdf(cx: &Cx<'_>, module: &str, id: &str) -> ApiResult<(String, Vec<u8>)> {
    let rec = cx.get(module, id).await?;
    let v = &rec.values;
    let s = Settings::load(cx).await?;
    let owner = if v.s("booking").is_empty() {
        values(json!({ "lease": v.s("lease") }))
    } else {
        values(json!({ "booking": v.s("booking") }))
    };
    let (_, name, _) = payer(cx, &owner).await?;
    let booking = cx.opt("bookings", v.s("booking")).await?;
    let unit = match &booking {
        Some(b) => cx.opt("units", b.values.s("unit")).await?,
        None => None,
    };
    let (title, number, rows) = if module == DUES {
        if v.s("demandNumber").is_empty() {
            return Err(refuse("This due was not demanded yet."));
        }
        let rows = vec![
            Row::new(["For".to_owned(), v.s("title").to_owned()]),
            Row::new(["Amount".to_owned(), cx.money(v.paise("amount"))]),
            Row::new(["GST".to_owned(), cx.money(v.paise("gst"))]),
            Row::new(["Already paid".to_owned(), cx.money(v.paise("paid"))]),
            Row::total(["To pay".to_owned(), cx.money(v.paise("balance"))]),
            Row::new(["Due on".to_owned(), v.s("dueOn").to_owned()]),
        ];
        ("Demand letter", v.s("demandNumber").to_owned(), rows)
    } else {
        let rows = vec![
            Row::total(["Received".to_owned(), cx.money(v.paise("amount"))]),
            Row::new(["TDS kept by the buyer".to_owned(), cx.money(v.paise("tds"))]),
            Row::new(["On".to_owned(), v.s("receivedOn").to_owned()]),
            Row::new(["How".to_owned(), v.s("mode").to_uppercase()]),
            Row::new(["Reference".to_owned(), v.s("reference").to_owned()]),
            Row::new(["Bank".to_owned(), v.s("bank").to_owned()]),
        ];
        let title = if v.s("status") == "refund" {
            "Refund voucher"
        } else {
            "Receipt"
        };
        (title, v.s("number").to_owned(), rows)
    };
    let mut doc = Pdf::new();
    for (text, bold, size) in [
        (s.company.as_str(), true, 16.0),
        (s.address.as_str(), false, 10.0),
    ] {
        if !text.is_empty() {
            or_print(doc.line(text, bold, size), "letter")?;
        }
    }
    or_print(doc.line(&format!("{title} {number}"), true, 13.0), "letter")?;
    let about = [
        if name.is_empty() {
            String::new()
        } else {
            format!("To {name}")
        },
        booking
            .map(|b| format!("Booking {}", b.values.s("number")))
            .unwrap_or_default(),
        unit.map(|u| format!("Unit {}", u.values.s("number")))
            .unwrap_or_default(),
    ];
    for line in about.iter().filter(|l| !l.is_empty()) {
        or_print(doc.line(line, false, 11.0), "letter")?;
    }
    doc.down(8.0);
    let cols = [
        Column {
            title: "",
            share: 0.45,
            right: false,
        },
        Column {
            title: "",
            share: 0.55,
            right: true,
        },
    ];
    let rows: Vec<Row> = rows
        .into_iter()
        .filter(|r| {
            r.cells
                .get(1)
                .is_some_and(|c| !c.is_empty() && c != &cx.money(0))
        })
        .collect();
    or_print(doc.table(&cols, &rows, 11.0), "letter")?;
    let bytes = or_print(doc.finish(&number, &s.from()), "letter")?;
    Ok((format!("{number}.pdf"), bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_due_stands_where_its_money_and_letter_say() {
        let at = |v: Value| status_of(&values(v));
        assert_eq!(at(json!({ "total": 100, "paid": 0 })), "upcoming");
        assert_eq!(at(json!({ "total": 100, "paid": 10 })), "upcoming");
        assert_eq!(
            at(json!({ "total": 100, "paid": 0, "demandNumber": "DL-1" })),
            "due"
        );
        assert_eq!(
            at(json!({ "total": 100, "paid": 5, "dueOn": "2000-01-01" })),
            "partly-paid"
        );
        assert_eq!(
            at(json!({ "total": 100, "paid": 100, "dueOn": "2999-01-01" })),
            "paid"
        );
        assert_eq!(at(json!({ "status": "waived", "total": 1 })), "waived");
        assert_eq!(at(json!({ "status": "cancelled" })), "cancelled");
        let d = due(values(
            json!({ "amount": 100, "gst": 5, "dueOn": "2000-01-01" }),
        ));
        assert_eq!(
            (d["total"].clone(), d["balance"].clone(), d.s("status")),
            (json!(105.0), json!(105.0), "due")
        );
        assert_eq!(
            [bucket(0), bucket(45), bucket(61), bucket(400)],
            ["0-30", "31-60", "61-90", "90+"]
        );
    }
}
