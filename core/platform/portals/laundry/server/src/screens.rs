//! Screens of the three phone apps as server-driven UI (`sdui/README.md`), so a change here reaches Android, iOS and
//! the web without a release:
//! - the worker app and the rider app (DashApp sign-in): `GET /api/o/{org}/laundry/screens/{route}` with `home`,
//!   `scan`, `trip` and `earnings`;
//! - the customer app (signed in at the Customers portal, or here with a code): `GET /api/public/laundry/{org}/me/screens/{route}`
//!   with `home`, `order/{id}`, `pickup`, `plans`, `plans/pay/{purchase}` and `profile`.
//!
//! Every screen is checked with `dashapp_sdui::check` before it is sent.

use crate::buy;
use crate::flow;
use crate::kit::{Desk, Get, find, must};
use crate::public;
use crate::trips;
use crate::wages;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use dashapp_sdui::ui::{
    badge, banner, button, card, column, divider, empty, key_values, kpi, progress, row, section,
    select, submit, text, text_field, timeline,
};
use dashapp_sdui::{Action, Condition, Node, Screen, signal, tone};
use portal_engine::calendar::{add_days, day_name};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde_json::{Value, json};

pub fn team_router() -> Router<AppState> {
    Router::new().route("/o/{org}/laundry/screens/{*route}", get(team_screen))
}

pub fn customer_router() -> Router<AppState> {
    Router::new().route(
        "/public/laundry/{org}/me/screens/{*route}",
        get(customer_screen),
    )
}

fn sent(screen: &Screen) -> ApiResult<Json<Value>> {
    let checked = screen.checked().map_err(|e| ApiError::internal(&e))?;
    Ok(Json(checked))
}

fn money(x: f64) -> String {
    format!("₹{x:.2}").replace(".00", "")
}

const SCAN_STAGES: [(&str, &str); 8] = [
    ("sorting", "Sorting"),
    ("stain", "Stain treatment"),
    ("washing", "Washing"),
    ("dry-cleaning", "Dry cleaning"),
    ("drying", "Drying"),
    ("ironing", "Ironing"),
    ("quality", "Quality check"),
    ("packing", "Packing"),
];

async fn team_screen(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, route)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let d = Desk::of(&st, &h, &org).await?;
    let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
    let screen = match parts.as_slice() {
        ["home"] | [""] => team_home(&st.records, &org, &d.email).await?,
        ["scan"] => scan_screen(&org),
        ["trip"] => trip_screen(&st.records, &org, &d.email).await?,
        ["earnings"] => earnings(&st.records, &org, &d.email).await?,
        _ => return Err(ApiError::not_found("No such screen.")),
    };
    sent(&screen)
}

async fn team_home(records: &Records, org: &str, email: &str) -> ApiResult<Screen> {
    let me = find(records, org, "staff", json!({ "email": email })).await?;
    let Some(me) = me.first() else {
        let root = column([empty(
            "Not set up yet",
            "Ask your manager to add you to Workers and riders.",
        )]);
        return Ok(Screen::new("laundry-home", "Laundry", root));
    };
    let on = me.yes("onDuty");
    let duty = Action::request(
        "POST",
        format!("/api/o/{org}/laundry/duty"),
        Some(json!({ "on": !on })),
    )
    .with("duty.busy", None, vec![Action::Reload]);
    let earned = wages::mine(records, org, email).await?;
    let mut parts = vec![
        row([
            text(format!("Hello {}", me.s("name")), "title"),
            badge(
                if on { "On duty" } else { "Off duty" },
                if on { tone::SUCCESS } else { tone::NEUTRAL },
            ),
        ]),
        button(
            if on { "End my shift" } else { "Start my shift" },
            if on { "secondary" } else { "primary" },
            vec![duty],
        )
        .set("busy", "duty.busy"),
        row([
            kpi("Pieces today", earned.f("todayPieces").to_string(), None),
            kpi("Earned today", money(earned.f("todayEarned")), None),
        ]),
    ];
    if me.s("role") == "rider" {
        parts.push(button(
            "Today's trip",
            "primary",
            vec![Action::navigate("trip")],
        ));
    } else {
        parts.push(button(
            "Scan garments",
            "primary",
            vec![Action::navigate("scan")],
        ));
        let mine: Vec<String> = me.list("skills");
        for stage in mine.iter().take(4) {
            let waiting = flow::queue(records, org, stage, me.s("branch"))
                .await?
                .len();
            parts.push(key_values([(
                flow::label(stage).to_owned(),
                format!("{waiting} waiting"),
            )]));
        }
    }
    parts.push(button(
        "My earnings",
        "text",
        vec![Action::navigate("earnings")],
    ));
    Ok(Screen::new("laundry-home", "Laundry", column(parts)).state("duty.busy", false))
}

fn scan_screen(org: &str) -> Screen {
    let body = json!({ "tag": signal("scan.tag"), "stage": signal("scan.stage"), "act": signal("scan.act"), "note": signal("scan.note") });
    let done = vec![
        Action::toast("Saved", tone::SUCCESS),
        Action::set("scan.tag", ""),
        Action::set("scan.note", ""),
    ];
    let go = |label: &str, act: &str, variant: &str| {
        button(
            label,
            variant,
            vec![
                Action::set("scan.act", act),
                act_scan(org, body.clone(), done.clone()),
            ],
        )
        .set("busy", "scan.busy")
    };
    let root = column([
        text(
            "Scan the tag or type it, choose your stage, then say what happened.",
            "body",
        ),
        text_field("scan.tag", "Tag", "scan.errors", "tag"),
        select(
            "scan.stage",
            "My stage",
            &SCAN_STAGES,
            "scan.errors",
            "stage",
        ),
        text_field("scan.note", "Note (optional)", "scan.errors", "note"),
        row([
            go("Done", "done", "primary"),
            go("Send back", "rework", "secondary"),
        ]),
        row([
            go("Hold", "hold", "secondary"),
            go("Missing", "missing", "danger"),
        ]),
    ]);
    Screen::new("laundry-scan", "Scan", root).form(
        "scan",
        &[
            ("tag", json!("")),
            ("stage", json!("ironing")),
            ("act", json!("done")),
            ("note", json!("")),
        ],
    )
}

fn act_scan(org: &str, body: Value, then: Vec<Action>) -> Action {
    Action::send(
        "POST",
        format!("/api/o/{org}/laundry/scan"),
        body,
        "scan",
        then,
    )
}

async fn trip_screen(records: &Records, org: &str, email: &str) -> ApiResult<Screen> {
    let Some((trip, stops)) = trips::today_of(records, org, email).await? else {
        let root = column([empty(
            "No trip today",
            "Your manager plans the day's pickups and deliveries.",
        )]);
        return Ok(Screen::new("laundry-trip", "Trip", root));
    };
    let url = |p: &str| format!("/api/o/{org}/laundry/trips/{}/{p}", trip.id);
    let mut parts = vec![
        row([
            text(trip.s("label"), "heading"),
            badge(trip.s("status"), tone::INFO),
        ]),
        key_values([
            (
                "Stops".to_owned(),
                format!("{} of {}", trip.f("doneStops"), trip.f("stops")),
            ),
            (
                "Distance".to_owned(),
                format!("{} km, about {} min", trip.f("km"), trip.f("minutes")),
            ),
        ]),
        progress(
            if trip.f("stops") > 0.0 {
                trip.f("doneStops") / trip.f("stops")
            } else {
                0.0
            },
            None,
        ),
    ];
    if trip.s("status") == "planned" {
        parts.push(
            button(
                "Set off",
                "primary",
                vec![Action::send(
                    "POST",
                    url("start"),
                    json!({}),
                    "trip",
                    vec![Action::Reload],
                )],
            )
            .set("busy", "trip.busy"),
        );
    }
    for s in &stops {
        let id = s["id"].as_str().unwrap_or_default();
        let kind = if s["kind"] == "pickup" {
            "Pickup"
        } else {
            "Delivery"
        };
        let due = s["due"].as_f64().unwrap_or(0.0);
        let mut lines = vec![
            text(
                format!(
                    "{}. {kind} · {}",
                    s["seq"].as_i64().unwrap_or(0) + 1,
                    s["number"].as_str().unwrap_or_default()
                ),
                "label",
            ),
            text(
                format!(
                    "{} · {}",
                    s["name"].as_str().unwrap_or_default(),
                    s["phone"].as_str().unwrap_or_default()
                ),
                "body",
            ),
            text(s["address"].as_str().unwrap_or_default(), "caption"),
        ];
        if s["kind"] == "delivery" && due > 0.0 {
            lines.push(banner(format!("Collect {}", money(due)), tone::WARNING));
        }
        if s["status"] == "open" && trip.s("status") == "started" {
            let stop_url = url(&format!("stops/{id}"));
            // Money due is taken in cash or by UPI; a stop with nothing to collect is just done.
            let ways: &[(&str, &str)] = if due > 0.0 {
                &[("Paid in cash", "cash"), ("Paid by UPI", "upi")]
            } else {
                &[("Done", "cash")]
            };
            let mut buttons: Vec<_> = ways
                .iter()
                .enumerate()
                .map(|(n, (label, method))| {
                    let done = json!({ "status": "done", "collected": due, "method": method });
                    let call =
                        Action::send("POST", stop_url.clone(), done, "trip", vec![Action::Reload]);
                    button(
                        label,
                        if n == 0 { "primary" } else { "secondary" },
                        vec![call],
                    )
                    .set("busy", "trip.busy")
                })
                .collect();
            buttons.push(button(
                "Could not",
                "secondary",
                vec![Action::confirm(
                    "Could not finish this stop?",
                    "The order goes back to the branch and is planned again.",
                    "Yes",
                    vec![Action::send(
                        "POST",
                        stop_url,
                        json!({ "status": "failed", "note": "Not done" }),
                        "trip",
                        vec![Action::Reload],
                    )],
                )],
            ));
            lines.push(row(buttons));
        } else if s["status"] != "open" {
            lines.push(badge(
                s["status"].as_str().unwrap_or_default(),
                if s["status"] == "done" {
                    tone::SUCCESS
                } else {
                    tone::ERROR
                },
            ));
        }
        parts.push(card(None, lines));
    }
    Ok(Screen::new("laundry-trip", "Trip", column(parts)).form("trip", &[]))
}

async fn earnings(records: &Records, org: &str, email: &str) -> ApiResult<Screen> {
    let e = wages::mine(records, org, email).await?;
    let lines: Vec<Node> = e
        .list("breakdown")
        .into_iter()
        .map(|l| text(l, "body"))
        .collect();
    let mut parts = vec![
        row([
            kpi(
                "Last 30 days",
                money(e.f("monthEarned")),
                Some(format!("{} pieces", e.f("monthPieces"))),
            ),
            kpi(
                "Today",
                money(e.f("todayEarned")),
                Some(format!("{} pieces", e.f("todayPieces"))),
            ),
        ]),
        divider(),
    ];
    if lines.is_empty() {
        parts.push(empty("Nothing yet", "Pieces you finish appear here."));
    } else {
        parts.push(section("How it adds up", lines));
    }
    Ok(Screen::new(
        "laundry-earnings",
        "My earnings",
        column(parts),
    ))
}

async fn customer_screen(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, route)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let c = public::session(&st, &h, &org).await?;
    let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
    let screen = match parts.as_slice() {
        ["home"] | [""] => customer_home(&st.records, &org, &c).await?,
        ["order", id] => {
            let o = must(&st.records, &org, "orders", id).await?;
            if o.s("customer") != c.id {
                return Err(ApiError::not_found("No such order."));
            }
            order_screen(&public::public_order(&st.records, &org, &o).await?)
        }
        ["pickup"] => pickup_screen(&st.records, &org, &c).await?,
        ["plans"] => plans_screen(&st.records, &org, &c).await?,
        ["plans", "pay", id] => pay_screen(&buy::state(&st.records, &org, &c, id).await?),
        ["profile"] => profile_screen(&org, &c),
        _ => return Err(ApiError::not_found("No such screen.")),
    };
    sent(&screen)
}

fn status_tone(status: &str) -> &'static str {
    match status {
        "ready" | "delivered" => tone::SUCCESS,
        "cancelled" => tone::ERROR,
        "out" => tone::ACCENT,
        _ => tone::INFO,
    }
}

async fn customer_home(records: &Records, org: &str, c: &RecordView) -> ApiResult<Screen> {
    let o = public::overview(records, org, c).await?;
    let mut parts = vec![
        text(format!("Hello {}", c.s("name")), "title"),
        button("Book a pickup", "primary", vec![Action::navigate("pickup")]),
    ];
    if let Some(p) = o["package"].as_object() {
        let mut lines = quota(
            (p.f("piecesLeft"), p.f("pieces")),
            (p.f("kgLeft"), p.f("kg")),
        );
        lines.push(text(format!("Until {}", day_name(p.s("end"))), "caption"));
        lines.push(button(
            "My package",
            "text",
            vec![Action::navigate("plans")],
        ));
        parts.push(card(Some(p.s("name")), lines));
    }
    parts.push(kpi("Loyalty points", c.f("points").to_string(), None));
    let orders = o["orders"].as_array().cloned().unwrap_or_default();
    if orders.is_empty() {
        parts.push(empty(
            "No orders yet",
            "Book a pickup or bring your clothes to a branch.",
        ));
    } else {
        let items: Vec<Value> = orders
            .iter()
            .map(|x| {
                let status = x["status"].as_str().unwrap_or_default();
                json!({
                    "title": format!("{} · {}", x["number"].as_str().unwrap_or_default(), flow_word(status)),
                    "subtitle": format!("{} pieces · {}", x["pieces"].as_f64().unwrap_or(0.0), money(x["total"].as_f64().unwrap_or(0.0))),
                    "done": matches!(status, "delivered"), "tone": status_tone(status),
                    "actionLabel": "Open", "onClick": [Action::navigate(format!("order/{}", x["id"].as_str().unwrap_or_default()))],
                })
            })
            .collect();
        parts.push(section("My orders", [timeline(items)]));
    }
    parts.push(button(
        "My details",
        "text",
        vec![Action::navigate("profile")],
    ));
    Ok(Screen::new(
        "laundry-customer-home",
        "My laundry",
        column(parts),
    ))
}

/// How much of a package is left: its pieces, or its kilos when it counts those.
fn quota(pieces: (f64, f64), kg: (f64, f64)) -> Vec<Node> {
    let (left, all, unit) = if pieces.1 > 0.0 {
        (pieces.0, pieces.1, "pieces")
    } else {
        (kg.0, kg.1, "kg")
    };
    let share = if all > 0.0 { left / all } else { 0.0 };
    // Pieces carried over from the month before come on top.
    let label = format!("{left} of {} {unit} left", all.max(left));
    vec![progress(share, Some(label))]
}

async fn plans_screen(records: &Records, org: &str, c: &RecordView) -> ApiResult<Screen> {
    let today = records.today(org).await;
    let mine = buy::packages(records, org, &c.id, &today).await?;
    let plans = find(records, org, "plans", json!({})).await?;
    let mut parts = vec![];
    let cards: Vec<Node> = mine
        .iter()
        .map(|s| {
            let plan = plans.iter().find(|p| p.id == s.s("plan"));
            package_card(org, s, plan, &today)
        })
        .collect();
    if !cards.is_empty() {
        parts.push(section("My package", cards));
    }
    let start = buy::first_day(&mine, &today);
    let now = mine.iter().find(|s| s.s("start") <= today.as_str());
    let mut sold: Vec<&RecordView> = plans.iter().filter(|p| buy::sold(p)).collect();
    sold.sort_by(|a, b| a.f("price").total_cmp(&b.f("price")));
    let services = find(records, org, "services", json!({})).await?;
    let cards: Vec<Node> = sold
        .into_iter()
        .map(|p| {
            let again = now.is_some_and(|s| s.s("plan") == p.id);
            plan_card(org, p, &services, &start, again)
        })
        .collect();
    if cards.is_empty() {
        parts.push(empty(
            "No packages in the app",
            "Ask your branch about monthly packages.",
        ));
    } else {
        parts.push(section("Monthly packages", cards));
    }
    Ok(Screen::new("laundry-plans", "Packages", column(parts)).form("plan", &[]))
}

/// A package the customer has: what is left, until when, and what comes after it.
fn package_card(org: &str, s: &RecordView, plan: Option<&RecordView>, today: &str) -> Node {
    let of = |key: &str| plan.map_or(0.0, |p| p.f(key));
    let to_come = s.s("start") > today;
    let mut lines = vec![badge(
        match s.s("status") {
            _ if to_come => "Starts later",
            "used-up" => "Used up",
            _ => "Active",
        },
        match s.s("status") {
            _ if to_come => tone::INFO,
            "used-up" => tone::WARNING,
            _ => tone::SUCCESS,
        },
    )];
    lines.extend(quota(
        (s.f("piecesLeft"), of("pieces")),
        (s.f("kgLeft"), of("kg")),
    ));
    let days = format!("{} to {}", day_name(s.s("start")), day_name(s.s("end")));
    lines.push(text(days, "caption"));
    if s.yes("autoRenew") {
        let next = day_name(&add_days(s.s("end"), 1));
        lines.push(text(format!("Renews by itself on {next}"), "body"));
        let url = format!("/api/public/laundry/{org}/me/packages/{}/stop", s.id);
        let stop = Action::send("POST", url, json!({}), "plan", vec![Action::Reload]);
        let sure = Action::confirm(
            "Stop renewing?",
            "You keep the package until its last day.",
            "Stop renewing",
            vec![stop],
        );
        lines.push(button("Stop renewing", "text", vec![sure]).set("busy", "plan.busy"));
    }
    card(Some(plan.map_or("Package", |p| p.s("name"))), lines)
}

/// A package to buy, or to renew when the customer has it now.
fn plan_card(org: &str, p: &RecordView, services: &[RecordView], start: &str, again: bool) -> Node {
    let mut facts = vec![("Price a month".to_owned(), money(p.f("price")))];
    if p.f("pieces") > 0.0 {
        facts.push(("Pieces".to_owned(), p.f("pieces").to_string()));
    } else if p.f("kg") > 0.0 {
        facts.push(("Kilos".to_owned(), p.f("kg").to_string()));
    }
    let codes = p.list("services");
    let names: Vec<&str> = services
        .iter()
        .filter(|s| codes.iter().any(|c| c.eq_ignore_ascii_case(s.s("code"))))
        .map(|s| s.s("name"))
        .collect();
    if !names.is_empty() {
        facts.push(("For".to_owned(), names.join(", ")));
    }
    if p.f("pickups") > 0.0 {
        facts.push(("Pickups".to_owned(), p.f("pickups").to_string()));
    }
    let mut lines = vec![key_values(facts)];
    if p.yes("carryOver") && p.f("pieces") > 0.0 {
        let kept = "Unused pieces move to the next month when you renew.";
        lines.push(text(kept, "caption"));
    }
    lines.push(text(format!("Starts on {}", day_name(start)), "caption"));
    let url = format!("/api/public/laundry/{org}/me/plans/{}/buy", p.id);
    let pay = vec![Action::navigate("$event.route")];
    let buy = Action::send("POST", url, json!({}), "plan", pay);
    let label = if again {
        "Renew and pay"
    } else {
        "Subscribe and pay"
    };
    lines.push(button(label, "primary", vec![buy]).set("busy", "plan.busy"));
    card(Some(p.s("name")), lines)
}

/// Paying a purchase: the page of the payment gateway, and what became of it.
fn pay_screen(p: &Value) -> Screen {
    let price = p["price"].as_f64().unwrap_or(0.0);
    let url = p["page"]["url"].as_str().unwrap_or_default();
    let done = || button("My packages", "secondary", vec![Action::navigate("plans")]);
    let again = |label: &str| button(label, "secondary", vec![Action::Reload]);
    let mut parts = vec![
        text(p["plan"].as_str().unwrap_or_default(), "title"),
        key_values([("To pay".to_owned(), money(price))]),
    ];
    match p["page"]["status"].as_str().unwrap_or_default() {
        "paid" => parts.extend([banner("Paid. Thank you!", tone::SUCCESS), done()]),
        "review" => parts.extend([
            banner(
                "Your payment came but does not fit. Please call your branch.",
                tone::WARNING,
            ),
            done(),
        ]),
        "open" => {
            let url = url.to_owned();
            parts.extend([
                button("Pay now", "primary", vec![Action::OpenUrl { url }]),
                again("I have paid"),
            ]);
        }
        "waiting" => parts.extend([
            banner("The payment page is being made.", tone::INFO),
            again("Check again"),
        ]),
        _ => parts.extend([
            banner(
                "The payment could not begin. Try again, or pay at your branch.",
                tone::ERROR,
            ),
            done(),
        ]),
    }
    Screen::new("laundry-pay", "Pay", column(parts))
}

fn flow_word(status: &str) -> &'static str {
    match status {
        "booked" => "pickup booked",
        "picked-up" => "picked up",
        "received" => "received",
        "processing" => "being cleaned",
        "ready" => "ready",
        "out" => "out for delivery",
        "delivered" => "delivered",
        _ => "cancelled",
    }
}

pub fn order_screen(o: &Value) -> Screen {
    let status = o["status"].as_str().unwrap_or_default();
    let steps: Vec<Value> = o["steps"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|s| json!({ "title": s["label"], "done": s["done"], "tone": if s["done"] == true { tone::SUCCESS } else { tone::NEUTRAL } }))
        .collect();
    let pieces: Vec<Node> = o["pieces"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|p| {
            row([
                text(
                    format!(
                        "{} · {}",
                        p["garment"].as_str().unwrap_or_default(),
                        p["service"].as_str().unwrap_or_default()
                    ),
                    "body",
                ),
                badge(
                    p["stageLabel"].as_str().unwrap_or_default(),
                    status_tone(p["stage"].as_str().unwrap_or_default()),
                ),
            ])
        })
        .collect();
    let mut parts = vec![
        row([
            text(o["number"].as_str().unwrap_or_default(), "title"),
            badge(flow_word(status), status_tone(status)),
        ]),
        timeline(steps),
        key_values([
            (
                "Total".to_owned(),
                money(o["total"].as_f64().unwrap_or(0.0)),
            ),
            ("Paid".to_owned(), money(o["paid"].as_f64().unwrap_or(0.0))),
            (
                "Still due".to_owned(),
                money(o["due"].as_f64().unwrap_or(0.0)),
            ),
            (
                "Ready by".to_owned(),
                o["dueAt"]
                    .as_str()
                    .unwrap_or("-")
                    .replace('T', " ")
                    .replace('Z', ""),
            ),
        ]),
    ];
    if !pieces.is_empty() {
        parts.push(section("Pieces", pieces));
    }
    if let Some(b) = o["branch"].as_object() {
        parts.push(card(
            Some(b["name"].as_str().unwrap_or("Branch")),
            [
                text(b["address"].as_str().unwrap_or_default(), "caption"),
                text(b["phone"].as_str().unwrap_or_default(), "body"),
            ],
        ));
    }
    let id = format!("laundry-order-{}", o["id"].as_str().unwrap_or_default());
    Screen::new(&id, o["number"].as_str().unwrap_or("Order"), column(parts))
}

async fn pickup_screen(records: &Records, org: &str, c: &RecordView) -> ApiResult<Screen> {
    let branches = find(records, org, "branches", json!({})).await?;
    let open: Vec<(String, String)> = branches
        .iter()
        .filter(|b| !b.values.contains_key("active") || b.yes("active"))
        .map(|b| (b.id.clone(), b.s("name").to_owned()))
        .collect();
    if open.is_empty() {
        return Ok(Screen::new(
            "laundry-pickup",
            "Book a pickup",
            column([empty("No branch is open", "Please call us.")]),
        ));
    }
    let options: Vec<(&str, &str)> = open.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let body = json!({
        "branch": signal("pickup.branch"), "pickupAt": signal("pickup.pickupAt"), "address": signal("pickup.address"),
        "notes": signal("pickup.notes"),
    });
    let url = format!("/api/public/laundry/{org}/me/pickups");
    let then = vec![
        Action::toast("Pickup booked", tone::SUCCESS),
        Action::navigate("home"),
    ];
    let root = column([
        select(
            "pickup.branch",
            "Branch",
            &options,
            "pickup.errors",
            "branch",
        ),
        text_field(
            "pickup.pickupAt",
            "When (YYYY-MM-DD HH:MM)",
            "pickup.errors",
            "pickupAt",
        ),
        text_field("pickup.address", "Address", "pickup.errors", "address").set("multiline", true),
        text_field(
            "pickup.notes",
            "Notes for the rider",
            "pickup.errors",
            "notes",
        ),
        submit(
            "Book the pickup",
            "pickup.busy",
            Some(Condition::not_empty("pickup.pickupAt")),
            vec![Action::send("POST", url, body, "pickup", then)],
        ),
    ]);
    Ok(Screen::new("laundry-pickup", "Book a pickup", root).form(
        "pickup",
        &[
            (
                "branch",
                json!(if c.s("branch").is_empty() {
                    open[0].0.clone()
                } else {
                    c.s("branch").to_owned()
                }),
            ),
            ("pickupAt", json!("")),
            ("address", json!(c.s("address"))),
            ("notes", json!("")),
        ],
    ))
}

fn profile_screen(org: &str, c: &RecordView) -> Screen {
    let body = json!({
        "name": signal("me.name"), "email": signal("me.email"), "address": signal("me.address"), "landmark": signal("me.landmark"),
    });
    let url = format!("/api/public/laundry/{org}/me");
    let root = column([
        text_field("me.name", "Name", "me.errors", "name"),
        text_field("me.email", "Email", "me.errors", "email").set("inputType", "email"),
        text_field("me.address", "Address", "me.errors", "address").set("multiline", true),
        text_field("me.landmark", "Landmark", "me.errors", "landmark"),
        submit(
            "Save",
            "me.busy",
            None,
            vec![Action::send(
                "PUT",
                url,
                body,
                "me",
                vec![Action::toast("Saved", tone::SUCCESS)],
            )],
        ),
        text(format!("Phone {}", c.s("phone")), "caption"),
    ]);
    Screen::new("laundry-profile", "My details", root).form(
        "me",
        &[
            ("name", json!(c.s("name"))),
            ("email", json!(c.s("email"))),
            ("address", json!(c.s("address"))),
            ("landmark", json!(c.s("landmark"))),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use dashapp_sdui::check;

    #[test]
    fn screens_pass_the_checker() {
        assert!(
            check(&scan_screen("acme")).is_empty(),
            "{:?}",
            check(&scan_screen("acme"))
        );
        let o = json!({
            "id": "o1", "number": "AND-1001", "status": "ready", "total": 120.0, "paid": 20.0, "due": 100.0,
            "dueAt": "2027-01-02T10:00:00Z", "steps": crate::public::steps("ready"),
            "pieces": [{ "garment": "Shirt", "service": "Iron", "stage": "ready", "stageLabel": "ready" }],
            "branch": { "name": "Andheri", "address": "Road 1", "phone": "+91 22 1234 5678" },
        });
        let s = order_screen(&o);
        assert!(check(&s).is_empty(), "{:?}", check(&s));
        for st in [
            "booked",
            "picked-up",
            "received",
            "processing",
            "ready",
            "out",
            "delivered",
            "cancelled",
        ] {
            assert!(!flow_word(st).is_empty());
            let _ = status_tone(st);
        }
        assert_eq!(money(12.0), "₹12");
        assert_eq!(money(12.5), "₹12.50");
    }
}
