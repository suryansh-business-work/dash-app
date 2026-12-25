//! What is due, told: an email for each reminder and activity at its time, to the person it is for (else who made it),
//! one email each morning with the follow-ups and to-dos of that day, and the bell of the portal (`GET /due`). Every email is written down before it goes, so no replica
//! and no restart sends it twice; a reminder moved to another time is told of again at that time.

use super::ai_calls::BY;
use super::{inbound, reminders, service};
use crate::rules::text;
use crate::sales::ACTIVITIES;
use crate::store;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::calendar::day_label;
use portal_engine::clock::{Clock, hour};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::kit::{now_ms, stamp};
use portal_engine::mail::{Mail, escape};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::schedule::{self, Schedule};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

/// One document for each email that was written.
pub const TOLD: &str = "crm_due_mails";
/// Until when each person has looked at the bell.
const SEEN: &str = "crm_due_seen";
/// The bell looks this far back.
const BELL_DAYS: i64 = 7;
/// What fell due longer ago than this is no news (the portal was down, or this was just switched on).
const LATE_MS: i64 = 6 * 60 * 60 * 1000;

const BATCH: i64 = 500;
/// The hour of the morning email, on the organization's clock.
const MORNING: &str = "08:30";
const MIDDAY: &str = "12:00";
/// Lines of the morning email; the rest is a number.
const LINES: usize = 30;

pub fn schedules() -> Vec<Schedule> {
    let minute = Duration::from_secs(60);
    let quarter = Duration::from_secs(15 * 60);
    vec![
        Schedule::every("crm.reminders-due", minute, |records| async move {
            due_now(&records).await.map_err(|e| e.message)
        }),
        Schedule::every("crm.morning-mail", quarter, |records| async move {
            for org in schedule::orgs(&records).await? {
                morning(&records, &org).await.map_err(|e| e.message)?;
            }
            Ok(())
        }),
    ]
}

/// Whether this email is ours to send: true once for each `key`.
async fn first(records: &Records, org: &str, key: &str) -> ApiResult<bool> {
    let new = doc! { "org": org, "at": DateTime::now() };
    let id = format!("{org}:{key}");
    let done = store::coll(&records.db, TOLD)
        .update_one(doc! { "_id": id }, doc! { "$setOnInsert": new })
        .upsert(true)
        .await?;
    Ok(done.upserted_id.is_some())
}

/// The person a to-do is for, when they are still in the team: who it is assigned to, else who made it.
async fn colleague(records: &Records, org: &str, r: &RecordView) -> ApiResult<Option<String>> {
    let who = owner_of(r);
    Ok(records.staff().is_staff(org, &who).await?.then_some(who))
}

fn owner_of(r: &RecordView) -> String {
    let who = text(&r.values, "assignedTo").unwrap_or_else(|| r.created_by.clone());
    who.trim().to_lowercase()
}

fn link(org: &str, path: &str, label: &str) -> String {
    let url = format!("{}/o/{org}{path}", portal_engine::config::portal_url("crm"));
    format!("<a href=\"{}\">{}</a>", escape(&url), escape(label))
}

/// The page a to-do is dealt with on: its lead, deal, contact or company, else the list it is in.
fn page_of(module: &str, r: &RecordView) -> String {
    let on = [
        ("lead", "leads"),
        ("deal", "deals"),
        ("person", "contacts"),
        ("account", "companies"),
    ];
    let found = on.iter().find_map(|(key, section)| {
        let id = text(&r.values, key)?;
        Some(format!("/{section}/{id}"))
    });
    found.unwrap_or_else(|| format!("/{module}"))
}

/// The reminders and activities still to do whose time matches `due`, of one organization or every one, soonest
/// first: `(module, organization, record)`.
async fn todo(
    records: &Records,
    org: Option<&str>,
    due: Document,
) -> ApiResult<Vec<(&'static str, String, RecordView)>> {
    let mut out = Vec::new();
    for module in [reminders::MODULE, ACTIVITIES] {
        let mut by = doc! {
            "deletedAt": Bson::Null, "values.status": { "$in": [reminders::PENDING, "open"] },
            "values.dueAt": due.clone(),
        };
        if let Some(o) = org {
            by.insert("orgId", o);
        }
        let docs: Vec<Document> = records
            .coll(module)
            .find(by)
            .sort(doc! { "values.dueAt": 1 })
            .limit(BATCH)
            .await?
            .try_collect()
            .await?;
        out.extend(docs.iter().map(|d| {
            let org = d.get_str("orgId").unwrap_or_default().to_owned();
            (module, org, RecordView::from_doc(d))
        }));
    }
    out.sort_by_key(|(_, _, r)| text(&r.values, "dueAt"));
    Ok(out)
}

/// Emails the reminders and activities that fell due since the last look.
pub async fn due_now(records: &Records) -> ApiResult<()> {
    let now = now_ms();
    let due = doc! { "$gt": stamp(now - LATE_MS), "$lte": stamp(now) };
    for (module, org, r) in todo(records, None, due).await? {
        let org = org.as_str();
        let at = text(&r.values, "dueAt").unwrap_or_default();
        let Some(to) = colleague(records, org, &r).await? else {
            continue;
        };
        if !first(records, org, &format!("{}:{at}", r.id)).await? {
            continue;
        }
        let title = text(&r.values, "title").unwrap_or_default();
        let when = Clock::of(records, org).await?.read([at.as_str()]).await?;
        let mut body = format!(
            "<p><strong>{}</strong></p><p>Due {}</p>",
            escape(&title),
            when.label(&at)
        );
        if let Some(n) = text(&r.values, "notes") {
            body.push_str(&format!("<p>{}</p>", escape(&n).replace('\n', "<br>")));
        }
        let open = link(org, &page_of(module, &r), "Open it in the CRM");
        body.push_str(&format!("<p>{open}</p>"));
        let mail = Mail::new(&to, &format!("Reminder: {title}"), &body);
        records.mail().send(org, mail, &Actor::person(BY)).await?;
    }
    Ok(())
}

/// The follow-ups up to `today` of leads that are still open: of everybody, or of one person.
async fn follow_ups(
    records: &Records,
    org: &str,
    today: &str,
    who: Option<&str>,
) -> ApiResult<Vec<RecordView>> {
    let mut by = doc! {
        "values.assignee": { "$nin": [Bson::Null, ""] },
        "values.nextFollowUp": { "$gt": "", "$lte": today },
        "values.stage": { "$nin": ["converted", "lost"] },
    };
    if let Some(w) = who {
        by.insert("values.assignee", inbound::exactly(w));
    }
    let mut list = inbound::matching(records, org, service::MODULE, by).await?;
    list.sort_by_key(|l| text(&l.values, "nextFollowUp"));
    Ok(list)
}

/// Runs the morning email when it is morning there.
pub async fn morning(records: &Records, org: &str) -> ApiResult<()> {
    let now = Clock::of(records, org).await?.now().await?;
    match now.split_once(' ') {
        // After midday it is no morning email any more.
        Some((today, time)) if (MORNING..MIDDAY).contains(&time) => {
            day_mail(records, org, today).await
        }
        _ => Ok(()),
    }
}

/// The email of one day: each person's follow-ups and to-dos, late follow-ups first.
pub async fn day_mail(records: &Records, org: &str, today: &str) -> ApiResult<()> {
    let clock = Clock::of(records, org).await?;
    let mut all: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for l in follow_ups(records, org, today, None).await? {
        let v = |k: &str| text(&l.values, k).unwrap_or_default();
        let day = v("nextFollowUp");
        let late = if day.as_str() < today {
            format!(" (since {})", day_label(&day))
        } else {
            String::new()
        };
        let line = format!(
            "Follow up with {}{late}",
            link(org, &format!("/leads/{}", l.id), &v("name"))
        );
        all.entry(v("assignee").to_lowercase())
            .or_default()
            .push(line);
    }
    let from = clock.at(today, "00:00").await?.unwrap_or_default();
    let to = clock.at(today, "23:59").await?.unwrap_or_default();
    let list = todo(records, Some(org), doc! { "$gte": from, "$lte": to }).await?;
    let due: Vec<String> = list
        .iter()
        .filter_map(|(_, _, r)| text(&r.values, "dueAt"))
        .collect();
    let times = clock.read(due.iter().map(String::as_str)).await?;
    for (module, _, r) in &list {
        let at = text(&r.values, "dueAt").unwrap_or_default();
        let time = times.local(&at).split_once(' ').map_or("", |x| x.1);
        let title = text(&r.values, "title").unwrap_or_default();
        all.entry(owner_of(r)).or_default().push(format!(
            "{}: {}",
            hour(time),
            link(org, &page_of(module, r), &title)
        ));
    }
    for (who, lines) in all {
        if !records.staff().is_staff(org, &who).await?
            || !first(records, org, &format!("{today}:{who}")).await?
        {
            continue;
        }
        let n = lines.len();
        let shown: String = lines
            .iter()
            .take(LINES)
            .map(|l| format!("<li>{l}</li>"))
            .collect();
        let more = match n.saturating_sub(LINES) {
            0 => String::new(),
            m => format!("<p>And {m} more.</p>"),
        };
        let open = link(org, "/reminders", "Open the calendar");
        let mail = Mail::new(
            &who,
            &format!("Your CRM day: {n} due, {}", day_label(today)),
            &format!("<ul>{shown}</ul>{more}<p>{open}</p>"),
        );
        records.mail().send(org, mail, &Actor::person(BY)).await?;
    }
    Ok(())
}

/// The bell of one person: their to-dos that fell due in the last days and are still open, and their follow-ups up to
/// today, the newest first. What came after they last looked is new.
pub async fn bell(records: &Records, org: &str, who: &str) -> ApiResult<Value> {
    let clock = Clock::of(records, org).await?;
    let now = now_ms();
    let today = clock.now().await?;
    let today = today.split(' ').next().unwrap_or_default();
    let seen = store::coll(&records.db, SEEN)
        .find_one(doc! { "_id": format!("{org}:{who}") })
        .await?
        .and_then(|d| d.get_i64("at").ok())
        .unwrap_or_default();
    let fresh = |at: &str| portal_engine::kit::ms(at).is_some_and(|t| t > seen);
    let mut items = Vec::new();
    let due = doc! { "$gt": stamp(now - BELL_DAYS * 86_400_000), "$lte": stamp(now) };
    for (module, _, r) in todo(records, Some(org), due).await? {
        if owner_of(&r) == who {
            items.push((
                text(&r.values, "dueAt").unwrap_or_default(),
                r.id.clone(),
                text(&r.values, "title").unwrap_or_default(),
                "Due",
                page_of(module, &r),
            ));
        }
    }
    // A follow-up is a day: it is told of from that morning on.
    for l in follow_ups(records, org, today, Some(who)).await? {
        let day = text(&l.values, "nextFollowUp").unwrap_or_default();
        items.push((
            clock.at(&day, "08:30").await?.unwrap_or_default(),
            l.id.clone(),
            format!(
                "Follow up with {}",
                text(&l.values, "name").unwrap_or_default()
            ),
            "Follow-up",
            format!("/leads/{}", l.id),
        ));
    }
    items.sort_by(|a, b| b.cmp(a));
    let new = items.iter().filter(|i| fresh(&i.0)).count();
    let items: Vec<Value> = items
        .into_iter()
        .take(LINES)
        .map(|(at, id, title, detail, path)| {
            let unread = fresh(&at);
            json!({ "id": id, "title": title, "detail": detail, "at": at, "unread": unread, "path": path })
        })
        .collect();
    Ok(json!({ "items": items, "unread": new }))
}

#[derive(Deserialize)]
struct Looked {
    /// The newest notice the person was shown.
    at: String,
}

async fn bell_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (user, _) = s.org(&h, &org).await?;
    bell(&s.records, &org, &user.email.to_lowercase())
        .await
        .map(Json)
}

async fn looked_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Looked>,
) -> ApiResult<Json<Value>> {
    let (user, _) = s.org(&h, &org).await?;
    let who = user.email.to_lowercase();
    let at = portal_engine::kit::ms(&b.at).unwrap_or_else(now_ms);
    store::coll(&s.records.db, SEEN)
        .update_one(
            doc! { "_id": format!("{org}:{who}") },
            doc! { "$max": { "at": at } },
        )
        .upsert(true)
        .await?;
    bell(&s.records, &org, &who).await.map(Json)
}

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/crm/due", get(bell_route).put(looked_route))
}

/// The notes of what was mailed go after a month.
pub async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    let keep = mongodb::options::IndexOptions::builder()
        .expire_after(Duration::from_secs(30 * 86_400))
        .build();
    let index = mongodb::IndexModel::builder()
        .keys(doc! { "at": 1 })
        .options(keep)
        .build();
    store::coll(db, TOLD).create_index(index).await?;
    Ok(())
}
