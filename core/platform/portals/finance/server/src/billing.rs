//! The arithmetic of a billed document, pure: lines, discounts, the tax of each rate and the total, all in whole minor
//! units (paise, cents). Tax is worked out once per rate on the sum of its lines, half up, and a rate made of parts
//! (a state and a central tax) splits that tax so the parts always add back to it.

use crate::money::half_up;
use portal_engine::values::FieldErrors;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MAX_LINES: usize = 60;
/// What a record's long text holds, less some room.
const MAX_TEXT: usize = 9_900;
/// The largest amount of one document, in minor units.
const MAX_MINOR: i64 = 100_000_000_000_000;

/// One part of a tax rate: the state's share of a goods tax.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, Default)]
#[serde(default)]
pub struct TaxPart {
    pub name: String,
    pub pct: f64,
}

/// A tax rate the organization uses. Without parts it is one tax.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, Default)]
#[serde(default)]
pub struct TaxRate {
    pub id: String,
    pub name: String,
    pub pct: f64,
    pub parts: Vec<TaxPart>,
}

/// A line as typed.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, Default, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct LineInput {
    pub description: String,
    /// What the quantity counts: hour, piece.
    pub unit: String,
    pub quantity: f64,
    pub unit_price: f64,
    /// A percentage off this line, 0 to 100.
    pub discount_pct: f64,
    /// The id of a tax rate; empty for no tax.
    pub tax: String,
    /// The HSN or SAC code of what is sold (India), 4 to 8 digits.
    pub hsn: String,
}

/// A line as kept on the document: with the tax rate it had that day and what it comes to.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Line {
    pub description: String,
    pub unit: String,
    pub quantity: f64,
    pub unit_price: f64,
    pub discount_pct: f64,
    pub tax: String,
    pub tax_name: String,
    pub tax_pct: f64,
    pub tax_parts: Vec<TaxPart>,
    /// After the discount; with the tax inside when the document's prices include tax.
    pub amount: f64,
    pub hsn: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, Default)]
#[serde(default)]
pub struct TaxLine {
    pub name: String,
    pub pct: f64,
    pub taxable: f64,
    pub amount: f64,
}

/// What a document comes to.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub subtotal: f64,
    pub discount: f64,
    pub tax: f64,
    pub taxes: Vec<TaxLine>,
    pub round_off: f64,
    pub total: f64,
}

/// An amount in minor units, half up (nothing for what is not a number).
#[allow(clippy::cast_possible_truncation)]
pub fn minor(amount: f64) -> i64 {
    if amount.is_finite() {
        half_up(amount * 100.0) as i64
    } else {
        0
    }
}

#[allow(clippy::cast_precision_loss)]
pub fn major(minor: i64) -> f64 {
    minor as f64 / 100.0
}

/// `a / b`, half up (both at least 0).
fn div(a: i128, b: i128) -> i64 {
    i64::try_from((2 * a + b) / (2 * b)).unwrap_or(i64::MAX)
}

/// A percentage or a quantity in thousandths.
#[allow(clippy::cast_possible_truncation)]
fn milli(v: f64) -> i128 {
    (v * 1000.0).round() as i128
}

/// Has `v` at most `places` decimals?
fn decimals(v: f64, places: i32) -> bool {
    let scaled = v * 10f64.powi(places);
    (scaled - scaled.round()).abs() < 1e-5
}

/// Checks the lines as typed (errors as `items.<n>.<field>`) and prices them with the organization's tax rates.
/// `kept` are the document's lines so far: a rate that has since been removed still prices the line that has it.
pub fn price(
    lines: &[LineInput],
    rates: &[TaxRate],
    kept: &[Line],
) -> Result<Vec<Line>, FieldErrors> {
    let mut e = FieldErrors::new();
    if lines.is_empty() {
        e.insert("items".into(), "Add at least one line.".into());
    } else if lines.len() > MAX_LINES {
        e.insert("items".into(), format!("At most {MAX_LINES} lines."));
    }
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let mut bad = |field: &str, why: &str| {
            e.insert(format!("items.{i}.{field}"), why.into());
        };
        let description = l.description.trim();
        if description.is_empty() {
            bad("description", "Say what this line is for.");
        } else if description.chars().count() > 300 {
            bad("description", "At most 300 characters.");
        }
        if l.unit.trim().chars().count() > 20 {
            bad("unit", "At most 20 characters.");
        }
        if !(l.quantity > 0.0 && l.quantity <= 1_000_000.0) || !decimals(l.quantity, 3) {
            bad(
                "quantity",
                "Enter a quantity above 0, with up to 3 decimals.",
            );
        }
        if !(0.0..=1_000_000_000.0).contains(&l.unit_price) || !decimals(l.unit_price, 2) {
            bad(
                "unitPrice",
                "Enter a price of 0 or more, with up to 2 decimals.",
            );
        }
        if !(0.0..=100.0).contains(&l.discount_pct) || !decimals(l.discount_pct, 3) {
            bad("discountPct", "Enter a percentage from 0 to 100.");
        }
        let hsn = l.hsn.trim();
        if !hsn.is_empty()
            && !((4..=8).contains(&hsn.len()) && hsn.bytes().all(|b| b.is_ascii_digit()))
        {
            bad("hsn", "An HSN or SAC code is 4 to 8 digits.");
        }
        let id = l.tax.trim();
        let rate = rates.iter().find(|r| r.id == id).cloned().or_else(|| {
            kept.iter().find(|k| k.tax == id).map(|k| TaxRate {
                id: k.tax.clone(),
                name: k.tax_name.clone(),
                pct: k.tax_pct,
                parts: k.tax_parts.clone(),
            })
        });
        if rate.is_none() && !id.is_empty() {
            bad("tax", "Choose a tax rate from the list.");
        }
        let rate = rate.unwrap_or_default();
        out.push(Line {
            description: description.to_owned(),
            unit: l.unit.trim().to_owned(),
            quantity: l.quantity,
            unit_price: l.unit_price,
            discount_pct: l.discount_pct,
            tax: rate.id,
            tax_name: rate.name,
            tax_pct: rate.pct,
            tax_parts: rate.parts,
            amount: 0.0,
            hsn: hsn.to_owned(),
        });
    }
    if !e.is_empty() {
        return Err(e);
    }
    for l in &mut out {
        l.amount = major(gross(l) - discount(l));
    }
    if kept_text(&out).len() > MAX_TEXT {
        e.insert(
            "items".into(),
            "These lines are too long for one document. Shorten the descriptions or use two."
                .into(),
        );
        return Err(e);
    }
    Ok(out)
}

fn gross(l: &Line) -> i64 {
    div(milli(l.quantity) * i128::from(minor(l.unit_price)), 1000)
}

fn discount(l: &Line) -> i64 {
    div(i128::from(gross(l)) * milli(l.discount_pct), 100_000)
}

/// What the lines come to. `inclusive`: the prices have the tax inside. `whole`: round the total to a whole amount
/// (the difference is the round-off, which may be below 0).
pub fn totals(lines: &[Line], inclusive: bool, whole: bool) -> Result<Totals, FieldErrors> {
    let mut rates: Vec<(&Line, i64)> = Vec::new();
    let (mut sum, mut off) = (0_i64, 0_i64);
    for l in lines {
        let d = discount(l);
        let net = gross(l).saturating_sub(d);
        off = off.saturating_add(d);
        sum = sum.saturating_add(net);
        match rates
            .iter_mut()
            .find(|(r, _)| r.tax == l.tax && r.tax_pct.to_bits() == l.tax_pct.to_bits())
        {
            Some((_, base)) => *base = base.saturating_add(net),
            None => rates.push((l, net)),
        }
    }
    let mut taxes = Vec::new();
    let mut tax = 0_i64;
    for (l, base) in rates {
        let pct = milli(l.tax_pct);
        if pct <= 0 {
            continue;
        }
        let amount = if inclusive {
            div(i128::from(base) * pct, 100_000 + pct)
        } else {
            div(i128::from(base) * pct, 100_000)
        };
        let taxable = major(if inclusive { base - amount } else { base });
        tax = tax.saturating_add(amount);
        if l.tax_parts.is_empty() {
            taxes.push(TaxLine {
                name: l.tax_name.clone(),
                pct: l.tax_pct,
                taxable,
                amount: major(amount),
            });
            continue;
        }
        let (mut before, mut given) = (0_i128, 0_i64);
        for p in &l.tax_parts {
            before += milli(p.pct);
            let upto = div(i128::from(amount) * before, pct);
            taxes.push(TaxLine {
                name: p.name.clone(),
                pct: p.pct,
                taxable,
                amount: major(upto - given),
            });
            given = upto;
        }
    }
    let exact = if inclusive {
        sum
    } else {
        sum.saturating_add(tax)
    };
    if exact > MAX_MINOR {
        let mut e = FieldErrors::new();
        e.insert("items".into(), "The total is too large.".into());
        return Err(e);
    }
    let total = if whole {
        (exact + 50) / 100 * 100
    } else {
        exact
    };
    Ok(Totals {
        subtotal: major(exact - tax),
        discount: major(off),
        tax: major(tax),
        taxes,
        round_off: major(total - exact),
        total: major(total),
    })
}

/// The lines kept on a document (`items`), or none when there are none yet.
pub fn lines_of(raw: Option<&Value>) -> Vec<Line> {
    raw.and_then(Value::as_str)
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default()
}

pub fn taxes_of(raw: Option<&Value>) -> Vec<TaxLine> {
    raw.and_then(Value::as_str)
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default()
}

/// The lines as a record keeps them: without what is empty or 0, so more of them fit.
fn kept_text(lines: &[Line]) -> String {
    let mut v = json!(lines);
    for l in v.as_array_mut().into_iter().flatten() {
        if let Some(o) = l.as_object_mut() {
            o.retain(|_, v| match v {
                Value::String(s) => !s.is_empty(),
                Value::Array(a) => !a.is_empty(),
                v => v.as_f64() != Some(0.0),
            });
        }
    }
    v.to_string()
}

/// The total, its parts and the lines as a record keeps them.
pub fn record_values(lines: &[Line], t: &Totals, inclusive: bool) -> Value {
    json!({
        "items": kept_text(lines),
        "taxInclusive": inclusive,
        "subtotal": t.subtotal,
        "discount": t.discount,
        "tax": t.tax,
        "taxBreakdown": serde_json::to_string(&t.taxes).unwrap_or_default(),
        "roundOff": t.round_off,
        "amount": t.total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate(id: &str, pct: f64, parts: &[(&str, f64)]) -> TaxRate {
        TaxRate {
            id: id.into(),
            name: format!("Tax {pct}%"),
            pct,
            parts: parts
                .iter()
                .map(|(n, p)| TaxPart {
                    name: (*n).into(),
                    pct: *p,
                })
                .collect(),
        }
    }

    fn line(quantity: f64, unit_price: f64, discount_pct: f64, tax: &str) -> LineInput {
        LineInput {
            description: "Work".into(),
            unit: "h".into(),
            quantity,
            unit_price,
            discount_pct,
            tax: tax.into(),
            hsn: String::new(),
        }
    }

    fn rates() -> Vec<TaxRate> {
        vec![
            rate("std", 18.0, &[("Central", 9.0), ("State", 9.0)]),
            rate("low", 5.0, &[]),
            rate("odd", 8.875, &[]),
        ]
    }

    fn bill(lines: &[LineInput], inclusive: bool, whole: bool) -> Totals {
        totals(&price(lines, &rates(), &[]).unwrap(), inclusive, whole).unwrap()
    }

    fn same(a: f64, b: f64) {
        assert!((a - b).abs() < 0.0001, "{a} != {b}");
    }

    #[test]
    fn tax_is_added_per_rate_and_its_parts_add_back() {
        let t = bill(
            &[
                line(3.0, 333.33, 0.0, "std"),
                line(1.0, 0.05, 0.0, "std"),
                line(2.0, 50.0, 10.0, "low"),
                line(1.0, 10.0, 0.0, ""),
            ],
            false,
            false,
        );
        // std base 1000.04 -> 180.0072 -> 180.01, split 90.01 + 90.00 (half up, then the rest).
        same(t.subtotal, 1000.04 + 90.0 + 10.0);
        same(t.discount, 10.0);
        same(t.tax, 180.01 + 4.5);
        same(t.total, 1284.55);
        assert_eq!(
            t.taxes
                .iter()
                .map(|x| (x.name.as_str(), x.amount))
                .collect::<Vec<_>>(),
            [("Central", 90.01), ("State", 90.0), ("Tax 5%", 4.5)]
        );
        same(t.round_off, 0.0);
    }

    #[test]
    fn inclusive_prices_take_the_tax_out() {
        let t = bill(&[line(1.0, 1180.0, 0.0, "std")], true, false);
        same(t.subtotal, 1000.0);
        same(t.tax, 180.0);
        same(t.total, 1180.0);
        let t = bill(&[line(1.0, 100.0, 0.0, "std")], true, false);
        // 15.2542… -> 15.25, and the rest is the taxable value.
        same(t.tax, 15.25);
        same(t.subtotal, 84.75);
        same(t.taxes[0].amount + t.taxes[1].amount, 15.25);
    }

    #[test]
    fn rounds_half_up_and_to_whole_amounts_when_asked() {
        // 0.5 of a cent goes up: 2.5 x 0.01 = 0.025 -> 0.03.
        same(bill(&[line(2.5, 0.01, 0.0, "")], false, false).total, 0.03);
        // 8.875% of 100.00 = 8.875 -> 8.88.
        same(
            bill(&[line(1.0, 100.0, 0.0, "odd")], false, false).tax,
            8.88,
        );
        let up = bill(&[line(1.0, 99.5, 0.0, "")], false, true);
        same(up.total, 100.0);
        same(up.round_off, 0.5);
        let down = bill(&[line(1.0, 100.49, 0.0, "")], false, true);
        same(down.total, 100.0);
        same(down.round_off, -0.49);
        // A value floats cannot hold exactly: 1.005 is refused as a price, 3 x 19.99 is exact.
        same(
            bill(&[line(3.0, 19.99, 0.0, "")], false, false).total,
            59.97,
        );
        same(bill(&[line(1.1, 1.1, 0.0, "")], false, false).total, 1.21);
        assert_eq!(minor(f64::NAN), 0);
    }

    #[test]
    fn names_what_is_wrong_on_each_line() {
        assert!(price(&[], &[], &[]).unwrap_err().contains_key("items"));
        let many = vec![line(1.0, 1.0, 0.0, ""); MAX_LINES + 1];
        assert!(price(&many, &[], &[]).unwrap_err().contains_key("items"));
        let mut blank = line(0.0, -1.0, 101.0, "gone");
        blank.description = " ".into();
        blank.unit = "x".repeat(21);
        let long = LineInput {
            description: "x".repeat(301),
            ..line(1.0001, 1.005, 0.0, "")
        };
        let e = price(&[blank, long], &rates(), &[]).unwrap_err();
        for key in [
            "items.0.description",
            "items.0.unit",
            "items.0.quantity",
            "items.0.unitPrice",
            "items.0.discountPct",
            "items.0.tax",
            "items.1.description",
            "items.1.quantity",
            "items.1.unitPrice",
        ] {
            assert!(e.contains_key(key), "{key}: {e:?}");
        }
        let wordy = vec![
            LineInput {
                description: "x".repeat(300),
                ..line(1.0, 1.0, 0.0, "")
            };
            40
        ];
        assert!(price(&wordy, &[], &[]).unwrap_err().contains_key("items"));
        let huge = price(&[line(1_000_000.0, 1_000_000_000.0, 0.0, "")], &[], &[]).unwrap();
        assert!(totals(&huge, false, false).is_err());
    }

    #[test]
    fn a_removed_rate_still_prices_the_line_that_has_it() {
        let kept = price(&[line(1.0, 100.0, 0.0, "low")], &rates(), &[]).unwrap();
        let again = price(&[line(2.0, 100.0, 0.0, "low")], &[], &kept).unwrap();
        same(again[0].tax_pct, 5.0);
        let v = record_values(&again, &totals(&again, false, false).unwrap(), false);
        assert_eq!(lines_of(v.get("items")), again);
        assert_eq!(taxes_of(v.get("taxBreakdown")).len(), 1);
        assert!(lines_of(Some(&json!("{"))).is_empty() && taxes_of(None).is_empty());
    }
}
