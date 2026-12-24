//! The payroll rules of an organization, its own settings from the first to the last: how people can be paid, what
//! comes off by rule and how income tax is withheld. One document per organization (`_pay_rules`), and one per person
//! for what was decided for them alone (`_pay_choices`). A rule changes drafts (they ask to be worked out again);
//! released pay stays what it was.

use crate::routes::{desk_user, not_own, pay_month};
use crate::rules::deductions::{SCHEMES_MAX, Scheme, Wages, Who, owed};
use crate::rules::input::{Check, is_month};
use crate::rules::pay_types::{PayType, usual_types};
use crate::rules::payroll::{AMOUNT_MAX, NOTE_MAX};
use crate::rules::starter;
use crate::rules::tax::{Facts, Mode, REGIMES_MAX, Regime, TaxChoice, TaxRule, tax_year, withhold};
use crate::rules::{now, to_paise, to_rupees};
use crate::store::{self, Entry, changed_under_you, conflict, opt, put_versioned, s};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures::TryStreamExt;
use mongodb::bson::doc;
use mongodb::bson::oid::ObjectId;
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

const RULES: &str = "_pay_rules";
const CHOICES: &str = "_pay_choices";
const LOG_MAX: usize = 50;
const TYPES_MAX: usize = 20;

/// How much of a day an attendance mark counts as worked, for people paid by the day.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Mark {
    pub mark: String,
    pub part: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PayRules {
    #[serde(rename = "_id")]
    org: String,
    version: i64,
    pub pay_types: Vec<PayType>,
    pub marks: Vec<Mark>,
    pub deductions: Vec<Scheme>,
    pub tax: TaxRule,
    pub tax_tables: Vec<Regime>,
    /// Who changed what, the newest first.
    log: Vec<Logged>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Logged {
    at: String,
    by: String,
    what: String,
}

impl Default for PayRules {
    fn default() -> Self {
        let mark = |mark: &str, part| Mark {
            mark: mark.into(),
            part,
        };
        Self {
            org: String::new(),
            version: 0,
            pay_types: usual_types(),
            marks: vec![
                mark("present", 1.0),
                mark("remote", 1.0),
                mark("half-day", 0.5),
            ],
            deductions: Vec::new(),
            tax: TaxRule::default(),
            tax_tables: Vec::new(),
            log: Vec::new(),
        }
    }
}

impl PayRules {
    /// The pay type with this id; without one the first monthly salary.
    pub fn pay_type(&self, id: Option<&str>) -> Option<&PayType> {
        match id {
            Some(id) => self.pay_types.iter().find(|t| t.active && t.id == id),
            None => self
                .pay_types
                .iter()
                .find(|t| t.active && t.basis == crate::rules::pay_types::Basis::Month),
        }
    }
    pub fn part_of(&self, mark: &str) -> f64 {
        let found = self.marks.iter().find(|m| m.mark == mark);
        found.map_or(0.0, |m| m.part)
    }
}

/// What was decided for one person; private, and never told to another portal.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Choice {
    /// The employee record's id.
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    version: i64,
    #[serde(flatten)]
    pub tax: TaxChoice,
    /// Deductions switched off for them.
    pub skip: Vec<String>,
    note: String,
}

fn rules_of(records: &Records) -> Collection<PayRules> {
    records.db.collection(RULES)
}
fn choices_of(records: &Records) -> Collection<Choice> {
    records.db.collection(CHOICES)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let index = IndexModel::builder().keys(doc! { "orgId": 1 }).build();
    choices_of(records).create_index(index).await.map(|_| ())
}

pub async fn of(records: &Records, org: &str) -> ApiResult<PayRules> {
    let found = rules_of(records).find_one(doc! { "_id": org }).await?;
    Ok(found.unwrap_or_else(|| PayRules {
        org: org.to_owned(),
        ..PayRules::default()
    }))
}

/// Everyone's choices, by employee id.
pub async fn choices(records: &Records, org: &str) -> ApiResult<HashMap<String, Choice>> {
    let rows = choices_of(records).find(doc! { "orgId": org }).await?;
    let all: Vec<Choice> = rows.try_collect().await?;
    Ok(all.into_iter().map(|c| (c.id.clone(), c)).collect())
}

async fn choice_of(records: &Records, org: &str, id: &str) -> ApiResult<Choice> {
    let find = doc! { "_id": id, "orgId": org };
    let found = choices_of(records).find_one(find).await?;
    Ok(found.unwrap_or_else(|| Choice {
        id: id.to_owned(),
        org_id: org.to_owned(),
        ..Choice::default()
    }))
}

/// What a page or a tool sends to change one part of the rules.
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct RuleInput {
    pub version: Option<i64>,
    pub value: Value,
}

fn read<T: DeserializeOwned>(value: &Value) -> ApiResult<T> {
    serde_json::from_value(value.clone())
        .map_err(|_| ApiError::bad_request("Something in this rule is not of the right kind."))
}

/// Puts `item` in its list: over the entry with this id, or as a new one.
fn place<T>(
    list: &mut Vec<T>,
    id: Option<&str>,
    item: T,
    key: impl Fn(&T) -> &str,
) -> ApiResult<()> {
    match id {
        None => list.push(item),
        Some(id) => {
            let at = list.iter().position(|x| key(x) == id);
            let at = at.ok_or_else(|| ApiError::not_found("No such payroll rule."))?;
            list[at] = item;
        }
    }
    Ok(())
}

/// The lists of the rules, and the two parts that are one thing each.
pub const PARTS: [&str; 5] = ["pay-types", "deductions", "tax-tables", "tax", "marks"];

/// Changes one entry of a list, or the whole of `tax` and `marks`. Answers what was saved.
fn apply(
    rules: &mut PayRules,
    part: &str,
    id: Option<&str>,
    value: &Value,
    marks: &[(String, String)],
) -> ApiResult<(String, Value)> {
    let mut c = Check::default();
    let own = id.map_or_else(|| ObjectId::new().to_hex(), str::to_owned);
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    let full = |have: usize, max: usize| id.is_none() && have >= max;
    let (what, saved) = match part {
        "pay-types" => {
            let mut t: PayType = read(value)?;
            t.id.clone_from(&own);
            t.name = t.name.trim().to_owned();
            c.required("name", &t.name, "A name", 60);
            if let Some(was) = rules.pay_types.iter().find(|x| x.id == own) {
                // A changed basis would change the meaning of pay that is already agreed on.
                t.basis = was.basis;
            }
            if rules
                .pay_types
                .iter()
                .any(|x| x.id != own && same(&x.name, &t.name))
            {
                c.fail("name", "There is already a pay type with this name");
            }
            if full(rules.pay_types.len(), TYPES_MAX) {
                c.fail("name", "Keep at most 20 pay types");
            }
            let saved = (format!("Pay type {}", t.name), json!(t));
            place(&mut rules.pay_types, id, t, |x| &x.id)?;
            saved
        }
        "deductions" => {
            let mut d: Scheme = read(value)?;
            d.id.clone_from(&own);
            d.check(&mut c);
            if rules
                .deductions
                .iter()
                .any(|x| x.id != own && same(&x.name, &d.name))
            {
                c.fail("name", "There is already a deduction with this name");
            }
            if full(rules.deductions.len(), SCHEMES_MAX) {
                c.fail("name", "Keep at most 30 deductions");
            }
            let saved = (format!("Deduction {}", d.name), json!(d));
            place(&mut rules.deductions, id, d, |x| &x.id)?;
            saved
        }
        "tax-tables" => {
            let mut t: Regime = read(value)?;
            t.id.clone_from(&own);
            t.check(&mut c);
            let twin = |x: &&Regime| x.id != own && x.year == t.year && same(&x.name, &t.name);
            if rules.tax_tables.iter().any(|x| twin(&x)) {
                c.fail(
                    "name",
                    "There is already a table with this name for this year",
                );
            }
            if full(rules.tax_tables.len(), REGIMES_MAX) {
                c.fail("name", "Keep at most 60 tax tables");
            }
            let saved = (format!("Tax table {} {}", t.name, t.year), json!(t));
            place(&mut rules.tax_tables, id, t, |x| &x.id)?;
            still_there(rules, &mut c, "active");
            saved
        }
        "tax" => {
            let mut t: TaxRule = read(value)?;
            t.check(&rules.tax_tables, &mut c);
            rules.tax = t;
            ("Income tax".to_owned(), json!(rules.tax))
        }
        "marks" => {
            let mut given: Vec<Mark> = read(value)?;
            given.retain(|m| marks.iter().any(|(offered, _)| *offered == m.mark));
            for (i, m) in given.iter().enumerate() {
                if !(0.0..=1.0).contains(&m.part) {
                    c.fail(&format!("{i}.part"), "Use 0 to 1 of a day");
                }
            }
            rules.marks = given;
            ("What a day counts for".to_owned(), json!(rules.marks))
        }
        _ => return Err(ApiError::not_found("No such part of the payroll rules.")),
    };
    c.done()?;
    Ok((what, saved))
}

/// Tax by tables needs the organization's own table.
fn still_there(rules: &PayRules, c: &mut Check, field: &str) {
    let known = |r: &Regime| r.active && r.name == rules.tax.regime;
    if rules.tax.mode == Mode::Slabs && !rules.tax_tables.iter().any(known) {
        c.fail(
            field,
            "Income tax uses this table. Choose another one there first",
        );
    }
}

/// Saves the rules after `apply` or a removal, with a line in the log.
async fn keep(
    records: &Records,
    actor: &Actor,
    mut rules: PayRules,
    what: String,
) -> ApiResult<()> {
    let read = rules.version;
    rules.version += 1;
    let entry = Logged {
        at: now(),
        by: actor.email.clone(),
        what,
    };
    rules.log.insert(0, entry);
    rules.log.truncate(LOG_MAX);
    let id = rules.org.clone();
    put_versioned(rules_of(records), (&id, read), &rules).await
}

fn same_version(rules: &PayRules, given: Option<i64>) -> ApiResult<()> {
    if given.is_some_and(|v| v != rules.version) {
        return Err(changed_under_you());
    }
    Ok(())
}

/// Changes a part of the rules; `id` is the entry of a list (none: a new one).
pub async fn change(
    records: &Records,
    org: &str,
    actor: &Actor,
    (part, id): (&str, Option<&str>),
    input: &RuleInput,
) -> ApiResult<Value> {
    let mut rules = of(records, org).await?;
    same_version(&rules, input.version)?;
    let marks = records.choices(org, "attendance", "status");
    let (what, saved) = apply(&mut rules, part, id, &input.value, &marks)?;
    keep(records, actor, rules, format!("{what} saved")).await?;
    Ok(saved)
}

/// Is there something in the starter for this organization? Only while it has no deduction and no tax of its own.
fn can_start(records: &Records, org: &str, rules: &PayRules) -> bool {
    records.currency(org) == starter::CURRENCY
        && rules.deductions.is_empty()
        && rules.tax_tables.is_empty()
        && rules.tax.mode == Mode::None
}

/// Fills empty rules with the usual ones of India, for HR to correct.
pub async fn start(
    records: &Records,
    org: &str,
    actor: &Actor,
    version: Option<i64>,
) -> ApiResult<Value> {
    let mut rules = of(records, org).await?;
    same_version(&rules, version)?;
    if !can_start(records, org, &rules) {
        return Err(conflict(
            "Only empty payroll rules of an organization in India can be filled this way.",
        ));
    }
    let today = store::today(records, org).await;
    let id = || ObjectId::new().to_hex();
    rules.tax_tables = starter::tables(tax_year(&today, starter::START_MONTH).0);
    rules.tax_tables.iter_mut().for_each(|t| t.id = id());
    rules.deductions = starter::deductions();
    rules.deductions.iter_mut().for_each(|d| d.id = id());
    rules.tax = starter::tax();
    let what = "Started from the usual rules of India".to_owned();
    keep(records, actor, rules, what).await?;
    read_all(records, org).await
}

/// How many people have a pay revision of each pay type, by its name.
async fn used_types(records: &Records, org: &str) -> ApiResult<HashMap<String, usize>> {
    let mut by_type: HashMap<String, usize> = HashMap::new();
    for c in records.all(org, "compensation", &Map::new()).await? {
        if let Some(id) = opt(&c.values, "payTypeId") {
            *by_type.entry(id.to_owned()).or_default() += 1;
        }
    }
    Ok(by_type)
}

/// Removes an entry of a list.
pub async fn remove_rule(
    records: &Records,
    org: &str,
    actor: &Actor,
    (part, id): (&str, &str),
) -> ApiResult<Value> {
    let mut rules = of(records, org).await?;
    let gone = || ApiError::not_found("No such payroll rule.");
    let name = match part {
        "pay-types" => {
            let at = rules
                .pay_types
                .iter()
                .position(|t| t.id == id)
                .ok_or_else(gone)?;
            if used_types(records, org).await?.contains_key(id) {
                return Err(conflict("People are paid this way. Switch it off instead."));
            }
            rules.pay_types.remove(at).name
        }
        "deductions" => {
            let at = rules
                .deductions
                .iter()
                .position(|d| d.id == id)
                .ok_or_else(gone)?;
            rules.deductions.remove(at).name
        }
        "tax-tables" => {
            let at = rules
                .tax_tables
                .iter()
                .position(|t| t.id == id)
                .ok_or_else(gone)?;
            let t = rules.tax_tables.remove(at);
            let mut c = Check::default();
            still_there(&rules, &mut c, "table");
            if let Some(message) = c.0.get("table") {
                return Err(conflict(message.clone()));
            }
            format!("{} {}", t.name, t.year)
        }
        _ => return Err(gone()),
    };
    keep(records, actor, rules, format!("{name} removed")).await?;
    Ok(json!({ "removed": name }))
}

/// The rules with what their forms offer.
pub async fn read_all(records: &Records, org: &str) -> ApiResult<Value> {
    let rules = of(records, org).await?;
    let used = used_types(records, org).await?;
    let pairs = |all: Vec<(String, String)>| -> Vec<Value> {
        let pair = |(value, label)| json!({ "value": value, "label": label });
        all.into_iter().map(pair).collect()
    };
    let marks: Vec<Value> = records
        .choices(org, "attendance", "status")
        .into_iter()
        .map(|(mark, label)| json!({ "part": rules.part_of(&mark), "mark": mark, "label": label }))
        .collect();
    let types: Vec<Value> = rules
        .pay_types
        .iter()
        .map(|t| {
            let mut v = json!(t);
            v["uses"] = json!(used.get(&t.id).copied().unwrap_or(0));
            v
        })
        .collect();
    let today = store::today(records, org).await;
    Ok(json!({
        "version": rules.version, "payTypes": types, "marks": marks, "deductions": rules.deductions,
        "tax": rules.tax, "taxTables": rules.tax_tables, "log": rules.log, "currency": records.currency(org),
        "starter": can_start(records, org, &rules).then_some(starter::CHECKED),
        "taxYear": tax_year(&today, rules.tax.start_month).0, "month": &today[..7],
        "employmentTypes": pairs(records.choices(org, "employees", "employmentType")),
        "countries": pairs(records.choices(org, "holidays", "countries")),
    }))
}

/// A made-up person, to see what the rules do before they are used.
#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct TryInput {
    pub month: String,
    /// Everything earned in the month, and how much of it is the basic.
    pub gross: f64,
    pub basic: Option<f64>,
    pub country: String,
    pub employment_type: String,
    #[serde(flatten)]
    pub tax: TaxChoice,
}

/// What the rules take from a full month of `gross`, when the whole tax year is paid the same.
pub async fn try_out(records: &Records, org: &str, t: &TryInput) -> ApiResult<Value> {
    let rules = of(records, org).await?;
    let mut c = Check::default();
    if !is_month(&t.month) {
        c.fail("month", "Use a YYYY-MM month");
    }
    if !(t.gross > 0.0 && t.gross <= AMOUNT_MAX) {
        c.fail("gross", "Enter an amount above zero");
    }
    let basic = t.basic.unwrap_or(t.gross);
    if !(0.0..=t.gross).contains(&basic) {
        c.fail("basic", "The basic is a part of the gross pay");
    }
    check_choice(&t.tax, &rules, &mut c);
    c.done()?;
    let (gross, basic) = (to_paise(t.gross), to_paise(basic));
    let lines = vec![
        ("basic".to_owned(), basic),
        ("rest".to_owned(), gross - basic),
    ];
    let wages = Wages {
        basic: "basic".into(),
        earned: lines.clone(),
        full: lines,
    };
    let who = Who {
        country: &t.country,
        employment_type: &t.employment_type,
        skip: &[],
    };
    let taken = owed(&rules.deductions, &t.month, &who, &wages);
    let before: i64 = taken
        .iter()
        .filter(|o| o.before_tax)
        .map(|o| o.employee)
        .sum();
    let taxable = (gross - before).max(0);
    let (year, first, _) = tax_year(&t.month, rules.tax.start_month);
    let passed = crate::rules::tax::months_between(&first, &t.month) - 1;
    let facts = Facts {
        taxable,
        usual: taxable,
        months: 12,
        outside: passed,
        left: 12 - passed,
        ..Facts::default()
    };
    let tax = withhold(&rules.tax, &rules.tax_tables, &t.tax, year, &facts);
    let off: i64 = taken.iter().map(|o| o.employee).sum::<i64>() + tax.amount;
    let employer: i64 = taken.iter().map(|o| o.employer).sum();
    let rows: Vec<Value> = taken
        .iter()
        .map(|o| json!({ "name": o.name, "employee": to_rupees(o.employee), "employer": to_rupees(o.employer), "note": o.note }))
        .collect();
    Ok(json!({
        "deductions": rows, "gross": to_rupees(gross), "taxable": to_rupees(taxable), "tax": to_rupees(tax.amount),
        "taxLabel": rules.tax.label, "taxNote": tax.note, "noTable": tax.no_table, "taxYear": year,
        "yearIncome": tax.year.map(|y| to_rupees(y.0)), "yearTax": tax.year.map(|y| to_rupees(y.1)),
        "net": to_rupees(gross - off), "employer": to_rupees(employer),
    }))
}

fn check_choice(t: &TaxChoice, rules: &PayRules, c: &mut Check) {
    if t.tax_percent.is_some_and(|p| !(0.0..=100.0).contains(&p)) {
        c.fail("taxPercent", "Use 0 to 100 percent");
    }
    if !t.regime.is_empty() && !rules.tax_tables.iter().any(|r| r.name == t.regime) {
        c.fail("regime", "Choose one of your tax tables");
    }
}

/// What a page or a tool sends about one person.
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct ChoiceInput {
    pub version: Option<i64>,
    #[serde(flatten)]
    pub tax: TaxChoice,
    pub skip: Vec<String>,
    pub note: String,
}

/// Saves what applies to one person alone. The history says that it changed, not what their tax is.
pub async fn choose(
    records: &Records,
    org: &str,
    actor: &Actor,
    emp: &RecordView,
    input: &ChoiceInput,
) -> ApiResult<Choice> {
    let rules = of(records, org).await?;
    let was = choice_of(records, org, &emp.id).await?;
    if input.version.is_some_and(|v| v != was.version) {
        return Err(changed_under_you());
    }
    let mut c = Check::default();
    check_choice(&input.tax, &rules, &mut c);
    let known = |id: &String| rules.deductions.iter().any(|d| d.id == *id);
    if !input.skip.iter().all(known) {
        c.fail("skip", "Choose from your deductions");
    }
    c.max("note", &input.note, NOTE_MAX);
    c.done()?;
    let now = Choice {
        version: was.version + 1,
        tax: input.tax.clone(),
        skip: input.skip.clone(),
        note: input.note.trim().to_owned(),
        ..was.clone()
    };
    put_versioned(choices_of(records), (&emp.id, was.version), &now).await?;
    let entry = Entry {
        kind: "pay-rules-changed",
        summary: "Tax and deductions changed",
        effective: None,
        reason: None,
        note: None,
    };
    entry.write(records, org, &emp.id, &[], actor).await?;
    Ok(now)
}

/// Someone's choices with what this month comes to under the rules.
pub async fn person(
    records: &Records,
    org: &str,
    actor: &Actor,
    emp: &RecordView,
) -> ApiResult<Value> {
    let rules = of(records, org).await?;
    let choice = choice_of(records, org, &emp.id).await?;
    let month = store::today(records, org).await[..7].to_owned();
    let line = pay_month::estimate(records, org, actor, &emp.id, &month).await?;
    let mut tables: Vec<&str> = rules.tax_tables.iter().map(|t| t.name.as_str()).collect();
    tables.sort_unstable();
    tables.dedup();
    let deductions: Vec<Value> = rules
        .deductions
        .iter()
        .filter(|d| d.active)
        .map(|d| json!({ "value": d.id, "label": d.name }))
        .collect();
    let mut out = json!(choice);
    for key in ["_id", "orgId"] {
        out.as_object_mut().and_then(|o| o.remove(key));
    }
    Ok(json!({
        "choice": out, "tables": tables, "deductions": deductions, "mode": rules.tax.mode,
        "month": month, "estimate": line,
    }))
}

// ---- routes ----

pub async fn list(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    read_all(&st.records, &org).await.map(Json)
}

pub async fn add(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, part)): Path<(String, String)>,
    Json(input): Json<RuleInput>,
) -> ApiResult<Response> {
    let actor = desk_user(&st, &headers, &org).await?;
    let saved = change(&st.records, &org, &actor, (&part, None), &input).await?;
    Ok((StatusCode::CREATED, Json(saved)).into_response())
}

pub async fn fill(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<RuleInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    start(&st.records, &org, &actor, input.version)
        .await
        .map(Json)
}

pub async fn save(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, part, id)): Path<(String, String, String)>,
    Json(input): Json<RuleInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let at = (part.as_str(), Some(id.as_str()));
    change(&st.records, &org, &actor, at, &input)
        .await
        .map(Json)
}

pub async fn remove(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, part, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    remove_rule(&st.records, &org, &actor, (&part, &id))
        .await
        .map(Json)
}

pub async fn try_rules(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<TryInput>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    try_out(&st.records, &org, &input).await.map(Json)
}

pub async fn of_person(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let emp = store::employee(&st.records, &org, &id).await?;
    person(&st.records, &org, &actor, &emp).await.map(Json)
}

pub async fn put_person(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ChoiceInput>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let emp = store::employee(&st.records, &org, &id).await?;
    not_own(
        &st,
        &org,
        &actor,
        s(&emp.values, "email"),
        "change your own tax",
    )
    .await?;
    choose(&st.records, &org, &actor, &emp, &input).await?;
    person(&st.records, &org, &actor, &emp).await.map(Json)
}
