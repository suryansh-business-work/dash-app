//! Calendars the portals read, never write: which calendars are connected and whose they are (`calendar.accounts`),
//! and the meetings in one of them between two moments (`calendar.events`). The note taker of the AI portal joins
//! the ones with a video link.
//!
//! An event leaves here only when somebody would sit in it at a set time: whole days, cancelled events and the ones
//! the person declined are left out. A meeting that repeats is one event for each time it happens.

use crate::http::{Ctx, json_or_error};
use crate::oauth::{access_token, value_str};
use crate::ops::text;
use crate::store::{self, Conn};
use crate::{adapters, dispatch};
use mongodb::bson::{Document, doc};
use portal_engine::records::Records;
use serde_json::{Value, json};

pub const ACCOUNTS: &str = "calendar.accounts";
pub const EVENTS: &str = "calendar.events";
const API: &str = "https://www.googleapis.com/calendar/v3/calendars";
/// Pages of 250 events that one question reads at most.
const PAGES: usize = 4;

/// The calendar connections this portal may read, with whose account each is and who connected it.
pub async fn accounts(records: &Records, org: &str, portal: &str) -> Result<Value, String> {
    let all: Vec<Document> =
        store::oldest_first(&records.db, doc! { "org": org, "slot": "calendar" }).await?;
    let shown: Vec<Value> = all
        .iter()
        .map(|d| {
            let s = |k: &str| d.get_str(k).unwrap_or_default();
            let account = d
                .get_document("account")
                .ok()
                .and_then(|a| a.get_str("name").ok())
                .unwrap_or_default();
            let problem = dispatch::usable(d, portal, portal, "calendar").err();
            json!({ "id": s("_id"), "name": s("name"), "account": account, "by": s("createdBy"), "problem": problem })
        })
        .collect();
    Ok(json!({ "accounts": shown }))
}

/// The calendar a connection reads: the one named in it, else the account's own.
fn calendar(conn: &Conn) -> String {
    let named = conn.cfg("calendar_id");
    if named.is_empty() {
        "primary".into()
    } else {
        named
    }
}

async fn page(ctx: &Ctx, conn: &mut Conn, query: &[(&str, String)]) -> Result<Value, String> {
    let (token, _) = access_token(ctx, conn).await?;
    let mut url = url::Url::parse(&ctx.url(API)).map_err(|e| e.to_string())?;
    url.path_segments_mut()
        .map_err(|()| "The calendar address is wrong.".to_owned())?
        .extend([calendar(conn).as_str(), "events"]);
    url.query_pairs_mut().extend_pairs(query);
    let sent = ctx.http.get(url).bearer_auth(token).send().await;
    json_or_error(sent.map_err(|e| e.to_string())?).await
}

/// The most guests of a meeting that are told.
const GUESTS: usize = 50;

/// The link people join with: Google Meet's own, else the video link of whatever the meeting uses.
fn link(e: &Value) -> String {
    let meet = value_str(&e["hangoutLink"]);
    if !meet.is_empty() {
        return meet;
    }
    e["conferenceData"]["entryPoints"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["entryPointType"] == "video")
        .map(|p| value_str(&p["uri"]))
        .unwrap_or_default()
}

/// An event as the portals read it, when the person takes part in it at a set time.
pub fn event(e: &Value) -> Option<Value> {
    let start = value_str(&e["start"]["dateTime"]);
    let people = e["attendees"].as_array();
    let declined = people
        .into_iter()
        .flatten()
        .any(|a| a["self"] == json!(true) && a["responseStatus"] == "declined");
    if start.is_empty() || declined || e["status"] == "cancelled" {
        return None;
    }
    let title = value_str(&e["summary"]);
    // The other people in it, by address; rooms and the calendar's own person are no guests.
    let guests: Vec<String> = people
        .into_iter()
        .flatten()
        .filter(|a| a["self"] != json!(true) && a["resource"] != json!(true))
        .map(|a| value_str(&a["email"]).to_lowercase())
        .filter(|email| !email.is_empty())
        .take(GUESTS)
        .collect();
    Some(json!({
        "id": e["id"], "title": if title.is_empty() { "(No title)".into() } else { title },
        "start": start, "end": value_str(&e["end"]["dateTime"]), "link": link(e),
        "organizer": value_str(&e["organizer"]["email"]), "people": people.map_or(0, Vec::len), "guests": guests,
    }))
}

/// `{ events }`: what is in the calendar from `from` until `to` (RFC 3339), by start.
async fn events(ctx: &Ctx, conn: &mut Conn, args: &Value) -> Result<Value, String> {
    let (from, to) = (text(args, "from"), text(args, "to"));
    if from.is_empty() || to.is_empty() {
        return Err("Say from when until when to read the calendar.".into());
    }
    let mut found = Vec::new();
    let mut next = String::new();
    for _ in 0..PAGES {
        let mut query = vec![
            ("timeMin", from.clone()),
            ("timeMax", to.clone()),
            ("singleEvents", "true".into()),
            ("orderBy", "startTime".into()),
            ("maxResults", "250".into()),
        ];
        if !next.is_empty() {
            query.push(("pageToken", next));
        }
        let said = page(ctx, conn, &query).await?;
        found.extend(
            said["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(event),
        );
        next = value_str(&said["nextPageToken"]);
        if next.is_empty() {
            break;
        }
    }
    Ok(json!({ "events": found }))
}

pub async fn work(ctx: &Ctx, conn: &mut Conn, kind: &str, args: &Value) -> Result<Value, String> {
    match kind {
        EVENTS => events(ctx, conn, args).await,
        _ => Err("Integrations does not know this kind of work.".into()),
    }
}

/// Signs in and reads one event, so a wrong calendar or an API that is switched off shows here.
pub async fn test(ctx: &Ctx, conn: &mut Conn) -> Result<String, String> {
    adapters::identify(ctx, conn).await?;
    let said = page(ctx, conn, &[("maxResults", "1".into())]).await?;
    Ok(format!(
        "Connected as {}. The calendar \"{}\" can be read.",
        conn.account("name"),
        value_str(&said["summary"])
    ))
}
