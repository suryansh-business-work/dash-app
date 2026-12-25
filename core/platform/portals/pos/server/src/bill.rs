//! A bill as a PDF: for the staff to send or keep, and for a guest to save from the page of their table. The guest's copy
//! names no customer, because everybody at a table opens the same page.

use crate::desk::{Desk, minor, num, refuse, text};
use crate::orders::Order;
use crate::rules::Rules;
use crate::sales;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use portal_engine::error::ApiResult;
use portal_engine::pdf::{Column, Pdf, Row, or_print};
use serde_json::{Value, json};

const WHAT: &str = "bill";

/// The name and bytes of a bill's PDF. `named` also prints who the bill is for.
pub async fn pdf(d: &Desk<'_>, sale: &str, named: bool) -> ApiResult<(String, Vec<u8>)> {
    let sale = d.get(sales::MODULE, sale).await?;
    let v = &sale.values;
    if text(v, "status") == "voided" {
        return Err(refuse("This bill was voided."));
    }
    let full = sales::shown(d, &sale).await?;
    let rules = Rules::load(d).await?;
    let number = text(v, "number");
    let mut pdf = Pdf::new();
    let mut head = vec![
        (rules.shop.clone(), true, 16.0),
        (rules.address.clone(), false, 10.0),
        (rules.phone.clone(), false, 10.0),
    ];
    if !rules.tax_number.is_empty() {
        head.push((format!("Tax number: {}", rules.tax_number), false, 10.0));
    }
    head.push((format!("Bill {number}"), true, 14.0));
    let sold = text(v, "soldAt").get(..10).unwrap_or_default();
    head.push((format!("Date: {sold}"), false, 10.0));
    if named {
        let who = [text(v, "customerName"), text(v, "customerPhone")];
        let who: Vec<&str> = who.into_iter().filter(|s| !s.is_empty()).collect();
        if !who.is_empty() {
            head.push((format!("For: {}", who.join(", ")), false, 10.0));
        }
    }
    for (line, bold, size) in head.iter().filter(|h| !h.0.is_empty()) {
        or_print(pdf.line(line, *bold, *size), WHAT)?;
    }
    pdf.down(10.0);
    let cols = [
        ("Item", 0.5),
        ("Qty", 0.12),
        ("Price", 0.19),
        ("Amount", 0.19),
    ];
    let cols = cols.map(|(title, share)| Column {
        title,
        share,
        right: title != "Item",
    });
    let money = |x: &Value| d.money(minor(x.as_f64().unwrap_or(0.0)));
    let mut rows: Vec<Row> = Vec::new();
    for l in full["detail"]["lines"].as_array().into_iter().flatten() {
        let name = l["name"].as_str().unwrap_or_default().to_owned();
        let qty = l["qty"].as_f64().unwrap_or(0.0).to_string();
        rows.push(Row::new([
            name,
            qty,
            money(&l["price"]),
            money(&l["gross"]),
        ]));
    }
    let sum = |name: &str, key: &str| {
        let amount = d.money(minor(num(v, key)));
        [name.to_owned(), String::new(), String::new(), amount]
    };
    for (name, key) in [("Discount", "discount"), ("Tax", "tax")] {
        if num(v, key) > 0.0 {
            rows.push(Row::new(sum(name, key)));
        }
    }
    rows.push(Row::total(sum("Total", "total")));
    if num(v, "refunded") > 0.0 {
        rows.push(Row::new(sum("Given back", "refunded")));
    }
    or_print(pdf.table(&cols, &rows, 10.0), WHAT)?;
    pdf.down(10.0);
    for line in rules.footer.lines().filter(|l| !l.trim().is_empty()) {
        or_print(pdf.line(line.trim(), false, 10.0), WHAT)?;
    }
    let bytes = or_print(pdf.finish(&format!("Bill {number}"), ""), WHAT)?;
    Ok((format!("{number}.pdf"), bytes))
}

/// The bill of a guest's order, for their page to save.
pub async fn for_guest(d: &Desk<'_>, o: &Order) -> ApiResult<Value> {
    let billed = o.detail.lines.iter().find(|l| !l.sale.is_empty());
    let Some(line) = billed else {
        return Err(refuse("The bill is ready once the counter has made it."));
    };
    let (name, bytes) = pdf(d, &line.sale, false).await?;
    Ok(json!({ "name": name, "pdf": STANDARD.encode(bytes) }))
}
