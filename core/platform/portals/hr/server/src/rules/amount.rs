//! The one place where payroll rounds. Amounts are whole minor units (`i64`, the hundredth of the currency); a share
//! or a rate is worked out as an exact fraction of whole numbers and rounded once, half up.

use serde::{Deserialize, Serialize};

/// Percentages are kept to four decimals: 100% is this many parts.
pub const WHOLE: i64 = 1_000_000;

/// What a worked-out amount is rounded to, chosen for each deduction and for the tax.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Rounding {
    /// The nearest hundredth.
    #[default]
    Cent,
    /// The nearest whole unit of the currency.
    Whole,
    /// Any part of a whole unit counts as one.
    WholeUp,
}

/// `over / under`, half up to the nearest whole number; nothing for a fraction below zero.
#[allow(clippy::cast_possible_truncation)]
pub fn ratio(over: i128, under: i128) -> i64 {
    if over <= 0 || under <= 0 {
        return 0;
    }
    ((over * 2 + under) / (under * 2)).min(i128::from(i64::MAX)) as i64
}

impl Rounding {
    /// `over / under` minor units, rounded this way.
    pub fn of(self, over: i128, under: i128) -> i64 {
        match self {
            Self::Cent => ratio(over, under),
            Self::Whole => ratio(over, under * 100) * 100,
            Self::WholeUp if over <= 0 => 0,
            Self::WholeUp => ratio((over + under * 100 - 1) / (under * 100), 1) * 100,
        }
    }
}

/// A percentage as parts of `WHOLE`, kept within 0 and 100.
#[allow(clippy::cast_possible_truncation)]
pub fn parts(percent: f64) -> i64 {
    (percent.clamp(0.0, 100.0) * 10_000.0).round() as i64
}

/// `percent` of an amount.
pub fn share(amount: i64, percent: f64, rounding: Rounding) -> i64 {
    rounding.of(
        i128::from(amount) * i128::from(parts(percent)),
        i128::from(WHOLE),
    )
}

/// A quantity (hours, days) in hundredths.
#[allow(clippy::cast_possible_truncation)]
pub fn hundredths(quantity: f64) -> i64 {
    (quantity * 100.0).round() as i64
}

/// An amount as people read it in a note: `15,000.00`.
pub fn plain(amount: i64) -> String {
    let digits = (amount / 100).abs().to_string();
    let mut whole = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            whole.push(',');
        }
        whole.push(d);
    }
    let sign = if amount < 0 { "-" } else { "" };
    format!("{sign}{whole}.{:02}", (amount % 100).abs())
}

/// A percentage or a quantity without needless zeros: `12`, `0.75`.
pub fn short(number: f64) -> String {
    let text = format!("{number:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_half_up_once_and_never_below_zero() {
        assert_eq!(ratio(1, 2), 1);
        assert_eq!(ratio(149, 100), 1);
        assert_eq!(ratio(150, 100), 2);
        assert_eq!(ratio(-5, 2), 0);
        assert_eq!(ratio(5, 0), 0);
        assert_eq!(share(1_000_001, 12.0, Rounding::Cent), 120_000);
        assert_eq!(share(1_000_005, 10.0, Rounding::Cent), 100_001);
        assert_eq!(share(100, 150.0, Rounding::Cent), 100);
        assert_eq!(share(100, -5.0, Rounding::Cent), 0);
    }

    #[test]
    fn rounds_to_a_whole_unit_near_or_up() {
        assert_eq!(Rounding::Whole.of(12_349, 1), 12_300);
        assert_eq!(Rounding::Whole.of(12_350, 1), 12_400);
        assert_eq!(Rounding::WholeUp.of(12_301, 1), 12_400);
        assert_eq!(Rounding::WholeUp.of(12_300, 1), 12_300);
        assert_eq!(Rounding::WholeUp.of(123_001, 10), 12_400);
        assert_eq!(Rounding::WholeUp.of(0, 1), 0);
    }

    #[test]
    fn writes_amounts_and_numbers_for_people() {
        assert_eq!(plain(1_500_000), "15,000.00");
        assert_eq!(plain(123_456_789), "1,234,567.89");
        assert_eq!(plain(-5), "-0.05");
        assert_eq!((short(12.0), short(0.75)), ("12".into(), "0.75".into()));
        assert_eq!(hundredths(152.505), 15_251);
    }
}
