//! What the HR desk sends, and the checks it must pass before anything is written. The wording matches the forms,
//! so a message the server sends lands under the same field.

use super::deductions::is_amount;
use super::employee::{Kind, StoredLine};
use super::payroll::{AMOUNT_MAX, LABEL_MAX, NOTE_MAX};
use portal_engine::error::ApiError;
use portal_engine::values::{FieldErrors, is_date, is_email};
use serde::Deserialize;
use serde_json::{Map, Value};

pub const NAME_MAX: usize = 60;
pub const TITLE_MAX: usize = 120;
pub const DEPARTMENT_MAX: usize = 80;
pub const LOCATION_MAX: usize = 80;
pub const ADDRESS_MAX: usize = 500;
/// "Name (relation), phone", as the Employee portal writes it.
pub const EMERGENCY_MAX: usize = 200;
pub const LONG_NOTE_MAX: usize = 1000;
pub const BANK_NAME_MAX: usize = 80;
pub const CODE_MAX: usize = 24;
pub const COMPONENTS_MAX: usize = 20;
pub const NOTICE_DAYS_MAX: f64 = 365.0;
pub const ADJUST_MAX: f64 = 365.0;

pub const JOB_REASONS: [&str; 5] = [
    "promotion",
    "transfer",
    "role-change",
    "manager-change",
    "correction",
];
pub const PAY_REASONS: [&str; 4] = ["hire", "revision", "promotion", "correction"];

/// Collects field messages; `done` answers 422 with all of them, or Ok.
#[derive(Default)]
pub struct Check(pub FieldErrors);

impl Check {
    pub fn fail(&mut self, key: &str, message: impl Into<String>) {
        self.0
            .entry(key.to_owned())
            .or_insert_with(|| message.into());
    }
    pub fn ok(&self, key: &str) -> bool {
        !self.0.contains_key(key)
    }
    /// A text that must be there, at most `max` characters.
    pub fn required(&mut self, key: &str, value: &str, label: &str, max: usize) {
        if value.trim().is_empty() {
            self.fail(key, format!("{label} is required"));
        } else {
            self.max(key, value, max);
        }
    }
    pub fn max(&mut self, key: &str, value: &str, max: usize) {
        if value.trim().chars().count() > max {
            self.fail(key, format!("Must be at most {max} characters"));
        }
    }
    pub fn opt_max(&mut self, key: &str, value: Option<&String>, max: usize) {
        if let Some(v) = value {
            self.max(key, v, max);
        }
    }
    pub fn date(&mut self, key: &str, value: &str, label: &str) {
        if !is_date(value.trim()) {
            self.fail(key, format!("{label} must be a date (YYYY-MM-DD)"));
        }
    }
    pub fn opt_date(&mut self, key: &str, value: Option<&String>, label: &str) {
        if let Some(v) = value.filter(|v| !v.trim().is_empty()) {
            self.date(key, v, label);
        }
    }
    pub fn opt_email(&mut self, key: &str, value: Option<&String>, label: &str) {
        if let Some(v) = value.filter(|v| !v.trim().is_empty())
            && !is_email(v.trim())
        {
            self.fail(key, format!("Enter a valid {}", label.to_lowercase()));
        }
    }
    pub fn one_of(&mut self, key: &str, value: &str, options: &[&str], message: &str) {
        if !options.contains(&value) {
            self.fail(key, message);
        }
    }
    /// A choice from the organization's own list (`Records::choices`).
    pub fn choice(&mut self, key: &str, value: &str, options: &[(String, String)], message: &str) {
        if !options.iter().any(|(v, _)| v == value) {
            self.fail(key, message);
        }
    }
    pub fn note(
        &mut self,
        key: &str,
        value: Option<&String>,
        at_least_three: Option<&str>,
        max: usize,
    ) {
        let v = value.map_or("", |s| s.trim());
        match at_least_three {
            Some(message) if v.chars().count() < 3 => self.fail(key, message),
            _ => self.max(key, v, max),
        }
    }
    pub fn done(self) -> Result<(), ApiError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(ApiError::invalid(self.0))
        }
    }
}

pub fn is_account_number(s: &str) -> bool {
    (6..=18).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}
/// An ID of any country (IFSC, sort code, routing number, IBAN, PAN, SSN, VAT number, UAN): `min` to `max` letters
/// and digits, which may be set apart by spaces, dots, slashes and hyphens.
fn is_id(s: &str, min: usize, max: usize) -> bool {
    let b = s.as_bytes();
    (min..=max).contains(&b.len())
        && b[0].is_ascii_alphanumeric()
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b' ' | b'.' | b'/' | b'-'))
}
pub fn is_bank_code(s: &str) -> bool {
    is_id(s, 4, 34)
}
pub fn is_tax_id(s: &str) -> bool {
    is_id(s, 4, 30)
}
pub fn is_social_id(s: &str) -> bool {
    is_id(s, 4, 30)
}
/// A time of the day: 09:30.
pub fn is_clock(s: &str) -> bool {
    let Some((h, m)) = s.split_once(':') else {
        return false;
    };
    let two =
        |part: &str, below: u32| part.len() == 2 && part.parse::<u32>().is_ok_and(|n| n < below);
    two(h, 24) && two(m, 60)
}
/// A web address that can be opened.
pub fn is_link(s: &str) -> bool {
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"));
    s.len() <= 500 && !s.contains(char::is_whitespace) && rest.is_some_and(|r| r.len() > 2)
}
pub fn is_month(s: &str) -> bool {
    portal_engine::calendar::parse_month(s).is_some() && s.len() == 7
}

/// Trimmed text, or None when blank.
pub fn clean(value: Option<&String>) -> Option<String> {
    value.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

/// A text value for a record: the trimmed text, or null.
pub fn text_value(value: Option<&String>) -> Value {
    clean(value).map_or(Value::Null, Value::String)
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct JobInput {
    pub job_title: String,
    pub department: Option<String>,
    pub manager_id: Option<String>,
    pub location: Option<String>,
    pub employment_type: String,
    pub probation_end_date: Option<String>,
    pub notice_period_days: Option<f64>,
    pub effective_date: String,
    pub reason: String,
    /// A few words for the history (a job change only).
    pub note: Option<String>,
}

/// The job fields of a hire or a job change; `joining` checks the probation date.
pub fn check_job(c: &mut Check, j: &JobInput, joining: &str) {
    c.required("jobTitle", &j.job_title, "Job title", TITLE_MAX);
    c.opt_max("department", j.department.as_ref(), DEPARTMENT_MAX);
    c.opt_max("location", j.location.as_ref(), LOCATION_MAX);
    c.opt_date(
        "probationEndDate",
        j.probation_end_date.as_ref(),
        "Probation end date",
    );
    if let Some(p) = clean(j.probation_end_date.as_ref())
        && c.ok("probationEndDate")
        && is_date(joining)
        && p.as_str() < joining
    {
        c.fail(
            "probationEndDate",
            "Probation must end on or after the joining date",
        );
    }
    if let Some(n) = j.notice_period_days {
        if n.fract() != 0.0 {
            c.fail("noticePeriodDays", "Notice period must be whole days");
        } else if n < 0.0 {
            c.fail("noticePeriodDays", "Notice period cannot be negative");
        } else if n > NOTICE_DAYS_MAX {
            c.fail("noticePeriodDays", "Notice period is at most 365 days");
        }
    }
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct PersonalInput {
    pub name: String,
    pub phone: Option<String>,
    pub personal_email: Option<String>,
    pub date_of_birth: Option<String>,
    pub gender: Option<String>,
    pub address: Option<String>,
    pub permanent_address: Option<String>,
    pub emergency_contact: Option<String>,
}

pub fn check_personal(c: &mut Check, p: &PersonalInput) {
    c.required("name", &p.name, "Name", NAME_MAX * 2);
    c.opt_email("personalEmail", p.personal_email.as_ref(), "Personal email");
    c.opt_date("dateOfBirth", p.date_of_birth.as_ref(), "Date of birth");
    c.opt_max("address", p.address.as_ref(), ADDRESS_MAX);
    c.opt_max(
        "permanentAddress",
        p.permanent_address.as_ref(),
        ADDRESS_MAX,
    );
    c.opt_max(
        "emergencyContact",
        p.emergency_contact.as_ref(),
        EMERGENCY_MAX,
    );
    c.opt_max("phone", p.phone.as_ref(), 32);
}

pub fn personal_values(p: &PersonalInput) -> Map<String, Value> {
    let mut v = Map::new();
    v.insert("name".into(), Value::String(p.name.trim().to_owned()));
    v.insert("phone".into(), text_value(p.phone.as_ref()));
    v.insert(
        "personalEmail".into(),
        clean(p.personal_email.as_ref()).map_or(Value::Null, |e| Value::String(e.to_lowercase())),
    );
    v.insert("dateOfBirth".into(), text_value(p.date_of_birth.as_ref()));
    v.insert("gender".into(), text_value(p.gender.as_ref()));
    v.insert("address".into(), text_value(p.address.as_ref()));
    v.insert(
        "permanentAddress".into(),
        text_value(p.permanent_address.as_ref()),
    );
    v.insert(
        "emergencyContact".into(),
        text_value(p.emergency_contact.as_ref()),
    );
    v
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct BankInput {
    pub account_name: Option<String>,
    pub account_number: Option<String>,
    pub ifsc: Option<String>,
    pub bank_name: Option<String>,
    pub pan: Option<String>,
    pub uan: Option<String>,
    pub reason: Option<String>,
}

impl BankInput {
    pub fn ifsc(&self) -> Option<String> {
        clean(self.ifsc.as_ref()).map(|s| s.to_uppercase())
    }
    pub fn pan(&self) -> Option<String> {
        clean(self.pan.as_ref()).map(|s| s.to_uppercase())
    }
    pub fn uan(&self) -> Option<String> {
        clean(self.uan.as_ref()).map(|s| s.to_uppercase())
    }
}

pub const BANK_CODE_INVALID: &str =
    "Enter a valid bank code (IFSC, sort code, routing number, SWIFT or IBAN)";
const TAX_ID_INVALID: &str = "Enter a valid tax ID (4 to 30 letters or digits)";
const SOCIAL_ID_INVALID: &str =
    "Enter a valid social security or pension number (4 to 30 letters or digits)";

pub fn check_bank(c: &mut Check, b: &BankInput) {
    c.opt_max("accountName", b.account_name.as_ref(), NAME_MAX * 2);
    if let Some(n) = clean(b.account_number.as_ref())
        && !is_account_number(&n)
    {
        c.fail("accountNumber", "Account number is 6 to 18 digits");
    }
    if b.ifsc().is_some_and(|s| !is_bank_code(&s)) {
        c.fail("ifsc", BANK_CODE_INVALID);
    }
    c.opt_max("bankName", b.bank_name.as_ref(), BANK_NAME_MAX);
    if b.pan().is_some_and(|s| !is_tax_id(&s)) {
        c.fail("pan", TAX_ID_INVALID);
    }
    if b.uan().is_some_and(|s| !is_social_id(&s)) {
        c.fail("uan", SOCIAL_ID_INVALID);
    }
}

/// The employee fields a bank input sets: the masked tail only (the full number is sealed, see `bank.rs`).
pub fn bank_values(b: &BankInput) -> Map<String, Value> {
    let mut v = Map::new();
    let number = clean(b.account_number.as_ref());
    v.insert(
        "bankAccountName".into(),
        text_value(b.account_name.as_ref()),
    );
    v.insert(
        "bankAccountMasked".into(),
        number.as_deref().map_or(Value::Null, |n| {
            Value::String(super::employee::masked_account(n))
        }),
    );
    v.insert("ifsc".into(), b.ifsc().map_or(Value::Null, Value::String));
    v.insert("bankName".into(), text_value(b.bank_name.as_ref()));
    v.insert("pan".into(), b.pan().map_or(Value::Null, Value::String));
    v.insert("uan".into(), b.uan().map_or(Value::Null, Value::String));
    v
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct CompInput {
    pub effective_from: String,
    pub reason: String,
    pub currency: String,
    /// One of the organization's pay types (its id); without one, a monthly salary.
    pub pay_type: Option<String>,
    /// What an hour or a day pays, for the types that work by a rate.
    pub rate: Option<f64>,
    pub lines: Vec<StoredLine>,
    pub note: Option<String>,
}

/// `by_rate`: the pay type works by a rate for each hour or day, so there are no monthly lines.
pub fn check_compensation(c: &mut Check, p: &CompInput, by_rate: bool) {
    c.date("effectiveFrom", &p.effective_from, "Effective date");
    c.one_of("reason", &p.reason, &PAY_REASONS, "Choose a reason");
    let currency = p.currency.trim();
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_alphabetic()) {
        c.fail("currency", "Use a 3-letter currency code");
    }
    c.opt_max("note", p.note.as_ref(), LONG_NOTE_MAX);
    if by_rate {
        match p.rate {
            Some(x) if x > 0.0 && is_amount(x) => {}
            _ => c.fail("rate", "Enter a rate above zero, with at most two decimals"),
        }
        return;
    }
    if p.lines.is_empty() {
        c.fail("lines", "Add at least one pay line");
    } else if p.lines.len() > COMPONENTS_MAX {
        c.fail("lines", "At most 20 pay lines");
    }
    for (i, l) in p.lines.iter().enumerate() {
        if l.label.trim().is_empty() {
            c.fail(&format!("lines.{i}.label"), "Pay line name is required");
        } else if l.label.trim().chars().count() > LABEL_MAX {
            c.fail(&format!("lines.{i}.label"), "Must be at most 60 characters");
        }
        if l.amount < 0.0 {
            c.fail(&format!("lines.{i}.amount"), "Amounts cannot be negative");
        } else if l.amount > AMOUNT_MAX {
            c.fail(&format!("lines.{i}.amount"), "Amount is too large");
        }
    }
    if !p.lines.is_empty()
        && !p
            .lines
            .iter()
            .any(|l| l.kind == Kind::Earning && l.amount > 0.0)
    {
        c.fail("lines", "Add at least one earning above zero");
    }
    if p.lines
        .iter()
        .any(|l| l.kind != Kind::Earning && l.target_linked)
    {
        c.fail("lines", "Only an earning can be linked to targets");
    }
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct HireInput {
    pub name: String,
    pub email: String,
    pub employee_code: Option<String>,
    pub phone: Option<String>,
    pub personal_email: Option<String>,
    pub job_title: String,
    pub department: Option<String>,
    pub manager_id: Option<String>,
    pub location: Option<String>,
    pub employment_type: String,
    pub join_date: String,
    pub probation_end_date: Option<String>,
    pub notice_period_days: Option<f64>,
    pub date_of_birth: Option<String>,
    pub gender: Option<String>,
    pub address: Option<String>,
    pub permanent_address: Option<String>,
    pub emergency_contact: Option<String>,
    pub bank: Option<BankInput>,
    pub compensation: Option<CompInput>,
    /// The candidate this person was, when they applied.
    pub candidate_id: Option<String>,
    /// The account to ask Admin for; left out when they have one or need none.
    pub account: Option<AccountInput>,
}

/// What someone's account should open.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AccountInput {
    /// member or admin
    pub role: String,
    pub portals: Vec<String>,
}

impl HireInput {
    pub fn job(&self) -> JobInput {
        JobInput {
            job_title: self.job_title.clone(),
            department: self.department.clone(),
            manager_id: self.manager_id.clone(),
            location: self.location.clone(),
            employment_type: self.employment_type.clone(),
            probation_end_date: self.probation_end_date.clone(),
            notice_period_days: self.notice_period_days,
            effective_date: self.join_date.clone(),
            ..JobInput::default()
        }
    }
    pub fn personal(&self) -> PersonalInput {
        PersonalInput {
            name: self.name.clone(),
            phone: self.phone.clone(),
            personal_email: self.personal_email.clone(),
            date_of_birth: self.date_of_birth.clone(),
            gender: self.gender.clone(),
            address: self.address.clone(),
            permanent_address: self.permanent_address.clone(),
            emergency_contact: self.emergency_contact.clone(),
        }
    }
}

pub fn check_hire(h: &HireInput) -> Check {
    let mut c = Check::default();
    check_personal(&mut c, &h.personal());
    if !is_email(h.email.trim()) {
        c.fail("email", "Enter a valid work email");
    }
    if let Some(code) = clean(h.employee_code.as_ref()) {
        let code = code.to_uppercase();
        if code.len() > CODE_MAX
            || !code
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
        {
            c.fail(
                "employeeCode",
                "Employee code uses letters, digits and dashes",
            );
        }
    }
    c.date("joinDate", &h.join_date, "Date of joining");
    check_job(&mut c, &h.job(), h.join_date.trim());
    if let Some(b) = &h.bank {
        let mut inner = Check::default();
        check_bank(&mut inner, b);
        for (k, v) in inner.0 {
            c.fail(&format!("bank.{k}"), v);
        }
    }
    c
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct ExitInput {
    pub exit_type: String,
    pub resignation_date: Option<String>,
    pub exit_date: String,
    pub reason: Option<String>,
    pub eligible_for_rehire: bool,
    /// Who the leaver's direct reports report to from now on (needed when there are any).
    pub hand_over_to: Option<String>,
    /// Ask Admin to remove their account on the last working day.
    pub remove_access: bool,
}

pub fn check_exit(e: &ExitInput) -> Check {
    let mut c = Check::default();
    c.opt_date(
        "resignationDate",
        e.resignation_date.as_ref(),
        "Resignation date",
    );
    c.date("exitDate", &e.exit_date, "Last working day");
    c.opt_max("reason", e.reason.as_ref(), LONG_NOTE_MAX);
    if let Some(r) = clean(e.resignation_date.as_ref())
        && c.ok("resignationDate")
        && c.ok("exitDate")
        && r.as_str() > e.exit_date.trim()
    {
        c.fail(
            "exitDate",
            "The last working day cannot be before the resignation date",
        );
    }
    c
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct RehireInput {
    pub join_date: String,
    pub job_title: Option<String>,
    /// Like the location and the manager: left out keeps the old one, empty clears it.
    pub department: Option<String>,
    pub location: Option<String>,
    pub manager_id: Option<String>,
    pub employment_type: Option<String>,
    /// Left out: no probation this time.
    pub probation_end_date: Option<String>,
    pub notice_period_days: Option<f64>,
    pub reason: String,
    /// Ask Admin to give their access back.
    pub restore_access: bool,
}

/// `{ reason }`, `{ note }`: a free text that must say something (≥ 3 characters).
#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Said {
    pub reason: Option<String>,
    pub note: Option<String>,
}

/// `{ approve, note }`: declining needs a reason.
#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Decision {
    pub approve: bool,
    pub note: Option<String>,
}

pub fn check_decision(d: &Decision, decline_message: &str) -> Check {
    let mut c = Check::default();
    c.note(
        "note",
        d.note.as_ref(),
        (!d.approve).then_some(decline_message),
        NOTE_MAX,
    );
    c
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct LeaveAdjustInput {
    pub employee_id: String,
    pub leave_type: String,
    pub leave_year: Option<f64>,
    pub days: Option<f64>,
    pub note: Option<String>,
}

pub fn check_leave_adjustment(a: &LeaveAdjustInput) -> Check {
    let mut c = Check::default();
    if a.employee_id.trim().is_empty() {
        c.fail("employeeId", "Choose the employee");
    }
    match a.leave_year {
        Some(y) if y.fract() == 0.0 && (2000.0..=2100.0).contains(&y) => {}
        _ => c.fail("leaveYear", "Choose a leave year"),
    }
    match a.days.filter(|d| *d != 0.0) {
        None => c.fail("days", "Adjust by more than zero days"),
        Some(d) if d.abs() > ADJUST_MAX => c.fail("days", "Adjust by at most 365 days"),
        Some(d) if (d * 2.0).fract() != 0.0 => c.fail("days", "Adjust in steps of half a day"),
        Some(_) => {}
    }
    c.note(
        "note",
        a.note.as_ref(),
        Some("Say why the balance changes"),
        NOTE_MAX,
    );
    c
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct LineAdjustmentInput {
    pub label: String,
    pub kind: String,
    pub amount: Option<f64>,
    pub note: Option<String>,
    /// An addition that is no pay, such as money back for an expense: no deduction or tax is worked out on it.
    pub tax_free: bool,
}

pub fn check_line_adjustment(a: &LineAdjustmentInput) -> Check {
    let mut c = Check::default();
    if a.label.trim().is_empty() {
        c.fail("label", "Name the adjustment");
    } else if a.label.trim().chars().count() > LABEL_MAX {
        c.fail("label", "At most 60 characters");
    }
    c.one_of(
        "kind",
        &a.kind,
        &["earning", "deduction"],
        "Choose an earning or a deduction",
    );
    match a.amount {
        None => c.fail("amount", "Enter an amount above zero"),
        Some(x) if x <= 0.0 => c.fail("amount", "Enter an amount above zero"),
        Some(x) if x > AMOUNT_MAX => c.fail("amount", "That amount is too large"),
        Some(x) if ((x * 100.0) - (x * 100.0).round()).abs() > 1e-6 => {
            c.fail("amount", "Use at most two decimals")
        }
        Some(_) => {}
    }
    if a.note
        .as_ref()
        .is_some_and(|n| n.trim().chars().count() > NOTE_MAX)
    {
        c.fail("note", "At most 500 characters");
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> JobInput {
        JobInput {
            job_title: "Analyst".into(),
            employment_type: "full-time".into(),
            notice_period_days: Some(30.0),
            effective_date: "2026-03-01".into(),
            reason: "promotion".into(),
            ..JobInput::default()
        }
    }

    #[test]
    fn checks_identity_formats() {
        assert!(is_account_number("123456") && is_account_number("123456789012345678"));
        assert!(!is_account_number("12345") && !is_account_number("12345a"));
        assert!(
            is_bank_code("HDFC0001234")
                && is_bank_code("12-34-56")
                && is_bank_code("GB82 WEST 1234 5698 7654 32")
        );
        assert!(
            !is_bank_code("bad")
                && !is_bank_code("-1234")
                && !is_bank_code("12_34")
                && !is_bank_code(&"A".repeat(35))
        );
        assert!(
            is_tax_id("ABCDE1234F")
                && is_tax_id("123-45-6789")
                && !is_tax_id("12")
                && !is_tax_id("12 34 \u{e9}")
        );
        assert!(
            is_social_id("100000000001")
                && is_social_id("QQ 12 34 56 C")
                && !is_social_id("1234 5678 9012 3456 7890 1234 5678 901")
        );
        assert!(is_month("2026-11") && !is_month("2026-13") && !is_month("2026-1"));
    }

    #[test]
    fn refuses_a_probation_before_joining_and_bad_notice_periods() {
        let mut c = Check::default();
        check_job(
            &mut c,
            &JobInput {
                probation_end_date: Some("2026-02-28".into()),
                ..job()
            },
            "2026-03-01",
        );
        assert_eq!(
            c.0["probationEndDate"],
            "Probation must end on or after the joining date"
        );
        let mut c = Check::default();
        check_job(
            &mut c,
            &JobInput {
                notice_period_days: Some(1.5),
                job_title: " ".into(),
                ..job()
            },
            "2026-03-01",
        );
        assert_eq!(c.0["noticePeriodDays"], "Notice period must be whole days");
        assert_eq!(c.0["jobTitle"], "Job title is required");
        let mut c = Check::default();
        check_job(&mut c, &job(), "2026-03-01");
        assert!(c.0.is_empty());
    }

    #[test]
    fn needs_an_earning_above_zero_and_keeps_target_links_to_earnings() {
        let line = |kind, amount, target_linked| StoredLine {
            label: "L".into(),
            kind,
            amount,
            target_linked,
        };
        let pay = |lines| CompInput {
            effective_from: "2026-03-01".into(),
            reason: "revision".into(),
            currency: "INR".into(),
            lines,
            ..CompInput::default()
        };
        let mut c = Check::default();
        check_compensation(&mut c, &pay(vec![line(Kind::Earning, 1.0, false)]), false);
        assert!(c.0.is_empty());
        let mut c = Check::default();
        check_compensation(&mut c, &pay(vec![line(Kind::Deduction, 1.0, false)]), false);
        assert_eq!(c.0["lines"], "Add at least one earning above zero");
        let mut c = Check::default();
        check_compensation(
            &mut c,
            &pay(vec![
                line(Kind::Earning, 1.0, false),
                line(Kind::Deduction, 1.0, true),
            ]),
            false,
        );
        assert_eq!(c.0["lines"], "Only an earning can be linked to targets");
        for (rate, right) in [
            (None, false),
            (Some(0.0), false),
            (Some(1.005), false),
            (Some(250.5), true),
        ] {
            let mut c = Check::default();
            let by_hour = CompInput {
                rate,
                ..pay(vec![])
            };
            check_compensation(&mut c, &by_hour, true);
            assert_eq!(c.0.is_empty(), right, "{rate:?}");
        }
    }

    #[test]
    fn refuses_a_last_working_day_before_the_resignation_date() {
        let exit = |r: &str| ExitInput {
            exit_type: "resignation".into(),
            resignation_date: Some(r.into()),
            exit_date: "2026-12-01".into(),
            reason: None,
            eligible_for_rehire: true,
            hand_over_to: None,
            remove_access: false,
        };
        assert!(check_exit(&exit("2026-11-01")).0.is_empty());
        assert_eq!(
            check_exit(&exit("2026-12-02")).0["exitDate"],
            "The last working day cannot be before the resignation date"
        );
    }

    #[test]
    fn checks_bank_details_with_the_forms_wording() {
        let mut c = Check::default();
        check_bank(
            &mut c,
            &BankInput {
                account_number: Some("12".into()),
                ifsc: Some("x".into()),
                pan: Some("abc".into()),
                uan: Some("1".into()),
                ..BankInput::default()
            },
        );
        assert_eq!(c.0["accountNumber"], "Account number is 6 to 18 digits");
        assert_eq!(c.0["ifsc"], BANK_CODE_INVALID);
        assert_eq!(c.0["pan"], TAX_ID_INVALID);
        assert_eq!(c.0["uan"], SOCIAL_ID_INVALID);
        let ok = BankInput {
            account_number: Some("123456789012".into()),
            ifsc: Some("hdfc0001234".into()),
            ..BankInput::default()
        };
        let values = bank_values(&ok);
        assert_eq!(values["ifsc"], "HDFC0001234");
        assert_eq!(values["bankAccountMasked"], "•••• 9012");
    }

    #[test]
    fn checks_leave_adjustments_and_decisions() {
        let base = LeaveAdjustInput {
            employee_id: "e1".into(),
            leave_type: "casual".into(),
            leave_year: Some(2026.0),
            days: Some(1.5),
            note: Some("Comp off".into()),
        };
        assert!(check_leave_adjustment(&base).0.is_empty());
        assert_eq!(
            check_leave_adjustment(&LeaveAdjustInput {
                days: Some(0.0),
                ..base.clone()
            })
            .0["days"],
            "Adjust by more than zero days"
        );
        assert_eq!(
            check_leave_adjustment(&LeaveAdjustInput {
                days: Some(0.3),
                ..base.clone()
            })
            .0["days"],
            "Adjust in steps of half a day"
        );
        assert_eq!(
            check_leave_adjustment(&LeaveAdjustInput {
                note: Some("no".into()),
                ..base
            })
            .0["note"],
            "Say why the balance changes"
        );
        let decline = Decision {
            approve: false,
            note: None,
        };
        assert_eq!(
            check_decision(&decline, "Say why the request is declined").0["note"],
            "Say why the request is declined"
        );
        assert!(
            check_decision(
                &Decision {
                    approve: true,
                    note: None
                },
                "x"
            )
            .0
            .is_empty()
        );
    }

    #[test]
    fn takes_adjustments_above_zero_with_at_most_two_decimals() {
        let a = |amount| LineAdjustmentInput {
            label: "Bonus".into(),
            kind: "earning".into(),
            amount: Some(amount),
            ..LineAdjustmentInput::default()
        };
        assert!(check_line_adjustment(&a(10.01)).0.is_empty());
        assert_eq!(
            check_line_adjustment(&a(10.005)).0["amount"],
            "Use at most two decimals"
        );
        assert_eq!(
            check_line_adjustment(&a(0.0)).0["amount"],
            "Enter an amount above zero"
        );
    }
}
