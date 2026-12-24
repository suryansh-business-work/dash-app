//! Every hour, the open tickets that are close to a time promised in Settings, or past one: whoever has the ticket gets
//! one email about all of theirs, and the whole Support team gets one about those nobody has. A ticket that went past a time in the last day is also escalated, once. A ticket is named at most
//! once a day for each time it is close to or past. While a ticket waits for its customer nobody is told.

use crate::SYSTEM;
use crate::escalate::escalate;
use crate::promises;
use crate::routes::{alert, number_of, queue, settings};
use crate::rules::{DAY_MS, Settings, day_at, iso, now_ms, parse_ms, sla_state, text};
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde_json::json;
use std::collections::BTreeMap;
use std::time::Duration;

pub const SCHEDULE: &str = "support.promises";
/// What was told already: `<org>|<ticket>|<what>|<day>`, forgotten after a few days.
const TOLD: &str = "_promises_told";
const KEEP_MS: i64 = 3 * DAY_MS;
/// Tickets looked at in one run, those due first.
const MOST: i64 = 1000;
/// Tickets named in one email.
const NAMED: usize = 20;

fn told(records: &Records) -> Collection<Document> {
    records.db.collection(TOLD)
}

pub async fn init(records: &Records) -> Result<(), String> {
    let gone = IndexOptions::builder().expire_after(Duration::ZERO).build();
    let index = IndexModel::builder()
        .keys(doc! { "expireAt": 1 })
        .options(gone)
        .build();
    let made = told(records).create_index(index).await;
    made.map(|_| ()).map_err(|e| e.to_string())
}

/// Whether this is the first time today that `what` is told about `ticket`.
async fn first_today(records: &Records, org: &str, ticket: &str, what: &str, day: &str) -> bool {
    let row = doc! {
        "_id": format!("{org}|{ticket}|{what}|{day}"), "orgId": org,
        "expireAt": DateTime::from_millis(now_ms() + KEEP_MS),
    };
    told(records).insert_one(row).await.is_ok()
}

/// One time a ticket is close to or past.
struct Missed {
    what: &'static str,
    due: i64,
    past: bool,
}

/// The times `ticket` is close to (their last quarter) or past.
fn missed(ticket: &RecordView, now: i64) -> Vec<Missed> {
    let at = |key: &str| text(&ticket.values, key).and_then(|d| parse_ms(&d));
    let opened = parse_ms(&ticket.created_at);
    let mut all = Vec::new();
    for (soon, late, due, done) in [
        (
            "first reply due soon",
            "first reply overdue",
            at("firstResponseDue"),
            at("firstResponseAt"),
        ),
        (
            "to be resolved soon",
            "past its time to resolve",
            at("resolveDue"),
            None,
        ),
    ] {
        let what = match sla_state(opened, due, done, now) {
            "due-soon" => soon,
            "overdue" => late,
            _ => continue,
        };
        all.push(Missed {
            what,
            due: due.unwrap_or_default(),
            past: what == late,
        });
    }
    all
}

/// The time `ticket` went past in the last day, when it was never escalated by itself. Older ones stay as they are, so
/// that a desk that starts with this is not flooded.
fn just_past(ticket: &RecordView, now: i64) -> Option<Missed> {
    if text(&ticket.values, "autoEscalatedAt").is_some() {
        return None;
    }
    let mut all = missed(ticket, now).into_iter();
    all.find(|m| m.past && now - m.due < DAY_MS)
}

/// The organization's open tickets with a time that can be close or past, those due first.
async fn candidates(records: &Records, org: &str, now: i64) -> ApiResult<Vec<RecordView>> {
    // The last quarter of the longest promise is the earliest that something is close.
    let until = json!(iso(now + promises::LONGEST_MS / 4));
    let until = until.as_str().unwrap_or_default();
    let mut cursor = records
        .coll("tickets")
        .find(doc! {
            "orgId": org, "deletedAt": Bson::Null, "values.status": "open",
            "$or": [
                { "values.resolveDue": { "$ne": Bson::Null, "$lt": until } },
                { "values.firstResponseAt": Bson::Null, "values.firstResponseDue": { "$ne": Bson::Null, "$lt": until } },
            ],
        })
        .sort(doc! { "values.resolveDue": 1, "_id": 1 })
        .limit(MOST)
        .await?;
    let mut rows = Vec::new();
    while cursor.advance().await? {
        rows.push(RecordView::from_doc(&cursor.deserialize_current()?));
    }
    Ok(rows)
}

/// `2026-12-24 14:30` in the organization's zone.
fn clock(ms: i64, s: &Settings) -> String {
    let there = iso(ms + s.utc_offset_minutes * 60_000);
    there.chars().take(16).collect::<String>().replace('T', " ")
}

/// The email about `lines`: what it is about first, then each ticket.
async fn tell(records: &Records, org: &str, to: &str, lines: &[String]) -> ApiResult<()> {
    let n = lines.len();
    let mut body = lines[..n.min(NAMED)].join("\n");
    if n > NAMED {
        body.push_str(&format!("\nAnd {} more.", n - NAMED));
    }
    let page = format!(
        "{}/o/{org}/tickets",
        portal_engine::config::portal_url("support")
    );
    let subject = if n == 1 {
        "1 ticket needs you now".to_owned()
    } else {
        format!("{n} tickets need you now")
    };
    queue(
        records,
        org,
        json!({
            "subject": subject, "kind": "alert", "channel": "email", "to": to,
            "body": format!("{body}\n\n{page}"),
        }),
        SYSTEM,
    )
    .await?;
    Ok(())
}

async fn one_org(records: &Records, org: &str, now: i64) -> ApiResult<()> {
    let s = settings(records, org).await?;
    if !s.promises.warnings && !s.promises.escalate {
        return Ok(());
    }
    let mut tickets = candidates(records, org, now).await?;
    if s.promises.escalate {
        for ticket in &mut tickets {
            if let Some(m) = just_past(ticket, now) {
                let why = format!("It is past a promised time: {}.", m.what);
                *ticket = escalate(records, org, ticket, &why, SYSTEM, true).await?;
            }
        }
    }
    if !s.promises.warnings {
        return Ok(());
    }
    let today = day_at(now, s.utc_offset_minutes);
    let mut mails: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for ticket in tickets {
        let no = number_of(&ticket);
        let subject = text(&ticket.values, "subject").unwrap_or_default();
        for m in missed(&ticket, now) {
            if !first_today(records, org, &ticket.id, m.what, &today).await {
                continue;
            }
            let due = clock(m.due, &s);
            let who = text(&ticket.values, "assignee").unwrap_or_default();
            let line = format!("- {no} {subject}: {} ({due})", m.what);
            mails.entry(who.to_lowercase()).or_default().push(line);
            alert(
                records,
                org,
                if m.past {
                    "ticket-overdue"
                } else {
                    "ticket-due-soon"
                },
                &format!("{no} {subject}"),
                &format!("{}: {due}", m.what),
                ("ticket", &ticket.id),
                SYSTEM,
            )
            .await?;
        }
    }
    let nobodys = mails.remove("");
    if let Some(lines) = nobodys {
        for one in records.staff().search(org, None, &[], 50).await? {
            let mail = mails.entry(one.email.to_lowercase()).or_default();
            mail.extend(lines.iter().map(|l| format!("{l}, nobody has it")));
        }
    }
    for (to, lines) in &mails {
        tell(records, org, to, lines).await?;
    }
    Ok(())
}

/// Every organization's turn. One that fails does not keep the others waiting.
pub async fn sweep(records: &Records) -> Result<(), String> {
    let now = now_ms();
    let mut wrong = Vec::new();
    for org in portal_engine::schedule::orgs(records).await? {
        if let Err(e) = one_org(records, &org, now).await {
            wrong.push(format!("{org}: {}", e.message));
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("; "))
    }
}
