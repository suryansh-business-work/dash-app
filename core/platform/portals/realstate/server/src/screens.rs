//! Screens of the buyer's app as server-driven UI (`sdui/README.md`): `GET /public/realstate/{org}/me/screens/{route}`
//! with `home`, `visits`, `visit/{id}`, `ask`, `ask/{project}`, `project/{id}`, `booking/{id}` and `documents`, those of
//! [`crate::app_units`] (`units/{project}`, `unit/{id}`, `unit/{id}/{plan}`), of [`crate::app_snags`]
//! (`snags/{booking}`, `snag/{id}`, `report/{booking}`) and of [`crate::app_partner`] (`partner`, `partner/register`,
//! `partner/lead/{id}`). The Customers portal serves the profile. Their buttons call the routes of [`crate::me`].

use crate::kit::{Read, today};
use crate::ledger::{DUES, RECEIPTS};
use crate::me::{Me, SENT, VISITS, ahead, on_show, photos, shown, when};
use crate::quotes;
use crate::sales;
use crate::{app_partner, app_snags, app_units};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use dashapp_sdui::ui::{
    badge, banner, button, card, column, empty, grid, image, key_values, progress, row, section,
    select, submit, text, text_field, timeline,
};
use dashapp_sdui::{Action, Condition, Node, Screen, entry, pairs, signal, tone};
use mongodb::bson::doc;
use portal_engine::calendar::day_name;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::RecordView;
use serde_json::{Value, json};

pub fn router() -> Router<AppState> {
    Router::new().route("/public/realstate/{org}/me/screens/{*route}", get(screen))
}

async fn screen(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, route)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let me = Me::look(&st, &h, &org).await?;
    let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
    let made = match parts.as_slice() {
        ["home"] => home(&me).await?,
        ["visits"] => visits(&me).await?,
        ["visit", id] => visit(&me, id).await?,
        ["ask"] => ask(&me, "").await?,
        ["ask", project] => ask(&me, project).await?,
        ["project", id] => project(&me, id).await?,
        ["booking", id] => booking(&me, id).await?,
        ["documents"] => documents(&me).await?,
        ["units", project] => app_units::units(&me, project).await?,
        ["unit", id] => app_units::unit(&me, id, "").await?,
        ["unit", id, plan] => app_units::unit(&me, id, plan).await?,
        ["snags", booking] => app_snags::all(&me, booking).await?,
        ["snag", id] => app_snags::one(&me, id).await?,
        ["report", booking] => app_snags::form(&me, booking).await?,
        ["partner"] => app_partner::screen(&me).await?,
        ["partner", "register"] => app_partner::form(&me).await?,
        ["partner", "lead", id] => app_partner::lead(&me, id).await?,
        _ => return Err(ApiError::not_found("No such screen.")),
    };
    let checked = made.checked().map_err(|e| ApiError::internal(&e))?;
    Ok(Json(checked))
}

pub(crate) fn url(me: &Me<'_>, path: &str) -> String {
    format!("/api/public/realstate/{}/me/{path}", me.cx.org)
}

fn open_pdf(me: &Me<'_>, path: &str) -> Vec<Action> {
    let url = url(me, path);
    vec![Action::OpenUrl { url }]
}

/// The label of a choice as the organization words it.
pub(crate) fn word(me: &Me<'_>, module: &str, field: &str, value: &str) -> String {
    let all = me.cx.r.choices(me.cx.org, module, field);
    all.into_iter()
        .find(|(v, _)| v == value)
        .map_or_else(|| value.to_owned(), |(_, label)| label)
}

fn booking_tone(status: &str) -> &'static str {
    match status {
        "handed-over" => tone::SUCCESS,
        "cancelled" => tone::ERROR,
        _ => tone::INFO,
    }
}

fn due_tone(due: &RecordView) -> &'static str {
    let v = &due.values;
    match v.s("status") {
        "paid" => tone::SUCCESS,
        "due" | "partly-paid" if v.s("dueOn") < today().as_str() => tone::ERROR,
        "due" | "partly-paid" => tone::WARNING,
        _ => tone::NEUTRAL,
    }
}

/// The facts that are known, one line each.
pub(crate) fn facts(all: impl IntoIterator<Item = (&'static str, String)>) -> Node {
    let known = all.into_iter().filter(|(_, v)| !v.is_empty());
    key_values(known.map(|(k, v)| (k.to_owned(), v)))
}

/// The dues of a booking, oldest first; those without a day yet come last.
async fn dues_of(me: &Me<'_>, booking: &str) -> ApiResult<Vec<RecordView>> {
    let of =
        doc! { "values.booking": booking, "values.status": { "$nin": ["waived", "cancelled"] } };
    let order = doc! { "createdAt": 1, "_id": 1 };
    let mut all = me.cx.find(DUES, of, order).await?;
    all.sort_by_key(|d| {
        let on = d.values.s("dueOn").to_owned();
        (on.is_empty(), on)
    });
    Ok(all)
}

fn next_due(dues: &[RecordView]) -> Option<&RecordView> {
    let left = |d: &&RecordView| d.values.paise("balance") > 0 && !d.values.s("dueOn").is_empty();
    dues.iter().find(left)
}

/// "Next: ₹4,17,000 by 4 January 2027", in red once that day has passed, and its demand letter once it was sent.
fn to_pay(me: &Me<'_>, due: &RecordView) -> Vec<Node> {
    let letter = (!due.values.s("demandNumber").is_empty()).then(|| {
        let open = open_pdf(me, &format!("dues/{}/demand.pdf", due.id));
        button("Open the demand letter", "secondary", open)
    });
    std::iter::once(when_to_pay(me, due))
        .chain(letter)
        .collect()
}

fn when_to_pay(me: &Me<'_>, due: &RecordView) -> Node {
    let v = &due.values;
    let sum = me.cx.money(v.paise("balance"));
    let on = day_name(v.s("dueOn"));
    if v.s("dueOn") < today().as_str() {
        return banner(format!("{sum} was due on {on}."), tone::ERROR);
    }
    banner(format!("Next: {sum} by {on}."), tone::INFO)
}

/// What is paid of the home and what is left.
#[allow(clippy::cast_precision_loss)]
fn sums(me: &Me<'_>, b: &RecordView) -> Vec<Node> {
    let v = &b.values;
    if v.s("status") == "cancelled" {
        let back = v.paise("refundDue");
        let note = (back > 0).then(|| {
            let sum = me.cx.money(back);
            banner(format!("{sum} is still to come back to you."), tone::INFO)
        });
        return note.into_iter().collect();
    }
    let (total, paid) = (v.paise("total"), v.paise("collected"));
    let part = if total > 0 {
        (paid as f64 / total as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let left = (total - paid).max(0);
    let now = match v.paise("outstanding") {
        n if n > 0 => me.cx.money(n),
        _ => String::new(),
    };
    vec![
        progress(part, Some(format!("{:.0}% paid", part * 100.0))),
        facts([
            ("Price", me.cx.money(total)),
            ("Paid", me.cx.money(paid)),
            ("Left", me.cx.money(left)),
            ("Due now", now),
        ]),
    ]
}

/// The project and unit of a booking: "Skyline Heights, A-201".
pub(crate) async fn place(me: &Me<'_>, b: &RecordView) -> ApiResult<String> {
    let project = me.cx.label("projects", b.values.s("project"), "name");
    let unit = me.cx.label("units", b.values.s("unit"), "number");
    Ok(format!("{}, {}", project.await?, unit.await?))
}

fn status_of(me: &Me<'_>, b: &RecordView) -> Node {
    let status = b.values.s("status");
    badge(word(me, "bookings", "status", status), booking_tone(status))
}

async fn home(me: &Me<'_>) -> ApiResult<Screen> {
    let hello = match me.customer.name.trim() {
        "" => "Hello".to_owned(),
        name => format!("Hello {name}"),
    };
    let mut parts = vec![text(hello, "title")];
    parts.extend(app_partner::door(me).await?);
    let mine = me.mine(sales::MODULE, doc! { "createdAt": -1 }).await?;
    for b in &mine {
        let mut lines = vec![status_of(me, b)];
        lines.extend(sums(me, b));
        if b.values.s("status") != "cancelled" {
            let dues = dues_of(me, &b.id).await?;
            lines.extend(next_due(&dues).into_iter().flat_map(|d| to_pay(me, d)));
        }
        let open = vec![Action::navigate(format!("booking/{}", b.id))];
        lines.push(button("Open", "secondary", open));
        parts.push(card(Some(&place(me, b).await?), lines));
    }
    let visits = me.mine(VISITS, doc! { "values.at": 1 }).await?;
    if let Some(v) = visits.iter().find(|v| ahead(v)) {
        parts.push(section(
            "Your next visit",
            [timeline([visit_row(me, v).await?])],
        ));
    }
    parts.push(section("Our projects", [projects(me).await?]));
    let ask = vec![Action::navigate("ask")];
    parts.push(button("Ask for a site visit", "primary", ask));
    Ok(Screen::new("realstate-home", "Home", column(parts)))
}

/// The first photos of a project.
fn pictures(me: &Me<'_>, p: &RecordView, most: usize) -> Vec<Node> {
    let org = me.cx.org;
    let one = |id| {
        image(
            format!("/api/public/realstate/{org}/me/photos/{id}"),
            p.values.s("name"),
        )
    };
    photos(p).take(most).map(one).collect()
}

async fn projects(me: &Me<'_>) -> ApiResult<Node> {
    let all = on_show(&me.cx).await?;
    if all.is_empty() {
        return Ok(empty("Nothing on show now", "New projects appear here."));
    }
    Ok(column(all.iter().map(|p| {
        let v = &p.values;
        let status = word(me, "projects", "status", v.s("status"));
        let about = [locality(p), status].join(" · ");
        let open = vec![Action::navigate(format!("project/{}", p.id))];
        let mut parts = pictures(me, p, 1);
        parts.push(text(about.trim_start_matches(" · "), "caption"));
        parts.push(button("See it", "secondary", open));
        card(Some(v.s("name")), parts)
    })))
}

fn locality(p: &RecordView) -> String {
    let parts = [p.values.s("locality"), p.values.s("city")];
    let known: Vec<&str> = parts.into_iter().filter(|x| !x.is_empty()).collect();
    known.join(", ")
}

async fn project(me: &Me<'_>, id: &str) -> ApiResult<Screen> {
    let p = shown(&me.cx, id).await?;
    let v = &p.values;
    let mut pictures = pictures(me, &p, 9);
    let more = pictures.split_off(pictures.len().min(1));
    let mut parts = pictures;
    if !more.is_empty() {
        parts.push(grid(100, more));
    }
    parts.push(text(v.s("name"), "title"));
    parts.push(badge(
        word(me, "projects", "status", v.s("status")),
        tone::INFO,
    ));
    if !v.s("description").is_empty() {
        parts.push(text(v.s("description"), "body"));
    }
    parts.push(facts([
        ("Where", locality(&p)),
        ("Address", v.s("address").to_owned()),
        ("Ready by", day_name(v.s("possessionDate"))),
        ("RERA number", v.s("reraNumber").to_owned()),
        ("Amenities", v.list("amenities").join(", ")),
    ]));
    let free = vec![Action::navigate(format!("units/{}", p.id))];
    parts.push(button("See free homes and prices", "secondary", free));
    let ask = vec![Action::navigate(format!("ask/{}", p.id))];
    parts.push(button("Ask for a site visit", "primary", ask));
    Ok(Screen::new("realstate-project", v.s("name"), column(parts)))
}

async fn ask(me: &Me<'_>, chosen: &str) -> ApiResult<Screen> {
    if !chosen.is_empty() {
        shown(&me.cx, chosen).await?;
    }
    let all = on_show(&me.cx).await?;
    let Some(first) = all.first() else {
        let none = empty("Nothing to visit now", "Please call us.");
        return Ok(Screen::new("realstate-ask", "Site visit", column([none])));
    };
    let options: Vec<(String, String)> = all
        .iter()
        .map(|p| (p.id.clone(), p.values.s("name").to_owned()))
        .collect();
    let chosen = if chosen.is_empty() { &first.id } else { chosen };
    let body = json!({ "project": signal("visit.project"), "at": signal("visit.at"), "pickup": signal("visit.pickup") });
    let then = vec![
        Action::toast("We will see you there.", tone::SUCCESS),
        Action::navigate("visits"),
    ];
    let errors = "visit.errors";
    let root = column([
        select(
            "visit.project",
            "Project",
            &pairs(&options),
            errors,
            "project",
        ),
        text_field("visit.at", "When (YYYY-MM-DD HH:MM)", errors, "at"),
        select(
            "visit.pickup",
            "Shall we pick you up?",
            &[("no", "No, I will come"), ("yes", "Yes, please call me")],
            errors,
            "pickup",
        ),
        submit(
            "Ask for the visit",
            "visit.busy",
            Some(Condition::not_empty("visit.at")),
            vec![Action::send("POST", url(me, "visits"), body, "visit", then)],
        ),
    ]);
    let fields = [
        ("project", json!(chosen)),
        ("at", json!("")),
        ("pickup", json!("no")),
    ];
    Ok(Screen::new("realstate-ask", "Site visit", root).form("visit", &fields))
}

fn visit_tone(status: &str) -> &'static str {
    match status {
        "done" => tone::SUCCESS,
        "scheduled" => tone::INFO,
        "no-show" => tone::WARNING,
        _ => tone::NEUTRAL,
    }
}

async fn visit_row(me: &Me<'_>, visit: &RecordView) -> ApiResult<Value> {
    let v = &visit.values;
    let name = me.cx.label("projects", v.s("project"), "name").await?;
    let at = when(&me.cx, v.s("at")).await;
    let status = word(me, VISITS, "status", v.s("status"));
    let open = vec![Action::navigate(format!("visit/{}", visit.id))];
    Ok(entry(
        name,
        format!("{at} · {status}"),
        visit_tone(v.s("status")),
        Some(("Open", open)),
    ))
}

async fn visits(me: &Me<'_>) -> ApiResult<Screen> {
    let ask = vec![Action::navigate("ask")];
    let mut parts = vec![button("Ask for a site visit", "primary", ask)];
    let all = me.mine(VISITS, doc! { "values.at": -1 }).await?;
    if all.is_empty() {
        parts.push(empty(
            "No visits yet",
            "Come and see a project. We will show you around.",
        ));
        return Ok(Screen::new("realstate-visits", "Visits", column(parts)));
    }
    let (mut coming, past): (Vec<_>, Vec<_>) = all.iter().partition(|v| ahead(v));
    coming.reverse();
    for (title, some) in [("Coming", coming), ("Before", past)] {
        let mut rows = Vec::new();
        for v in some.into_iter().take(50) {
            rows.push(visit_row(me, v).await?);
        }
        if !rows.is_empty() {
            parts.push(section(title, [timeline(rows)]));
        }
    }
    Ok(Screen::new("realstate-visits", "Visits", column(parts)))
}

async fn visit(me: &Me<'_>, id: &str) -> ApiResult<Screen> {
    let visit = me.own(VISITS, id).await?;
    let v = &visit.values;
    let project = me.cx.opt("projects", v.s("project")).await?;
    let (name, address) = project
        .map(|p| {
            (
                p.values.s("name").to_owned(),
                p.values.s("address").to_owned(),
            )
        })
        .unwrap_or_default();
    let status = word(me, VISITS, "status", v.s("status"));
    let mut parts = vec![
        row([
            text(name, "title"),
            badge(status, visit_tone(v.s("status"))),
        ]),
        facts([
            ("When", when(&me.cx, v.s("at")).await),
            ("Address", address),
            (
                "Pick up",
                if v.on("pickup") { "Yes" } else { "No" }.to_owned(),
            ),
        ]),
    ];
    if ahead(&visit) {
        let call = url(me, &format!("visits/{id}/cancel"));
        let then = vec![Action::toast("Cancelled", tone::SUCCESS), Action::Reload];
        let off = Action::confirm(
            "Cancel this visit?",
            "You can ask for another time any day.",
            "Cancel the visit",
            vec![Action::send("POST", call, json!({}), "visit", then)],
        );
        parts.push(button("Cancel the visit", "danger", vec![off]).set("busy", "visit.busy"));
    }
    Ok(Screen::new("realstate-visit", "Site visit", column(parts)).form("visit", &[]))
}

/// A due with its demand letter once it was sent.
fn due_row(me: &Me<'_>, due: &RecordView) -> Value {
    let v = &due.values;
    let on = match (v.s("status"), v.s("dueOn")) {
        ("paid", _) => "paid".to_owned(),
        (_, "") => word(me, DUES, "status", v.s("status")),
        (_, on) => format!("by {}", day_name(on)),
    };
    let sum = match v.paise("balance") {
        0 => v.paise("total"),
        left => left,
    };
    let letter = open_pdf(me, &format!("dues/{}/demand.pdf", due.id));
    entry(
        v.s("title"),
        format!("{} · {on}", me.cx.money(sum)),
        due_tone(due),
        (!v.s("demandNumber").is_empty()).then_some(("Letter", letter)),
    )
}

async fn booking(me: &Me<'_>, id: &str) -> ApiResult<Screen> {
    let b = me.own(sales::MODULE, id).await?;
    let v = &b.values;
    let mut parts = vec![
        row([text(place(me, &b).await?, "title"), status_of(me, &b)]),
        facts([
            ("Booking", v.s("number").to_owned()),
            ("Booked on", day_name(v.s("bookedOn"))),
            ("Possession", day_name(v.s("possessionOn"))),
            ("Keys", day_name(v.s("handedOverOn"))),
        ]),
    ];
    parts.extend(sums(me, &b));
    if v.s("status") != "cancelled" {
        let dues = dues_of(me, &b.id).await?;
        parts.extend(next_due(&dues).into_iter().flat_map(|d| to_pay(me, d)));
        let rows: Vec<Value> = dues.iter().map(|d| due_row(me, d)).collect();
        if !rows.is_empty() {
            parts.push(section("Payments", [timeline(rows)]));
        }
        let snags = vec![Action::navigate(format!("snags/{}", b.id))];
        parts.push(button("Problems in my home", "secondary", snags));
    }
    let all = vec![Action::navigate("documents")];
    parts.push(button("Letters and receipts", "secondary", all));
    Ok(Screen::new(
        "realstate-booking",
        "My booking",
        column(parts),
    ))
}

/// The letters and receipts of one booking.
async fn papers(me: &Me<'_>, b: &RecordView) -> ApiResult<Vec<Value>> {
    let mut rows = Vec::new();
    let allotted = b.values.s("allotmentNumber");
    if !allotted.is_empty() {
        let open = open_pdf(me, &format!("bookings/{}/allotment.pdf", b.id));
        let open = Some(("Open", open));
        rows.push(entry("Allotment letter", allotted, tone::INFO, open));
    }
    for due in dues_of(me, &b.id).await? {
        let v = &due.values;
        if v.s("demandNumber").is_empty() {
            continue;
        }
        let open = open_pdf(me, &format!("dues/{}/demand.pdf", due.id));
        let about = format!("{} · {}", v.s("title"), me.cx.money(v.paise("total")));
        let title = format!("Demand letter {}", v.s("demandNumber"));
        rows.push(entry(title, about, due_tone(&due), Some(("Open", open))));
    }
    let of = doc! { "values.booking": &b.id, "values.status": { "$ne": "bounced" } };
    let newest = doc! { "values.receivedOn": -1, "createdAt": -1 };
    for r in me.cx.find(RECEIPTS, of, newest).await? {
        let v = &r.values;
        let what = if v.s("status") == "refund" {
            "Refund"
        } else {
            "Receipt"
        };
        let open = open_pdf(me, &format!("receipts/{}/receipt.pdf", r.id));
        let on = day_name(v.s("receivedOn"));
        rows.push(entry(
            format!("{what} {}", v.s("number")),
            format!("{} · {on}", me.cx.money(v.paise("amount"))),
            tone::SUCCESS,
            Some(("Open", open)),
        ));
    }
    Ok(rows)
}

/// The cost sheets the sales team sent them.
async fn cost_sheets(me: &Me<'_>) -> ApiResult<Vec<Value>> {
    let mut rows = Vec::new();
    let all = me.mine(quotes::MODULE, doc! { "createdAt": -1 }).await?;
    for q in all.iter().filter(|q| SENT.contains(&q.values.s("status"))) {
        let v = &q.values;
        let open = open_pdf(me, &format!("quotes/{}/quote.pdf", q.id));
        rows.push(entry(
            format!("Cost sheet {}", v.s("number")),
            format!(
                "{} · {}",
                place(me, q).await?,
                me.cx.money(v.paise("total"))
            ),
            tone::INFO,
            Some(("Open", open)),
        ));
    }
    Ok(rows)
}

async fn documents(me: &Me<'_>) -> ApiResult<Screen> {
    let mut parts = Vec::new();
    for b in me.mine(sales::MODULE, doc! { "createdAt": -1 }).await? {
        let rows = papers(me, &b).await?;
        if !rows.is_empty() {
            parts.push(section(&place(me, &b).await?, [timeline(rows)]));
        }
    }
    let sheets = cost_sheets(me).await?;
    if !sheets.is_empty() {
        parts.push(section("Cost sheets", [timeline(sheets)]));
    }
    if parts.is_empty() {
        parts.push(empty(
            "No documents yet",
            "Your cost sheets, allotment letter, demand letters and receipts appear here.",
        ));
    }
    Ok(Screen::new(
        "realstate-documents",
        "Documents",
        column(parts),
    ))
}
