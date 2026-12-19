//! Lists of the HR desk to read and to keep as a CSV file: the people, attendance, leave, goals, reviews and so on.
//! Pay and other private fields are on none of them; a payroll run has its own pages.

use crate::routes::desk_user;
use crate::routes::leave::{YearQuery, balances_of_year};
use crate::rules::input::Check;
use crate::staff_requests::{self, StaffRequest};
use crate::store::{opt, s, today};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView};
use portal_engine::sheets::write_csv;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

/// How many rows a page shows; the file has all of them.
const PREVIEW: usize = 50;
const NO_DEPARTMENT: &str = "No department";

struct Report {
    id: &'static str,
    name: &'static str,
    about: &'static str,
    module: &'static str,
    /// The field with the work email of the person a row is about.
    who: &'static str,
    /// The day that the period is about.
    date: &'static str,
    columns: &'static [&'static str],
}

#[rustfmt::skip]
const REPORTS: [Report; 14] = [
    Report { id: "employees", name: "Employees", about: "Everyone on record with their job. The period is when they joined.", module: "employees", who: "email", date: "joinDate",
        columns: &["employeeCode", "email", "jobTitle", "location", "manager", "employmentType", "status", "joinDate", "probationEndDate", "exitDate"] },
    Report { id: "headcount", name: "Headcount by department", about: "Who works in each department, and who joined and left in the period.", module: "employees", who: "email", date: "", columns: &[] },
    Report { id: "exits", name: "Exits", about: "People with a last working day in the period.", module: "employees", who: "email", date: "exitDate",
        columns: &["employeeCode", "jobTitle", "joinDate", "exitType", "resignationDate", "exitDate", "eligibleForRehire"] },
    Report { id: "attendance", name: "Attendance", about: "Every mark in the period with the hours.", module: "attendance", who: "employee", date: "day",
        columns: &["day", "status", "firstIn", "lastOut", "hours", "markedFrom"] },
    Report { id: "leave", name: "Leave requests", about: "Requests that start in the period and what was decided.", module: "leave", who: "employee", date: "startDate",
        columns: &["leaveType", "startDate", "endDate", "halfDay", "days", "status", "approver"] },
    Report { id: "balances", name: "Leave balances", about: "What everyone has left of each kind of leave this leave year.", module: "leave-adjustments", who: "email", date: "", columns: &[] },
    Report { id: "holidays", name: "Holidays", about: "The holidays in the period and where they are kept.", module: "holidays", who: "", date: "date",
        columns: &["date", "name", "kind", "countries", "regions", "cities", "optional"] },
    Report { id: "goals", name: "Goals", about: "Goals due in the period and how far they are.", module: "goals", who: "employee", date: "dueDate",
        columns: &["title", "kpi", "weight", "startDate", "dueDate", "status", "progress"] },
    Report { id: "targets", name: "Targets", about: "Targets due in the period and what was reached.", module: "targets", who: "employee", date: "dueDate",
        columns: &["month", "title", "targetValue", "achievedValue", "completionPercent", "status", "dueDate"] },
    Report { id: "reviews", name: "Performance reviews", about: "Reviews due in the period with their rating.", module: "reviews", who: "employeeEmail", date: "dueDate",
        columns: &["employee", "cycle", "reviewer", "status", "rating", "score", "dueDate"] },
    Report { id: "trainings", name: "Trainings", about: "Trainings due in the period and who finished them.", module: "trainings", who: "employee", date: "dueDate",
        columns: &["title", "category", "provider", "mandatory", "assignedOn", "dueDate", "status", "completedOn"] },
    Report { id: "documents", name: "Documents, benefits and equipment", about: "What people have, by the day it was given to them.", module: "documents", who: "employee", date: "issuedOn",
        columns: &["title", "area", "kind", "provider", "issuedOn", "expiresOn", "returnedOn"] },
    Report { id: "requests", name: "Employee requests", about: "What people asked for on the Employee portal, by the day they asked.", module: "", who: "email", date: "", columns: &[] },
    Report { id: "candidates", name: "Candidates", about: "People who applied, by the day of their interview.", module: "candidates", who: "", date: "interviewDate",
        columns: &["name", "email", "role", "stage", "sourcedFrom", "interviewDate", "recruiter", "rating"] },
];

pub fn all() -> Value {
    let row = |r: &Report| json!({ "id": r.id, "name": r.name, "about": r.about, "period": r.id != "balances", "people": !r.who.is_empty() });
    json!({ "reports": REPORTS.iter().map(row).collect::<Vec<_>>() })
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Asked {
    /// The first and the last day, `YYYY-MM-DD`; empty for no limit.
    pub from: String,
    pub to: String,
    pub department: String,
    /// `csv` for the whole file.
    pub format: String,
}

pub struct Sheet {
    name: &'static str,
    head: Vec<String>,
    rows: Vec<Vec<Value>>,
}

impl Sheet {
    /// The first rows, and how many there are.
    pub fn preview(&self) -> Value {
        let some: Vec<_> = self.rows.iter().take(PREVIEW).collect();
        json!({ "name": self.name, "head": self.head, "rows": some, "total": self.rows.len() })
    }
}

fn within(day: &str, q: &Asked) -> bool {
    let day = day.get(..10).unwrap_or(day);
    let open = q.from.is_empty() && q.to.is_empty();
    open || (!day.is_empty() && day >= q.from.as_str() && (q.to.is_empty() || day <= q.to.as_str()))
}

fn department(p: Option<&RecordView>) -> &str {
    p.and_then(|p| opt(&p.values, "department"))
        .unwrap_or(NO_DEPARTMENT)
}

/// Works a report out for an organization.
pub async fn run(st: &AppState, org: &str, actor: &Actor, id: &str, q: &Asked) -> ApiResult<Sheet> {
    let records = &st.records;
    let found = REPORTS.iter().find(|r| r.id == id);
    let r = found.ok_or_else(|| ApiError::not_found("No such report."))?;
    let mut c = Check::default();
    for (key, day, label) in [
        ("from", &q.from, "The first day"),
        ("to", &q.to, "The last day"),
    ] {
        if !day.is_empty() {
            c.date(key, day, label);
        }
    }
    if !q.to.is_empty() && q.to < q.from {
        c.fail("to", "The last day is before the first");
    }
    c.done()?;
    let mut people = records.all(org, "employees", &Map::new()).await?;
    people.sort_by_key(|p| s(&p.values, "name").to_lowercase());
    let wanted = |p: Option<&RecordView>| q.department.is_empty() || department(p) == q.department;
    if r.id == "headcount" {
        people.retain(|p| wanted(Some(p)));
        let day = today(records, org).await;
        return Ok(headcount(r, &people, &day, q));
    }
    if r.id == "balances" {
        let answer = balances_of_year(st, org, actor, &YearQuery::default()).await?;
        people.retain(|p| wanted(Some(p)));
        return Ok(balances(r, &people, &answer));
    }
    let by_email: HashMap<String, &RecordView> = people
        .iter()
        .map(|p| (s(&p.values, "email").to_lowercase(), p))
        .collect();
    if r.id == "requests" {
        let mut all = staff_requests::all(records, org).await?;
        all.retain(|x| within(&x.asked_on, q) && wanted(by_email.get(&x.email).copied()));
        return Ok(requests(r, &by_email, &all));
    }
    let names: HashMap<&str, &str> = people
        .iter()
        .map(|p| (p.id.as_str(), s(&p.values, "name")))
        .collect();
    let def = records.def_for(org);
    let module = def.module(r.module);
    let fields: Vec<_> = r
        .columns
        .iter()
        .filter_map(|key| module.and_then(|m| m.field(key)))
        .filter(|f| !f.private)
        .collect();
    let cell = |v: &Map<String, Value>, f: &portal_engine::def::Field| {
        let named = |x: &Value| {
            let text = x.as_str().unwrap_or_default();
            let option = f.options.iter().find(|o| o.value == text);
            let label = option
                .map(|o| o.label.as_str())
                .or_else(|| names.get(text).copied());
            label.map_or_else(|| x.clone(), |l| json!(l))
        };
        match v.get(&f.key) {
            Some(Value::Array(many)) => many.iter().map(named).collect(),
            Some(Value::Bool(yes)) => json!(if *yes { "Yes" } else { "No" }),
            Some(one) => named(one),
            None => Value::Null,
        }
    };
    let mut found = records.all(org, r.module, &Map::new()).await?;
    found.retain(|x| within(s(&x.values, r.date), q));
    if r.id == "exits" {
        found.retain(|x| opt(&x.values, "exitDate").is_some());
    }
    found.sort_by(|a, b| s(&a.values, r.date).cmp(s(&b.values, r.date)));
    let mut head: Vec<String> = fields.iter().map(|f| f.label.clone()).collect();
    if !r.who.is_empty() {
        head.splice(0..0, ["Name".to_owned(), "Department".to_owned()]);
    }
    let mut rows = Vec::new();
    for x in &found {
        let v = &x.values;
        let mut row = Vec::new();
        if !r.who.is_empty() {
            let email = s(v, r.who);
            let p = by_email.get(&email.to_lowercase()).copied();
            if !wanted(p) {
                continue;
            }
            row.push(json!(p.map_or(email, |p| s(&p.values, "name"))));
            row.push(json!(department(p)));
        }
        row.extend(fields.iter().map(|f| cell(v, f)));
        rows.push(row);
    }
    Ok(Sheet {
        name: r.name,
        head,
        rows,
    })
}

fn sheet(r: &Report, head: &[&str], rows: Vec<Vec<Value>>) -> Sheet {
    Sheet {
        name: r.name,
        head: head.iter().map(|h| (*h).to_owned()).collect(),
        rows,
    }
}

/// People per department on `day`, and who joined and left in the period.
fn headcount(r: &Report, people: &[RecordView], day: &str, q: &Asked) -> Sheet {
    let mut all: BTreeMap<&str, [i64; 5]> = BTreeMap::new();
    for p in people {
        let v = &p.values;
        let here = s(v, "status") != "exited" && s(v, "joinDate") <= day;
        let left = opt(v, "exitDate").is_some_and(|last| last <= day && within(last, q));
        let one = [
            here,
            here && s(v, "status") == "on-notice",
            s(v, "joinDate") > day,
            s(v, "joinDate") <= day && within(s(v, "joinDate"), q),
            left,
        ];
        let sum = all.entry(department(Some(p))).or_default();
        for (n, yes) in sum.iter_mut().zip(one) {
            *n += i64::from(yes);
        }
    }
    let total = all.values().fold([0; 5], |mut sum, of| {
        for (n, x) in sum.iter_mut().zip(of) {
            *n += x;
        }
        sum
    });
    let rows = all.into_iter().chain([("All departments", total)]);
    let rows = rows.map(|(name, of)| {
        let counts = of.iter().map(|n| json!(n));
        [json!(name)].into_iter().chain(counts).collect()
    });
    let head = [
        "Department",
        "Working now",
        "On notice",
        "Still to join",
        "Joined in the period",
        "Left in the period",
    ];
    sheet(r, &head, rows.collect())
}

/// "in-progress" as people read it. The lists of the Employee portal are its own; HR knows the keys.
fn words(key: &str) -> String {
    let text = key.replace(['-', '_'], " ");
    let mut letters = text.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

fn requests(r: &Report, people: &HashMap<String, &RecordView>, all: &[StaffRequest]) -> Sheet {
    let row = |x: &StaffRequest| {
        let p = people.get(&x.email).copied();
        vec![
            json!(p.map_or(x.email.as_str(), |p| s(&p.values, "name"))),
            json!(department(p)),
            json!(x.title),
            json!(words(&x.kind)),
            json!(words(&x.priority)),
            json!(words(&x.status)),
            json!(x.asked_on),
            json!(x.needed_by),
            json!(x.handled_by),
        ]
    };
    let head = [
        "Name",
        "Department",
        "Request",
        "For",
        "Priority",
        "Status",
        "Asked on",
        "Needed by",
        "Handled by",
    ];
    sheet(r, &head, all.iter().map(row).collect())
}

/// One row for each person and kind of leave, from the answer of the balances page.
fn balances(r: &Report, people: &[RecordView], answer: &Value) -> Sheet {
    let keys = [
        "granted",
        "carried",
        "adjusted",
        "taken",
        "pending",
        "available",
    ];
    let none = Vec::new();
    let of = |p: &RecordView| {
        let all = answer["rows"].as_array().unwrap_or(&none);
        let own = all.iter().find(|x| x["employee"]["id"] == p.id.as_str());
        own.and_then(|x| x["balances"].as_array()).unwrap_or(&none)
    };
    let mut rows = Vec::new();
    for p in people {
        for b in of(p) {
            let mut row = vec![
                json!(s(&p.values, "name")),
                json!(department(Some(p))),
                b["name"].clone(),
            ];
            row.extend(keys.map(|k| b[k].clone()));
            rows.push(row);
        }
    }
    let head = [
        "Name",
        "Department",
        "Leave type",
        "Granted",
        "Carried over",
        "Adjusted",
        "Taken",
        "Pending",
        "Available",
    ];
    sheet(r, &head, rows)
}

// ---- routes ----

pub async fn list(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    Ok(Json(all()))
}

pub async fn read(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<Asked>,
) -> ApiResult<Response> {
    let actor = desk_user(&st, &headers, &org).await?;
    let sheet = run(&st, &org, &actor, &id, &q).await?;
    if q.format != "csv" {
        return Ok(Json(sheet.preview()).into_response());
    }
    let head: Vec<&str> = sheet.head.iter().map(String::as_str).collect();
    let bytes = write_csv(&head, &sheet.rows).map_err(|e| ApiError::internal(&e))?;
    Ok(files::made(
        &format!("{id}.csv"),
        "text/csv; charset=utf-8",
        bytes,
    ))
}
