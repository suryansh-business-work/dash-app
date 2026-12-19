//! An order is packed in as many parcels as the warehouses its products lie in. The first one is kept under the order's
//! own id and number; the others add theirs (`ORD-1001-2`).

use crate::money;
use crate::orders::{Detail, Line};
use crate::tx::Stored;
use crate::util::s;
use portal_engine::error::{ApiError, ApiResult};
use serde::Deserialize;
use std::collections::HashMap;

/// Which parcel of an order is meant; left out, the first.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct At {
    #[serde(default = "first")]
    pub n: usize,
}

pub fn first() -> usize {
    1
}

/// What of an order comes from one warehouse.
#[derive(Debug, Clone, Default)]
pub struct Pack {
    /// From 1 on.
    pub n: usize,
    /// How many parcels the order has.
    pub of: usize,
    /// Empty: the address of the settings.
    pub warehouse: String,
    pub lines: Vec<Line>,
}

impl Pack {
    /// The id its parcel is kept under.
    pub fn id(&self, order: &str) -> String {
        if self.n == 1 {
            order.to_owned()
        } else {
            format!("{order}:{}", self.n)
        }
    }

    /// The number the courier knows it by.
    pub fn number(&self, o: &Stored) -> String {
        let number = s(o.values(), "number");
        if self.n == 1 {
            number.to_owned()
        } else {
            format!("{number}-{}", self.n)
        }
    }

    fn worth(&self) -> i64 {
        self.lines.iter().map(|l| l.total).sum()
    }
}

/// The parcels of an order, in the order of its lines. An order without products has one too, with nothing in it.
pub fn packs(d: &Detail) -> Vec<Pack> {
    let mut at: HashMap<&str, usize> = HashMap::new();
    let mut out: Vec<Pack> = Vec::new();
    for l in &d.lines {
        let i = *at.entry(&l.warehouse).or_insert(out.len());
        if i == out.len() {
            out.push(Pack {
                n: i + 1,
                warehouse: l.warehouse.clone(),
                ..Pack::default()
            });
        }
        out[i].lines.push(l.clone());
    }
    if out.is_empty() {
        out.push(Pack {
            n: first(),
            ..Pack::default()
        });
    }
    let of = out.len();
    for p in &mut out {
        p.of = of;
    }
    out
}

/// The parcel `n` of an order.
pub fn pack(d: &Detail, n: usize) -> ApiResult<Pack> {
    let found = packs(d).into_iter().find(|p| p.n == n);
    found.ok_or_else(|| ApiError::not_found("This order has no such parcel."))
}

/// What parcel `n` has of an amount of the whole order: as much as its products cost of it, and the first one the rest,
/// so that all together are the amount.
pub fn share(d: &Detail, n: usize, amount: i64) -> i64 {
    let all = packs(d);
    let worth: i64 = all.iter().map(Pack::worth).sum();
    let part = |p: &Pack| {
        if worth > 0 {
            money::mul_div(amount, p.worth(), worth)
        } else {
            0
        }
    };
    if n > 1 {
        all.get(n - 1).map_or(0, part)
    } else {
        amount - all.iter().skip(1).map(part).sum::<i64>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(lines: &[(&str, i64)]) -> Detail {
        let line = |(warehouse, total): &(&str, i64)| Line {
            warehouse: (*warehouse).into(),
            total: *total,
            ..Line::default()
        };
        Detail {
            lines: lines.iter().map(line).collect(),
            ..Detail::default()
        }
    }

    #[test]
    fn one_parcel_for_every_warehouse() {
        let d = order(&[("a", 100), ("b", 50), ("a", 50), ("", 1)]);
        let all = packs(&d);
        let of: Vec<_> = all.iter().map(|p| (p.n, p.of, p.lines.len())).collect();
        assert_eq!(of, [(1, 3, 2), (2, 3, 1), (3, 3, 1)]);
        assert_eq!(
            (all[0].id("o1"), all[1].id("o1")),
            ("o1".into(), "o1:2".into())
        );
        assert!(pack(&d, 4).is_err() && pack(&d, 0).is_err());
    }

    #[test]
    fn an_order_without_products_has_one_parcel() {
        let d = order(&[]);
        let all = packs(&d);
        assert_eq!((all.len(), all[0].n, all[0].of), (1, 1, 1));
        assert!(all[0].lines.is_empty() && pack(&d, 1).is_ok());
        assert_eq!(share(&d, 1, 70), 70);
    }

    #[test]
    fn the_parts_are_the_whole() {
        let d = order(&[("a", 100), ("b", 100), ("c", 100)]);
        let parts = [1, 2, 3].map(|n| share(&d, n, 1000));
        assert_eq!(parts.iter().sum::<i64>(), 1000);
        assert_eq!(parts[1], parts[2]);
        assert_eq!(share(&order(&[("a", 0), ("b", 0)]), 1, 70), 70);
        assert_eq!(share(&order(&[("a", 5)]), 1, 70), 70);
    }
}
