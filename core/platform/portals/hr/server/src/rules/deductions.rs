//! What an organization takes out of pay by rule: pension, insurance, a monthly levy. Every rate, ceiling and band is
//! its own setting; no country's law is in here. One rule can have a share of the employee and one of the employer.
//!
//! A deduction is worked out on the wage of the month as it was earned. Whether it applies at all (the wage limit) is
//! decided by the full monthly wage, so that unpaid leave does not bring someone under the limit for a month.

use super::amount::{Rounding, plain, share, short};
use super::input::{Check, is_month};
use super::to_paise;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    /// A percentage of the wage.
    #[default]
    Percent,
    /// The same amount every month.
    Amount,
    /// An amount by the size of the wage.
    Bands,
}

/// What a deduction is worked out on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Base {
    /// Everything earned in the month.
    #[default]
    Gross,
    /// The first earning of the salary structure.
    Basic,
    /// The earnings named in `lines`.
    Lines,
}

/// Wages up to and including `up_to` (None: without end) take these amounts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Band {
    pub up_to: Option<f64>,
    pub employee: f64,
    pub employer: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Scheme {
    pub id: String,
    pub name: String,
    pub how: How,
    pub base: Base,
    pub lines: Vec<String>,
    /// The employee's and the employer's share: percentages, or amounts a month.
    pub employee: f64,
    pub employer: f64,
    pub bands: Vec<Band>,
    /// The most wage it is worked out on; what is above is left out.
    pub ceiling: Option<f64>,
    /// It applies only while the full monthly wage is at or below this.
    pub limit: Option<f64>,
    /// Whom it applies to; empty: everyone.
    pub countries: Vec<String>,
    pub employment_types: Vec<String>,
    /// The first and the last month it applies to (`YYYY-MM`); empty: always.
    pub from: String,
    pub until: String,
    /// The employee's share comes off before income tax is worked out.
    pub before_tax: bool,
    pub rounding: Rounding,
    pub active: bool,
}

pub const SCHEMES_MAX: usize = 30;
pub const BANDS_MAX: usize = 20;
const MONEY_MAX: f64 = 100_000_000.0;

/// Is this an amount that can be a setting: zero or more, with at most two decimals?
pub fn is_amount(x: f64) -> bool {
    (0.0..=MONEY_MAX).contains(&x) && ((x * 100.0) - (x * 100.0).round()).abs() < 1e-6
}

/// The upper ends of bands or slabs grow, and only the last one may be open.
pub fn check_steps(c: &mut Check, key: &str, ends: &[Option<f64>]) {
    let mut before = 0.0;
    for (i, end) in ends.iter().enumerate() {
        match end {
            None if i + 1 < ends.len() => c.fail(
                &format!("{key}.{i}.upTo"),
                "Only the last step can be without an end",
            ),
            Some(x) if !is_amount(*x) => {
                c.fail(&format!("{key}.{i}.upTo"), "Use an amount of 0 or more");
            }
            Some(x) if *x <= before => c.fail(
                &format!("{key}.{i}.upTo"),
                "Each step must end higher than the one before",
            ),
            _ => {}
        }
        before = end.unwrap_or(before);
    }
}

impl Scheme {
    /// Trims what was typed and checks it.
    pub fn check(&mut self, c: &mut Check) {
        self.name = self.name.trim().to_owned();
        c.required("name", &self.name, "A name", 60);
        self.lines = self.lines.iter().map(|l| l.trim().to_owned()).collect();
        self.lines.retain(|l| !l.is_empty());
        if self.base == Base::Lines && self.lines.is_empty() {
            c.fail("lines", "Name at least one earning");
        }
        let shares = [("employee", self.employee), ("employer", self.employer)];
        for (key, x) in shares {
            match self.how {
                How::Percent if !(0.0..=100.0).contains(&x) => c.fail(key, "Use 0 to 100 percent"),
                How::Amount if !is_amount(x) => c.fail(key, "Use an amount of 0 or more"),
                _ => {}
            }
        }
        if self.how == How::Bands {
            self.check_bands(c);
        } else {
            self.bands.clear();
            if self.employee <= 0.0 && self.employer <= 0.0 {
                c.fail("employee", "Give the employee or the employer a share");
            }
        }
        for (key, x) in [("ceiling", self.ceiling), ("limit", self.limit)] {
            if x.is_some_and(|x| x <= 0.0 || !is_amount(x)) {
                c.fail(key, "Use an amount above 0, or leave it empty");
            }
        }
        for (key, month) in [("from", &self.from), ("until", &self.until)] {
            if !month.is_empty() && !is_month(month) {
                c.fail(key, "Use a YYYY-MM month");
            }
        }
        if !self.from.is_empty() && !self.until.is_empty() && self.until < self.from {
            c.fail("until", "The last month is before the first");
        }
    }

    fn check_bands(&self, c: &mut Check) {
        if self.bands.is_empty() || self.bands.len() > BANDS_MAX {
            c.fail("bands", "Use 1 to 20 bands");
        }
        let ends: Vec<_> = self.bands.iter().map(|b| b.up_to).collect();
        check_steps(c, "bands", &ends);
        for (i, b) in self.bands.iter().enumerate() {
            for (key, x) in [("employee", b.employee), ("employer", b.employer)] {
                if !is_amount(x) {
                    c.fail(&format!("bands.{i}.{key}"), "Use an amount of 0 or more");
                }
            }
        }
    }
}

/// Whose pay it is, as far as the rules ask.
#[derive(Debug, Clone, Copy, Default)]
pub struct Who<'a> {
    pub country: &'a str,
    pub employment_type: &'a str,
    /// Deductions that are switched off for this person.
    pub skip: &'a [String],
}

/// One month's earnings as (name, amount): what was earned, and what a full month would be.
#[derive(Debug, Clone, Default)]
pub struct Wages {
    pub basic: String,
    pub earned: Vec<(String, i64)>,
    pub full: Vec<(String, i64)>,
}

/// What one deduction comes to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Owed {
    pub scheme: String,
    pub name: String,
    pub employee: i64,
    pub employer: i64,
    pub before_tax: bool,
    /// How the employee's and the employer's share were worked out.
    pub note: String,
    pub employer_note: String,
}

fn on(scheme: &Scheme, basic: &str, earnings: &[(String, i64)]) -> i64 {
    let counts = |name: &str| match scheme.base {
        Base::Gross => true,
        Base::Basic => name == basic,
        Base::Lines => scheme.lines.iter().any(|l| l.eq_ignore_ascii_case(name)),
    };
    let sum = earnings.iter().filter(|(name, _)| counts(name));
    sum.map(|(_, amount)| amount).sum()
}

fn applies(s: &Scheme, month: &str, who: &Who) -> bool {
    let listed = |list: &[String], x: &str| list.is_empty() || list.iter().any(|l| l == x);
    s.active
        && (s.from.is_empty() || month >= s.from.as_str())
        && (s.until.is_empty() || month <= s.until.as_str())
        && listed(&s.countries, who.country)
        && listed(&s.employment_types, who.employment_type)
        && !who.skip.contains(&s.id)
}

/// What the rules take out of a month's pay. Nothing earned, nothing taken.
pub fn owed(schemes: &[Scheme], month: &str, who: &Who, wages: &Wages) -> Vec<Owed> {
    let mut out = Vec::new();
    for s in schemes.iter().filter(|s| applies(s, month, who)) {
        let wage = on(s, &wages.basic, &wages.earned);
        let over = |x: f64| on(s, &wages.basic, &wages.full) > to_paise(x);
        if wage <= 0 || s.limit.is_some_and(over) {
            continue;
        }
        let counted = s.ceiling.map_or(wage, |x| wage.min(to_paise(x)));
        let (employee, employer, notes) = match s.how {
            How::Percent => (
                share(counted, s.employee, s.rounding),
                share(counted, s.employer, s.rounding),
                [s.employee, s.employer].map(|p| format!("{}% of {}", short(p), plain(counted))),
            ),
            How::Amount => (
                to_paise(s.employee),
                to_paise(s.employer),
                ["", ""].map(str::to_owned),
            ),
            How::Bands => {
                let within = |b: &&Band| b.up_to.is_none_or(|x| wage <= to_paise(x));
                let Some(band) = s.bands.iter().find(within) else {
                    continue;
                };
                let note = format!("on {}", plain(wage));
                (
                    to_paise(band.employee),
                    to_paise(band.employer),
                    [note.clone(), note],
                )
            }
        };
        if employee > 0 || employer > 0 {
            let [note, employer_note] = notes;
            out.push(Owed {
                scheme: s.id.clone(),
                name: s.name.clone(),
                employee,
                employer,
                before_tax: s.before_tax,
                note,
                employer_note,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pension() -> Scheme {
        Scheme {
            id: "pension".into(),
            name: "Pension".into(),
            base: Base::Basic,
            employee: 12.0,
            employer: 13.0,
            ceiling: Some(15_000.0),
            active: true,
            ..Scheme::default()
        }
    }
    fn wages(basic: i64, other: i64) -> Wages {
        let lines = vec![("Basic".to_owned(), basic), ("Housing".to_owned(), other)];
        Wages {
            basic: "Basic".into(),
            earned: lines.clone(),
            full: lines,
        }
    }
    fn one(s: &Scheme, w: &Wages) -> (i64, i64) {
        let all = owed(
            std::slice::from_ref(s),
            "2026-11",
            &Who {
                country: "IN",
                employment_type: "full-time",
                skip: &[],
            },
            w,
        );
        all.first().map_or((0, 0), |o| (o.employee, o.employer))
    }

    #[test]
    fn a_percentage_stops_at_the_ceiling_and_the_ceiling_itself_counts_in_full() {
        assert_eq!(
            one(&pension(), &wages(1_000_000, 9_000_000)),
            (120_000, 130_000)
        );
        assert_eq!(one(&pension(), &wages(1_499_999, 0)), (180_000, 195_000));
        assert_eq!(one(&pension(), &wages(1_500_000, 0)), (180_000, 195_000));
        assert_eq!(one(&pension(), &wages(1_500_001, 0)), (180_000, 195_000));
        assert_eq!(one(&pension(), &wages(9_900_000, 0)), (180_000, 195_000));
    }

    #[test]
    fn a_wage_limit_includes_its_own_amount_and_looks_at_the_full_month() {
        let insurance = Scheme {
            base: Base::Gross,
            employee: 0.75,
            employer: 3.25,
            ceiling: None,
            limit: Some(21_000.0),
            rounding: Rounding::WholeUp,
            ..pension()
        };
        assert_eq!(
            one(&insurance, &wages(2_000_000, 100_000)),
            (15_800, 68_300)
        );
        assert_eq!(one(&insurance, &wages(2_000_000, 100_001)), (0, 0));
        // Half a month of a wage above the limit stays above it.
        let mut half = wages(2_000_000, 400_000);
        half.earned = vec![("Basic".into(), 1_000_000), ("Housing".into(), 200_000)];
        assert_eq!(one(&insurance, &half), (0, 0));
    }

    #[test]
    fn bands_include_their_upper_end_and_the_last_may_be_open() {
        let band = |up_to, employee| Band {
            up_to,
            employee,
            employer: 0.0,
        };
        let levy = Scheme {
            how: How::Bands,
            base: Base::Gross,
            bands: vec![
                band(Some(10_000.0), 0.0),
                band(Some(20_000.0), 150.0),
                band(None, 200.0),
            ],
            ..pension()
        };
        for (wage, takes) in [
            (1_000_000, 0),
            (1_000_001, 15_000),
            (2_000_000, 15_000),
            (2_000_001, 20_000),
            (99_000_000, 20_000),
        ] {
            assert_eq!(one(&levy, &wages(wage, 0)).0, takes, "{wage}");
        }
        let closed = Scheme {
            bands: vec![band(Some(100.0), 5.0)],
            ..levy
        };
        assert_eq!(one(&closed, &wages(10_001, 0)), (0, 0), "above every band");
    }

    #[test]
    fn nothing_is_taken_from_no_pay_not_even_a_fixed_amount() {
        let club = Scheme {
            how: How::Amount,
            base: Base::Gross,
            employee: 50.0,
            employer: 0.0,
            ..pension()
        };
        assert_eq!(one(&club, &wages(0, 0)), (0, 0));
        assert_eq!(one(&club, &wages(1, 0)), (5_000, 0));
        assert_eq!(one(&pension(), &wages(0, 0)), (0, 0));
    }

    #[test]
    fn applies_to_the_people_the_months_and_the_lines_it_names() {
        let who = Who {
            country: "IN",
            employment_type: "intern",
            skip: &[],
        };
        let w = wages(1_000_000, 500_000);
        let takes = |s: Scheme, who: &Who| owed(&[s], "2026-11", who, &w).len();
        let of = |change: fn(&mut Scheme)| {
            let mut s = pension();
            change(&mut s);
            s
        };
        assert_eq!(takes(pension(), &who), 1);
        assert_eq!(takes(of(|s| s.active = false), &who), 0);
        assert_eq!(takes(of(|s| s.countries = vec!["DE".into()]), &who), 0);
        assert_eq!(
            takes(of(|s| s.employment_types = vec!["intern".into()]), &who),
            1
        );
        assert_eq!(
            takes(of(|s| s.employment_types = vec!["full-time".into()]), &who),
            0
        );
        assert_eq!(takes(of(|s| s.from = "2026-12".into()), &who), 0);
        assert_eq!(takes(of(|s| s.from = "2026-11".into()), &who), 1);
        assert_eq!(takes(of(|s| s.until = "2026-10".into()), &who), 0);
        let skip = ["pension".to_owned()];
        assert_eq!(takes(pension(), &Who { skip: &skip, ..who }), 0);
        let housing = of(|s| {
            s.base = Base::Lines;
            s.lines = vec!["housing".into()];
        });
        let found = owed(&[housing], "2026-11", &who, &w);
        assert_eq!(found[0].employee, 60_000);
        assert_eq!(found[0].note, "12% of 5,000.00");
        assert_eq!(found[0].employer_note, "13% of 5,000.00");
    }

    #[test]
    fn says_what_is_wrong_with_a_rule() {
        let wrong = |mut s: Scheme, field: &str| {
            let mut c = Check::default();
            s.check(&mut c);
            assert!(!c.ok(field), "{field}: {:?}", c.0);
        };
        let mut good = pension();
        let mut c = Check::default();
        good.check(&mut c);
        assert!(c.0.is_empty(), "{:?}", c.0);
        let band = |up_to, employee| Band {
            up_to,
            employee,
            employer: 0.0,
        };
        let bands = |bands| Scheme {
            how: How::Bands,
            bands,
            ..pension()
        };
        wrong(
            Scheme {
                name: " ".into(),
                ..pension()
            },
            "name",
        );
        wrong(
            Scheme {
                base: Base::Lines,
                lines: vec![" ".into()],
                ..pension()
            },
            "lines",
        );
        wrong(
            Scheme {
                employer: 101.0,
                ..pension()
            },
            "employer",
        );
        wrong(
            Scheme {
                employee: 0.0,
                employer: 0.0,
                ..pension()
            },
            "employee",
        );
        wrong(
            Scheme {
                how: How::Amount,
                employee: 1.234,
                ..pension()
            },
            "employee",
        );
        wrong(
            Scheme {
                ceiling: Some(0.0),
                ..pension()
            },
            "ceiling",
        );
        wrong(
            Scheme {
                limit: Some(-1.0),
                ..pension()
            },
            "limit",
        );
        wrong(
            Scheme {
                from: "May".into(),
                ..pension()
            },
            "from",
        );
        wrong(
            Scheme {
                from: "2026-05".into(),
                until: "2026-04".into(),
                ..pension()
            },
            "until",
        );
        wrong(bands(vec![]), "bands");
        wrong(
            bands(vec![band(None, 1.0), band(Some(5.0), 1.0)]),
            "bands.0.upTo",
        );
        wrong(
            bands(vec![band(Some(5.0), 1.0), band(Some(5.0), 1.0)]),
            "bands.1.upTo",
        );
        wrong(bands(vec![band(Some(-5.0), 1.0)]), "bands.0.upTo");
        wrong(bands(vec![band(Some(5.0), -1.0)]), "bands.0.employee");
    }
}
