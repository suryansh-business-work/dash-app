//! How someone is paid. The types (their names) are the organization's own list; each one works by one of four bases.

use super::amount::{hundredths, ratio};
use super::employee::effective_on;
use super::payroll::Revision;
use portal_engine::calendar::each_day;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Basis {
    /// A monthly salary, less the days not employed and unpaid leave.
    #[default]
    Month,
    /// The same amount for the month, however many days are worked.
    Fixed,
    /// A rate for each day worked.
    Day,
    /// A rate for each hour worked.
    Hour,
}

impl Basis {
    pub fn of(text: &str) -> Self {
        match text {
            "fixed" => Self::Fixed,
            "day" => Self::Day,
            "hour" => Self::Hour,
            _ => Self::Month,
        }
    }
    /// Is the pay a rate times what was worked?
    pub fn by_unit(self) -> bool {
        matches!(self, Self::Day | Self::Hour)
    }
    pub fn unit(self) -> &'static str {
        if self == Self::Hour { "hours" } else { "days" }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PayType {
    pub id: String,
    pub name: String,
    pub basis: Basis,
    pub active: bool,
}

/// What every organization starts with.
pub fn usual_types() -> Vec<PayType> {
    [
        ("monthly", "Monthly salary", Basis::Month),
        ("fixed", "Fixed amount", Basis::Fixed),
        ("daily", "Daily rate", Basis::Day),
        ("hourly", "Hourly rate", Basis::Hour),
    ]
    .into_iter()
    .map(|(id, name, basis)| PayType {
        id: id.into(),
        name: name.into(),
        basis,
        active: true,
    })
    .collect()
}

/// What an attendance mark says was worked on a day, in hundredths.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DayWork {
    pub hours: Option<i64>,
    /// The part of the day that counts as worked.
    pub part: i64,
}

/// Pay for what was worked under one revision.
#[derive(Debug, Clone, PartialEq)]
pub struct UnitPay {
    pub name: String,
    pub basis: Basis,
    pub rate: i64,
    /// Hundredths of an hour or a day.
    pub units: i64,
    pub amount: i64,
}

/// What daily and hourly rates pay in a month, one entry for each revision in force; `typed` (hours or days entered by
/// HR) replaces what the marks say. The flag: there is a rate, and nothing says how much was worked.
pub fn earn_units(
    window: Option<&(String, String)>,
    revisions: &[Revision],
    worked: &HashMap<String, DayWork>,
    typed: Option<f64>,
) -> (Vec<UnitPay>, bool) {
    let mut found: Vec<(&Revision, i64)> = Vec::new();
    let mut known = typed.is_some();
    for day in window.map(|(f, t)| each_day(f, t)).unwrap_or_default() {
        let Some(r) = effective_on(revisions, &day, |r| r.effective_from.as_str()) else {
            continue;
        };
        if !r.basis.by_unit() {
            continue;
        }
        let mark = worked.get(&day);
        let units = match r.basis {
            Basis::Hour => mark.and_then(|m| m.hours),
            _ => mark.map(|m| m.part),
        };
        known |= units.is_some();
        match found.iter_mut().find(|(have, _)| have.id == r.id) {
            Some((_, sum)) => *sum += units.unwrap_or(0),
            None => found.push((r, units.unwrap_or(0))),
        }
    }
    if let Some(units) = typed
        && let Some(last) = found.pop()
    {
        found = vec![(last.0, hundredths(units))];
    }
    let missing = !found.is_empty() && !known;
    let pay = |(r, units): (&Revision, i64)| UnitPay {
        name: r.pay_type.clone(),
        basis: r.basis,
        rate: r.rate,
        units,
        amount: ratio(i128::from(r.rate) * i128::from(units), 100),
    };
    (found.into_iter().map(pay).collect(), missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate(from: &str, basis: Basis, rate: i64) -> Revision {
        Revision {
            id: from.into(),
            effective_from: from.into(),
            basis,
            pay_type: "Rate".into(),
            rate,
            ..Revision::default()
        }
    }
    fn june() -> (String, String) {
        ("2026-06-01".into(), "2026-06-30".into())
    }
    fn day(hours: Option<i64>, part: i64) -> DayWork {
        DayWork { hours, part }
    }

    #[test]
    fn pays_hours_and_days_by_the_rate_in_force_on_the_day() {
        let worked = HashMap::from([
            ("2026-06-01".to_owned(), day(Some(750), 100)),
            ("2026-06-02".to_owned(), day(None, 50)),
            ("2026-06-20".to_owned(), day(Some(825), 100)),
            ("2026-07-01".to_owned(), day(Some(800), 100)),
        ]);
        let rates = [
            rate("2026-01-01", Basis::Hour, 2_000),
            rate("2026-06-15", Basis::Hour, 3_000),
        ];
        let (pay, missing) = earn_units(Some(&june()), &rates, &worked, None);
        assert!(!missing);
        let got: Vec<_> = pay.iter().map(|p| (p.units, p.amount)).collect();
        assert_eq!(got, [(750, 15_000), (825, 24_750)]);
        let days = [rate("2026-01-01", Basis::Day, 10_001)];
        let (pay, _) = earn_units(Some(&june()), &days, &worked, None);
        assert_eq!(
            (pay[0].units, pay[0].amount),
            (250, 25_003),
            "two and a half days"
        );
    }

    #[test]
    fn typed_hours_win_and_no_hours_at_all_are_reported() {
        let rates = [rate("2026-01-01", Basis::Hour, 2_000)];
        let none = HashMap::new();
        let (pay, missing) = earn_units(Some(&june()), &rates, &none, None);
        assert!(missing);
        assert_eq!(pay[0].amount, 0);
        let (pay, missing) = earn_units(Some(&june()), &rates, &none, Some(152.5));
        assert!(!missing);
        assert_eq!((pay[0].units, pay[0].amount), (15_250, 305_000));
        let (_, missing) = earn_units(Some(&june()), &rates, &none, Some(0.0));
        assert!(!missing, "zero hours is an answer");
        let salary = [rate("2026-01-01", Basis::Month, 0)];
        assert_eq!(
            earn_units(Some(&june()), &salary, &none, Some(5.0)),
            (vec![], false)
        );
        assert_eq!(earn_units(None, &rates, &none, None), (vec![], false));
    }

    #[test]
    fn reads_a_basis_and_names_its_unit() {
        for (text, basis) in [
            ("", Basis::Month),
            ("fixed", Basis::Fixed),
            ("day", Basis::Day),
            ("hour", Basis::Hour),
        ] {
            assert_eq!(Basis::of(text), basis);
        }
        assert_eq!((Basis::Hour.unit(), Basis::Day.unit()), ("hours", "days"));
        assert!(usual_types().iter().all(|t| t.active));
    }
}
