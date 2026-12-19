//! What one month pays each person: the salary lines of a run, worked out from pay revisions, leave, attendance,
//! targets and the payroll rules. Nothing is written here.

use super::payroll::by_run;
use crate::pay_rules::{self, Choice, PayRules};
use crate::rules::amount::{hundredths, plain, short};
use crate::rules::deductions::{Owed, Wages, Who, owed};
use crate::rules::employee::{Kind, lines_of};
use crate::rules::pay_types::{Basis, DayWork, earn_units};
use crate::rules::payroll::{
    IssueFacts, Revision, earn_month, employed_window, is_fixed, is_target_linked, issues_for,
    line_totals, pay_date_for, variable_for,
};
use crate::rules::tax::{Facts, months_between, tax_year, withhold};
use crate::rules::{to_paise, to_rupees};
use crate::setup;
use crate::store::{self, Settings, b, conflict, leave_data, n, opt, s};
use portal_engine::calendar::{first_day_of, last_day_of};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

/// What a recompute keeps of a line: HR's adjustments, a hold, and hours or days that HR entered.
#[derive(Default)]
pub struct Kept {
    pub adjustments: Vec<Value>,
    pub held: bool,
    pub hold_reason: Value,
    pub units: Option<f64>,
}

impl Kept {
    pub fn of(line: &RecordView) -> Self {
        let v = &line.values;
        let workings: Value = serde_json::from_str(s(v, "workings")).unwrap_or_default();
        Self {
            adjustments: serde_json::from_str(s(v, "adjustments")).unwrap_or_default(),
            held: b(v, "held"),
            hold_reason: v.get("holdReason").cloned().unwrap_or(Value::Null),
            units: workings["typed"].as_f64(),
        }
    }
}

/// A month of the tax year that another run paid.
struct Earlier {
    employee: String,
    taxable: i64,
    tax: i64,
}

/// Everything a month's lines are worked out from, loaded in a fixed number of reads.
pub struct MonthInputs {
    month: String,
    /// The day salaries are paid.
    pay_on: String,
    /// Everyone who works on a day of the month.
    pub employed: Vec<RecordView>,
    /// Whose employment type is not paid in payroll.
    pub not_paid: HashSet<String>,
    /// Employee to the other run that pays them this month.
    pub taken: HashMap<String, String>,
    /// The ones this run can pay.
    pub people: Vec<RecordView>,
    revisions: HashMap<String, Vec<Revision>>,
    /// email → day → unpaid share
    unpaid: HashMap<String, HashMap<String, f64>>,
    pending: HashSet<String>,
    /// email → reviewed targets not paid in another run
    reviewed: HashMap<String, Vec<RecordView>>,
    unreviewed: HashSet<String>,
    /// What salaries are paid in: the organization's currency.
    pub currency: String,
    rules: PayRules,
    choices: HashMap<String, Choice>,
    /// Employee to the country they work in.
    countries: HashMap<String, String>,
    /// email → day → what was worked
    worked: HashMap<String, HashMap<String, DayWork>>,
    /// What earlier runs of the tax year paid.
    earlier: Vec<Earlier>,
}

pub async fn load_inputs(
    records: &Records,
    org: &str,
    month: &str,
    run_id: &str,
    actor: &Actor,
) -> ApiResult<MonthInputs> {
    let none = Map::new();
    let settings = &Settings::from(&store::settings(records, org, actor).await?);
    let data = leave_data(records, org).await?;
    let rules = pay_rules::of(records, org).await?;
    let currency = records.currency(org);
    let (first, last) = (first_day_of(month), last_day_of(month));
    let employed: Vec<RecordView> = records
        .all(org, "employees", &none)
        .await?
        .into_iter()
        .filter(|p| {
            let v = &p.values;
            opt(v, "joinDate").is_some_and(|j| j <= last.as_str())
                && match s(v, "status") {
                    "exited" => opt(v, "exitDate").is_some_and(|e| e >= first.as_str()),
                    _ => true,
                }
        })
        .collect();
    let mut revisions: HashMap<String, Vec<Revision>> = HashMap::new();
    for c in records.all(org, "compensation", &none).await? {
        revisions
            .entry(s(&c.values, "employee").to_owned())
            .or_default()
            .push(Revision {
                id: c.id.clone(),
                effective_from: s(&c.values, "effectiveFrom").to_owned(),
                currency: opt(&c.values, "currency")
                    .map_or_else(|| currency.clone(), str::to_owned),
                basis: Basis::of(s(&c.values, "basis")),
                pay_type: s(&c.values, "payType").to_owned(),
                rate: to_paise(n(&c.values, "rate").unwrap_or(0.0)),
                lines: lines_of(c.values.get("lines")),
            });
    }
    let lines = records.all(org, "payroll-lines", &none).await?;
    let (_, year_from, _) = tax_year(month, rules.tax.start_month);
    let earlier = lines
        .iter()
        .map(|l| &l.values)
        .filter(|v| {
            s(v, "run") != run_id && s(v, "month") >= year_from.as_str() && s(v, "month") < month
        })
        .filter_map(|v| {
            Some(Earlier {
                employee: s(v, "employee").to_owned(),
                taxable: to_paise(n(v, "taxable")?),
                tax: to_paise(n(v, "tax").unwrap_or(0.0)),
            })
        })
        .collect();
    let mut worked: HashMap<String, HashMap<String, DayWork>> = HashMap::new();
    if revisions.values().flatten().any(|r| r.basis.by_unit()) {
        for m in records.all(org, "attendance", &none).await? {
            let v = &m.values;
            if s(v, "day").starts_with(month) {
                let work = DayWork {
                    hours: n(v, "hours").map(hundredths),
                    part: hundredths(rules.part_of(s(v, "status"))),
                };
                let days = worked.entry(s(v, "employee").to_lowercase()).or_default();
                days.insert(s(v, "day").to_owned(), work);
            }
        }
    }
    let taken: HashMap<String, String> = lines
        .iter()
        .map(|l| &l.values)
        .filter(|v| s(v, "month") == month && s(v, "run") != run_id)
        .map(|v| (s(v, "employee").to_owned(), s(v, "run").to_owned()))
        .collect();
    let kinds = setup::all(records, org).await?;
    let not_paid: HashSet<String> = employed
        .iter()
        .filter(|p| !setup::is_paid(&kinds, s(&p.values, "employmentType")))
        .map(|p| p.id.clone())
        .collect();
    let people: Vec<RecordView> = employed
        .iter()
        .filter(|p| revisions.contains_key(&p.id))
        .filter(|p| !not_paid.contains(&p.id) && !taken.contains_key(&p.id))
        .cloned()
        .collect();
    // Variable pay never reaches back before the first run: earlier months were paid outside payroll.
    let other_runs = records.all(org, "payroll-runs", &none).await?;
    let floor = other_runs
        .iter()
        .filter(|r| r.id != run_id)
        .map(|r| s(&r.values, "month").to_owned())
        .filter(|m| m.as_str() < month)
        .min()
        .unwrap_or_else(|| month.to_owned());
    let floor_first = first_day_of(&floor);
    let mut unpaid: HashMap<String, HashMap<String, f64>> = HashMap::new();
    let mut pending = HashSet::new();
    for l in &data.leave {
        let v = &l.values;
        let email = s(v, "employee").to_lowercase();
        let (start, end) = (s(v, "startDate"), s(v, "endDate"));
        if s(v, "status") == "pending" && end >= first.as_str() && start <= last.as_str() {
            pending.insert(email.clone());
        }
        if s(v, "status") == "approved"
            && !data.paid(s(v, "leaveType"))
            && end >= floor_first.as_str()
            && start <= last.as_str()
        {
            let days = unpaid.entry(email).or_default();
            for (day, d) in data.days_of(l, settings) {
                *days.entry(day).or_insert(0.0) += d;
            }
        }
    }
    let claimed: HashSet<String> = lines
        .iter()
        .filter(|l| s(&l.values, "run") != run_id)
        .flat_map(|l| {
            serde_json::from_str::<Vec<Value>>(s(&l.values, "breakdown"))
                .unwrap_or_default()
                .into_iter()
                .filter_map(|e| e.get("target").and_then(Value::as_str).map(str::to_owned))
        })
        .collect();
    let mut reviewed: HashMap<String, Vec<RecordView>> = HashMap::new();
    let mut unreviewed = HashSet::new();
    for t in records.all(org, "targets", &none).await? {
        let v = &t.values;
        let (tm, email) = (s(v, "month").to_owned(), s(v, "employee").to_lowercase());
        if tm.as_str() < floor.as_str() || tm.as_str() > month {
            continue;
        }
        if s(v, "status") == "reviewed"
            && n(v, "completionPercent").is_some()
            && !claimed.contains(&t.id)
        {
            reviewed.entry(email).or_default().push(t);
        } else if s(v, "status") != "reviewed" && tm == month {
            unreviewed.insert(email);
        }
    }
    let country = |p: &RecordView| data.country_of(s(&p.values, "email")).to_owned();
    Ok(MonthInputs {
        month: month.to_owned(),
        pay_on: pay_date_for(month, settings.schedule.timing, settings.schedule.pay_day),
        countries: people.iter().map(|p| (p.id.clone(), country(p))).collect(),
        choices: pay_rules::choices(records, org).await?,
        rules,
        worked,
        earlier,
        employed,
        not_paid,
        taken,
        currency,
        people,
        revisions,
        unpaid,
        pending,
        reviewed,
        unreviewed,
    })
}

impl MonthInputs {
    /// The tax year around this month for one person: `taxable` is this month's pay, `usual` a full month's.
    fn year(&self, p: &RecordView, taxable: i64, usual: i64) -> (i32, Facts) {
        let (year, first, last) = tax_year(&self.month, self.rules.tax.start_month);
        let of = |key: &str| opt(&p.values, key).and_then(|d| d.get(..7));
        let from = of("joinDate").map_or(first.as_str(), |j| j.max(&first));
        let to = of("exitDate").map_or(last.as_str(), |e| e.min(&last));
        let before: Vec<&Earlier> = self.earlier.iter().filter(|e| e.employee == p.id).collect();
        let passed = months_between(from, &self.month) - 1;
        let facts = Facts {
            taxable,
            usual,
            paid: before.iter().map(|e| e.taxable).sum(),
            withheld: before.iter().map(|e| e.tax).sum(),
            months: months_between(from, to),
            outside: (passed - i64::try_from(before.len()).unwrap_or(passed)).max(0),
            left: months_between(&self.month, to),
        };
        (year, facts)
    }
}

/// The lines of a payslip while they are collected: what is shown, and what counts for the totals.
#[derive(Default)]
struct Paper {
    shown: Vec<Value>,
    parts: Vec<(Kind, i64)>,
    /// Earnings that deductions and tax are worked out on.
    earned: Vec<(String, i64)>,
}

impl Paper {
    fn add(&mut self, label: &str, kind: Kind, amount: i64, more: Value) {
        let mut entry = json!({ "label": label, "kind": kind, "amount": to_rupees(amount) });
        if let (Some(e), Value::Object(more)) = (entry.as_object_mut(), more) {
            e.extend(more);
        }
        self.shown.push(entry);
        self.parts.push((kind, amount));
        if kind == Kind::Earning {
            self.earned.push((label.to_owned(), amount));
        }
    }

    fn take(&mut self, o: &Owed) {
        for (kind, amount, note) in [
            (Kind::Deduction, o.employee, &o.note),
            (Kind::Employer, o.employer, &o.employer_note),
        ] {
            if amount > 0 {
                let more = json!({ "scheme": o.scheme, "note": note });
                self.add(&o.name, kind, amount, more);
            }
        }
    }
}

/// One person's salary line for the month, or None when they were not employed on any of its days.
pub fn line_for(
    p: &RecordView,
    run_id: &str,
    inputs: &MonthInputs,
    kept: &Kept,
) -> Option<Map<String, Value>> {
    let v = &p.values;
    let month = inputs.month.as_str();
    let email = s(v, "email").to_lowercase();
    let joining = s(v, "joinDate");
    let last = opt(v, "exitDate");
    let window = employed_window(month, joining, last)?;
    let revisions = inputs.revisions.get(&p.id).map_or(&[][..], Vec::as_slice);
    let none = HashMap::new();
    let unpaid = inputs.unpaid.get(&email).unwrap_or(&none);
    let fixed = earn_month(month, Some(&window), revisions, unpaid, is_fixed);
    let mut paper = Paper::default();
    for l in &fixed.lines {
        let more = json!({ "monthly": to_rupees(l.monthly_paise) });
        paper.add(&l.label, l.kind, l.amount_paise, more);
    }
    let nothing = HashMap::new();
    let worked = inputs.worked.get(&email).unwrap_or(&nothing);
    let (by_unit, no_units) = earn_units(Some(&window), revisions, worked, kept.units);
    for u in &by_unit {
        let (units, rate) = (u.units, to_rupees(u.rate));
        let note = format!(
            "{} {} at {}",
            short(to_rupees(units)),
            u.basis.unit(),
            plain(u.rate)
        );
        let more = json!({ "note": note, "units": to_rupees(units), "rate": rate });
        paper.add(&u.name, Kind::Earning, u.amount, more);
    }
    for t in inputs.reviewed.get(&email).map_or(&[][..], Vec::as_slice) {
        let tm = s(&t.values, "month");
        let tw = employed_window(tm, joining, last);
        let earned = earn_month(tm, tw.as_ref(), revisions, unpaid, is_target_linked);
        let percent = n(&t.values, "completionPercent").unwrap_or(0.0);
        for (label, base, amount) in variable_for(&earned, percent) {
            let more = json!({
                "base": to_rupees(base), "targetLinked": true, "percent": percent.clamp(0.0, 100.0),
                "targetMonth": tm, "target": t.id,
            });
            paper.add(&format!("{label} ({tm})"), Kind::Earning, amount, more);
        }
    }
    for (kind, amount, counts) in kept.adjustments.iter().map(adjustment) {
        paper.parts.push((kind, amount));
        if counts {
            paper.earned.push((String::new(), amount));
        }
    }
    let current = fixed.last_revision.as_ref();
    let basic = |r: &Revision| {
        r.lines
            .iter()
            .find(|l| l.kind == Kind::Earning)
            .map(|l| l.label.clone())
    };
    let mut wages = Wages {
        basic: current
            .and_then(basic)
            .or_else(|| by_unit.last().map(|u| u.name.clone()))
            .unwrap_or_default(),
        earned: std::mem::take(&mut paper.earned),
        full: Vec::new(),
    };
    wages.full = match current {
        Some(r) if !r.basis.by_unit() => r
            .lines
            .iter()
            .filter(|l| l.kind == Kind::Earning && is_fixed(l))
            .map(|l| (l.label.clone(), l.monthly_paise))
            .collect(),
        _ => wages.earned.clone(),
    };
    let choice = inputs.choices.get(&p.id).cloned().unwrap_or_default();
    let who = Who {
        country: inputs.countries.get(&p.id).map_or("", String::as_str),
        employment_type: s(v, "employmentType"),
        skip: &choice.skip,
    };
    let schemes = &inputs.rules.deductions;
    let taken = owed(schemes, month, &who, &wages);
    taken.iter().for_each(|o| paper.take(o));
    let taxable = after(&wages.earned, &taken);
    let whole = Wages {
        earned: wages.full.clone(),
        ..wages.clone()
    };
    let usual = after(&wages.full, &owed(schemes, month, &who, &whole));
    let (year, facts) = inputs.year(p, taxable, usual);
    let rule = &inputs.rules.tax;
    let tax = withhold(rule, &inputs.rules.tax_tables, &choice.tax, year, &facts);
    if tax.amount > 0 {
        let more = json!({ "tax": true, "note": tax.note });
        paper.add(&rule.label, Kind::Deduction, tax.amount, more);
    }
    let totals = line_totals(&paper.parts);
    let currency = current.map_or(inputs.currency.as_str(), |r| r.currency.as_str());
    let has_target_pay = revisions
        .iter()
        .any(|r| r.lines.iter().any(is_target_linked));
    let issues: Vec<&str> = issues_for(&IssueFacts {
        covered_days: fixed.covered_days,
        currency,
        paid_in: &inputs.currency,
        has_bank: opt(v, "bankAccountMasked").is_some() && opt(v, "ifsc").is_some(),
        net_paise: totals.net,
        pending_leave: inputs.pending.contains(&email),
        unreviewed_variable: has_target_pay && inputs.unreviewed.contains(&email),
        no_units,
        no_tax_table: tax.no_table,
    })
    .into_iter()
    .map(|i| i.as_str())
    .collect();
    let units: i64 = by_unit.iter().map(|u| u.units).sum();
    let workings = json!({
        "basis": current.map(|r| r.basis), "typed": kept.units, "usual": to_rupees(usual),
        "taxYear": year, "yearIncome": tax.year.map(|y| to_rupees(y.0)), "yearTax": tax.year.map(|y| to_rupees(y.1)),
        "withheld": to_rupees(facts.withheld), "monthsLeft": facts.left,
    });
    let text = |key: &str| opt(v, key).map_or(Value::Null, |x| json!(x));
    let line = json!({
        "employeeName": s(v, "name"), "run": run_id, "employee": p.id, "employeeEmail": email,
        "employeeCode": text("employeeCode"), "department": text("department"),
        "month": month, "payOn": inputs.pay_on, "daysInMonth": fixed.days_in_month,
        "payableDays": fixed.payable_days, "lopDays": fixed.lop_days,
        "payType": current.map(|r| r.pay_type.as_str()).filter(|t| !t.is_empty()),
        "units": (!by_unit.is_empty() && !no_units).then(|| to_rupees(units)),
        "gross": to_rupees(totals.gross), "deductions": to_rupees(totals.deductions), "net": to_rupees(totals.net),
        "employer": to_rupees(totals.employer), "taxable": to_rupees(taxable), "tax": to_rupees(tax.amount),
        "held": kept.held, "holdReason": kept.hold_reason, "issues": issues,
        "breakdown": Value::Array(paper.shown).to_string(),
        "adjustments": Value::Array(kept.adjustments.clone()).to_string(),
        "workings": workings.to_string(), "published": false,
    });
    line.as_object().cloned()
}

/// What counts for income tax: the earnings less the deductions that come off before it.
fn after(earnings: &[(String, i64)], taken: &[Owed]) -> i64 {
    let earned: i64 = earnings.iter().map(|(_, amount)| amount).sum();
    let off: i64 = taken
        .iter()
        .filter(|o| o.before_tax)
        .map(|o| o.employee)
        .sum();
    (earned - off).max(0)
}

/// One of HR's additions or deductions: its side, the amount, and whether it counts as pay for deductions and tax.
fn adjustment(a: &Value) -> (Kind, i64, bool) {
    let kind = if a["kind"] == "deduction" {
        Kind::Deduction
    } else {
        Kind::Earning
    };
    let counts = kind == Kind::Earning && a["taxFree"] != true;
    (kind, to_paise(a["amount"].as_f64().unwrap_or(0.0)), counts)
}

/// A line as it is kept, and as it works out now: nothing when the person is not in the run (yet, or any more).
pub type Worked = (Option<RecordView>, Option<Map<String, Value>>);

/// The run's lines worked out again, keeping adjustments and holds. Nothing is written.
pub async fn work_out(
    records: &Records,
    org: &str,
    run: &RecordView,
    actor: &Actor,
) -> ApiResult<Vec<Worked>> {
    let month = s(&run.values, "month").to_owned();
    let mut inputs = load_inputs(records, org, &month, &run.id, actor).await?;
    let chosen: Option<Vec<String>> = serde_json::from_str(s(&run.values, "people")).ok();
    if let Some(chosen) = chosen {
        inputs.people.retain(|p| chosen.contains(&p.id));
    }
    let existing = records.all(org, "payroll-lines", &by_run(&run.id)).await?;
    let mut by_employee: HashMap<String, RecordView> = existing
        .into_iter()
        .map(|l| (s(&l.values, "employee").to_owned(), l))
        .collect();
    let mut out = Vec::new();
    for p in &inputs.people {
        let old = by_employee.remove(&p.id);
        let kept = old.as_ref().map(Kept::of).unwrap_or_default();
        let now = line_for(p, &run.id, &inputs, &kept);
        if old.is_some() || now.is_some() {
            out.push((old, now));
        }
    }
    out.extend(by_employee.into_values().map(|l| (Some(l), None)));
    Ok(out)
}

/// One line of a draft run again, with `kept` in place of what it had.
pub async fn rework(
    records: &Records,
    org: &str,
    run: &RecordView,
    line: &RecordView,
    kept: &Kept,
    actor: &Actor,
) -> ApiResult<Map<String, Value>> {
    let inputs = load_inputs(records, org, s(&run.values, "month"), &run.id, actor).await?;
    let person = inputs
        .people
        .iter()
        .find(|p| p.id == s(&line.values, "employee"));
    let now = person.and_then(|p| line_for(p, &run.id, &inputs, kept));
    now.ok_or_else(|| conflict("This person is no longer paid in this run. Recompute it first."))
}

/// What a month would pay one person, as their line; None when a run cannot pay them.
pub async fn estimate(
    records: &Records,
    org: &str,
    actor: &Actor,
    employee: &str,
    month: &str,
) -> ApiResult<Option<Map<String, Value>>> {
    let mut inputs = load_inputs(records, org, month, "", actor).await?;
    let person = inputs.employed.iter().position(|p| p.id == employee);
    let person = person.map(|at| inputs.employed.swap_remove(at));
    Ok(person
        .filter(|p| inputs.revisions.contains_key(&p.id))
        .and_then(|p| line_for(&p, "", &inputs, &Kept::default())))
}
