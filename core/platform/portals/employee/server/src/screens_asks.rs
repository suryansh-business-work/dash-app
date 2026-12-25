//! What a person asks for besides leave, in the employee app: requests to the team (corrected attendance, letters and
//! the like), expense claims, a new salary account and help tickets. `requests` lists the own ones with their state,
//! `requests/new/{kind}` is the form of a kind, and `requests/{kind}/{id}` shows one, where it can be taken back. Every
//! button calls the route that the portal's own page calls.

use crate::screens::{ROWS, colour_of, label, no_record, rows};
use crate::store::{self, Me, status_is};
use crate::tickets;
use dashapp_sdui::form::Form;
use dashapp_sdui::ui::{
    badge, banner, button, capture, card, column, empty, key_values, row, section, text, timeline,
};
use dashapp_sdui::{Action, Node, Screen, entry, tone};
use portal_engine::calendar::day_name;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::kit::{Get, Values};
use portal_engine::money::money;
use portal_engine::records::RecordView;
use serde_json::{Value, json};

/// How a value is written.
#[derive(Clone, Copy)]
enum As {
    Words,
    Day,
    Money,
    /// The label of a choice.
    Choice,
}

/// One kind of request.
struct Kind {
    /// Its name in the app's routes.
    route: &'static str,
    module: &'static str,
    name: &'static str,
    /// The button that begins one.
    ask: &'static str,
    /// The field that names one in a list.
    title: &'static str,
    /// Label, field and how it is written.
    facts: &'static [(&'static str, &'static str, As)],
    /// Who said it, and the field.
    notes: &'static [(&'static str, &'static str)],
    /// The field with the uploaded paper.
    paper: &'static str,
    /// The states in which it can be taken back.
    open: &'static [&'static str],
    /// What the person is told before they take it back.
    warning: &'static str,
}

const KINDS: [Kind; 4] = [
    Kind {
        route: "team",
        module: "requests",
        name: "Requests to the team",
        ask: "Ask the team",
        title: "title",
        facts: &[
            ("For", "type", As::Choice),
            ("Priority", "priority", As::Choice),
            ("Needed by", "neededBy", As::Day),
            ("Handled by", "assignee", As::Words),
            ("Manager's answer", "managerDecision", As::Choice),
        ],
        notes: &[
            ("", "details"),
            ("Manager", "managerNote"),
            ("Answer", "decisionNote"),
        ],
        paper: "",
        open: &["open", "in-progress"],
        warning: "You can send a new one later.",
    },
    Kind {
        route: "expense",
        module: "expense-claims",
        name: "Expense claims",
        ask: "Claim an expense",
        title: "description",
        facts: &[
            ("Claim number", "claimNumber", As::Words),
            ("Amount", "amount", As::Money),
            ("Category", "category", As::Choice),
            ("Date spent", "date", As::Day),
            ("Paid to", "merchant", As::Words),
            ("Paid with", "paymentMethod", As::Choice),
            ("Bill number", "billNumber", As::Words),
            ("Paid on", "paidOn", As::Day),
            ("Payment reference", "paymentReference", As::Words),
        ],
        notes: &[("", "notes"), ("Finance", "reviewNote")],
        paper: "bill",
        open: &["submitted"],
        warning: "Finance is told not to pay it.",
    },
    Kind {
        route: "bank",
        module: "bank-changes",
        name: "Salary account",
        ask: "Change my salary account",
        title: "accountNumber",
        facts: &[
            ("Account holder", "accountName", As::Words),
            ("Account number", "accountNumber", As::Words),
            ("IFSC", "ifsc", As::Words),
            ("Bank", "bankName", As::Words),
        ],
        notes: &[("", "reason"), ("HR", "hrNote")],
        paper: "proof",
        open: &["pending"],
        warning: "Your salary keeps going to the account that HR has now.",
    },
    Kind {
        route: "help",
        module: "tickets",
        name: "Help desk",
        ask: "Ask for help",
        title: "subject",
        facts: &[
            ("Number", "number", As::Words),
            ("For", "category", As::Choice),
            ("Priority", "priority", As::Choice),
            ("Handled by", "assigneeName", As::Words),
        ],
        notes: &[("", "description")],
        paper: "",
        // A ticket is closed, not taken back.
        open: &[],
        warning: "",
    },
];

fn unknown() -> ApiError {
    ApiError::not_found("No such screen.")
}

fn kind_of(route: &str) -> ApiResult<&'static Kind> {
    KINDS.iter().find(|k| k.route == route).ok_or_else(unknown)
}

/// The screen of what follows `requests/` in the route.
pub async fn screen(me: &Me<'_>, rest: &[&str]) -> ApiResult<Screen> {
    match rest {
        [] => list_screen(me).await,
        ["new", "team"] => Ok(team_form(me, "")),
        ["new", "team", about] => Ok(team_form(me, about)),
        ["new", "expense"] => Ok(expense_form(me)),
        ["new", "bank"] => bank_form(me).await,
        ["new", "help"] => Ok(help_form(me)),
        [kind, id] => one_screen(me, kind_of(kind)?, id).await,
        _ => Err(unknown()),
    }
}

/// A button that asks the team to correct the attendance, where the organization offers that kind.
pub fn correct_attendance(me: &Me<'_>) -> Option<Node> {
    let offered = me.records.offered(me.org, "requests", "type");
    let (_, name) = offered.iter().find(|(v, _)| v == "attendance")?;
    let go = Action::navigate("requests/new/team/attendance");
    Some(button(name, "text", vec![go]))
}

/* ------------------------------ the list ------------------------------ */

async fn list_screen(me: &Me<'_>) -> ApiResult<Screen> {
    let go = |label: &str, route: String| button(label, "secondary", vec![Action::navigate(route)]);
    let mut asks: Vec<Node> = KINDS
        .iter()
        .map(|k| go(k.ask, format!("requests/new/{}", k.route)))
        .collect();
    asks.push(go("Ask for leave", "leave".to_owned()));
    let mut parts = vec![row(asks).set("wrap", true)];
    for kind in &KINDS {
        let mine = me.mine(kind.module).await?;
        if !mine.is_empty() {
            let lines = mine.iter().take(ROWS).map(|r| line(me, kind, r));
            parts.push(section(kind.name, [timeline(lines)]));
        }
    }
    if parts.len() == 1 {
        parts.push(empty("No requests yet", "What you ask for appears here."));
    }
    Ok(Screen::new(
        "employee-requests",
        "My requests",
        column(parts),
    ))
}

fn state(me: &Me<'_>, kind: &Kind, r: &RecordView) -> String {
    label(me, kind.module, "status", r.s("status"))
}

fn line(me: &Me<'_>, kind: &Kind, r: &RecordView) -> Value {
    let mut said = vec![state(me, kind, r)];
    if r.f("amount") > 0.0 {
        said.push(money(r.f("amount"), &me.records.currency(me.org)));
    }
    said.push(day_of(&r.created_at));
    let open = Action::navigate(format!("requests/{}/{}", kind.route, r.id));
    entry(
        r.s(kind.title),
        said.join(" · "),
        colour_of(r.s("status")),
        Some(("Open", vec![open])),
    )
}

/// The day of a moment, as people write it.
fn day_of(moment: &str) -> String {
    day_name(moment.get(..10).unwrap_or(moment))
}

/* ------------------------------ one request ------------------------------ */

async fn one_screen(me: &Me<'_>, kind: &Kind, id: &str) -> ApiResult<Screen> {
    let r = me
        .own_record(kind.module, id, "You have no such request.")
        .await?;
    let mut lines = vec![row([
        text(r.s(kind.title), "heading"),
        badge(state(me, kind, &r), colour_of(r.s("status"))),
    ])];
    lines.push(key_values(facts(me, kind, &r)));
    lines.extend(notes(kind, &r));
    if let Some(id) = r.values.get(kind.paper).and_then(|p| p["id"].as_str()) {
        let url = format!("/api/o/{}/files/{id}", me.org);
        lines.push(button(
            "Open the file",
            "secondary",
            vec![Action::OpenUrl { url }],
        ));
    }
    let mut parts = vec![card(None, lines)];
    if kind.open.contains(&r.s("status")) {
        parts.push(take_back(me, kind, &r));
    }
    let mut urgent = Form::new("urgent");
    let mut reply = Form::new("reply");
    if kind.module == "tickets" {
        parts.extend(conversation(me, &r, &mut reply, &mut urgent).await?);
    }
    let screen = Screen::new("employee-request", kind.name, column(parts)).form("change", &[]);
    Ok(urgent.on(reply.on(screen)))
}

fn facts(me: &Me<'_>, kind: &Kind, r: &RecordView) -> Vec<(String, String)> {
    let mut all = vec![("Asked on".to_owned(), day_of(&r.created_at))];
    for (name, key, how) in kind.facts {
        let shown = match how {
            As::Money => money(r.f(key), &me.records.currency(me.org)),
            As::Day => day_name(r.s(key)),
            As::Choice => label(me, kind.module, key, r.s(key)),
            As::Words => r.s(key).to_owned(),
        };
        if !shown.is_empty() {
            all.push(((*name).to_owned(), shown));
        }
    }
    all
}

fn notes(kind: &Kind, r: &RecordView) -> Vec<Node> {
    let said = kind.notes.iter().filter(|(_, key)| !r.s(key).is_empty());
    said.map(|(who, key)| match *who {
        "" => text(r.s(key), "body"),
        who => text(format!("{who}: {}", r.s(key)), "body"),
    })
    .collect()
}

fn take_back(me: &Me<'_>, kind: &Kind, r: &RecordView) -> Node {
    let url = format!("/api/o/{}/me/{}/{}/withdraw", me.org, kind.module, r.id);
    let send = Action::send("POST", url, json!({}), "change", vec![Action::Reload]);
    let sure = Action::confirm("Take this back?", kind.warning, "Take it back", vec![send]);
    button("Take it back", "secondary", vec![sure]).set("busy", "change.busy")
}

/* ------------------------------ a help ticket ------------------------------ */

/// What was said on a ticket, and what the person can do next.
async fn conversation(
    me: &Me<'_>,
    ticket: &RecordView,
    reply: &mut Form,
    urgent: &mut Form,
) -> ApiResult<Vec<Node>> {
    let page = tickets::page(me, &ticket.id).await?;
    let mut parts = files(me, &ticket.id, &page["files"]);
    if ticket.yes("escalated") {
        let told = "This cannot wait. The whole help desk was told.";
        parts.push(banner(told, tone::WARNING));
    }
    parts.extend(rows(&page["messages"]).iter().map(|m| said(me, ticket, m)));
    let url = |what: &str| format!("/api/o/{}/me/tickets/{}/{what}", me.org, ticket.id);
    let to = |status: &str, label: &str| {
        let body = json!({ "status": status });
        let send = Action::send("POST", url("status"), body, "change", vec![Action::Reload]);
        button(label, "secondary", vec![send]).set("busy", "change.busy")
    };
    if status_is(ticket, "closed") {
        parts.push(to("open", "Open it again"));
        return Ok(parts);
    }
    reply.text("text", "Your answer", "").long();
    let then = vec![Action::set("reply.text", ""), Action::Reload];
    let send = reply.send("POST", url("replies"), then);
    parts.push(card(None, reply.with_button("Send", send)));
    let waits = status_is(ticket, "open") || status_is(ticket, "in-progress");
    if waits && !ticket.yes("escalated") {
        urgent.text("reason", "Why it cannot wait", "");
        let send = urgent.send("POST", url("escalate"), vec![Action::Reload]);
        let fields = urgent.with_button("Tell the whole help desk", send);
        parts.push(card(Some("Is it urgent?"), fields));
    }
    parts.push(to("closed", "Close the ticket"));
    Ok(parts)
}

/// One entry of a conversation.
fn said(me: &Me<'_>, ticket: &RecordView, m: &Value) -> Node {
    let of = |key: &str| m[key].as_str().unwrap_or_default();
    let when = format!("{}, {}", of("name"), day_of(of("at")));
    let did = match (of("kind"), of("text")) {
        ("status", status) => {
            let now = label(me, "tickets", "status", status).to_lowercase();
            Some(format!("Now {now}"))
        }
        ("handler", "") => Some("Given back to the help desk".to_owned()),
        ("handler", who) => Some(format!("Given to {who}")),
        _ => None,
    };
    if let Some(did) = did {
        return text(format!("{did} · {when}"), "caption");
    }
    let mut lines = vec![text(when, "caption"), text(of("text"), "body")];
    lines.extend(files(me, &ticket.id, &m["files"]));
    card(None, lines)
}

/// A button for each file that came with a ticket.
fn files(me: &Me<'_>, ticket: &str, all: &Value) -> Vec<Node> {
    let one = |f: &Value| {
        let id = f["id"].as_str().unwrap_or_default();
        let url = format!("/api/o/{}/me/tickets/{ticket}/files/{id}", me.org);
        let name = f["name"].as_str().unwrap_or("File");
        button(name, "text", vec![Action::OpenUrl { url }])
    };
    rows(all).iter().map(one).collect()
}

/* ------------------------------ the forms ------------------------------ */

fn sent(who: &str) -> Vec<Action> {
    vec![
        Action::toast(format!("Sent to {who}"), tone::SUCCESS),
        Action::Back,
    ]
}

/// The form as the screen of its kind.
fn form_screen(mut f: Form, title: &str, about: &str, label: &str, send: Action) -> Screen {
    let mut parts = vec![text(about, "body")];
    parts.extend(f.with_button(label, send));
    f.on(Screen::new("employee-ask", title, column(parts)))
}

/// The choices of a field for something new, with one that says nothing on top.
fn choices(me: &Me<'_>, module: &str, field: &str, none: &str) -> Vec<(String, String)> {
    let mut all = vec![(String::new(), none.to_owned())];
    all.extend(me.records.offered(me.org, module, field));
    all
}

/// A picture of a paper, stored for the field of the module that keeps it.
fn picture(me: &Me<'_>, f: &mut Form, form: &str, module: &str, key: &str, name: &str) {
    let url = format!("/api/o/{}/files?module={module}&field={key}", me.org);
    f.text(key, name, "").but(|_| {
        let (bind, errors) = (format!("{form}.{key}"), format!("{form}.errors"));
        capture("photo", &bind, name, &url, &errors, key)
    });
}

/// `about` is the kind of request that is chosen already.
fn team_form(me: &Me<'_>, about: &str) -> Screen {
    let types = choices(me, "requests", "type", "Choose");
    let first = types.iter().find(|(v, _)| v == about);
    let first = first.map_or("", |(v, _)| v.as_str());
    let priorities = me.records.offered(me.org, "requests", "priority");
    let mut f = Form::new("ask");
    f.text("title", "What you need", "")
        .pick("type", "For", &types, first)
        .pick("priority", "Priority", &priorities, "medium");
    f.text("neededBy", "Needed by (optional)", "").typed("date");
    f.text("details", "Details (optional)", "").long();
    f.nest("values", Values::new());
    let url = format!("/api/o/{}/m/requests", me.org);
    let send = f.send("POST", url, sent("your manager and the team"));
    let about = "Ask IT, HR, finance or the office for anything you need.";
    form_screen(f, "New request", about, "Send request", send)
}

fn expense_form(me: &Me<'_>) -> Screen {
    let module = "expense-claims";
    let mut f = Form::new("claim");
    f.text("description", "What was it for", "");
    f.text("date", "Date spent", "").typed("date");
    f.text("amount", "Amount", "").typed("number");
    let categories = choices(me, module, "category", "Choose");
    f.pick("category", "Category", &categories, "");
    let ways = choices(me, module, "paymentMethod", "Not said");
    f.pick("paymentMethod", "Paid with", &ways, "")
        .text("merchant", "Paid to (optional)", "")
        .text("billNumber", "Bill number (optional)", "");
    picture(me, &mut f, "claim", module, "bill", "Photo of the bill");
    f.text("notes", "Notes (optional)", "").long();
    f.fixed("status", "submitted").nest("values", Values::new());
    let url = format!("/api/o/{}/m/{module}", me.org);
    let send = f.send("POST", url, sent("Finance"));
    let about = "Claim back money you spent for work. Finance approves and pays it.";
    form_screen(f, "New expense claim", about, "Send claim", send)
}

async fn bank_form(me: &Me<'_>) -> ApiResult<Screen> {
    let title = "Salary account";
    let told = |node| Ok(Screen::new("employee-ask", title, column([node])));
    let Some(profile) = me.profile().await? else {
        return told(no_record());
    };
    if store::exited(&profile) {
        let ended = "Your employment has ended, so your bank details are read-only.";
        return told(banner(ended, tone::INFO));
    }
    let mine = me.mine("bank-changes").await?;
    if mine.iter().any(|r| status_is(r, "pending")) {
        let waits = "You already have a change that waits for HR. Take it back to ask for another.";
        return told(banner(waits, tone::INFO));
    }
    let mut f = Form::new("bank");
    f.text("accountName", "Name on the account", "")
        .text("accountNumber", "Account number", "")
        .text("confirmNumber", "Account number again", "")
        .text("ifsc", "IFSC", "")
        .text("bankName", "Bank (optional)", "")
        .text("reason", "Why it changes (optional)", "");
    let proof = "Photo of a cancelled cheque or passbook";
    picture(me, &mut f, "bank", "bank-changes", "proof", proof);
    let send = f.send(
        "POST",
        format!("/api/o/{}/me/bank-changes", me.org),
        sent("HR"),
    );
    let about = "HR checks the proof before your salary goes to the new account.";
    Ok(form_screen(f, title, about, "Ask HR to change it", send))
}

fn help_form(me: &Me<'_>) -> Screen {
    let topics = choices(me, "tickets", "category", "Choose");
    let priorities = me.records.offered(me.org, "tickets", "priority");
    let mut f = Form::new("help");
    f.text("subject", "What it is about", "")
        .pick("category", "For", &topics, "")
        .pick("priority", "Priority", &priorities, "medium");
    f.text("description", "What happened", "").long();
    let send = f.send(
        "POST",
        format!("/api/o/{}/me/tickets", me.org),
        sent("the help desk"),
    );
    let about = "Something does not work, or you have a question. The answer comes here.";
    form_screen(f, "Ask for help", about, "Send", send)
}
