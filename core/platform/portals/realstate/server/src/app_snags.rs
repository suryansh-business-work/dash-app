//! What is wrong in a buyer's own home, in the app: they see the snags of their unit, report one and follow it until it
//! is fixed and checked. Only a booking that stands opens them, and the team's notes and vendors stay with the team.

use crate::kit::{Cx, Read, bad, refuse, values};
use crate::me::{self, Me, nothing};
use crate::sales;
use crate::screens::{facts, place, url, word};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use dashapp_sdui::form::Form;
use dashapp_sdui::ui::{badge, button, column, empty, row, section, text, timeline};
use dashapp_sdui::{Action, Screen, entry, tone};
use mongodb::bson::{Document, doc};
use portal_engine::calendar::day_name;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::kit::locked;
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Value, json};

const MODULE: &str = "snags";
/// The way a snag goes; `rejected` leaves it.
const STEPS: [&str; 4] = ["open", "fixing", "fixed", "verified"];
/// Snags of one home that may wait at once, so that nobody floods the team.
const WAITING: usize = 100;

pub fn router() -> Router<AppState> {
    Router::new().route(&me::at("bookings/{id}/snags"), post(report))
}

/// A booking of theirs that was not cancelled, or 404.
async fn standing(me: &Me<'_>, id: &str) -> ApiResult<RecordView> {
    let b = me.own(sales::MODULE, id).await?;
    if b.values.s("status") == "cancelled" {
        return Err(nothing());
    }
    Ok(b)
}

/// The snags of a booking's unit, without those of somebody who had the unit before.
fn of(b: &RecordView) -> Document {
    doc! { "values.unit": b.values.s("unit"), "values.booking": { "$in": [&b.id, "", null] } }
}

/// A snag of a home of theirs with its booking, or 404.
async fn own(me: &Me<'_>, id: &str) -> ApiResult<(RecordView, RecordView)> {
    let snag = me.cx.opt(MODULE, id).await?.ok_or_else(nothing)?;
    let v = &snag.values;
    let fits = |b: &RecordView| {
        b.values.s("status") != "cancelled"
            && b.values.s("unit") == v.s("unit")
            && (v.s("booking").is_empty() || v.s("booking") == b.id)
    };
    let mine = me.mine(sales::MODULE, doc! {}).await?;
    let b = mine.into_iter().find(fits).ok_or_else(nothing)?;
    Ok((snag, b))
}

fn snag_tone(status: &str) -> &'static str {
    match status {
        "fixed" | "verified" => tone::SUCCESS,
        "fixing" => tone::INFO,
        "open" => tone::WARNING,
        _ => tone::NEUTRAL,
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Wrong {
    title: String,
    area: String,
    /// More words for the team.
    notes: String,
}

async fn keep(cx: &Cx<'_>, b: &RecordView, w: &Wrong) -> ApiResult<RecordView> {
    let title = w.title.trim();
    let mut waiting = of(b);
    waiting.insert("values.status", doc! { "$in": STEPS[..3].to_vec() });
    let there = cx.find(MODULE, waiting, doc! {}).await?;
    let same = |s: &RecordView| s.values.s("title") == title && s.values.s("area") == w.area;
    if there.iter().any(same) {
        return Err(refuse("You already told us about this. We are on it."));
    }
    if there.len() >= WAITING {
        return Err(refuse("Many problems wait already. Please call us."));
    }
    let mut v = values(json!({
        "title": title, "unit": b.values.s("unit"), "booking": b.id, "project": b.values.s("project"), "severity": "minor", "status": "open",
        "reportedBy": "buyer", "notes": w.notes.trim(),
    }));
    if !w.area.is_empty() {
        v.insert("area".into(), json!(w.area));
    }
    cx.create(MODULE, v).await
}

async fn report(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(wrong): Json<Wrong>,
) -> ApiResult<Json<Value>> {
    let me = Me::enter(&st, &h, &org, me::WRITE).await?;
    let b = standing(&me, &id).await?;
    if wrong.title.trim().is_empty() {
        return Err(bad("title", "Say what is wrong."));
    }
    // One at a time for a home, so that two taps do not make two snags.
    let key = format!("snags:{}", b.id);
    let made = locked(&st.records, &org, &key, keep(&me.cx, &b, &wrong)).await?;
    let v = &made.values;
    let home = place(&me, &b).await?;
    let letter = me
        .team(format!("New snag in {home}"))
        .await?
        .row("What", v.s("title"))
        .row("Where", word(&me, MODULE, "area", v.s("area")))
        .row("More", v.s("notes"))
        .row("Buyer", &*me.customer.phone);
    me.cx.notify(&letter).await?;
    Ok(Json(
        json!({ "id": made.id, "route": format!("snag/{}", made.id) }),
    ))
}

/// The snags of one home.
pub async fn all(me: &Me<'_>, booking: &str) -> ApiResult<Screen> {
    let b = standing(me, booking).await?;
    let tell = vec![Action::navigate(format!("report/{}", b.id))];
    let mut parts = vec![
        text(place(me, &b).await?, "title"),
        button("Report a problem", "primary", tell),
    ];
    let found = me.cx.find(MODULE, of(&b), doc! { "createdAt": -1 }).await?;
    if found.is_empty() {
        parts.push(empty(
            "No problems so far",
            "Tell us when something in your home is not right.",
        ));
    } else {
        parts.push(timeline(found.iter().map(|s| line(me, s))));
    }
    Ok(Screen::new(
        "realstate-snags",
        "Problems at home",
        column(parts),
    ))
}

fn line(me: &Me<'_>, snag: &RecordView) -> Value {
    let v = &snag.values;
    let about = [
        word(me, MODULE, "area", v.s("area")),
        word(me, MODULE, "status", v.s("status")),
    ];
    let about: Vec<String> = about.into_iter().filter(|x| !x.is_empty()).collect();
    let open = vec![Action::navigate(format!("snag/{}", snag.id))];
    let colour = snag_tone(v.s("status"));
    entry(
        v.s("title"),
        about.join(" · "),
        colour,
        Some(("Open", open)),
    )
}

/// One snag and how far it is.
pub async fn one(me: &Me<'_>, id: &str) -> ApiResult<Screen> {
    let (snag, b) = own(me, id).await?;
    let v = &snag.values;
    let status = v.s("status");
    let mut parts = vec![
        row([
            text(v.s("title"), "title"),
            badge(word(me, MODULE, "status", status), snag_tone(status)),
        ]),
        facts([
            ("Home", place(me, &b).await?),
            ("Where", word(me, MODULE, "area", v.s("area"))),
            ("To be fixed by", day_name(v.s("dueOn"))),
        ]),
    ];
    if let Some(at) = STEPS.iter().position(|s| *s == status) {
        let steps = STEPS.iter().enumerate().map(|(i, s)| {
            let colour = if i <= at {
                tone::SUCCESS
            } else {
                tone::NEUTRAL
            };
            entry(word(me, MODULE, "status", s), "", colour, None)
        });
        parts.push(section("Progress", [timeline(steps)]));
    }
    Ok(Screen::new("realstate-snag", "Problem", column(parts)))
}

/// The form that reports a snag.
pub async fn form(me: &Me<'_>, booking: &str) -> ApiResult<Screen> {
    let b = standing(me, booking).await?;
    let mut areas = vec![(String::new(), "Somewhere else".to_owned())];
    areas.extend(me.cx.r.choices(me.cx.org, MODULE, "area"));
    let mut f = Form::new("snag");
    f.text("title", "What is wrong?", "")
        .pick("area", "Where?", &areas, "")
        .text("notes", "Tell us more (if you like)", "")
        .long();
    let to = url(me, &format!("bookings/{}/snags", b.id));
    let then = vec![
        Action::toast("Thank you. We will look at it.", tone::SUCCESS),
        Action::navigate("$event.route"),
    ];
    let send = f.send("POST", to, then);
    let mut parts = vec![text(place(me, &b).await?, "heading")];
    parts.extend(f.with_button("Send", send));
    let screen = Screen::new("realstate-report", "Report a problem", column(parts));
    Ok(f.on(screen))
}
