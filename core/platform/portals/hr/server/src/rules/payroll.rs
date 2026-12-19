//! Payroll maths. Everything is whole paise.
//!
//! One rule pays a month: each day someone is employed earns 1/(days in the month) of every line of the pay
//! revision in force that day, less the unpaid-leave share of the day (a whole or half day). So a mid-month joiner,
//! a last working day, unpaid leave and a raise from the 15th all fall out of the same sum, and a full month with no
//! unpaid leave pays exactly the monthly figure. Sums stay exact and are rounded once per line (`amount.rs`). Pay of
//! the basis `fixed` is the same for any number of days; daily and hourly rates are in `pay_types.rs`.
//!
//! Target-linked earnings are left out of the month's own pay. They are paid for a target month once its target is
//! reviewed: the same day rule over that month, times the reviewed completion percentage.

use super::amount::{Rounding, WHOLE, parts, ratio, share};
use super::employee::{Kind, PayLine, effective_on};
use super::pay_types::Basis;
use portal_engine::calendar::{
    add_days, each_day, first_day_of, last_day_of, month_length, shift_month,
};
use std::collections::HashMap;

/// A pay revision: in force from its date until the next one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Revision {
    pub id: String,
    pub effective_from: String,
    pub currency: String,
    pub basis: Basis,
    /// The name of the pay type.
    pub pay_type: String,
    /// For a daily or an hourly rate.
    pub rate: i64,
    pub lines: Vec<PayLine>,
}

/// The days of `month` someone is employed on, or None when there are none.
pub fn employed_window(
    month: &str,
    joining: &str,
    last_working_day: Option<&str>,
) -> Option<(String, String)> {
    let first = first_day_of(month);
    let last = last_day_of(month);
    let from = if joining > first.as_str() {
        joining.to_owned()
    } else {
        first
    };
    let to = match last_working_day {
        Some(l) if l < last.as_str() => l.to_owned(),
        _ => last,
    };
    (from <= to).then_some((from, to))
}

#[derive(Debug, Clone, PartialEq)]
pub struct EarnedLine {
    pub label: String,
    pub kind: Kind,
    pub target_linked: bool,
    /// The monthly figure on the latest revision in force during the month.
    pub monthly_paise: i64,
    pub amount_paise: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MonthEarned {
    pub days_in_month: u32,
    /// Employed days less unpaid leave, in halves.
    pub payable_days: f64,
    pub lop_days: f64,
    /// Employed days that had a pay revision in force.
    pub covered_days: u32,
    pub lines: Vec<EarnedLine>,
    /// The revision in force on the last covered day.
    pub last_revision: Option<Revision>,
}

pub fn is_target_linked(line: &PayLine) -> bool {
    line.kind == Kind::Earning && line.target_linked
}
pub fn is_fixed(line: &PayLine) -> bool {
    !is_target_linked(line)
}

/// The day rule over one month for the lines `include` picks. `unpaid` maps a day key to the unpaid share of it.
pub fn earn_month(
    month: &str,
    window: Option<&(String, String)>,
    revisions: &[Revision],
    unpaid: &HashMap<String, f64>,
    include: impl Fn(&PayLine) -> bool,
) -> MonthEarned {
    let days_in_month = month_length(month);
    // (kind, target-linked, label) → sums by day in millionths (a monthly salary, a fixed amount), and the monthly
    let mut order: Vec<(Kind, bool, String)> = Vec::new();
    let mut sums: HashMap<(Kind, bool, String), ([i128; 2], i64)> = HashMap::new();
    let (mut payable, mut lop, mut covered) = (0.0, 0.0, 0u32);
    let mut last: Option<&Revision> = None;
    let days = window.map(|(f, t)| each_day(f, t)).unwrap_or_default();
    for day in &days {
        let off = unpaid.get(day).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        lop += off;
        payable += 1.0 - off;
        let Some(revision) = effective_on(revisions, day, |r| r.effective_from.as_str()) else {
            continue;
        };
        covered += 1;
        last = Some(revision);
        let fixed = revision.basis == Basis::Fixed;
        let worth = if fixed {
            WHOLE
        } else {
            parts((1.0 - off) * 100.0)
        };
        for line in revision.lines.iter().filter(|l| include(l)) {
            let key = (line.kind, line.target_linked, line.label.clone());
            let entry = sums.entry(key.clone()).or_insert_with(|| {
                order.push(key);
                ([0, 0], 0)
            });
            entry.0[usize::from(fixed)] += i128::from(line.monthly_paise) * i128::from(worth);
            entry.1 = line.monthly_paise;
        }
    }
    let lines = order
        .into_iter()
        .map(|key| {
            let ([salary, fixed], monthly) = sums[&key];
            // A salary is shared over the days of the month, a fixed amount over the days it was in force.
            let (days, held) = (i128::from(days_in_month), i128::from(covered));
            let exact = salary * held + fixed * days;
            EarnedLine {
                label: key.2,
                kind: key.0,
                target_linked: key.1,
                monthly_paise: monthly,
                amount_paise: ratio(exact, days * held * i128::from(WHOLE)),
            }
        })
        .collect();
    MonthEarned {
        days_in_month,
        payable_days: payable,
        lop_days: lop,
        covered_days: covered,
        lines,
        last_revision: last.cloned(),
    }
}

/// Target-linked pay a reviewed month earned, scaled by its completion percentage: (label, base, amount).
pub fn variable_for(earned: &MonthEarned, completion_percent: f64) -> Vec<(String, i64, i64)> {
    earned
        .lines
        .iter()
        .filter(|l| l.amount_paise > 0)
        .map(|l| {
            (
                l.label.clone(),
                l.amount_paise,
                share(l.amount_paise, completion_percent, Rounding::Cent),
            )
        })
        .collect()
}

/// Gross, deductions, net and employer cost of a line (paise).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LineTotals {
    pub gross: i64,
    pub deductions: i64,
    pub net: i64,
    pub employer: i64,
}

/// Adds every part to its side: earnings, variable pay and earning adjustments to gross; deductions and deduction
/// adjustments to deductions.
pub fn line_totals(parts: &[(Kind, i64)]) -> LineTotals {
    let sum = |k: Kind| {
        parts
            .iter()
            .filter(|(kind, _)| *kind == k)
            .map(|(_, a)| a)
            .sum::<i64>()
    };
    let gross = sum(Kind::Earning);
    let deductions = sum(Kind::Deduction);
    LineTotals {
        gross,
        deductions,
        net: gross - deductions,
        employer: sum(Kind::Employer),
    }
}

/// What stops or flags a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Issue {
    NoCompensation,
    NoBank,
    NegativeNet,
    UnsupportedCurrency,
    /// A daily or hourly rate, and nobody said how much was worked.
    NoUnits,
    PendingLeave,
    TargetNotReviewed,
    /// Tax is withheld by tables, and there is none for this tax year.
    NoTaxTable,
}

impl Issue {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoCompensation => "no-compensation",
            Self::NoBank => "no-bank",
            Self::NegativeNet => "negative-net",
            Self::UnsupportedCurrency => "unsupported-currency",
            Self::NoUnits => "no-units",
            Self::PendingLeave => "pending-leave",
            Self::TargetNotReviewed => "target-not-reviewed",
            Self::NoTaxTable => "no-tax-table",
        }
    }
}

/// The issues that stop a run from being approved (unless the line is held).
pub const BLOCKING: [&str; 5] = [
    "no-compensation",
    "no-bank",
    "negative-net",
    "unsupported-currency",
    "no-units",
];

pub struct IssueFacts<'a> {
    pub covered_days: u32,
    pub currency: &'a str,
    /// What the organization pays salaries in: its own currency.
    pub paid_in: &'a str,
    pub has_bank: bool,
    pub net_paise: i64,
    pub pending_leave: bool,
    pub unreviewed_variable: bool,
    pub no_units: bool,
    pub no_tax_table: bool,
}

pub fn issues_for(f: &IssueFacts) -> Vec<Issue> {
    let mut out = Vec::new();
    if f.covered_days == 0 {
        out.push(Issue::NoCompensation);
    }
    if !f.has_bank {
        out.push(Issue::NoBank);
    }
    if f.net_paise < 0 {
        out.push(Issue::NegativeNet);
    }
    if f.currency != f.paid_in {
        out.push(Issue::UnsupportedCurrency);
    }
    if f.no_units {
        out.push(Issue::NoUnits);
    }
    if f.pending_leave {
        out.push(Issue::PendingLeave);
    }
    if f.unreviewed_variable {
        out.push(Issue::TargetNotReviewed);
    }
    if f.no_tax_table {
        out.push(Issue::NoTaxTable);
    }
    out
}

pub fn blocking_issues<'a>(issues: &[&'a str]) -> Vec<&'a str> {
    issues
        .iter()
        .copied()
        .filter(|i| BLOCKING.contains(i))
        .collect()
}

/// A line that gets paid (and a payslip): not held, nothing blocking, and something to send.
pub fn is_payable(held: bool, issues: &[&str], net_paise: i64) -> bool {
    !held && blocking_issues(issues).is_empty() && net_paise > 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayTiming {
    SameMonth,
    NextMonth,
}

/// The day a month's salary is due by the settings; a day past the month's end is its last day.
pub fn pay_date_for(month: &str, timing: PayTiming, pay_day: u32) -> String {
    let base = match timing {
        PayTiming::SameMonth => month.to_owned(),
        PayTiming::NextMonth => shift_month(month, 1),
    };
    format!(
        "{base}-{:02}",
        pay_day.clamp(1, 31).min(month_length(&base))
    )
}

#[derive(Debug, Clone, Copy)]
pub struct Schedule {
    pub timing: PayTiming,
    pub pay_day: u32,
    pub draft_lead_days: i64,
}

pub fn draft_date_for(month: &str, s: &Schedule) -> String {
    add_days(
        &pay_date_for(month, s.timing, s.pay_day),
        -s.draft_lead_days,
    )
}

/// The payroll months whose drafting window (draft day to pay day) contains `today`.
pub fn months_due_for_draft(today: &str, s: &Schedule) -> Vec<String> {
    let current = &today[..7.min(today.len())];
    [
        shift_month(current, -1),
        current.to_owned(),
        shift_month(current, 1),
    ]
    .into_iter()
    .filter(|m| {
        draft_date_for(m, s).as_str() <= today
            && today <= pay_date_for(m, s.timing, s.pay_day).as_str()
    })
    .collect()
}

pub fn can_edit_run(status: &str) -> bool {
    status == "draft"
}
pub fn can_return_run(status: &str) -> bool {
    status == "approved"
}
pub fn can_release_run(status: &str) -> bool {
    status == "approved"
}

/// Limits of what HR types into a run.
pub const LABEL_MAX: usize = 60;
pub const NOTE_MAX: usize = 500;
pub const AMOUNT_MAX: f64 = 100_000_000.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn line(label: &str, kind: Kind, monthly_paise: i64, target_linked: bool) -> PayLine {
        PayLine {
            label: label.into(),
            kind,
            monthly_paise,
            target_linked,
        }
    }
    fn rev(from: &str, lines: Vec<PayLine>) -> Revision {
        Revision {
            id: from.into(),
            effective_from: from.into(),
            currency: "INR".into(),
            lines,
            ..Revision::default()
        }
    }
    fn pay() -> Revision {
        rev(
            "2025-01-01",
            vec![
                line("Basic", Kind::Earning, 3_000_000, false),
                line("Incentive", Kind::Earning, 1_000_000, true),
                line("PF", Kind::Deduction, 180_000, false),
                line("Employer PF", Kind::Employer, 180_000, false),
            ],
        )
    }
    fn amount_of(e: &MonthEarned, label: &str) -> Option<i64> {
        e.lines
            .iter()
            .find(|l| l.label == label)
            .map(|l| l.amount_paise)
    }
    fn none() -> HashMap<String, f64> {
        HashMap::new()
    }
    fn w(month: &str, joining: &str, last: Option<&str>) -> Option<(String, String)> {
        employed_window(month, joining, last)
    }

    #[test]
    fn the_window_is_the_whole_month_from_joining_or_up_to_the_last_working_day() {
        assert_eq!(
            w("2026-11", "2025-01-01", None),
            Some(("2026-11-01".into(), "2026-11-30".into()))
        );
        assert_eq!(
            w("2026-11", "2026-11-16", None),
            Some(("2026-11-16".into(), "2026-11-30".into()))
        );
        assert_eq!(
            w("2026-11", "2025-01-01", Some("2026-11-10")),
            Some(("2026-11-01".into(), "2026-11-10".into()))
        );
        assert_eq!(w("2026-11", "2026-12-01", None), None);
        assert_eq!(w("2026-11", "2025-01-01", Some("2026-10-31")), None);
    }

    #[test]
    fn pays_exactly_the_monthly_figures_for_a_full_month_and_leaves_target_linked_pay_out() {
        let e = earn_month(
            "2026-11",
            w("2026-11", "2025-01-01", None).as_ref(),
            &[pay()],
            &none(),
            is_fixed,
        );
        assert_eq!((e.days_in_month, e.covered_days), (30, 30));
        assert!((e.payable_days - 30.0).abs() < 1e-9 && e.lop_days.abs() < 1e-9);
        let got: Vec<(&str, i64)> = e
            .lines
            .iter()
            .map(|l| (l.label.as_str(), l.amount_paise))
            .collect();
        assert_eq!(
            got,
            [
                ("Basic", 3_000_000),
                ("PF", 180_000),
                ("Employer PF", 180_000)
            ]
        );
    }

    #[test]
    fn pays_a_mid_month_joiner_for_the_days_from_joining() {
        let e = earn_month(
            "2026-11",
            w("2026-11", "2026-11-16", None).as_ref(),
            &[pay()],
            &none(),
            is_fixed,
        );
        assert!((e.payable_days - 15.0).abs() < 1e-9);
        assert_eq!(amount_of(&e, "Basic"), Some(1_500_000));
    }

    #[test]
    fn takes_out_a_whole_and_a_half_day_of_unpaid_leave() {
        let unpaid = HashMap::from([
            ("2026-11-10".to_owned(), 1.0),
            ("2026-11-11".to_owned(), 0.5),
        ]);
        let e = earn_month(
            "2026-11",
            w("2026-11", "2025-01-01", None).as_ref(),
            &[pay()],
            &unpaid,
            is_fixed,
        );
        assert!((e.payable_days - 28.5).abs() < 1e-9 && (e.lop_days - 1.5).abs() < 1e-9);
        assert_eq!(amount_of(&e, "Basic"), Some(2_850_000));
    }

    #[test]
    fn pays_each_day_at_the_revision_in_force_that_day_when_pay_changes_mid_month() {
        let raise = rev(
            "2026-11-16",
            vec![line("Basic", Kind::Earning, 4_500_000, false)],
        );
        let revisions = [
            rev(
                "2025-01-01",
                vec![line("Basic", Kind::Earning, 3_000_000, false)],
            ),
            raise.clone(),
        ];
        let e = earn_month(
            "2026-11",
            w("2026-11", "2025-01-01", None).as_ref(),
            &revisions,
            &none(),
            is_fixed,
        );
        assert_eq!(amount_of(&e, "Basic"), Some(3_750_000));
        assert_eq!(e.lines[0].monthly_paise, 4_500_000);
        assert_eq!(e.last_revision, Some(raise));
    }

    #[test]
    fn a_fixed_amount_is_paid_in_full_for_any_days_and_shared_when_the_pay_type_changes() {
        let mut fixed = rev(
            "2025-01-01",
            vec![line("Stipend", Kind::Earning, 900_000, false)],
        );
        fixed.basis = Basis::Fixed;
        let unpaid = HashMap::from([("2026-11-20".to_owned(), 1.0)]);
        let window = w("2026-11", "2026-11-16", None);
        let one = std::slice::from_ref(&fixed);
        let e = earn_month("2026-11", window.as_ref(), one, &unpaid, is_fixed);
        assert_eq!(amount_of(&e, "Stipend"), Some(900_000));
        let salary = rev(
            "2026-11-21",
            vec![line("Stipend", Kind::Earning, 1_200_000, false)],
        );
        let all = [fixed, salary];
        let window = w("2026-11", "2025-01-01", None);
        let e = earn_month("2026-11", window.as_ref(), &all, &none(), is_fixed);
        // 20 of 30 days of the fixed amount, 10 days of the salary.
        assert_eq!(amount_of(&e, "Stipend"), Some(1_000_000));
    }

    #[test]
    fn stops_at_the_last_working_day() {
        let e = earn_month(
            "2026-11",
            w("2026-11", "2025-01-01", Some("2026-11-10")).as_ref(),
            &[pay()],
            &none(),
            is_fixed,
        );
        assert_eq!(amount_of(&e, "Basic"), Some(1_000_000));
    }

    #[test]
    fn pays_nothing_when_no_revision_is_in_force_and_says_so_with_zero_covered_days() {
        let later = rev(
            "2026-12-01",
            vec![line("Basic", Kind::Earning, 3_000_000, false)],
        );
        let e = earn_month(
            "2026-11",
            w("2026-11", "2025-01-01", None).as_ref(),
            &[later],
            &none(),
            is_fixed,
        );
        assert_eq!(e.covered_days, 0);
        assert!(e.lines.is_empty() && e.last_revision.is_none());
        assert!(
            earn_month("2026-11", None, &[pay()], &none(), is_fixed)
                .lines
                .is_empty()
        );
    }

    #[test]
    fn rounds_once_per_line_to_the_nearest_paisa() {
        let odd = rev(
            "2025-01-01",
            vec![line("Basic", Kind::Earning, 1_000_001, false)],
        );
        let unpaid = HashMap::from([("2026-12-02".to_owned(), 1.0)]);
        let e = earn_month(
            "2026-12",
            w("2026-12", "2025-01-01", None).as_ref(),
            &[odd],
            &unpaid,
            is_fixed,
        );
        assert_eq!(amount_of(&e, "Basic"), Some(967_743));
    }

    #[test]
    fn pays_the_reviewed_percentage_of_target_linked_pay_within_0_and_100() {
        let e = earn_month(
            "2026-10",
            w("2026-10", "2025-01-01", None).as_ref(),
            &[pay()],
            &none(),
            is_target_linked,
        );
        assert_eq!(
            variable_for(&e, 80.0),
            [("Incentive".to_owned(), 1_000_000, 800_000)]
        );
        assert_eq!(variable_for(&e, 150.0)[0].2, 1_000_000);
        assert_eq!(variable_for(&e, -5.0)[0].2, 0);
        let plain = rev("2025-01-01", vec![line("Basic", Kind::Earning, 100, false)]);
        let e = earn_month(
            "2026-10",
            w("2026-10", "2025-01-01", None).as_ref(),
            &[plain],
            &none(),
            is_target_linked,
        );
        assert!(variable_for(&e, 100.0).is_empty());
    }

    #[test]
    fn adds_adjustments_to_the_side_they_belong_to() {
        let t = line_totals(&[
            (Kind::Earning, 100),
            (Kind::Earning, 50),
            (Kind::Deduction, 30),
            (Kind::Employer, 20),
            (Kind::Earning, 10),
            (Kind::Deduction, 200),
        ]);
        assert_eq!(
            t,
            LineTotals {
                gross: 160,
                deductions: 230,
                net: -70,
                employer: 20
            }
        );
    }

    #[test]
    fn lists_every_issue_and_only_the_blocking_ones_stop_a_payout() {
        let all: Vec<&str> = issues_for(&IssueFacts {
            covered_days: 0,
            currency: "USD",
            paid_in: "INR",
            has_bank: false,
            net_paise: -1,
            pending_leave: true,
            unreviewed_variable: true,
            no_units: true,
            no_tax_table: true,
        })
        .into_iter()
        .map(Issue::as_str)
        .collect();
        assert_eq!(
            all,
            [
                "no-compensation",
                "no-bank",
                "negative-net",
                "unsupported-currency",
                "no-units",
                "pending-leave",
                "target-not-reviewed",
                "no-tax-table"
            ]
        );
        assert_eq!(
            blocking_issues(&all),
            [
                "no-compensation",
                "no-bank",
                "negative-net",
                "unsupported-currency",
                "no-units"
            ]
        );
        let clean = IssueFacts {
            covered_days: 30,
            currency: "INR",
            paid_in: "INR",
            has_bank: true,
            net_paise: 5,
            pending_leave: false,
            unreviewed_variable: false,
            no_units: false,
            no_tax_table: false,
        };
        assert!(issues_for(&clean).is_empty());
        assert!(is_payable(false, &["pending-leave"], 1));
        assert!(!is_payable(true, &[], 1));
        assert!(!is_payable(false, &[], 0));
        assert!(!is_payable(false, &["no-bank"], 1));
    }

    #[test]
    fn clamps_a_pay_day_to_the_month_and_moves_next_month_a_month_on() {
        assert_eq!(
            pay_date_for("2026-02", PayTiming::SameMonth, 31),
            "2026-02-28"
        );
        assert_eq!(
            pay_date_for("2026-11", PayTiming::NextMonth, 5),
            "2026-12-05"
        );
        assert_eq!(
            pay_date_for("2026-12", PayTiming::NextMonth, 31),
            "2027-01-31"
        );
    }

    #[test]
    fn opens_the_drafting_window_lead_days_before_the_pay_day_and_closes_it_on_the_pay_day() {
        let same = Schedule {
            timing: PayTiming::SameMonth,
            pay_day: 30,
            draft_lead_days: 5,
        };
        assert_eq!(draft_date_for("2026-11", &same), "2026-11-25");
        assert!(months_due_for_draft("2026-11-24", &same).is_empty());
        assert_eq!(months_due_for_draft("2026-11-25", &same), ["2026-11"]);
        assert_eq!(months_due_for_draft("2026-11-30", &same), ["2026-11"]);
        assert!(months_due_for_draft("2026-12-01", &same).is_empty());
        let next = Schedule {
            timing: PayTiming::NextMonth,
            pay_day: 3,
            draft_lead_days: 5,
        };
        assert_eq!(months_due_for_draft("2026-11-28", &next), ["2026-11"]);
        assert_eq!(months_due_for_draft("2026-12-02", &next), ["2026-11"]);
        assert!(months_due_for_draft("2026-12-04", &next).is_empty());
    }

    #[test]
    fn edits_only_drafts_and_returns_or_releases_only_approved_runs() {
        assert_eq!(
            ["draft", "approved", "released"].map(can_edit_run),
            [true, false, false]
        );
        assert_eq!(
            ["draft", "approved", "released"].map(can_return_run),
            [false, true, false]
        );
        assert_eq!(
            ["draft", "approved", "released"].map(can_release_run),
            [false, true, false]
        );
    }
}
