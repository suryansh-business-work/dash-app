//! The invoice of an own order as a PDF, with what the shop page prints on it.

use super::orders::stored;
use super::{Shop, rows, word};
use crate::orders::{self, Address};
use crate::store::account::signed;
use crate::util::{conflict, s};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use portal_engine::error::ApiResult;
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::pdf::{Column, Pdf, Printed, Row, or_print};
use serde_json::Value;

/// `GET me/orders/{number}/invoice.pdf`. A cancelled order has no invoice.
pub async fn invoice(
    State(st): State<AppState>,
    Path((org, number)): Path<(String, String)>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let (settings, who) = signed(&st, &h, &org).await?;
    let shop = Shop::new(&st, &org, settings, who);
    let o = stored(&shop, &number).await?;
    if s(o.values(), "status") == "cancelled" {
        return Err(conflict("A cancelled order has no invoice."));
    }
    let of = orders::invoice(&o, &shop.settings)?;
    let bytes = or_print(printed(&shop, &of, &number), "invoice")?;
    let name = format!("{number}.pdf");
    Ok(files::made(&name, "application/pdf", bytes))
}

/// Who sells: the name first, then how to reach them.
fn letterhead(of: &Value) -> (String, Vec<String>) {
    let shop = &of["shop"];
    let name = ["legalName", "shopName"].map(|k| word(shop, k));
    let name = name.into_iter().find(|n| !n.is_empty());
    let mut lines: Vec<String> = word(shop, "address").lines().map(str::to_owned).collect();
    lines.extend(["email", "phone", "website"].map(|k| word(shop, k).to_owned()));
    let tax = word(shop, "taxNumber");
    if !tax.is_empty() {
        lines.push(format!("Tax number: {tax}"));
    }
    lines.retain(|l| !l.trim().is_empty());
    (name.unwrap_or("Invoice").to_owned(), lines)
}

/// An address in lines, under the name on the order when it has none of its own.
fn party(address: &Value, name: &str) -> String {
    let a: Address = serde_json::from_value(address.clone()).unwrap_or_default();
    let who = if a.name.is_empty() { name } else { &a.name };
    let parts = [
        who,
        &a.line1,
        &a.line2,
        &a.city,
        &a.region,
        &a.postal_code,
        &a.country,
    ];
    let said: Vec<&str> = parts.into_iter().filter(|t| !t.is_empty()).collect();
    said.join(", ")
}

fn products(shop: &Shop<'_>, of: &Value) -> Vec<Row> {
    rows(of, "lines")
        .iter()
        .map(|l| {
            let code = word(l, "taxCode");
            let code = if code.is_empty() {
                String::new()
            } else {
                format!(" ({code})")
            };
            Row::new([
                format!("{}{code}", word(l, "title")),
                l["quantity"].to_string(),
                shop.cash(&l["price"]),
                format!("{}%", l["taxRate"]),
                shop.cash(&l["gross"]),
            ])
        })
        .collect()
}

/// Adds a line to the sums, unless it is zero. What is taken off has a minus.
fn add(out: &mut Vec<Row>, shop: &Shop<'_>, label: &str, amount: &Value, minus: bool) {
    if amount.as_f64().is_some_and(|x| x != 0.0) {
        let sign = if minus { "- " } else { "" };
        let sum = format!("{sign}{}", shop.cash(amount));
        out.push(Row::new([label.to_owned(), sum]));
    }
}

/// Each step from the products to what is still to be paid; what is zero is left out.
fn sums(shop: &Shop<'_>, of: &Value) -> Vec<Row> {
    let mut out = Vec::new();
    let points = format!("{} points", of["pointsUsed"]);
    for (label, key, minus) in [
        ("Items", "subtotal", false),
        ("Discount", "discount", true),
        (&points, "pointsWorth", true),
        (word(of, "shippingName"), "shipping", false),
        ("Paying on delivery", "fee", false),
    ] {
        add(&mut out, shop, label, &of[key], minus);
    }
    let inside = if of["pricesIncludeTax"] == true {
        " (in the price)"
    } else {
        ""
    };
    for t in rows(of, "taxes") {
        let label = format!("{} {}%{inside}", word(t, "name"), t["rate"]);
        add(&mut out, shop, &label, &t["tax"], false);
    }
    let round = &of["roundOff"];
    let minus = round["minus"] == true;
    add(&mut out, shop, "Rounding", &round["amount"], minus);
    out.push(Row::total(["Total".into(), shop.cash(&of["total"])]));
    let v = &of["record"]["values"];
    add(&mut out, shop, "Paid", &v["paid"], false);
    add(&mut out, shop, "Given back", &v["refunded"], true);
    add(&mut out, shop, "Still to pay", &v["due"], false);
    out
}

const fn column(title: &str, share: f64, right: bool) -> Column<'_> {
    Column {
        title,
        share,
        right,
    }
}

fn printed(shop: &Shop<'_>, of: &Value, number: &str) -> Printed<Vec<u8>> {
    let v = &of["record"]["values"];
    let (name, lines) = letterhead(of);
    let mut doc = Pdf::new();
    doc.line(&name, true, 16.0)?;
    for l in &lines {
        doc.line(l, false, 10.0)?;
    }
    doc.rule();
    doc.line(&format!("Invoice {number}"), true, 13.0)?;
    let at = super::day(word(&of["record"], "createdAt"));
    doc.line(&at, false, 10.0)?;
    doc.down(6.0);
    let customer = word(v, "customerName");
    let to = party(&of["delivery"], customer);
    doc.line(&format!("Deliver to: {to}"), false, 10.0)?;
    let bill = &of["billing"];
    let bill = if bill.is_object() {
        bill
    } else {
        &of["delivery"]
    };
    doc.line(&format!("Bill to: {}", party(bill, customer)), false, 10.0)?;
    doc.down(8.0);
    let columns = [
        column("Product", 0.44, false),
        column("Pieces", 0.11, true),
        column("Price", 0.17, true),
        column("Tax", 0.1, true),
        column("Amount", 0.18, true),
    ];
    doc.table(&columns, &products(shop, of), 10.0)?;
    doc.down(8.0);
    let columns = [column("", 0.7, true), column("", 0.3, true)];
    doc.table(&columns, &sums(shop, of), 10.0)?;
    doc.down(8.0);
    if !word(v, "note").is_empty() {
        doc.line(&format!("Note: {}", word(v, "note")), false, 10.0)?;
    }
    for l in word(&of["shop"], "invoiceNote").lines() {
        doc.line(l, false, 9.0)?;
    }
    doc.finish(number, "")
}
