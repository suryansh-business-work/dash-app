//! Reports over some days: hours against what was expected, time per project and app, as a page, a PDF or a CSV file.
//! And the same hours by email, to the team's managers and to each person about themselves. A report never names a
//! window title and never holds a screenshot.

use crate::billing::{self, Bill, Earned, in_hours};
use crate::breaks::Breaks;
use crate::hours::{self, Line, Sheet, Total};
use crate::people::{self, Grant, Viewer};
use crate::settings::{self, Settings};
use crate::store::{DAY, MINUTE, SENT, insert_once, int, now, text};
use crate::{mail, zone};
use axum::response::Response;
use mongodb::bson::{Bson, DateTime, doc};
use portal_engine::calendar::{add_days, day_name, month_key, parse_month, weekday};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::money::money;
use portal_engine::pdf::{self, Column, Pdf, Printed, Row};
use portal_engine::records::Records;
use portal_engine::schedule;
use portal_engine::sheets::{write_csv, write_xlsx};
use portal_engine::tenancy;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const APPS: usize = 30;

/// One person's part of a report.
#[derive(Debug, Clone, Serialize)]
pub struct Person {
    pub email: String,
    pub name: String,
    pub days: Vec<Line>,
    pub total: Total,
}

/// A name and the time it took.
#[derive(Debug, Clone, Serialize)]
pub struct Part {
    pub id: String,
    pub name: String,
    pub ms: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub from: String,
    pub to: String,
    pub people: Vec<Person>,
    /// Everybody together, per day.
    pub days: Vec<Line>,
    pub total: Total,
    pub projects: Vec<Part>,
    pub apps: Vec<Part>,
}

/// The longest first.
fn parts(sums: BTreeMap<String, (String, i64)>, most: usize) -> Vec<Part> {
    let mut out: Vec<Part> = sums
        .into_iter()
        .filter(|(_, (_, ms))| *ms > 0)
        .map(|(id, (name, ms))| Part { id, name, ms })
        .collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.ms));
    out.truncate(most);
    out
}

/// One line for everybody of a day. Who is done or short is each person's own matter, so it has no status.
fn together(day: &str, lines: &[&Line]) -> Line {
    let sum = |of: fn(&Line) -> i64| lines.iter().map(|l| of(l)).sum::<i64>();
    let (active, idle) = (sum(|l| l.active_ms), sum(|l| l.idle_ms));
    let mut breaks = Breaks::default();
    for l in lines {
        breaks += l.breaks;
    }
    Line {
        day: day.to_owned(),
        status: "",
        target_ms: sum(|l| l.target_ms),
        active_ms: active,
        off_computer_ms: sum(|l| l.off_computer_ms),
        worked_ms: sum(|l| l.worked_ms),
        idle_ms: idle,
        activity: hours::activity(active, idle),
        name: None,
        breaks,
    }
}

/// The hours of some people between two days.
pub async fn report(
    records: &Records,
    org: &str,
    people: &[Grant],
    from: &str,
    to: &str,
) -> ApiResult<Report> {
    let sheet = Sheet::load(records, org, people, hours::range(from, to)?).await?;
    let (mut projects, mut apps) = (BTreeMap::new(), BTreeMap::new());
    let mut rows = Vec::new();
    for g in people {
        for sum in sheet.days.iter().filter_map(|d| sheet.sum(g, d)) {
            for (id, name, ms) in hours::projects(sum) {
                projects.entry(id).or_insert((name, 0)).1 += ms;
            }
            for a in sum
                .get_array("apps")
                .into_iter()
                .flatten()
                .filter_map(Bson::as_document)
            {
                apps.entry(text(a, "name"))
                    .or_insert((text(a, "name"), 0))
                    .1 += int(a, "ms");
            }
        }
        let days = sheet.lines(g);
        rows.push(Person {
            email: g.email.clone(),
            name: g.called(),
            total: hours::total(&days),
            days,
        });
    }
    let day = |i: usize, d: &String| {
        together(
            d,
            &rows
                .iter()
                .filter_map(|p| p.days.get(i))
                .collect::<Vec<_>>(),
        )
    };
    let days = sheet
        .days
        .iter()
        .enumerate()
        .map(|(i, d)| day(i, d))
        .collect();
    Ok(Report {
        from: from.to_owned(),
        to: to.to_owned(),
        total: add(rows.iter().map(|p| &p.total)),
        days,
        people: rows,
        projects: parts(projects, usize::MAX),
        apps: parts(apps, APPS),
    })
}

fn add<'a>(totals: impl Iterator<Item = &'a Total>) -> Total {
    let mut t = Total::default();
    for p in totals {
        t.target_ms += p.target_ms;
        t.active_ms += p.active_ms;
        t.off_computer_ms += p.off_computer_ms;
        t.worked_ms += p.worked_ms;
        t.idle_ms += p.idle_ms;
        t.missing_ms += p.missing_ms;
        t.over_ms += p.over_ms;
        t.breaks += p.breaks;
    }
    t.activity = hours::activity(t.active_ms, t.idle_ms);
    t
}

/// The report a viewer asks for: one person, or everybody they manage.
pub async fn asked(
    records: &Records,
    v: &Viewer,
    person: Option<&str>,
    from: &str,
    to: &str,
) -> ApiResult<Report> {
    let people = match person.filter(|p| !p.is_empty()) {
        Some(p) => vec![v.person(records, p).await?],
        None => {
            v.must_lead()?;
            people::list(records, &v.org, v.team()).await?
        }
    };
    report(records, &v.org, &people, from, to).await
}

// ── Files ────────────────────────────────────────────────────────────────────────────────────────────────────────────

const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

/// The rows as a CSV or an Excel file.
fn sheet(name: &str, excel: bool, head: &[&str], rows: &[Vec<Value>]) -> ApiResult<Response> {
    let (made, end, mime) = if excel {
        (write_xlsx("Time Tracker", head, rows), "xlsx", XLSX)
    } else {
        (write_csv(head, rows), "csv", "text/csv; charset=utf-8")
    };
    let bytes = made.map_err(|e| ApiError::internal(&e))?;
    Ok(files::made(&format!("{name}.{end}"), mime, bytes))
}

/// How a day went against what was expected, in a word.
const fn remark(status: &str) -> &str {
    match status.as_bytes() {
        b"weekly" => "Day off",
        b"holiday" => "Holiday",
        b"leave" => "Leave",
        b"short" => "Too short",
        b"none" => "No time",
        _ => "",
    }
}

/// Every person and day on a row of their own, in hours.
pub fn hours_sheet(r: &Report, excel: bool) -> ApiResult<Response> {
    let row = |p: &Person, l: &Line| {
        let mut cells = vec![
            json!(p.name),
            json!(p.email),
            json!(l.day),
            json!(in_hours(l.worked_ms)),
            json!(in_hours(l.active_ms)),
            json!(in_hours(l.off_computer_ms)),
            json!(in_hours(l.idle_ms)),
            json!(in_hours(l.target_ms)),
            json!(in_hours(if matches!(l.status, "future" | "today") {
                0
            } else {
                (l.target_ms - l.worked_ms).max(0)
            })),
            json!(l.activity),
            json!(l.name.as_deref().unwrap_or(remark(l.status))),
        ];
        cells.extend(l.breaks.named().map(|(_, ms)| json!(in_hours(ms))));
        cells
    };
    let rows: Vec<Vec<Value>> = r
        .people
        .iter()
        .flat_map(|p| p.days.iter().map(move |l| row(p, l)))
        .collect();
    let head = [
        "Person",
        "Email",
        "Day",
        "Worked hours",
        "At the computer",
        "Off the computer",
        "Idle",
        "Target",
        "Missing",
        "Activity %",
        "Remark",
        "Lunch",
        "Break",
        "In a meeting",
        "Away",
    ];
    sheet(&format!("hours-{}-{}", r.from, r.to), excel, &head, &rows)
}

pub fn billing_sheet(b: &Bill, from: &str, to: &str, excel: bool) -> ApiResult<Response> {
    let name = |n: &str| {
        if n.is_empty() {
            "No project".to_owned()
        } else {
            n.to_owned()
        }
    };
    let mut rows = Vec::new();
    for p in &b.projects {
        for s in &p.people {
            rows.push(vec![
                json!(name(&p.name)),
                json!(p.client),
                json!(s.name),
                json!(s.email),
                json!(in_hours(s.ms)),
                json!(p.billable),
                json!(s.rate),
                json!(s.amount),
                json!(b.currency),
            ]);
        }
    }
    let head = [
        "Project", "Client", "Person", "Email", "Hours", "Billable", "Rate", "Amount", "Currency",
    ];
    sheet(&format!("billing-{from}-{to}"), excel, &head, &rows)
}

/// `7:05`, the way hours stand in a table.
pub fn short(ms: i64) -> String {
    let m = (ms + MINUTE / 2) / MINUTE;
    format!("{}:{:02}", m / 60, m % 60)
}

fn percent(n: Option<i64>) -> String {
    n.map_or_else(|| "-".to_owned(), |n| format!("{n}%"))
}

const fn left(title: &str, share: f64) -> Column<'_> {
    Column {
        title,
        share,
        right: false,
    }
}

const fn right(title: &str, share: f64) -> Column<'_> {
    Column {
        title,
        share,
        right: true,
    }
}

fn hour_columns(first: &str) -> [Column<'_>; 7] {
    [
        left(first, 2.6),
        right("Worked", 1.0),
        right("Computer", 1.1),
        right("Away", 1.0),
        right("Idle", 1.0),
        right("Target", 1.0),
        right("Activity", 1.0),
    ]
}

fn hour_cells(first: String, l: &Line) -> Row {
    Row::new([
        first,
        short(l.worked_ms),
        short(l.active_ms),
        short(l.off_computer_ms),
        short(l.idle_ms),
        short(l.target_ms),
        percent(l.activity),
    ])
}

fn total_cells(first: &str, t: &Total) -> Row {
    Row::total([
        first.to_owned(),
        short(t.worked_ms),
        short(t.active_ms),
        short(t.off_computer_ms),
        short(t.idle_ms),
        short(t.target_ms),
        percent(t.activity),
    ])
}

fn part_table(pdf: &mut Pdf, title: &str, rows: &[Part], none: &str) -> Printed {
    if rows.is_empty() {
        return Ok(());
    }
    pdf.down(14.0);
    pdf.line(title, true, 12.0)?;
    let cells: Vec<Row> = rows
        .iter()
        .map(|p| {
            Row::new([
                if p.name.is_empty() {
                    none.to_owned()
                } else {
                    p.name.clone()
                },
                short(p.ms),
            ])
        })
        .collect();
    pdf.table(&[left("", 4.0), right("Hours", 1.0)], &cells, 9.0)
}

fn print_hours(r: &Report, org: &str, pay: Option<&Earned>) -> Printed<Vec<u8>> {
    let mut pdf = Pdf::new();
    pdf.line(org, true, 16.0)?;
    let who = match r.people.as_slice() {
        [one] => format!("Hours of {}", one.name),
        _ => "Hours of the team".to_owned(),
    };
    pdf.line(
        &format!("{who}, {} to {}", day_name(&r.from), day_name(&r.to)),
        false,
        11.0,
    )?;
    pdf.down(10.0);
    match r.people.as_slice() {
        [one] => {
            let day = |l: &Line| {
                hour_cells(
                    match &l.name {
                        Some(name) => format!("{} ({name})", l.day),
                        None => l.day.clone(),
                    },
                    l,
                )
            };
            let mut rows: Vec<Row> = one.days.iter().map(day).collect();
            rows.push(total_cells("Total", &one.total));
            pdf.table(&hour_columns("Day"), &rows, 9.0)?;
        }
        many => {
            let person = |p: &Person| Row {
                bold: false,
                ..total_cells(&p.name, &p.total)
            };
            let mut rows: Vec<Row> = many.iter().map(person).collect();
            rows.push(total_cells("Total", &r.total));
            pdf.table(&hour_columns("Person"), &rows, 9.0)?;
        }
    }
    if let Some(e) = pay {
        pdf.down(10.0);
        let rate = money(e.rate.unwrap_or(0.0), &e.currency);
        pdf.line(
            &format!("Earned: {} ({rate} an hour)", money(e.amount, &e.currency)),
            true,
            11.0,
        )?;
    }
    part_table(&mut pdf, "By project", &r.projects, "No project")?;
    part_table(&mut pdf, "By app", &r.apps, "")?;
    let part = |(name, ms): (&str, i64)| Part {
        id: String::new(),
        name: name.to_owned(),
        ms,
    };
    let taken = r.total.breaks.named().into_iter().filter(|(_, ms)| *ms > 0);
    let taken: Vec<Part> = taken.map(part).collect();
    part_table(
        &mut pdf,
        "Breaks, meetings and time away: not counted as work",
        &taken,
        "",
    )?;
    pdf.finish(&format!("{org}, Time Tracker"), "")
}

pub async fn hours_pdf(records: &Records, v: &Viewer, r: &Report) -> ApiResult<Response> {
    let name = tenancy::org_name(&records.db, &v.org).await?;
    let pay = match r.people.as_slice() {
        [one] => {
            let g = v.person(records, &one.email).await?;
            billing::earnings(records, v, &g, &r.from, &r.to).await?
        }
        _ => None,
    };
    let bytes = pdf::or_print(print_hours(r, &name, pay.as_ref()), "report")?;
    Ok(files::made(
        &format!("hours-{}-{}.pdf", r.from, r.to),
        "application/pdf",
        bytes,
    ))
}

fn print_bill(b: &Bill, org: &str, from: &str, to: &str) -> Printed<Vec<u8>> {
    let mut pdf = Pdf::new();
    pdf.line(org, true, 16.0)?;
    pdf.line(
        &format!("Billing by project, {} to {}", day_name(from), day_name(to)),
        false,
        11.0,
    )?;
    let columns = [
        left("Person", 3.0),
        right("Hours", 1.0),
        right("Rate", 1.4),
        right("Amount", 1.6),
    ];
    for p in &b.projects {
        pdf.down(12.0);
        let name = if p.id.is_empty() {
            "No project"
        } else {
            p.name.as_str()
        };
        let client = if p.client.is_empty() {
            String::new()
        } else {
            format!(" ({})", p.client)
        };
        pdf.line(
            &format!(
                "{name}{client}{}",
                if p.billable { "" } else { ", not billed" }
            ),
            true,
            11.0,
        )?;
        let cost =
            |amount: Option<f64>| amount.map_or_else(|| "-".to_owned(), |a| money(a, &b.currency));
        let person = |s: &billing::Share| {
            Row::new([
                s.name.clone(),
                short(s.ms),
                cost(s.rate),
                cost(s.rate.map(|_| s.amount)),
            ])
        };
        let mut rows: Vec<Row> = p.people.iter().map(person).collect();
        rows.push(Row::total([
            "Total".into(),
            short(p.ms),
            String::new(),
            cost(Some(p.amount)),
        ]));
        pdf.table(&columns, &rows, 9.0)?;
    }
    pdf.down(14.0);
    pdf.line(
        &format!(
            "Total: {} in {} hours",
            money(b.amount, &b.currency),
            short(b.billable_ms)
        ),
        true,
        12.0,
    )?;
    pdf.finish(&format!("{org}, Time Tracker"), "")
}

pub async fn billing_pdf(
    records: &Records,
    org: &str,
    b: &Bill,
    from: &str,
    to: &str,
) -> ApiResult<Response> {
    let name = tenancy::org_name(&records.db, org).await?;
    let bytes = pdf::or_print(print_bill(b, &name, from, to), "report")?;
    Ok(files::made(
        &format!("billing-{from}-{to}.pdf"),
        "application/pdf",
        bytes,
    ))
}

// ── By email ─────────────────────────────────────────────────────────────────────────────────────────────────────────

/// A report that is due: its name and its days.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Due {
    name: &'static str,
    from: String,
    to: String,
}

/// The team's hours: the day before every morning, the seven days before on the first working morning of the week.
fn team_due(s: &Settings, local: &zone::Local) -> Vec<Due> {
    let mut out = Vec::new();
    if local.hour() < s.digest.hour {
        return out;
    }
    let before = add_days(&local.day, -1);
    if s.digest.daily {
        out.push(Due {
            name: "daily",
            from: before.clone(),
            to: before.clone(),
        });
    }
    if s.digest.weekly && weekday(&local.day) == Some(1) {
        out.push(Due {
            name: "weekly",
            from: add_days(&local.day, -7),
            to: before,
        });
    }
    out
}

/// Somebody's own hours: today in the evening, the week on its last day, the month on its last day.
fn own_due(s: &Settings, local: &zone::Local) -> Vec<Due> {
    let mut out = Vec::new();
    if local.hour() < s.own_report.hour {
        return out;
    }
    let day = &local.day;
    if s.own_report.daily {
        out.push(Due {
            name: "own-daily",
            from: day.clone(),
            to: day.clone(),
        });
    }
    if s.own_report.weekly && weekday(day) == Some(0) {
        out.push(Due {
            name: "own-weekly",
            from: add_days(day, -6),
            to: day.clone(),
        });
    }
    let month = parse_month(&day[..day.len().min(7)])
        .map(|(y, m)| month_key(y, m))
        .unwrap_or_default();
    if s.own_report.monthly && !add_days(day, 1).starts_with(&month) {
        out.push(Due {
            name: "own-monthly",
            from: format!("{month}-01"),
            to: day.clone(),
        });
    }
    out
}

/// True the first time: one report goes to one person once.
async fn first_time(records: &Records, org: &str, due: &Due, to: &str) -> ApiResult<bool> {
    let row = doc! {
        "_id": format!("{org}|{}|{}|{to}", due.name, due.to), "org": org, "expireAt": DateTime::from_millis(now() + 60 * DAY),
    };
    Ok(insert_once(&records.db, SENT, row).await?)
}

fn spoken(due: &Due) -> String {
    if due.from == due.to {
        day_name(&due.to)
    } else {
        format!("{} to {}", day_name(&due.from), day_name(&due.to))
    }
}

fn mail_row(name: &str, t: &Total) -> Vec<String> {
    vec![
        name.to_owned(),
        short(t.worked_ms),
        short(t.target_ms),
        percent(t.activity),
    ]
}

const MAIL_HEAD: [&str; 4] = ["", "Worked", "Target", "Activity"];

async fn team_mails(records: &Records, origin: &str, org: &str, s: &Settings) -> ApiResult<()> {
    let zone = zone::first_known(&records.db, &[&zone::of_org(&records.db, org).await?]).await?;
    let due = team_due(s, &zone::local(&records.db, &zone, now()).await?);
    if due.is_empty() {
        return Ok(());
    }
    let mut to = s.digest.to.clone();
    if to.is_empty() {
        let members = tenancy::members(&records.db, org).await?;
        to = members
            .into_iter()
            .filter(|m| m.role != "member")
            .map(|m| m.email)
            .collect();
    }
    let people = people::list(records, org, doc! { "active": true }).await?;
    for d in due.iter().filter(|_| !people.is_empty()) {
        let r = report(records, org, &people, &d.from, &d.to).await?;
        let mut rows: Vec<Vec<String>> = r
            .people
            .iter()
            .map(|p| mail_row(&p.name, &p.total))
            .collect();
        rows.push(mail_row("Total", &r.total));
        for email in &to {
            if !first_time(records, org, d, email).await? {
                continue;
            }
            let letter = mail::Letter {
                kind: "report",
                to: email.clone(),
                name: records.staff().name_of(email).await?,
                subject: format!("Hours of the team: {}", spoken(d)),
                lines: vec!["Hours and minutes of everybody who tracks time:".into()],
                table: mail::table(&MAIL_HEAD, &rows),
                button: Some((
                    "Open the report",
                    format!("{origin}/o/{org}/reports?from={}&to={}", d.from, d.to),
                )),
            };
            mail::send(records, org, letter, email).await?;
        }
    }
    Ok(())
}

async fn own_mails(records: &Records, origin: &str, org: &str, s: &Settings) -> ApiResult<()> {
    for g in people::list(records, org, doc! { "active": true }).await? {
        for d in own_due(s, &zone::local(&records.db, &g.zone, now()).await?) {
            if !first_time(records, org, &d, &g.email).await? {
                continue;
            }
            let r = report(records, org, std::slice::from_ref(&g), &d.from, &d.to).await?;
            let mut rows: Vec<Vec<String>> = r
                .projects
                .iter()
                .map(|p| {
                    vec![
                        if p.name.is_empty() {
                            "No project".into()
                        } else {
                            p.name.clone()
                        },
                        short(p.ms),
                        String::new(),
                        String::new(),
                    ]
                })
                .collect();
            rows.push(mail_row("Total", &r.total));
            let letter = mail::Letter {
                kind: "report",
                to: g.email.clone(),
                name: g.called(),
                subject: format!("Your hours: {}", spoken(&d)),
                lines: vec!["This is what you recorded, with approved time away from the computer in the total:".into()],
                table: mail::table(&MAIL_HEAD, &rows),
                button: Some(("My time", format!("{origin}/o/{org}/my-time"))),
            };
            mail::send(records, org, letter, &g.email).await?;
        }
    }
    Ok(())
}

async fn mails(records: &Records, origin: &str, org: &str) -> ApiResult<()> {
    let (s, _) = settings::read(records, org).await?;
    if s.digest.daily || s.digest.weekly {
        team_mails(records, origin, org, &s).await?;
    }
    if s.own_report.daily || s.own_report.weekly || s.own_report.monthly {
        own_mails(records, origin, org, &s).await?;
    }
    Ok(())
}

/// Sends what is due in every organization. One organization's problem does not stop the others.
pub async fn send_due(records: &Records, origin: &str) -> Result<(), String> {
    for org in schedule::orgs(records).await? {
        if let Err(e) = mails(records, origin, &org).await {
            tracing::warn!(org, error = %e.message, "reports by email not sent");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: &str, hour: i64) -> zone::Local {
        zone::Local {
            day: day.into(),
            minute: hour * 60,
            ..zone::Local::default()
        }
    }

    #[test]
    fn reports_are_due_at_their_hour_and_day() {
        let mut s = Settings::default();
        assert!(team_due(&s, &at("2026-03-09", 12)).is_empty());
        s.digest.daily = true;
        s.digest.weekly = true;
        assert!(
            team_due(&s, &at("2026-03-09", 8)).is_empty(),
            "before the hour"
        );
        let monday = team_due(&s, &at("2026-03-09", 9));
        assert_eq!(
            monday[0],
            Due {
                name: "daily",
                from: "2026-03-08".into(),
                to: "2026-03-08".into()
            }
        );
        assert_eq!(
            monday[1],
            Due {
                name: "weekly",
                from: "2026-03-02".into(),
                to: "2026-03-08".into()
            }
        );
        assert_eq!(team_due(&s, &at("2026-03-10", 9)).len(), 1);
        s.own_report.daily = true;
        s.own_report.weekly = true;
        s.own_report.monthly = true;
        let names = |day: &str, hour: i64| {
            own_due(&s, &at(day, hour))
                .into_iter()
                .map(|d| d.name)
                .collect::<Vec<_>>()
        };
        assert!(names("2026-03-15", 19).is_empty());
        assert_eq!(
            names("2026-03-15", 20),
            ["own-daily", "own-weekly"],
            "a Sunday"
        );
        assert_eq!(names("2026-03-31", 21), ["own-daily", "own-monthly"]);
        assert_eq!(own_due(&s, &at("2026-02-28", 22))[1].from, "2026-02-01");
    }

    #[test]
    fn hours_are_written_short() {
        assert_eq!(
            [0, 29_999, 30_000, 7 * 3_600_000 + 5 * 60_000].map(short),
            ["0:00", "0:00", "0:01", "7:05"]
        );
    }

    #[test]
    fn papers_print_what_they_hold() {
        let line = Line {
            day: "2026-03-09".into(),
            worked_ms: 3_600_000,
            name: Some("Half a day of leave".into()),
            ..Line::default()
        };
        let total = Total {
            worked_ms: 3_600_000,
            ..Total::default()
        };
        let person = Person {
            email: "a@x.test".into(),
            name: "Ana".into(),
            days: vec![line.clone()],
            total: total.clone(),
        };
        let part = |name: &str| Part {
            id: name.into(),
            name: name.into(),
            ms: 3_600_000,
        };
        let mut r = Report {
            from: "2026-03-09".into(),
            to: "2026-03-09".into(),
            people: vec![person.clone()],
            days: vec![line],
            total,
            projects: vec![part("Website"), part("")],
            apps: vec![part("Mail")],
        };
        let pay = Earned {
            currency: "EUR".into(),
            rate: Some(20.0),
            ms: 3_600_000,
            amount: 20.0,
        };
        assert!(
            print_hours(&r, "Acme", Some(&pay))
                .unwrap()
                .starts_with(b"%PDF")
        );
        assert!(print_hours(&r, "Acme", None).unwrap().starts_with(b"%PDF"));
        r.people.push(Person {
            name: "\u{0905}".into(),
            ..person
        });
        assert_eq!(
            print_hours(&r, "Acme", None).unwrap_err(),
            '\u{0905}',
            "a letter the PDF does not have"
        );
    }
}
