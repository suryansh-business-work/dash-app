//! The employee app as server-driven UI (`sdui/README.md`): `GET /api/o/{org}/employee/screens/{route}` for whoever is
//! signed in, with `home`, `attendance` (and `attendance/{month}`), `leave`, `pay` and `requests` (`screens_asks.rs`). What a screen shows is what the
//! portal's own pages show, and its buttons call the same routes.

use crate::routes::{Answer, viewer, who};
use crate::store::{self, Me, status_is};
use crate::{attendance, home, leave, notices, pay, screens_asks};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use dashapp_sdui::ui::{
    badge, banner, button, card, column, empty, key_values, kpi, row, section, select, submit,
    text, text_field, timeline,
};
use dashapp_sdui::{Action, Condition, Node, Screen, entry, pairs, signal, tone};
use portal_engine::calendar::{day_name, month_name, shift_month};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::kit::{Get, Values, vals};
use portal_engine::money::money;
use portal_engine::records::RecordView;
use serde_json::{Value, json};

const HALVES: [(&str, &str); 3] = [
    ("", "Full day"),
    ("first-half", "First half"),
    ("second-half", "Second half"),
];
/// How many rows a list on the phone shows.
pub(crate) const ROWS: usize = 20;

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/employee/screens/{*route}", get(screen))
}

async fn screen(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, route)): Path<(String, String)>,
) -> Answer {
    let email = viewer(&st, &h, &org).await?;
    let me = who(&st, &org, &email);
    let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
    let screen = match parts.as_slice() {
        ["home"] => home_screen(&me).await?,
        ["attendance"] => attendance_screen(&me, None).await?,
        ["attendance", month] => attendance_screen(&me, Some((*month).to_owned())).await?,
        ["leave"] => leave_screen(&me).await?,
        ["pay"] => pay_screen(&me).await?,
        ["requests", rest @ ..] => screens_asks::screen(&me, rest).await?,
        _ => return Err(ApiError::not_found("No such screen.")),
    };
    let checked = screen.checked().map_err(|e| ApiError::internal(&e))?;
    Ok(Json(checked))
}

pub(crate) fn no_record() -> Node {
    empty("Not set up yet", store::NO_RECORD)
}

/// The values of a record in an answer of the portal's own pages.
fn values(v: &Value) -> Values {
    vals(v["values"].clone())
}

pub(crate) fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// The label of a choice of a field, or the value itself.
pub(crate) fn label(me: &Me<'_>, module: &str, field: &str, value: &str) -> String {
    let all = me.records.choices(me.org, module, field);
    let found = all.into_iter().find(|(v, _)| v == value);
    found.map_or_else(|| value.to_owned(), |(_, l)| l)
}

fn number(x: f64) -> String {
    format!("{x}")
}

/* ------------------------------ home ------------------------------ */

async fn home_screen(me: &Me<'_>) -> ApiResult<Screen> {
    let screen = |parts| Screen::new("employee-home", "Home", column(parts));
    let all = home::home(me).await?;
    let person = values(&all["profile"]);
    if person.is_empty() {
        return Ok(screen(vec![no_record()]));
    }
    let mut parts = vec![text(format!("Hello {}", person.s("name")), "title")];
    let today = attendance::month(me, None).await?;
    let now = values(&today["now"]);
    let marked = label(me, "attendance", "status", now.s("status"));
    parts.push(card(
        Some("Today"),
        [
            text(
                if now.is_empty() {
                    "You have not marked today yet.".to_owned()
                } else {
                    format!("Marked: {marked}")
                },
                "body",
            ),
            button(
                "Attendance",
                "primary",
                vec![Action::navigate("attendance")],
            ),
        ],
    ));
    let waiting = all["approvals"].as_u64().unwrap_or(0);
    if waiting > 0 {
        parts.push(banner(
            format!("{waiting} requests of your team wait for your answer in the portal."),
            tone::WARNING,
        ));
    }
    parts.push(row(balances(&all["balances"])));
    parts.push(button(
        "My requests",
        "secondary",
        vec![Action::navigate("requests")],
    ));
    if let Some(name) = all["nextHoliday"]["name"].as_str() {
        let day = all["nextHoliday"]["date"].as_str().unwrap_or_default();
        parts.push(key_values([(
            "Next holiday".to_owned(),
            format!("{name}, {}", day_name(day)),
        )]));
    }
    let to_do: Vec<Value> = rows(&all["toDo"])
        .iter()
        .take(ROWS)
        .map(|t| {
            let day = t["date"].as_str().map(day_name).unwrap_or_default();
            let colour = if t["late"] == true {
                tone::ERROR
            } else {
                tone::INFO
            };
            entry(t["title"].as_str().unwrap_or("To do"), day, colour, None)
        })
        .collect();
    if !to_do.is_empty() {
        parts.push(section("To do", [timeline(to_do)]));
    }
    let off: Vec<Value> = rows(&all["upcoming"])
        .iter()
        .map(|r| {
            let v = values(r);
            let kind = label(me, "leave-requests", "leaveType", v.s("leaveType"));
            entry(kind, notices::days_text(&v), colour_of(v.s("status")), None)
        })
        .collect();
    if !off.is_empty() {
        parts.push(section("Leave coming up", [timeline(off)]));
    }
    let news = rows(&all["notices"]);
    if !news.is_empty() {
        parts.push(section("Messages", news.iter().map(|n| message(me, n))));
    }
    Ok(screen(parts).form("read", &[]))
}

/// A message to the person, with a button while it is unread.
fn message(me: &Me<'_>, n: &Value) -> Node {
    let v = values(n);
    let mut lines = vec![text(v.s("text"), "body")];
    if v.s("readAt").is_empty() {
        let id = n["id"].as_str().unwrap_or_default();
        let url = format!("/api/o/{}/me/notices/{id}/read", me.org);
        let read = Action::send("POST", url, json!({}), "read", vec![Action::Reload]);
        lines.push(button("Mark as read", "text", vec![read]).set("busy", "read.busy"));
    }
    card(Some(v.s("subject")), lines)
}

/// What is left of each leave type that has a balance.
fn balances(all: &Value) -> Vec<Node> {
    rows(&all["balances"])
        .iter()
        .filter_map(|b| {
            let left = b["available"].as_f64()?;
            let name = b["name"].as_str().unwrap_or_default();
            Some(kpi(name, number(left), Some("days left".to_owned())))
        })
        .collect()
}

pub(crate) fn colour_of(status: &str) -> &'static str {
    match status {
        "approved" | "paid" | "done" | "resolved" => tone::SUCCESS,
        "rejected" | "failed" | "declined" => tone::ERROR,
        "cancelled" | "withdrawn" | "closed" => tone::NEUTRAL,
        _ => tone::WARNING,
    }
}

/* ------------------------------ attendance ------------------------------ */

async fn attendance_screen(me: &Me<'_>, month: Option<String>) -> ApiResult<Screen> {
    let all = attendance::month(me, month).await?;
    let shown = all["month"].as_str().unwrap_or_default();
    let today = all["today"].as_str().unwrap_or_default();
    let now = values(&all["now"]);
    let mut parts = vec![];
    let here = me.profile().await?.is_some_and(|p| !store::exited(&p));
    let this_month = today.starts_with(shown);
    let choices = me.records.choices(me.org, "attendance", "status");
    if !here {
        parts.push(no_record());
    } else if this_month && now.s("markedFrom") == "hr" {
        let marked = label(me, "attendance", "status", now.s("status"));
        parts.push(banner(
            format!("HR marked today: {marked}. Ask HR to change it."),
            tone::INFO,
        ));
    } else if this_month {
        parts.push(mark_card(me, today, &choices, !now.is_empty()));
    }
    let mut days: Vec<(String, Value)> = rows(&all["marks"])
        .iter()
        .map(|m| {
            let v = values(m);
            let day = v.s("day").to_owned();
            let kind = label(me, "attendance", "status", v.s("status"));
            let hours = v.f("hours");
            let more = if hours > 0.0 {
                format!("{kind} · {} hours", number(hours))
            } else {
                kind
            };
            let row = entry(day_name(&day), more, tone::SUCCESS, None);
            (day, row)
        })
        .collect();
    days.extend(rows(&all["holidays"]).iter().map(|h| {
        let day = h["date"].as_str().unwrap_or_default();
        let name = h["name"].as_str().unwrap_or("Holiday");
        let row = entry(day_name(day), format!("Holiday: {name}"), tone::INFO, None);
        (day.to_owned(), row)
    }));
    days.extend(rows(&all["leave"]).iter().map(|l| {
        let v = vals(json!({ "startDate": l["from"], "endDate": l["to"] }));
        let row = entry(notices::days_text(&v), "On leave", tone::WARNING, None);
        (v.s("startDate").to_owned(), row)
    }));
    days.sort_by(|a, b| b.0.cmp(&a.0));
    let step = |by: i64| Action::navigate(format!("attendance/{}", shift_month(shown, by)));
    let mut steps = vec![button("Month before", "text", vec![step(-1)])];
    if !this_month {
        steps.push(button("Month after", "text", vec![step(1)]));
    }
    let list = if days.is_empty() {
        empty(
            "Nothing yet",
            "Marked days, leave and holidays appear here.",
        )
    } else {
        timeline(days.into_iter().map(|d| d.1))
    };
    parts.push(section(&month_name(shown), [list, row(steps)]));
    parts.extend(screens_asks::correct_attendance(me));
    let status = match now.s("status") {
        "" => choices.first().map_or("", |c| c.0.as_str()),
        marked => marked,
    };
    Ok(
        Screen::new("employee-attendance", "Attendance", column(parts)).form(
            "mark",
            &[("status", json!(status)), ("note", json!(now.s("note")))],
        ),
    )
}

fn mark_card(me: &Me<'_>, today: &str, choices: &[(String, String)], again: bool) -> Node {
    let body = json!({ "status": signal("mark.status"), "note": signal("mark.note") });
    let then = vec![Action::toast("Saved", tone::SUCCESS), Action::Reload];
    let url = format!("/api/o/{}/me/attendance", me.org);
    let title = format!("Today, {}", day_name(today));
    card(
        Some(&title),
        [
            select(
                "mark.status",
                "I am",
                &pairs(choices),
                "mark.errors",
                "status",
            ),
            text_field("mark.note", "Note (optional)", "mark.errors", "note"),
            submit(
                if again { "Change today" } else { "Mark today" },
                "mark.busy",
                Some(Condition::not_empty("mark.status")),
                vec![Action::send("POST", url, body, "mark", then)],
            ),
        ],
    )
}

/* ------------------------------ leave ------------------------------ */

async fn leave_screen(me: &Me<'_>) -> ApiResult<Screen> {
    let screen = |parts| Screen::new("employee-leave", "Leave", column(parts));
    let Some(profile) = me.profile().await? else {
        return Ok(screen(vec![no_record()]));
    };
    let mut parts = vec![];
    if let Some(left) = store::balances_of(&profile) {
        parts.push(row(balances(&left)));
    }
    let types: Vec<(String, String)> = rows(&home::me(me).await?["leaveTypes"])
        .iter()
        .map(values)
        .map(|t| (t.s("code").to_owned(), t.s("name").to_owned()))
        .collect();
    if store::exited(&profile) {
        parts.push(banner(
            "Your employment has ended, so you cannot ask for leave.",
            tone::INFO,
        ));
    } else if types.is_empty() {
        parts.push(empty("No leave types", "HR has not added any yet."));
    } else {
        parts.push(ask_card(me, &types));
    }
    let today = store::today(me.records, me.org).await;
    let mine = me.mine("leave-requests").await?;
    let mut asked: Vec<&RecordView> = mine.iter().collect();
    asked.sort_by(|a, b| b.s("startDate").cmp(a.s("startDate")));
    let cards: Vec<Node> = asked
        .into_iter()
        .take(ROWS)
        .map(|r| request_card(me, r, &today))
        .collect();
    if cards.is_empty() {
        parts.push(empty("No requests yet", "What you ask for appears here."));
    } else {
        parts.push(section("My requests", cards));
    }
    let first = types.first().map_or("", |t| t.0.as_str());
    let fields = [
        ("leaveType", json!(first)),
        ("startDate", json!("")),
        ("endDate", json!("")),
        ("halfDay", json!("")),
        ("summary", json!("")),
        ("handover", json!("")),
    ];
    Ok(screen(parts).form("ask", &fields).form("cancel", &[]))
}

fn ask_card(me: &Me<'_>, types: &[(String, String)]) -> Node {
    let keys = [
        "leaveType",
        "startDate",
        "endDate",
        "halfDay",
        "summary",
        "handover",
    ];
    let body: Values = keys
        .iter()
        .map(|k| ((*k).to_owned(), signal(&format!("ask.{k}"))))
        .collect();
    let mut then = vec![Action::toast("Sent to your manager and HR", tone::SUCCESS)];
    then.extend(
        keys[1..]
            .iter()
            .map(|k| Action::set(&format!("ask.{k}"), "")),
    );
    then.push(Action::Reload);
    let url = format!("/api/o/{}/me/leave", me.org);
    let field =
        |key: &str, label: &str| text_field(&format!("ask.{key}"), label, "ask.errors", key);
    card(
        Some("Ask for leave"),
        [
            select(
                "ask.leaveType",
                "Type",
                &pairs(types),
                "ask.errors",
                "leaveType",
            ),
            field("startDate", "First day").set("inputType", "date"),
            field("endDate", "Last day").set("inputType", "date"),
            select("ask.halfDay", "How long", &HALVES, "ask.errors", "halfDay"),
            field("summary", "Reason"),
            field("handover", "Who takes over your work (optional)").set("multiline", true),
            submit(
                "Ask for leave",
                "ask.busy",
                Some(Condition::all(vec![
                    Condition::not_empty("ask.startDate"),
                    Condition::not_empty("ask.endDate"),
                    Condition::not_empty("ask.summary"),
                ])),
                vec![Action::send("POST", url, json!(body), "ask", then)],
            ),
        ],
    )
}

fn request_card(me: &Me<'_>, r: &RecordView, today: &str) -> Node {
    let kind = label(me, "leave-requests", "leaveType", r.s("leaveType"));
    let status = label(me, "leave-requests", "status", r.s("status"));
    let days = number(r.f("days"));
    let mut lines = vec![
        row([
            text(notices::days_text(&r.values), "label"),
            badge(status, colour_of(r.s("status"))),
        ]),
        text(format!("{kind} · {days} days"), "body"),
        text(r.s("summary"), "caption"),
    ];
    for (who, key) in [("Manager", "managerNote"), ("HR", "hrNote")] {
        if !r.s(key).is_empty() {
            lines.push(text(format!("{who}: {}", r.s(key)), "caption"));
        }
    }
    // Leave that has begun is HR's to cancel.
    let begun = status_is(r, "approved") && r.s("startDate") <= today;
    if leave::is_live(r) && !begun {
        let url = format!("/api/o/{}/me/leave/{}/cancel", me.org, r.id);
        let take_back = Action::send("POST", url, json!({}), "cancel", vec![Action::Reload]);
        let sure = Action::confirm(
            "Cancel this leave?",
            "Your manager and HR are told.",
            "Cancel the leave",
            vec![take_back],
        );
        lines.push(button("Cancel", "secondary", vec![sure]).set("busy", "cancel.busy"));
    }
    card(None, lines)
}

/* ------------------------------ pay ------------------------------ */

async fn pay_screen(me: &Me<'_>) -> ApiResult<Screen> {
    let currency = me.records.currency(me.org);
    let mut parts = vec![];
    let now = values(&pay::structure(me).await?["current"]);
    if !now.is_empty() {
        let shown = |key: &str| money(now.f(key), &currency);
        parts.push(card(
            Some("My salary"),
            [
                row([
                    kpi("In hand each month", shown("netMonthly"), None),
                    kpi("Gross each month", shown("grossMonthly"), None),
                ]),
                text(
                    format!("Since {}", day_name(now.s("effectiveFrom"))),
                    "caption",
                ),
            ],
        ));
    }
    let slips = me.mine("payslips").await?;
    if slips.is_empty() {
        parts.push(empty("No payslips yet", "HR sends one every month."));
    }
    let cards = slips.iter().take(24).map(|p| slip_card(me, p, &currency));
    if !slips.is_empty() {
        parts.push(section("Payslips", cards));
    }
    Ok(Screen::new("employee-pay", "Pay", column(parts)))
}

fn slip_card(me: &Me<'_>, p: &RecordView, currency: &str) -> Node {
    let status = label(me, "payslips", "payStatus", p.s("payStatus"));
    let mut top = vec![text(month_name(p.s("month")), "label")];
    if !status.is_empty() {
        top.push(badge(status, colour_of(p.s("payStatus"))));
    }
    let shown = |name: &str, key: &str| (name.to_owned(), money(p.f(key), currency));
    let url = format!("/api/o/{}/me/payslips/{}/pdf", me.org, p.id);
    card(
        None,
        [
            row(top),
            key_values([
                shown("Gross", "gross"),
                shown("Deductions", "deductions"),
                shown("In hand", "net"),
            ]),
            button("Open PDF", "secondary", vec![Action::OpenUrl { url }]),
        ],
    )
}
