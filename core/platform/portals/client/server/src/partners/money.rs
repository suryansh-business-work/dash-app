//! The partner's view of its money: payment releases and withdrawals as Finance tells them, found by the addresses of the
//! partner's people. Nothing is worked out that Finance did not say: what was earned, the commission and the tax show for
//! the payments that came with them. What may be taken out is in [`super::withdraw`].

use super::area::Partner;
use super::{MONEY, rows};
use crate::fmt::{day, parse_day, today};
use crate::store::field_error;
use axum::response::Response;
use chrono::{Datelike, Months, NaiveDate};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::files;
use portal_engine::money::money;
use portal_engine::pdf::{Column, Pdf, Printed, Row, or_print};
use portal_engine::records::Records;
use portal_engine::tenancy;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Item {
    /// payouts or withdrawals.
    kind: String,
    about: String,
    from: String,
    to: String,
    asked: f64,
    approved: f64,
    status: String,
    due_on: String,
    paid_at: String,
    reference: String,
    /// Before the commission and the tax were taken off, when Finance knows it; `net` is what is left.
    gross: Option<f64>,
    commission: Option<f64>,
    tax: Option<f64>,
    net: Option<f64>,
    #[serde(skip_serializing)]
    made: String,
    #[serde(skip_serializing)]
    at: i64,
}

impl Item {
    /// What it comes to: the amount approved once there is one.
    fn amount(&self) -> f64 {
        if self.approved > 0.0 {
            self.approved
        } else {
            self.asked
        }
    }

    fn state(&self) -> &'static str {
        match self.status.as_str() {
            "paid" => "paid",
            "approved" | "partially-approved" | "processing" => "coming",
            "pending" => "waiting",
            "in-wallet" => "wallet",
            _ => "stopped",
        }
    }

    /// The day that matters now: paid, put into the wallet, or planned.
    fn day(&self) -> &str {
        match self.state() {
            "paid" => &self.paid_at,
            "wallet" => &self.made,
            "coming" => &self.due_on,
            _ => "",
        }
    }
}

/// Whole minor units, so that many amounts add up.
fn sum<'a>(items: impl Iterator<Item = &'a Item>) -> f64 {
    let minor: f64 = items.map(|i| (i.amount() * 100.0).round()).sum();
    minor / 100.0
}

async fn items(records: &Records, me: &Partner) -> ApiResult<Vec<Item>> {
    let mine = doc! { "orgId": &me.org, "email": { "$in": &me.emails } };
    rows(records, MONEY, mine, doc! { "at": -1 }).await
}

/// Paid, coming and waiting, with every release and withdrawal, newest first.
pub async fn wallet(records: &Records, me: &Partner) -> ApiResult<Value> {
    let all = items(records, me).await?;
    let total = |state: &str| sum(all.iter().filter(|i| i.state() == state));
    let lines: Vec<Value> = all
        .iter()
        .map(|i| {
            let mut line = json!(i);
            line["amount"] = json!(i.amount());
            line["state"] = json!(i.state());
            line["day"] = json!(i.day().get(..10).unwrap_or_default());
            line
        })
        .collect();
    Ok(json!({
        "currency": records.currency(&me.org), "paid": total("paid"), "coming": total("coming"), "waiting": total("waiting"),
        "items": lines, "trend": trend(&all, today()),
    }))
}

/// The first days of the last twelve months, this one last.
pub(super) fn months(today: NaiveDate) -> Vec<String> {
    let first = today.with_day(1).unwrap_or(today);
    let months = (0..12)
        .rev()
        .filter_map(|n| first.checked_sub_months(Months::new(n)));
    months.map(|m| m.to_string()).collect()
}

/// The last twelve months: what the partner earned (payments made or put into a wallet) and what was paid out.
fn trend(all: &[Item], today: NaiveDate) -> Value {
    let months = months(today);
    let per_month = |counts: &dyn Fn(&Item) -> bool| -> Vec<f64> {
        let of = |m: &String| {
            sum(all
                .iter()
                .filter(|i| counts(i) && i.day().get(..7) == m.get(..7)))
        };
        months.iter().map(of).collect()
    };
    let earned = per_month(&|i| i.kind == "payouts" && ["paid", "wallet"].contains(&i.state()));
    json!({ "months": months, "earned": earned, "paid": per_month(&|i| i.state() == "paid") })
}

/// What was paid to the partner from one day to another, as a PDF.
pub async fn statement(
    records: &Records,
    me: &Partner,
    from: &str,
    to: &str,
) -> ApiResult<Response> {
    let (Some(first), Some(last)) = (parse_day(from), parse_day(to)) else {
        return Err(field_error("from", "Choose both days."));
    };
    if first > last {
        return Err(field_error("to", "This day is before the first one."));
    }
    let mut paid = items(records, me).await?;
    let within = |i: &Item| parse_day(&i.paid_at).is_some_and(|d| (first..=last).contains(&d));
    paid.retain(|i| i.state() == "paid" && within(i));
    paid.sort_by(|a, b| a.paid_at.cmp(&b.paid_at));
    let org = tenancy::org_name(&records.db, &me.org).await?;
    let currency = records.currency(&me.org);
    let period = format!("{} to {}", day(&first.to_string()), day(&last.to_string()));
    let bytes = or_print(
        print(&org, &me.name, &period, &currency, &paid),
        "statement",
    )?;
    Ok(files::made(
        &format!("statement-{first}-{last}.pdf"),
        "application/pdf",
        bytes,
    ))
}

fn print(org: &str, name: &str, period: &str, currency: &str, paid: &[Item]) -> Printed<Vec<u8>> {
    let mut pdf = Pdf::new();
    pdf.line(org, true, 16.0)?;
    pdf.line(&format!("Statement for {name}"), true, 12.0)?;
    pdf.line(period, false, 11.0)?;
    pdf.down(12.0);
    let column = |title, share, right| Column {
        title,
        share,
        right,
    };
    let columns = [
        column("Paid on", 0.18, false),
        column("For", 0.34, false),
        column("Reference", 0.26, false),
        column("Amount", 0.22, true),
    ];
    let mut lines: Vec<Row> = paid
        .iter()
        .map(|i| {
            let about = match (i.about.as_str(), i.kind.as_str()) {
                ("", "withdrawals") => "Withdrawal",
                ("", _) => "Payment",
                (about, _) => about,
            };
            Row::new([
                day(i.paid_at.get(..10).unwrap_or_default()),
                about.to_owned(),
                i.reference.clone(),
                money(i.amount(), currency),
            ])
        })
        .collect();
    let total = money(sum(paid.iter()), currency);
    lines.push(Row::total([
        "Total".into(),
        String::new(),
        String::new(),
        total,
    ]));
    pdf.table(&columns, &lines, 10.0)?;
    pdf.finish(org, &day(&today().to_string()))
}
