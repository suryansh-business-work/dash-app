//! The group chat of an event: notices by the team, and messages by people who booked. It is off until the team switches it
//! on for an event (`chat`), because it shows people to each other: the others see the first name of who writes, never a
//! full name, an address or a ticket.
//!
//! A notice also goes out like any message about a booking, except to people who muted the chat. What people write is only
//! in the chat. Anybody in it can report a message; the team hears of it once and takes it away or leaves it.

use crate::bookings::{self, Booking};
use crate::change;
use crate::cx::{Cx, DAY, Read, Rec, bad, iso, new_id, now, taken, text};
use crate::events::{self, each};
use crate::notices::{self, about};
use crate::public::{self, Answer};
use crate::setup::Setup;
use crate::staff::desk;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use serde::Deserialize;
use serde_json::{Value, json};

pub const COLL: &str = "_group";
/// How many messages one event may have.
const MOST: u64 = 2000;
/// How many of them are shown, the newest ones.
const SHOWN: i64 = 300;
/// People can write until so many days after the end.
const AFTER: i64 = 14;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/bookings/events/{{id}}/group{path}");
    Router::new()
        .route(&at(""), get(team_page).post(team_says))
        .route(&at("/{message}/remove"), post(team_removes))
}

pub fn visitors() -> Router<AppState> {
    Router::new().route(
        "/public/bookings/{org}/my/group",
        get(own_page).post(own_step),
    )
}

/// The event whose chat a booking belongs to, if there is one that is open to it.
pub async fn of(cx: Cx<'_>, b: &Booking) -> ApiResult<Option<Rec>> {
    let id = b.rec.v.s("event");
    if id.is_empty() || !matches!(b.rec.v.s("status"), "confirmed" | "completed") {
        return Ok(None);
    }
    let e = cx.get(events::MODULE, id).await?;
    Ok(Some(e).filter(|e| e.v.on("chat")))
}

async fn rows(cx: Cx<'_>, event: &str) -> ApiResult<Vec<Document>> {
    let of = doc! { "orgId": cx.org, "event": event };
    let coll = cx.coll(COLL);
    let newest = coll.find(of).sort(doc! { "at": -1 }).limit(SHOWN).await?;
    let mut all: Vec<Document> = newest.try_collect().await?;
    all.reverse();
    Ok(all)
}

fn word<'a>(row: &'a Document, key: &str) -> &'a str {
    row.get_str(key).unwrap_or_default()
}

fn reports(row: &Document) -> usize {
    row.get_array("reports").map_or(0, Vec::len)
}

fn line(row: &Document) -> Value {
    let at = row.get_datetime("at").map_or(0, |d| d.timestamp_millis());
    json!({ "id": word(row, "_id"), "name": word(row, "name"), "text": word(row, "text"), "team": word(row, "booking").is_empty(), "at": iso(at) })
}

/// What the team sees: also who wrote it, how often it was reported and what was taken away.
async fn for_team(cx: Cx<'_>, event: &str) -> ApiResult<Value> {
    let one = |row: &Document| {
        let mut out = line(row);
        out["by"] = json!(word(row, "by"));
        out["booking"] = json!(word(row, "booking"));
        out["reports"] = json!(reports(row));
        out["removed"] = json!(word(row, "removed"));
        out
    };
    let all = rows(cx, event).await?;
    Ok(json!({ "messages": all.iter().map(one).collect::<Vec<_>>() }))
}

/// What somebody who booked sees.
async fn for_visitor(cx: Cx<'_>, e: &Rec, b: &Booking) -> ApiResult<Value> {
    let all = rows(cx, &e.id).await?;
    let own = b.rec.id.as_str();
    let left = all.iter().filter(|r| word(r, "removed").is_empty());
    let one = |row: &Document| {
        let mut out = line(row);
        let told = row.get_array("reports");
        let told = told.is_ok_and(|all| all.iter().any(|r| r.as_str() == Some(own)));
        out["mine"] = json!(word(row, "booking") == own);
        out["reported"] = json!(told);
        out
    };
    Ok(json!({
        "messages": left.map(one).collect::<Vec<_>>(), "muted": b.detail.muted, "open": open(e), "name": first(b.rec.v.s("name")),
    }))
}

fn open(e: &Rec) -> bool {
    e.v.at("endsAt") + AFTER * DAY > now()
}

/// The first of somebody's names; an address that stands in its place is not shown.
fn first(name: &str) -> &str {
    let word = name.split_whitespace().next().unwrap_or("Guest");
    if word.contains('@') || word.chars().any(|c| c.is_ascii_digit()) {
        return "Guest";
    }
    word
}

/// Adds one message; `booking` is empty when the team writes.
async fn add(cx: Cx<'_>, e: &Rec, booking: &str, name: &str, said: &str) -> ApiResult<String> {
    let said = text("text", said, 2000)?;
    if said.is_empty() {
        return Err(bad("text", "Write a message."));
    }
    if !open(e) {
        return Err(taken("This event is over, so its chat is closed."));
    }
    let of = doc! { "orgId": cx.org, "event": &e.id };
    if cx.coll(COLL).count_documents(of).await? >= MOST {
        return Err(taken("This chat is full."));
    }
    let row = doc! {
        "_id": new_id(), "orgId": cx.org, "event": &e.id, "booking": booking, "name": name, "by": &cx.who.email, "text": &said,
        "at": DateTime::now(), "reports": [], "removed": "",
    };
    cx.coll(COLL).insert_one(row).await?;
    Ok(said)
}

/// A notice by the team. Everybody whose booking is sure gets it as a message too, unless they muted the chat.
async fn notice(cx: Cx<'_>, setup: &Setup, e: &Rec, said: &str) -> ApiResult<()> {
    let said = &add(cx, e, "", &setup.name, said).await?;
    let to = doc! { "values.event": &e.id, "values.status": "confirmed", "detail.muted": { "$ne": true } };
    let all = cx.find(bookings::MODULE, to, doc! {}).await?;
    let told = each(all, |b| async move {
        change!(cx, |tx| {
            let mut b = Booking::within(tx, &b.id).await?;
            let letter = about(tx, setup, &mut b, "message", vec![said.clone()]);
            let keys = doc! { "$set": { "detail.keys": &b.detail.keys } };
            let one = doc! { "_id": &b.rec.id, "orgId": cx.org };
            tx.set(bookings::MODULE, one, keys, false).await?;
            let v = &b.rec.v;
            letter.send(tx, setup, v.s("email"), v.s("phone")).await
        })
    });
    if let Err(e) = told.await {
        tracing::warn!(error = %e.message, "a notice did not reach everybody");
        return Err(taken(
            "The notice is in the chat, but not everybody got the message.",
        ));
    }
    Ok(())
}

/// Somebody says that a message does not belong here. The team hears of the first report of each message.
async fn report(cx: Cx<'_>, setup: &Setup, e: &Rec, b: &Booking, message: &str) -> ApiResult<()> {
    let own = b.rec.id.as_str();
    let one = doc! { "_id": message, "orgId": cx.org, "event": &e.id, "removed": "", "booking": { "$nin": ["", own] } };
    change!(cx, |tx| {
        let row = cx.coll(COLL).find_one(one.clone()).await?;
        let row = row.ok_or_else(|| ApiError::not_found("This message is not here any more."))?;
        let add = doc! { "$addToSet": { "reports": own } };
        tx.set(COLL, one.clone(), add, false).await?;
        if reports(&row) > 0 {
            return Ok(());
        }
        let lines = vec![
            format!(
                "{} reports this message by {}:",
                b.rec.v.s("name"),
                word(&row, "name")
            ),
            word(&row, "text").to_owned(),
            "Open the group chat of the event to take it away.".to_owned(),
        ];
        notices::team(tx, setup, b, "Reported message", lines).await
    })
}

/// Takes a message away; the team still sees it with who took it away.
async fn remove(cx: Cx<'_>, event: &str, message: &str) -> ApiResult<()> {
    let one = doc! { "_id": message, "orgId": cx.org, "event": event, "removed": "" };
    let set = doc! { "$set": { "removed": &cx.who.email } };
    match cx.coll(COLL).update_one(one, set).await?.matched_count {
        0 => Err(ApiError::not_found("This message is not here any more.")),
        _ => Ok(()),
    }
}

async fn team_page(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let e = cx.get(events::MODULE, &id).await?;
    for_team(cx, &e.id).await.map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Notice {
    text: String,
}

async fn team_says(
    State(st): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    h: HeaderMap,
    Json(n): Json<Notice>,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    let e = cx.get(events::MODULE, &id).await?;
    if !e.v.on("chat") {
        return Err(taken("This event has no group chat. Switch it on first."));
    }
    notice(cx, &Setup::load(cx).await?, &e, &n.text).await?;
    for_team(cx, &id).await.map(Json)
}

async fn team_removes(
    State(st): State<AppState>,
    Path((org, id, message)): Path<(String, String, String)>,
    h: HeaderMap,
) -> Answer {
    let d = desk(&st, &h, &org).await?;
    let cx = d.cx(&st, &org);
    remove(cx, &id, &message).await?;
    for_team(cx, &id).await.map(Json)
}

/// The booking behind a private key, and the event whose chat it opens.
async fn member(cx: Cx<'_>, h: &HeaderMap) -> ApiResult<(Booking, Rec)> {
    let b = bookings::by_key(cx, public::key_of(h)).await?;
    let e = of(cx, &b).await?;
    let e = e.ok_or_else(|| ApiError::not_found("There is no group chat for this booking."))?;
    Ok((b, e))
}

async fn own_page(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Answer {
    let who = public::visitor();
    let (cx, _) = public::enter(&st, &h, &org, &who, public::KEY).await?;
    let (b, e) = member(cx, &h).await?;
    for_visitor(cx, &e, &b).await.map(Json)
}

/// One step of somebody who booked.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
enum Step {
    /// Writes a message.
    Say(String),
    /// Reports the message with this id.
    Report(String),
    /// Gets no messages about notices any more, or gets them again.
    Mute(bool),
}

async fn own_step(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
    Json(step): Json<Step>,
) -> Answer {
    let who = public::visitor();
    let (cx, setup) = public::enter(&st, &h, &org, &who, public::WRITE).await?;
    let (mut b, e) = member(cx, &h).await?;
    match step {
        Step::Say(said) => {
            add(cx, &e, &b.rec.id, first(b.rec.v.s("name")), &said).await?;
        }
        Step::Report(message) => report(cx, &setup, &e, &b, &message).await?,
        Step::Mute(muted) => {
            let one = doc! { "_id": &b.rec.id, "orgId": cx.org };
            let set = doc! { "$set": { "detail.muted": muted } };
            change!(cx, |tx| tx
                .set(bookings::MODULE, one.clone(), set.clone(), false)
                .await)?;
            b.detail.muted = muted;
        }
    }
    for_visitor(cx, &e, &b).await.map(Json)
}

#[cfg(test)]
mod tests {
    use super::first;

    #[test]
    fn only_a_first_name_is_shown() {
        for (name, shown) in [
            ("Nina Costa", "Nina"),
            (" ", "Guest"),
            ("nina@x.test", "Guest"),
            ("+351 912", "Guest"),
        ] {
            assert_eq!(first(name), shown);
        }
    }
}
