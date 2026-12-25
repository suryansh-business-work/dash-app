//! The note taker reads the calendars people connected (Google Calendar, in Integrations) and books itself into their
//! meetings that have a Google Meet link. The organization switches it on (`calendarJoin`), which also says that
//! everyone in those meetings is told about the recording; the bot writes it in the meeting chat too.
//!
//! Every few minutes the meetings of the next day are read. A new one is booked for the person whose calendar it is
//! (or who connected it, when the calendar's account is not a member), a moved one is moved, and one that is gone from
//! the calendar is cancelled as long as the note taker has not joined. A meeting a person cancelled here stays
//! cancelled. With the switch off, or the calendar disconnected, what was booked from it is cancelled.

use super::access::{desk_of, use_refusal};
use super::actions::{ScheduleInput, guests_of, meet_link};
use super::requests::why;
use super::settings;
use super::store;
use crate::calls::{expiring, in_days};
use crate::desk::{Desk, obj, refuse};
use crate::util::{instant_ms, iso, list, now_ms, text_or};
use axum::http::StatusCode;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::asks::Line;
use portal_engine::config::portal_url;
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use portal_engine::tenancy::Member;
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashSet};

pub const LINE: Line = Line {
    portal: "ai",
    table: "_asks",
    fallback: "The calendar could not be read. Check its connection in Integrations.",
};
/// One row for every event of a calendar that was booked: `org|connection|event`.
const BOOKED: &str = "_notetaker_calendar";
/// How the last reading went, one row for an organization.
const ROUNDS: &str = "_notetaker_calendar_rounds";
const WHO: &str = "notetaker@system";
const AHEAD_MS: i64 = 24 * 3_600_000;
/// A meeting that began this long ago is still worth joining.
const LATE_MS: i64 = 10 * 60_000;
const KEPT_DAYS: i64 = 7;

fn booked(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(BOOKED)
}

fn rounds(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(ROUNDS)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    LINE.ensure_indexes(&records.db).await?;
    booked(records).create_indexes([expiring()]).await?;
    Ok(())
}

/// A connected calendar, as Integrations tells it, with the member its meetings are booked for.
struct Account {
    id: String,
    name: String,
    owner: Result<Member, String>,
}

/// A meeting with a Google Meet link in one of the calendars.
struct Event {
    key: String,
    title: String,
    link: String,
    start: i64,
    guests: Vec<String>,
}

fn events_of(org: &str, account: &str, said: &Value) -> Vec<Event> {
    let from = now_ms() - LATE_MS;
    said["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let v = obj(e.clone());
            let start = instant_ms(&text_or(&v, "start")).filter(|s| *s >= from)?;
            Some(Event {
                key: format!("{org}|{account}|{}", text_or(&v, "id")),
                title: text_or(&v, "title").chars().take(200).collect(),
                link: meet_link(&text_or(&v, "link"))?,
                start,
                guests: guests_of(&list(&v, "guests")),
            })
        })
        .collect()
}

/// Whose meetings a calendar holds: its own account when that is a member, else the person who connected it.
async fn owner(
    records: &Records,
    org: &str,
    account: &str,
    by: &str,
) -> ApiResult<Result<Member, String>> {
    let first = use_refusal(records, org, account).await?;
    if first.is_ok() || by.is_empty() {
        return Ok(first);
    }
    Ok(use_refusal(records, org, by)
        .await?
        .map_err(|_| match first {
            Err(why) if !account.is_empty() => why,
            _ => "Nobody who may use the Note Taker connected this calendar.".into(),
        }))
}

async fn accounts(records: &Records, org: &str) -> ApiResult<Vec<Account>> {
    let said = LINE
        .ask(records, org, "calendar.accounts", "", json!({}), WHO)
        .await?;
    let mut all = Vec::new();
    for a in said["accounts"].as_array().into_iter().flatten() {
        let v = obj(a.clone());
        let part = |k: &str| text_or(&v, k);
        let account = part("account").to_lowercase();
        let owner = if part("problem").is_empty() {
            owner(records, org, &account, &part("by").to_lowercase()).await?
        } else {
            Err(part("problem"))
        };
        all.push(Account {
            id: part("id"),
            name: if account.is_empty() {
                part("name")
            } else {
                account
            },
            owner,
        });
    }
    Ok(all)
}

/// Moves the meeting that was booked for an event, unless the note taker is in it already or somebody cancelled it.
async fn move_meeting(desk: &Desk, meeting: &str, e: &Event) -> ApiResult<()> {
    let set = obj(
        json!({ "scheduledAt": iso(e.start), "meetUrl": e.link, "title": e.title, "guests": e.guests }),
    );
    let mut moved = false;
    let done = store::change(&desk.records, &desk.org, meeting, &desk.email, |m| {
        moved = text_or(&m.values, "status") == "scheduled";
        Ok(if moved { set.clone() } else { Map::new() })
    })
    .await;
    match done {
        Ok(_) if moved => {
            let why = "The calendar has a new time or link";
            store::log(&desk.records, &desk.org, meeting, WHO, "moved", why).await;
            Ok(())
        }
        Err(e) if e.status != StatusCode::NOT_FOUND => Err(e),
        // A meeting that was deleted here needs nothing more.
        _ => Ok(()),
    }
}

/// Books the event, or moves the meeting that was booked for it. An event refused as a double booking (two people
/// have the same meeting in their calendars) is fine: the note taker is there already.
async fn keep(desk: &Desk, account: &str, e: &Event) -> ApiResult<()> {
    let rows = booked(&desk.records);
    let old = rows.find_one(doc! { "_id": &e.key }).await?;
    let meeting = if let Some(old) = old {
        if old.get_i64("start") == Ok(e.start) && old.get_str("link") == Ok(e.link.as_str()) {
            return Ok(());
        }
        let meeting = old.get_str("meetingId").unwrap_or_default().to_owned();
        move_meeting(desk, &meeting, e).await?;
        meeting
    } else {
        let input = ScheduleInput {
            title: e.title.clone(),
            meet_url: Some(e.link.clone()),
            scheduled_at: Some(iso(e.start)),
            consent: true,
            guests: e.guests.clone(),
            ..ScheduleInput::default()
        };
        match desk.schedule_meeting(&input).await {
            Err(e) if e.status == StatusCode::CONFLICT => return Ok(()),
            done => text_or(&obj(done?), "id"),
        }
    };
    let row = doc! { "$set": { "orgId": &desk.org, "connection": account, "meetingId": meeting, "start": e.start,
    "link": &e.link, "expireAt": in_days(KEPT_DAYS) } };
    rows.update_one(doc! { "_id": &e.key }, row)
        .upsert(true)
        .await?;
    Ok(())
}

/// Cancels what was booked for events that are not in the calendars any more. Calendars that could not be read
/// (`unread`) keep theirs.
async fn drop_gone(
    records: &Records,
    org: &str,
    seen: &HashSet<String>,
    unread: &[String],
) -> ApiResult<()> {
    let rest =
        doc! { "orgId": org, "start": { "$gt": now_ms() }, "connection": { "$nin": unread } };
    let mut rows = booked(records).find(rest).await?;
    while rows.advance().await? {
        let row: Document = rows.deserialize_current()?;
        let key = row.get_str("_id").unwrap_or_default();
        if seen.contains(key) {
            continue;
        }
        let meeting = row.get_str("meetingId").unwrap_or_default();
        let mut set = Map::new();
        let done = store::change(records, org, meeting, WHO, |m| {
            set.clear();
            if text_or(&m.values, "status") == "scheduled" {
                set.insert("status".into(), "cancelled".into());
            }
            Ok(set.clone())
        })
        .await;
        match done {
            Ok(_) if !set.is_empty() => {
                let why = "Not in the calendar any more";
                store::log(records, org, meeting, WHO, "cancelled", why).await;
            }
            Err(e) if e.status != StatusCode::NOT_FOUND => return Err(e),
            _ => {}
        }
        booked(records).delete_one(doc! { "_id": key }).await?;
    }
    Ok(())
}

/// What one calendar has for the next day, booked; how many meetings that are.
async fn read(
    records: &Records,
    org: &str,
    a: &Account,
    seen: &mut HashSet<String>,
) -> ApiResult<usize> {
    let member = a.owner.clone().map_err(refuse)?;
    let now = now_ms();
    let args = json!({ "from": iso(now - LATE_MS), "to": iso(now + AHEAD_MS) });
    let said = LINE
        .ask(records, org, "calendar.events", &a.id, args, WHO)
        .await?;
    let events = events_of(org, &a.id, &said);
    // All of them are in the calendar, also when one of them cannot be booked below.
    seen.extend(events.iter().map(|e| e.key.clone()));
    let desk = desk_of(records, org, member).await?;
    for e in &events {
        keep(&desk, &a.id, e).await?;
    }
    Ok(events.len())
}

/// Reads every calendar of the organization once and keeps how it went.
async fn round(records: &Records, org: &str) -> ApiResult<()> {
    let s = settings::load(records, org).await?;
    if !(s.enabled && s.calendar_join) {
        rounds(records).delete_one(doc! { "_id": org }).await?;
        return drop_gone(records, org, &HashSet::new(), &[]).await;
    }
    let (mut seen, mut unread, mut said) = (HashSet::new(), Vec::new(), Vec::new());
    let all = accounts(records, org).await;
    let error = all.as_ref().err().map(|e| e.message.clone());
    for a in all.iter().flatten() {
        let done = read(records, org, a, &mut seen).await;
        if done.is_err() {
            unread.push(a.id.clone());
        }
        said.push(
            json!({ "id": a.id, "name": a.name, "owner": a.owner.as_ref().ok().map(|m| &m.email),
            "meetings": done.as_ref().unwrap_or(&0), "problem": done.err().map(|e| why(&e)) }),
        );
    }
    if error.is_none() {
        drop_gone(records, org, &seen, &unread).await?;
    }
    let row = json!({ "at": iso(now_ms()), "error": error, "accounts": said }).to_string();
    rounds(records)
        .update_one(doc! { "_id": org }, doc! { "$set": { "said": row } })
        .upsert(true)
        .await?;
    Ok(())
}

/// The organizations that switched it on, and those that still have meetings booked from a calendar.
async fn orgs(records: &Records) -> mongodb::error::Result<BTreeSet<String>> {
    let on = doc! { "deletedAt": Bson::Null, "values.calendarJoin": true };
    let ahead = doc! { "start": { "$gt": now_ms() } };
    let mut all = records.coll(settings::MODULE).distinct("orgId", on).await?;
    all.extend(booked(records).distinct("orgId", ahead).await?);
    Ok(all
        .iter()
        .filter_map(Bson::as_str)
        .map(str::to_owned)
        .collect())
}

/// One reading for every organization that wants it.
pub async fn sweep(records: Records) -> Result<(), String> {
    let mut first = None;
    for org in orgs(&records).await.map_err(|e| e.to_string())? {
        if let Err(e) = round(&records, &org).await {
            first.get_or_insert(e.message);
        }
    }
    first.map_or(Ok(()), Err)
}

impl Desk {
    /// `{ at, error, accounts: [{ id, name, owner, meetings, problem }], setup }`: how the last reading of the calendars went.
    pub async fn calendars(&self) -> ApiResult<Value> {
        self.managers_only()?;
        let row = rounds(&self.records)
            .find_one(doc! { "_id": &self.org })
            .await?;
        let mut said: Value = row
            .and_then(|r| serde_json::from_str(r.get_str("said").ok()?).ok())
            .unwrap_or_else(|| json!({ "at": null, "error": null, "accounts": [] }));
        said["setup"] = json!(format!(
            "{}/o/{}/connections",
            portal_url("integrations"),
            self.org
        ));
        Ok(said)
    }

    /// Reads the calendars now instead of at the next round.
    pub async fn read_calendars(&self) -> ApiResult<Value> {
        self.managers_only()?;
        round(&self.records, &self.org).await?;
        self.calendars().await
    }
}
