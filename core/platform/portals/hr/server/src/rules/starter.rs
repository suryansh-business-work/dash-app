//! What an organization in India can start its payroll rules from: the income tax tables and the usual deductions, for
//! HR to correct. They are a copy that belongs to the organization once it is made; nothing here changes later pay.
//!
//! The figures are those of the tax year that starts in [`CHECKED`]. They leave out what the rules cannot say: the
//! surcharge on incomes above 50 lakh and the marginal relief just above the rebate.

use super::amount::Rounding;
use super::deductions::{Base, How, Scheme};
use super::tax::{Mode, Regime, Slab, TaxRule};

/// The year whose tax tables these are.
pub const CHECKED: i32 = 2026;
/// The currency of the organizations that are offered it.
pub const CURRENCY: &str = "INR";
/// The Indian tax year starts in April.
pub const START_MONTH: u32 = 4;
const NEW: &str = "New regime";

fn slabs(steps: &[(f64, f64)], above: f64) -> Vec<Slab> {
    let mut out: Vec<Slab> = steps
        .iter()
        .map(|(up_to, percent)| Slab {
            up_to: Some(*up_to),
            percent: *percent,
        })
        .collect();
    out.push(Slab {
        up_to: None,
        percent: above,
    });
    out
}

/// The new regime, which everyone has who chooses nothing, and the old one.
pub fn tables(year: i32) -> Vec<Regime> {
    let new = [
        (400_000.0, 0.0),
        (800_000.0, 5.0),
        (1_200_000.0, 10.0),
        (1_600_000.0, 15.0),
        (2_000_000.0, 20.0),
        (2_400_000.0, 25.0),
    ];
    let old = [(250_000.0, 0.0), (500_000.0, 5.0), (1_000_000.0, 20.0)];
    let table = |name: &str, slabs, standard, limit, most| Regime {
        name: name.into(),
        year,
        slabs,
        standard_deduction: standard,
        rebate_limit: limit,
        rebate_max: most,
        cess: 4.0,
        active: true,
        ..Regime::default()
    };
    vec![
        table(NEW, slabs(&new, 30.0), 75_000.0, 1_200_000.0, 60_000.0),
        table(
            "Old regime",
            slabs(&old, 30.0),
            50_000.0,
            500_000.0,
            12_500.0,
        ),
    ]
}

/// Provident fund, state insurance, and the professional tax: that one is off, because each state has its own.
pub fn deductions() -> Vec<Scheme> {
    vec![
        Scheme {
            name: "Provident fund (EPF)".into(),
            how: How::Percent,
            base: Base::Basic,
            employee: 12.0,
            employer: 12.0,
            ceiling: Some(15_000.0),
            rounding: Rounding::Whole,
            active: true,
            ..Scheme::default()
        },
        Scheme {
            name: "State insurance (ESI)".into(),
            how: How::Percent,
            base: Base::Gross,
            employee: 0.75,
            employer: 3.25,
            limit: Some(21_000.0),
            rounding: Rounding::WholeUp,
            active: true,
            ..Scheme::default()
        },
        Scheme {
            name: "Professional tax".into(),
            how: How::Amount,
            employee: 200.0,
            rounding: Rounding::Whole,
            active: false,
            ..Scheme::default()
        },
    ]
}

/// Tax by the tables above.
pub fn tax() -> TaxRule {
    TaxRule {
        mode: Mode::Slabs,
        label: "Income tax (TDS)".into(),
        regime: NEW.into(),
        start_month: START_MONTH,
        rounding: Rounding::Whole,
        ..TaxRule::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::input::Check;

    #[test]
    fn what_it_starts_from_passes_the_checks_of_the_forms() {
        let mut c = Check::default();
        let mut all = tables(CHECKED);
        for t in &mut all {
            t.check(&mut c);
        }
        for d in &mut deductions() {
            d.check(&mut c);
        }
        tax().check(&all, &mut c);
        assert!(c.done().is_ok());
    }
}
