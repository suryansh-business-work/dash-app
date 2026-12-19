//! Income tax withheld from pay, by the organization's own tables. A table belongs to one tax year and has bands,
//! a standard deduction, a rebate for small incomes and a surcharge on the tax; which month a tax year starts in is a
//! setting too.
//!
//! The tax of a month is the tax of the year it is in, less what was withheld before, spread over the months that are
//! left. A raise, a bonus or a month of unpaid leave evens out over the rest of the year this way. Every figure stays
//! an exact fraction until the month's amount, which is rounded once.

use super::amount::{Rounding, WHOLE, parts, plain, share, short};
use super::deductions::{check_steps, is_amount};
use super::input::Check;
use super::to_paise;
use portal_engine::calendar::shift_month;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Nothing is withheld.
    #[default]
    None,
    /// The same percentage for everyone.
    Flat,
    /// By the tax tables.
    Slabs,
}

/// How the organization withholds income tax.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaxRule {
    pub mode: Mode,
    /// What payslips call it.
    pub label: String,
    /// For `flat`.
    pub percent: f64,
    /// The table for everyone who has not chosen another.
    pub regime: String,
    pub start_month: u32,
    pub rounding: Rounding,
}

impl Default for TaxRule {
    fn default() -> Self {
        Self {
            mode: Mode::None,
            label: "Income tax".into(),
            percent: 0.0,
            regime: String::new(),
            start_month: 1,
            rounding: Rounding::Cent,
        }
    }
}

/// Income up to and including `up_to` (None: without end) is taxed at `percent`, above the slab before it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Slab {
    pub up_to: Option<f64>,
    pub percent: f64,
}

/// One tax table: a regime in one tax year.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Regime {
    pub id: String,
    /// The same name every year, so that a person's choice of it stays.
    pub name: String,
    /// The calendar year the tax year starts in.
    pub year: i32,
    pub slabs: Vec<Slab>,
    pub standard_deduction: f64,
    /// Up to and including this taxable income, up to `rebate_max` of the tax is waived.
    pub rebate_limit: f64,
    pub rebate_max: f64,
    /// A surcharge on the tax, in percent.
    pub cess: f64,
    pub active: bool,
}

pub const REGIMES_MAX: usize = 60;
const SLABS_MAX: usize = 20;

impl TaxRule {
    pub fn check(&mut self, regimes: &[Regime], c: &mut Check) {
        self.label = self.label.trim().to_owned();
        self.regime = self.regime.trim().to_owned();
        c.required("label", &self.label, "A name", 60);
        if !(1..=12).contains(&self.start_month) {
            c.fail("startMonth", "Choose a month");
        }
        if !(0.0..=100.0).contains(&self.percent)
            || (self.mode == Mode::Flat && self.percent <= 0.0)
        {
            c.fail("percent", "Use more than 0 and at most 100 percent");
        }
        if self.mode == Mode::Slabs && !regimes.iter().any(|r| r.active && r.name == self.regime) {
            c.fail("regime", "Choose one of your active tax tables");
        }
    }
}

impl Regime {
    pub fn check(&mut self, c: &mut Check) {
        self.name = self.name.trim().to_owned();
        c.required("name", &self.name, "A name", 60);
        if !(2000..=2100).contains(&self.year) {
            c.fail("year", "Use a year from 2000 to 2100");
        }
        if self.slabs.is_empty() || self.slabs.len() > SLABS_MAX {
            c.fail("slabs", "Use 1 to 20 slabs");
        }
        let ends: Vec<_> = self.slabs.iter().map(|s| s.up_to).collect();
        check_steps(c, "slabs", &ends);
        if ends.last().is_some_and(Option::is_some) {
            let at = ends.len() - 1;
            c.fail(
                &format!("slabs.{at}.upTo"),
                "Leave the last slab without an end",
            );
        }
        for (i, s) in self.slabs.iter().enumerate() {
            if !(0.0..=100.0).contains(&s.percent) {
                c.fail(&format!("slabs.{i}.percent"), "Use 0 to 100 percent");
            }
        }
        for (key, x) in [
            ("standardDeduction", self.standard_deduction),
            ("rebateLimit", self.rebate_limit),
            ("rebateMax", self.rebate_max),
        ] {
            if !is_amount(x) {
                c.fail(key, "Use an amount of 0 or more");
            }
        }
        if !(0.0..=100.0).contains(&self.cess) {
            c.fail("cess", "Use 0 to 100 percent");
        }
    }

    /// A year's tax on an income, as a fraction over `SCALE`.
    fn tax(&self, income: i64) -> i128 {
        let taxable = (income - to_paise(self.standard_deduction)).max(0);
        let (mut tax, mut from) = (0_i128, 0_i64);
        for slab in &self.slabs {
            let to = slab.up_to.map_or(i64::MAX, to_paise);
            let within = taxable.min(to) - from;
            if within <= 0 {
                break;
            }
            tax += i128::from(within) * i128::from(parts(slab.percent));
            from = to;
        }
        if taxable <= to_paise(self.rebate_limit) {
            tax -= tax.min(i128::from(to_paise(self.rebate_max)) * i128::from(WHOLE));
        }
        tax * i128::from(WHOLE + parts(self.cess))
    }

    /// The same, in minor units.
    #[cfg(test)]
    pub fn yearly(&self, income: i64) -> i64 {
        super::amount::ratio(self.tax(income), SCALE)
    }
}

const SCALE: i128 = WHOLE as i128 * WHOLE as i128;

/// What was decided for one person.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaxChoice {
    /// No tax is withheld.
    pub tax_exempt: bool,
    /// A percentage of their own instead of the organization's rule.
    pub tax_percent: Option<f64>,
    /// The name of the table they chose; empty: the organization's.
    pub regime: String,
}

/// The tax year a month is in: the calendar year it starts in, and its first and last month.
pub fn tax_year(month: &str, start_month: u32) -> (i32, String, String) {
    let year: i32 = month.get(..4).and_then(|y| y.parse().ok()).unwrap_or(2000);
    let at: u32 = month.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(1);
    let year = if at >= start_month { year } else { year - 1 };
    let first = format!("{year}-{start_month:02}");
    let last = shift_month(&first, 11);
    (year, first, last)
}

/// `to - from` in months, counting both.
pub fn months_between(from: &str, to: &str) -> i64 {
    let at = |m: &str| -> i64 {
        let part = |r: std::ops::Range<usize>| m.get(r).and_then(|x| x.parse::<i64>().ok());
        part(0..4).unwrap_or(0) * 12 + part(5..7).unwrap_or(0)
    };
    (at(to) - at(from) + 1).max(0)
}

/// The year around a month, for one person.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    /// Pay that counts for tax: this month's, and what a usual month brings.
    pub taxable: i64,
    pub usual: i64,
    /// What earlier runs of the tax year paid and withheld.
    pub paid: i64,
    pub withheld: i64,
    /// Months they worked in this tax year, and how many of them were paid before payroll was kept here.
    pub months: i64,
    pub outside: i64,
    /// This month and the ones after it until the year or the employment ends.
    pub left: i64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Withheld {
    pub amount: i64,
    pub note: String,
    /// The income expected in the tax year and the tax on it, when a table was used.
    pub year: Option<(i64, i64)>,
    /// The table is missing for this tax year.
    pub no_table: bool,
}

/// What a month withholds for income tax.
pub fn withhold(
    rule: &TaxRule,
    regimes: &[Regime],
    choice: &TaxChoice,
    year: i32,
    f: &Facts,
) -> Withheld {
    let percent = match (rule.mode, choice.tax_percent) {
        _ if choice.tax_exempt || rule.mode == Mode::None => return Withheld::default(),
        (_, Some(own)) => Some(own),
        (Mode::Flat, None) if choice.regime.is_empty() => Some(rule.percent),
        _ => None,
    };
    if let Some(percent) = percent {
        return Withheld {
            amount: share(f.taxable, percent, rule.rounding),
            note: format!("{}% of {}", short(percent), plain(f.taxable.max(0))),
            ..Withheld::default()
        };
    }
    let name = if choice.regime.is_empty() {
        &rule.regime
    } else {
        &choice.regime
    };
    let table = regimes
        .iter()
        .find(|r| r.active && r.year == year && r.name == *name);
    let Some(table) = table else {
        return Withheld {
            no_table: true,
            ..Withheld::default()
        };
    };
    let left = f.left.max(1);
    let months = f.months.max(left);
    let income = f.paid + f.taxable.max(0) + f.usual.max(0) * (left - 1 + f.outside);
    let tax = table.tax(income);
    // The months paid elsewhere carry their own part of the year's tax; what is left of it is spread evenly.
    let here = tax * i128::from(months - f.outside);
    let before = i128::from(f.withheld) * SCALE * i128::from(months);
    let due = if f.taxable > 0 { here - before } else { 0 };
    Withheld {
        amount: rule
            .rounding
            .of(due, SCALE * i128::from(months) * i128::from(left)),
        note: name.clone(),
        year: Some((income, super::amount::ratio(tax, SCALE))),
        no_table: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slab(up_to: Option<f64>, percent: f64) -> Slab {
        Slab { up_to, percent }
    }
    /// 0 to 1,200: nothing; to 2,400: 10%; above: 20%.
    fn table() -> Regime {
        Regime {
            id: "t".into(),
            name: "Standard".into(),
            year: 2026,
            slabs: vec![
                slab(Some(1_200.0), 0.0),
                slab(Some(2_400.0), 10.0),
                slab(None, 20.0),
            ],
            active: true,
            ..Regime::default()
        }
    }
    fn rule() -> TaxRule {
        TaxRule {
            mode: Mode::Slabs,
            regime: "Standard".into(),
            ..TaxRule::default()
        }
    }
    /// A whole year at the same pay, seen from month `at` (1 to 12).
    fn year_at(at: i64, monthly: i64, withheld: i64) -> Facts {
        Facts {
            taxable: monthly,
            usual: monthly,
            paid: monthly * (at - 1),
            withheld,
            months: 12,
            outside: 0,
            left: 13 - at,
        }
    }
    fn take(f: &Facts) -> i64 {
        withhold(&rule(), &[table()], &TaxChoice::default(), 2026, f).amount
    }

    #[test]
    fn taxes_only_the_part_inside_each_slab_and_slab_ends_belong_to_the_lower_one() {
        let t = table();
        for (income, tax) in [
            (0, 0),
            (120_000, 0),
            (120_010, 1),
            (240_000, 12_000),
            (240_010, 12_002),
            (340_000, 32_000),
        ] {
            assert_eq!(t.yearly(income), tax, "{income}");
        }
    }

    #[test]
    fn takes_the_standard_deduction_the_rebate_and_then_the_cess() {
        let t = Regime {
            standard_deduction: 100.0,
            rebate_limit: 2_000.0,
            rebate_max: 60.0,
            cess: 4.0,
            ..table()
        };
        assert_eq!(t.yearly(5_000), 0, "below the standard deduction");
        // 1,900 taxable: 70 of tax, 60 waived, 4% on the 10 left.
        assert_eq!(t.yearly(200_000), 1_040);
        // Exactly at the limit: 80 less 60; one hundredth above it there is no rebate.
        assert_eq!(t.yearly(210_000), 2_080);
        assert_eq!(t.yearly(210_010), 8_321);
    }

    #[test]
    fn a_year_of_equal_months_withholds_exactly_the_years_tax() {
        let monthly = 33_333;
        let mut withheld = 0;
        for at in 1..=12 {
            withheld += take(&year_at(at, monthly, withheld));
        }
        assert_eq!(withheld, table().yearly(monthly * 12));
    }

    #[test]
    fn a_bonus_and_a_short_month_even_out_over_the_rest_of_the_year() {
        let plain = take(&year_at(1, 30_000, 0));
        assert_eq!(plain, table().yearly(360_000) / 12);
        let bonus = Facts {
            taxable: 150_000,
            ..year_at(1, 30_000, 0)
        };
        assert_eq!(take(&bonus), table().yearly(480_000) / 12);
        let mut late = year_at(12, 30_000, plain * 11);
        late.taxable = 10_000;
        assert!(take(&late) < plain);
        late.withheld = 900_000;
        assert_eq!(take(&late), 0, "never gives back more than it takes");
        late.taxable = 0;
        late.withheld = 0;
        assert_eq!(take(&late), 0, "no pay, no tax");
    }

    #[test]
    fn a_joiner_and_a_leaver_are_taxed_on_the_months_they_work() {
        let joined = Facts {
            taxable: 25_000,
            usual: 50_000,
            months: 6,
            left: 6,
            ..Facts::default()
        };
        // 25,000 in the first half month, then five full ones.
        assert_eq!(take(&joined), (table().yearly(275_000) + 3) / 6);
        let last = Facts {
            paid: 100_000,
            withheld: 0,
            months: 3,
            left: 1,
            ..joined
        };
        assert_eq!(
            take(&last),
            table().yearly(125_000),
            "all of it in the last month"
        );
    }

    #[test]
    fn months_paid_before_payroll_was_kept_here_carry_their_own_tax() {
        let f = Facts {
            taxable: 30_000,
            usual: 30_000,
            months: 12,
            outside: 5,
            left: 7,
            ..Facts::default()
        };
        assert_eq!(take(&f), table().yearly(360_000) / 12);
    }

    #[test]
    fn own_rates_exemptions_and_flat_rates_come_before_the_tables() {
        let f = year_at(1, 30_000, 0);
        let with =
            |rule: &TaxRule, choice: TaxChoice| withhold(rule, &[table()], &choice, 2026, &f);
        let own = TaxChoice {
            tax_percent: Some(5.0),
            ..TaxChoice::default()
        };
        let w = with(&rule(), own.clone());
        assert_eq!((w.amount, w.note.as_str()), (1_500, "5% of 300.00"));
        let exempt = TaxChoice {
            tax_exempt: true,
            ..own.clone()
        };
        assert_eq!(with(&rule(), exempt).amount, 0);
        assert_eq!(
            with(&TaxRule::default(), own).amount,
            0,
            "nothing is withheld at all"
        );
        let flat = TaxRule {
            mode: Mode::Flat,
            percent: 10.0,
            ..TaxRule::default()
        };
        assert_eq!(with(&flat, TaxChoice::default()).amount, 3_000);
        let chose = TaxChoice {
            regime: "Standard".into(),
            ..TaxChoice::default()
        };
        assert!(
            with(&flat, chose).year.is_some(),
            "their own table, also next to a flat rate"
        );
        let other = TaxChoice {
            regime: "Old".into(),
            ..TaxChoice::default()
        };
        assert!(with(&rule(), other).no_table);
        assert!(withhold(&rule(), &[table()], &TaxChoice::default(), 2027, &f).no_table);
    }

    #[test]
    fn a_tax_year_can_start_in_any_month() {
        let is = |m: &str, start| tax_year(m, start);
        assert_eq!(is("2026-03", 4), (2025, "2025-04".into(), "2026-03".into()));
        assert_eq!(is("2026-04", 4), (2026, "2026-04".into(), "2027-03".into()));
        assert_eq!(is("2026-01", 1), (2026, "2026-01".into(), "2026-12".into()));
        assert_eq!(months_between("2026-04", "2027-03"), 12);
        assert_eq!(months_between("2026-04", "2026-04"), 1);
        assert_eq!(months_between("2026-04", "2026-02"), 0);
    }

    #[test]
    fn says_what_is_wrong_with_a_table_or_the_rule() {
        let wrong = |mut t: Regime, field: &str| {
            let mut c = Check::default();
            t.check(&mut c);
            assert!(!c.ok(field), "{field}: {:?}", c.0);
        };
        let mut c = Check::default();
        table().check(&mut c);
        rule().check(&[table()], &mut c);
        assert!(c.0.is_empty(), "{:?}", c.0);
        wrong(
            Regime {
                name: String::new(),
                ..table()
            },
            "name",
        );
        wrong(
            Regime {
                year: 26,
                ..table()
            },
            "year",
        );
        wrong(
            Regime {
                slabs: vec![],
                ..table()
            },
            "slabs",
        );
        wrong(
            Regime {
                slabs: vec![slab(Some(10.0), 5.0)],
                ..table()
            },
            "slabs.0.upTo",
        );
        wrong(
            Regime {
                slabs: vec![slab(None, 101.0)],
                ..table()
            },
            "slabs.0.percent",
        );
        wrong(
            Regime {
                rebate_max: -1.0,
                ..table()
            },
            "rebateMax",
        );
        wrong(
            Regime {
                cess: 101.0,
                ..table()
            },
            "cess",
        );
        let unfit = |mut r: TaxRule, field: &str| {
            let mut c = Check::default();
            r.check(&[table()], &mut c);
            assert!(!c.ok(field), "{field}: {:?}", c.0);
        };
        unfit(
            TaxRule {
                regime: "Old".into(),
                ..rule()
            },
            "regime",
        );
        unfit(
            TaxRule {
                mode: Mode::Flat,
                ..rule()
            },
            "percent",
        );
        unfit(
            TaxRule {
                start_month: 13,
                ..rule()
            },
            "startMonth",
        );
        unfit(
            TaxRule {
                label: " ".into(),
                ..rule()
            },
            "label",
        );
    }
}
