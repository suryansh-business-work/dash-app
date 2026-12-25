//! What a cart costs: line prices from the catalogue, line and bill discounts, a coupon, and tax per line from the
//! tax of its item. Everything is worked in minor units; the discount of the bill is shared over the lines so that
//! tax is taken from what each line really costs and the lines add up to the total.

use crate::desk::{Desk, bad, flag, major, minor, num, text};
use crate::rules::Rules;
use portal_engine::error::ApiResult;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct LineIn {
    /// The item's id; empty for a one-off line with its own name and price.
    pub item: String,
    /// The name of a one-off line.
    pub name: String,
    pub qty: f64,
    /// The price of one. Used for one-off lines, and by sales made offline, which keep the price the customer saw.
    pub price: Option<f64>,
    /// Percent off this line.
    pub discount: f64,
    /// A size or kind of the item (one of its `variants`); empty for the first.
    pub variant: String,
    /// Extras of the item (its `modifiers`).
    pub modifiers: Vec<String>,
    /// What the kitchen should know about this line.
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct DiscountIn {
    /// percent or amount.
    pub kind: String,
    pub value: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct CartIn {
    pub lines: Vec<LineIn>,
    pub discount: Option<DiscountIn>,
    /// A coupon code.
    pub coupon: String,
}

/// A coupon that applies: its code, percent and the smallest bill it takes.
#[derive(Debug, Clone, Default)]
pub struct CouponRule {
    pub code: String,
    pub percent: f64,
    pub min_bill: i64,
    /// Most uses for one phone number; 0 for no limit.
    pub per_guest: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Line {
    pub item: String,
    pub name: String,
    pub unit: String,
    pub qty: f64,
    pub price: i64,
    pub gross: i64,
    pub discount: i64,
    pub tax_name: String,
    pub rate: f64,
    pub tax: i64,
    pub total: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub variant: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Priced {
    pub lines: Vec<Line>,
    pub subtotal: i64,
    pub discount: i64,
    pub tax: i64,
    pub total: i64,
    pub percent: f64,
    pub over_limit: bool,
    /// What the coupon alone took off.
    pub coupon_off: i64,
    pub coupon: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ItemFacts {
    pub name: String,
    pub unit: String,
    pub price: i64,
    pub tax: String,
    /// Sizes or kinds and extras, with what each adds.
    pub variants: Vec<(String, i64)>,
    pub extras: Vec<(String, i64)>,
}

impl ItemFacts {
    /// What a size and extras add to the price, and how the line is named; an error names a choice the item has not.
    pub fn chosen(&self, variant: &str, extras: &[String]) -> ApiResult<(i64, String)> {
        let mut add = 0;
        let mut name = self.name.clone();
        let size = if variant.is_empty() {
            self.variants.first()
        } else {
            self.variants.iter().find(|v| v.0 == variant)
        };
        match size {
            Some((n, p)) => {
                add += p;
                name = format!("{name} ({n})");
            }
            None if !variant.is_empty() => {
                return Err(bad("lines", format!("{} has no “{variant}”.", self.name)));
            }
            None => {}
        }
        for e in extras {
            let Some((n, p)) = self.extras.iter().find(|x| &x.0 == e) else {
                return Err(bad("lines", format!("{} has no extra “{e}”.", self.name)));
            };
            add += p;
            name = format!("{name} + {n}");
        }
        Ok((add, name))
    }
}

/// Items by id and taxes by name, read once for a cart.
pub struct Catalogue {
    pub items: HashMap<String, ItemFacts>,
    pub taxes: HashMap<String, (f64, bool)>,
}

impl Catalogue {
    pub async fn load(d: &Desk<'_>) -> ApiResult<Self> {
        let mut items = HashMap::new();
        for r in d.find("items", mongodb::bson::doc! {}).await? {
            let v = &r.values;
            items.insert(
                r.id.clone(),
                ItemFacts {
                    name: text(v, "name").to_owned(),
                    unit: text(v, "unit").to_owned(),
                    price: minor(num(v, "price")),
                    tax: text(v, "tax").to_owned(),
                    variants: crate::menu::choices(text(v, "variants")).unwrap_or_default(),
                    extras: crate::menu::choices(text(v, "modifiers")).unwrap_or_default(),
                },
            );
        }
        let mut taxes = HashMap::new();
        for r in d.find("taxes", mongodb::bson::doc! {}).await? {
            taxes.insert(
                text(&r.values, "name").to_owned(),
                (num(&r.values, "rate"), flag(&r.values, "inclusive")),
            );
        }
        Ok(Self { items, taxes })
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn share(cents: i64, percent: f64) -> i64 {
    (cents as f64 * percent / 100.0).round() as i64
}

/// Prices a cart. `trust` keeps the prices the lines carry (a sale made offline), and warns where the catalogue
/// has another price now.
pub fn price(
    cart: &CartIn,
    cat: &Catalogue,
    rules: &Rules,
    coupon: Option<&CouponRule>,
    trust: bool,
) -> ApiResult<Priced> {
    if cart.lines.is_empty() {
        return Err(bad("lines", "Add something to the bill."));
    }
    let mut out = Priced::default();
    let mut gross_all = 0;
    let mut line_off = 0;
    for l in &cart.lines {
        if !(l.qty > 0.0 && l.qty <= 100_000.0) {
            return Err(bad("lines", "Every line needs a quantity above 0."));
        }
        if !(0.0..=100.0).contains(&l.discount) {
            return Err(bad("lines", "A line discount is a percent from 0 to 100."));
        }
        let facts = cat.items.get(&l.item);
        let (name, unit, tax, price) = match (facts, l.price) {
            (Some(f), given) => {
                let (add, named) = f.chosen(&l.variant, &l.modifiers)?;
                let live = f.price + add;
                let at = given.map_or(live, minor);
                if trust && at != live {
                    out.warnings.push(format!(
                        "{} was sold at {} and now costs {}.",
                        named,
                        major(at),
                        major(live)
                    ));
                }
                (
                    named,
                    f.unit.clone(),
                    f.tax.clone(),
                    if trust { at } else { live },
                )
            }
            (None, Some(p)) if l.item.is_empty() && !l.name.trim().is_empty() && p >= 0.0 => (
                l.name.trim().to_owned(),
                String::new(),
                String::new(),
                minor(p),
            ),
            _ => {
                return Err(bad(
                    "lines",
                    "A line names an item, or has its own name and price.",
                ));
            }
        };
        let gross = share(price, l.qty * 100.0);
        let off = share(gross, l.discount);
        let tax_name = if tax.is_empty() {
            rules.default_tax.clone()
        } else {
            tax
        };
        let rate = cat.taxes.get(&tax_name).map_or(0.0, |t| t.0);
        gross_all += gross;
        line_off += off;
        out.lines.push(Line {
            item: l.item.clone(),
            name,
            unit,
            qty: l.qty,
            price,
            gross,
            discount: off,
            tax_name,
            rate,
            tax: 0,
            total: gross - off,
            variant: l.variant.clone(),
            modifiers: l.modifiers.clone(),
            note: l.note.trim().chars().take(200).collect(),
        });
    }
    out.subtotal = out.lines.iter().map(|l| l.total).sum();
    let mut bill_off = match &cart.discount {
        Some(d) if d.kind == "percent" && (0.0..=100.0).contains(&d.value) => {
            share(out.subtotal, d.value)
        }
        Some(d) if d.kind == "amount" && d.value >= 0.0 => minor(d.value),
        Some(_) => {
            return Err(bad(
                "discount",
                "Use a percent from 0 to 100, or an amount.",
            ));
        }
        None => 0,
    };
    if let Some(c) = coupon {
        if out.subtotal < c.min_bill {
            return Err(bad(
                "coupon",
                format!(
                    "This coupon needs a bill of at least {}.",
                    major(c.min_bill)
                ),
            ));
        }
        out.coupon_off = share(out.subtotal, c.percent);
        bill_off += out.coupon_off;
        out.coupon.clone_from(&c.code);
    }
    let bill_off = bill_off.min(out.subtotal);
    spread(&mut out.lines, bill_off, out.subtotal);
    for l in &mut out.lines {
        let inclusive = cat.taxes.get(&l.tax_name).is_some_and(|t| t.1);
        if inclusive {
            l.tax = l.total - share(l.total, 10_000.0 / (100.0 + l.rate));
        } else {
            l.tax = share(l.total, l.rate);
            l.total += l.tax;
        }
    }
    out.tax = out.lines.iter().map(|l| l.tax).sum();
    out.total = out.lines.iter().map(|l| l.total).sum();
    out.discount = line_off + bill_off;
    out.percent = if gross_all > 0 {
        out.discount as f64 * 100.0 / gross_all as f64
    } else {
        0.0
    };
    out.over_limit = out.percent > rules.discount_limit + 1e-9;
    Ok(out)
}

/// Takes `off` from the lines in proportion to what they cost; the last one takes what the rounding left.
#[allow(clippy::cast_precision_loss)]
fn spread(lines: &mut [Line], off: i64, of: i64) {
    if off == 0 || of == 0 {
        return;
    }
    let mut left = off;
    let last = lines.len() - 1;
    for (i, l) in lines.iter_mut().enumerate() {
        let part = if i == last {
            left
        } else {
            share(off, l.total as f64 * 100.0 / of as f64)
        };
        let part = part.min(l.total).min(left);
        l.total -= part;
        left -= part;
    }
}

impl Priced {
    /// Whether what the cashier took off, without the coupon, is over what they may give alone.
    #[allow(clippy::cast_precision_loss)]
    pub fn cashier_over(&self, rules: &Rules) -> bool {
        let gross: i64 = self.lines.iter().map(|l| l.gross).sum();
        let own = (self.discount - self.coupon_off).max(0);
        gross > 0 && own as f64 * 100.0 / gross as f64 > rules.discount_limit + 1e-9
    }

    /// What the pages and tools show, in the currency's own units.
    pub fn json(&self) -> Value {
        let lines: Vec<Value> = self
            .lines
            .iter()
            .map(|l| {
                json!({
                    "item": l.item, "name": l.name, "unit": l.unit, "qty": l.qty, "price": major(l.price),
                    "gross": major(l.gross), "discount": major(l.discount), "taxName": l.tax_name, "rate": l.rate,
                    "tax": major(l.tax), "total": major(l.total),
                })
            })
            .collect();
        json!({
            "lines": lines, "subtotal": major(self.subtotal), "discount": major(self.discount), "tax": major(self.tax),
            "total": major(self.total), "discountPercent": (self.percent * 100.0).round() / 100.0,
            "needsApproval": self.over_limit, "coupon": self.coupon, "warnings": self.warnings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cat() -> Catalogue {
        let mut items = HashMap::new();
        items.insert(
            "a".to_owned(),
            ItemFacts {
                name: "Tea".into(),
                unit: "pcs".into(),
                price: 10_000,
                tax: "gst-5".into(),
                variants: vec![("Small".into(), 0), ("Large".into(), 2_000)],
                extras: vec![("Honey".into(), 500)],
            },
        );
        items.insert(
            "b".to_owned(),
            ItemFacts {
                name: "Cake".into(),
                unit: "pcs".into(),
                price: 5_050,
                tax: String::new(),
                ..ItemFacts::default()
            },
        );
        let taxes = HashMap::from([
            ("gst-5".to_owned(), (5.0, false)),
            ("tax".to_owned(), (10.0, true)),
        ]);
        Catalogue { items, taxes }
    }

    fn line(item: &str, qty: f64) -> LineIn {
        LineIn {
            item: item.into(),
            qty,
            ..LineIn::default()
        }
    }

    #[test]
    fn adds_tax_per_line_and_shares_the_bill_discount() {
        let rules = Rules {
            default_tax: "tax".into(),
            ..Rules::default()
        };
        let cart = CartIn {
            lines: vec![line("a", 2.0), line("b", 1.0)],
            ..CartIn::default()
        };
        let p = price(&cart, &cat(), &rules, None, false).unwrap();
        assert_eq!(
            (p.subtotal, p.tax, p.total, p.discount),
            (25_050, 1_000 + 459, 25_050 + 1_000, 0)
        );
        let off = CartIn {
            discount: Some(DiscountIn {
                kind: "percent".into(),
                value: 10.0,
            }),
            ..cart.clone()
        };
        let p = price(&off, &cat(), &rules, None, false).unwrap();
        assert_eq!(p.discount, 2_505);
        assert_eq!(p.lines.iter().map(|l| l.total).sum::<i64>(), p.total);
        assert!(!p.over_limit && p.json()["discountPercent"] == 10.0);
        let big = CartIn {
            discount: Some(DiscountIn {
                kind: "amount".into(),
                value: 100.0,
            }),
            ..cart
        };
        let p = price(&big, &cat(), &rules, None, false).unwrap();
        assert!(p.over_limit && p.percent > 10.0);
    }

    #[test]
    fn takes_coupons_one_off_lines_and_offline_prices() {
        let rules = Rules::default();
        let coupon = CouponRule {
            code: "TEN".into(),
            percent: 10.0,
            min_bill: 5_000,
            per_guest: 0.0,
        };
        let cart = CartIn {
            lines: vec![line("a", 1.0)],
            coupon: "TEN".into(),
            ..CartIn::default()
        };
        let p = price(&cart, &cat(), &rules, Some(&coupon), false).unwrap();
        assert_eq!(
            (p.coupon.as_str(), p.discount, p.total),
            ("TEN", 1_000, 9_000 + 450)
        );
        let small = CouponRule {
            min_bill: 50_000,
            ..coupon
        };
        assert!(price(&cart, &cat(), &rules, Some(&small), false).is_err());
        let one_off = LineIn {
            name: "Gift wrap".into(),
            qty: 1.0,
            price: Some(20.0),
            ..LineIn::default()
        };
        let p = price(
            &CartIn {
                lines: vec![one_off],
                ..CartIn::default()
            },
            &cat(),
            &rules,
            None,
            false,
        )
        .unwrap();
        assert_eq!(p.total, 2_000);
        let old = LineIn {
            item: "a".into(),
            qty: 1.0,
            price: Some(90.0),
            ..LineIn::default()
        };
        let cart = CartIn {
            lines: vec![old],
            ..CartIn::default()
        };
        let live = price(&cart, &cat(), &rules, None, false).unwrap();
        let kept = price(&cart, &cat(), &rules, None, true).unwrap();
        assert_eq!(
            (
                live.subtotal,
                kept.subtotal,
                live.warnings.len(),
                kept.warnings.len()
            ),
            (10_000, 9_000, 0, 1)
        );
    }

    #[test]
    fn prices_sizes_and_extras() {
        let rules = Rules::default();
        let large = LineIn {
            variant: "Large".into(),
            modifiers: vec!["Honey".into()],
            note: " no sugar ".into(),
            ..line("a", 1.0)
        };
        let cart = CartIn {
            lines: vec![large.clone()],
            ..CartIn::default()
        };
        let p = price(&cart, &cat(), &rules, None, false).unwrap();
        let l = &p.lines[0];
        assert_eq!(
            (l.price, l.name.as_str(), l.note.as_str()),
            (12_500, "Tea (Large) + Honey", "no sugar")
        );
        let first = price(
            &CartIn {
                lines: vec![line("a", 1.0)],
                ..CartIn::default()
            },
            &cat(),
            &rules,
            None,
            false,
        )
        .unwrap();
        assert_eq!(first.lines[0].name, "Tea (Small)");
        for wrong in [
            LineIn {
                variant: "Huge".into(),
                ..large.clone()
            },
            LineIn {
                modifiers: vec!["Gold".into()],
                ..large
            },
        ] {
            assert!(
                price(
                    &CartIn {
                        lines: vec![wrong],
                        ..CartIn::default()
                    },
                    &cat(),
                    &rules,
                    None,
                    false
                )
                .is_err()
            );
        }
    }

    #[test]
    fn refuses_what_does_not_make_a_bill() {
        let rules = Rules::default();
        let go = |cart: CartIn| price(&cart, &cat(), &rules, None, false).is_err();
        assert!(go(CartIn::default()));
        assert!(go(CartIn {
            lines: vec![line("a", 0.0)],
            ..CartIn::default()
        }));
        assert!(go(CartIn {
            lines: vec![line("zzz", 1.0)],
            ..CartIn::default()
        }));
        assert!(go(CartIn {
            lines: vec![LineIn {
                discount: 120.0,
                ..line("a", 1.0)
            }],
            ..CartIn::default()
        }));
        let odd = DiscountIn {
            kind: "gift".into(),
            value: 1.0,
        };
        assert!(go(CartIn {
            lines: vec![line("a", 1.0)],
            discount: Some(odd),
            ..CartIn::default()
        }));
    }
}
