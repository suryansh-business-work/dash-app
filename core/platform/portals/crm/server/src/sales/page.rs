//! `GET /api/o/{org}/crm/{companies|contacts|deals}/{id}/page`: the record, what is linked to it, and one timeline of
//! everything that happened with it: activities, emails and calls, deals, reminders and notes of its leads, meetings
//! with a note taker, campaign messages, website forms, website chats and support tickets.
//!
//! Tickets and website chats belong to Support; the CRM keeps a line of each from Support's events ([`TOUCHES`]),
//! found again by the person's email address.

use super::{ACTIVITIES, COMPANIES, CONTACTS, DEALS};
use crate::leads::comms::{self, iso, s};
use crate::leads::inbound::{leads_with, matching};
use crate::leads::{campaigns, meetings, notes, reminders, service, social, visits};
use crate::rules::{email_key, text};
use crate::store;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const TOUCHES: &str = "crm_touches";
pub const EVENTS: [&str; 2] = ["support.tickets.*", "support.chats.*"];
/// Lines of one kind that are read, and lines the page gets.
const EACH: i64 = 200;
const MOST: usize = 500;
/// Characters of a line's detail.
const DETAIL: usize = 600;

/// Keeps a line of each support ticket and website chat of a person we have the address of.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let (kind, what) = match ev
        .kind
        .strip_prefix("support.")
        .and_then(|k| k.split_once('.'))
    {
        Some(("tickets", what)) => ("ticket", what),
        Some(("chats", what)) => ("chat", what),
        _ => return Ok(()),
    };
    let (Some(id), Some(v)) = (ev.data["id"].as_str(), ev.data["values"].as_object()) else {
        return Ok(());
    };
    let coll = store::coll(&records.db, TOUCHES);
    let key = doc! { "_id": format!("{}:{kind}:{id}", ev.org_id) };
    if what == "deleted" {
        coll.delete_one(key).await.map_err(|e| e.to_string())?;
        return Ok(());
    }
    let Some(email) = text(v, "email").as_deref().and_then(email_key) else {
        return Ok(());
    };
    let get = |k: &str| text(v, k).unwrap_or_default();
    let title = if kind == "ticket" {
        format!("{} {}", get("ticketNo"), get("subject"))
    } else {
        format!("Website chat {}", get("chatNo"))
    };
    let detail = get(if kind == "ticket" {
        "description"
    } else {
        "lastMessage"
    });
    let set = doc! {
        "org": &ev.org_id, "kind": kind, "source": id, "email": email, "title": title.trim(),
        "detail": detail, "status": get("status"),
    };
    let first = doc! { "at": if ev.occurred_at.is_empty() { store::now_iso() } else { ev.occurred_at.clone() } };
    coll.update_one(key, doc! { "$set": set, "$setOnInsert": first })
        .upsert(true)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// One line of the timeline. `link` is a page of the CRM (`/leads/…`) or a whole address.
struct Line {
    kind: &'static str,
    id: String,
    at: String,
    title: String,
    detail: String,
    status: String,
    by: String,
    link: String,
}

impl Line {
    fn json(&self) -> Value {
        json!({
            "kind": self.kind, "id": format!("{}:{}", self.kind, self.id), "at": self.at, "title": self.title,
            "detail": self.detail.chars().take(DETAIL).collect::<String>(), "status": self.status, "by": self.by,
            "link": self.link,
        })
    }
}

fn st(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn first(options: [String; 2]) -> String {
    options
        .into_iter()
        .find(|x| !x.is_empty())
        .unwrap_or_default()
}

fn ids(list: &[RecordView]) -> Vec<&str> {
    list.iter().map(|r| r.id.as_str()).collect()
}

/// The record a page is about and what is linked to it.
struct Known {
    record: RecordView,
    companies: Vec<RecordView>,
    contacts: Vec<RecordView>,
    deals: Vec<RecordView>,
    leads: Vec<RecordView>,
}

/// The live records of `module` whose `key` is one of `ids`.
async fn pointing(
    records: &Records,
    org: &str,
    module: &str,
    key: &str,
    ids: &[&str],
) -> ApiResult<Vec<RecordView>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let by = doc! { format!("values.{key}"): { "$in": ids } };
    matching(records, org, module, by).await
}

fn add(list: &mut Vec<RecordView>, more: Vec<RecordView>) {
    for r in more {
        if !list.iter().any(|x| x.id == r.id) {
            list.push(r);
        }
    }
}

async fn known(records: &Records, org: &str, module: &str, id: &str) -> ApiResult<Known> {
    let record = records
        .get(org, module, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("Not found. It may have been deleted."))?;
    let (mut companies, mut contacts, mut deals) = (Vec::new(), Vec::new(), Vec::new());
    match module {
        COMPANIES => {
            contacts = pointing(records, org, CONTACTS, "account", &[id]).await?;
            deals = pointing(records, org, DEALS, "account", &[id]).await?;
        }
        CONTACTS => {
            deals = pointing(records, org, DEALS, "person", &[id]).await?;
            companies
                .extend(super::linked(records, org, COMPANIES, &record.values, "account").await?);
        }
        _ => {
            contacts.extend(super::linked(records, org, CONTACTS, &record.values, "person").await?);
            companies
                .extend(super::linked(records, org, COMPANIES, &record.values, "account").await?);
        }
    }
    // The leads they came from, and those with the address of one of the people.
    let mut leads = Vec::new();
    let mut from: Vec<&RecordView> = vec![&record];
    if module != DEALS {
        from.extend(contacts.iter().chain(&deals));
    }
    let origin: BTreeSet<String> = from
        .iter()
        .filter_map(|r| text(&r.values, "lead"))
        .collect();
    if !origin.is_empty() {
        let list: Vec<String> = origin.into_iter().collect();
        leads = matching(
            records,
            org,
            service::MODULE,
            doc! { "_id": { "$in": list } },
        )
        .await?;
    }
    if module != DEALS {
        for email in emails(&record, &contacts) {
            add(&mut leads, leads_with(records, org, &email).await?);
        }
    }
    Ok(Known {
        record,
        companies,
        contacts,
        deals,
        leads,
    })
}

/// Every address of the record itself and the people at it.
fn emails(record: &RecordView, contacts: &[RecordView]) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = BTreeSet::new();
    for r in std::iter::once(record).chain(contacts) {
        out.extend(text(&r.values, "email").as_deref().and_then(email_key));
        let more = r.values.get("moreEmails").and_then(Value::as_array);
        out.extend(
            more.into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter_map(email_key),
        );
    }
    out
}

fn money(v: &Value) -> String {
    v.as_f64()
        .map(|n| format!("Worth {n:.0}"))
        .unwrap_or_default()
}

/// The activities on any of the records.
async fn activities(records: &Records, org: &str, k: &Known) -> ApiResult<Vec<RecordView>> {
    let own = |module: &str, list: &[RecordView]| -> Vec<String> {
        let mut all: Vec<String> = list.iter().map(|r| r.id.clone()).collect();
        if records.module(module).is_ok() {
            all.push(k.record.id.clone());
        }
        all
    };
    // A contact's page does not list what was done with the rest of the company.
    let by = doc! { "$or": [
        { "values.account": &k.record.id },
        { "values.person": { "$in": own(CONTACTS, if text(&k.record.values, "stage").is_some() { &[] } else { &k.contacts }) } },
        { "values.deal": { "$in": own(DEALS, &k.deals) } },
    ] };
    let mut list = matching(records, org, ACTIVITIES, by).await?;
    records
        .with_refs(org, records.module(ACTIVITIES)?, &mut list)
        .await?;
    Ok(list)
}

/// What the CRM keeps of the people's leads: notes, reminders, meetings and campaigns.
async fn of_leads(
    records: &Records,
    org: &str,
    leads: &[RecordView],
    viewer: &notes::Author,
    out: &mut Vec<Line>,
) -> ApiResult<()> {
    for l in leads {
        let link = |tab: &str| format!("/leads/{}?selectedtab={tab}", l.id);
        let name = text(&l.values, "name").unwrap_or_default();
        out.push(Line {
            kind: "lead",
            id: l.id.clone(),
            at: l.created_at.clone(),
            title: format!("Became a lead: {name}"),
            detail: text(&l.values, "notes").unwrap_or_default(),
            status: text(&l.values, "stage").unwrap_or_default(),
            by: l.created_by.clone(),
            link: format!("/leads/{}", l.id),
        });
        let logs = notes::list(records, org, &l.id, viewer).await?;
        for n in logs["logs"].as_array().into_iter().flatten() {
            if n["deleted"] == true {
                continue;
            }
            out.push(Line {
                kind: "note",
                id: st(&n["id"]),
                at: st(&n["createdAt"]),
                title: first([st(&n["summary"]), "Note".into()]),
                detail: st(&n["bodyText"]),
                status: String::new(),
                by: st(&n["createdBy"]),
                link: link("manual-logs"),
            });
        }
        for m in meetings::gather(records, org, Some(&l.id)).await? {
            out.push(Line {
                kind: "meeting",
                id: st(&m["id"]),
                at: meetings::when(&m),
                title: first([st(&m["title"]), "Meeting".into()]),
                detail: st(&m["notes"]["summary"]),
                status: st(&m["status"]),
                by: st(&m["askedBy"]),
                link: first([st(&m["url"]), link("meetings")]),
            });
        }
        let q = campaigns::CampaignQuery {
            page_size: 50,
            ..Default::default()
        };
        let sent = campaigns::of_lead(records, org, &l.id, &q).await?;
        for c in sent["items"].as_array().into_iter().flatten() {
            out.push(Line {
                kind: "campaign",
                id: format!("{}:{}", l.id, st(&c["id"])),
                at: st(&c["lastAt"]),
                title: format!("Campaign: {}", st(&c["name"])),
                detail: String::new(),
                status: first([st(&c["outcome"]), st(&c["events"][0]["event"])]),
                by: String::new(),
                link: link("campaigns"),
            });
        }
    }
    for r in pointing(records, org, reminders::MODULE, "lead", &ids(leads)).await? {
        out.push(Line {
            kind: "reminder",
            id: r.id.clone(),
            at: text(&r.values, "dueAt").unwrap_or_default(),
            title: text(&r.values, "title").unwrap_or_default(),
            detail: text(&r.values, "notes").unwrap_or_default(),
            status: text(&r.values, "status").unwrap_or_default(),
            by: first([
                text(&r.values, "assignedTo").unwrap_or_default(),
                r.created_by,
            ]),
            link: "/reminders".into(),
        });
    }
    Ok(())
}

async fn read(records: &Records, name: &str, by: Document, sort: &str) -> ApiResult<Vec<Document>> {
    let list = store::coll(&records.db, name)
        .find(by)
        .sort(doc! { sort: -1 })
        .limit(EACH)
        .await?;
    Ok(list.try_collect().await?)
}

/// What is kept by email address: the log of emails and calls, website forms, tickets and website chats.
async fn of_people(records: &Records, org: &str, k: &Known, out: &mut Vec<Line>) -> ApiResult<()> {
    let people: Vec<String> = emails(&k.record, &k.contacts).into_iter().collect();
    let mut contacts = ids(&k.contacts);
    contacts.push(&k.record.id);
    let by = doc! { "org": org, "$or": [
        { "lead": { "$in": ids(&k.leads) } }, { "contact": { "$in": contacts } },
        { "contactValue": { "$in": &people } },
    ] };
    for d in read(records, comms::COMMS, by, "createdAt").await? {
        let email = s(&d, "type") == "EMAIL";
        let inbound = s(&d, "direction") == "INBOUND";
        let who = first([s(&d, "contactName"), s(&d, "contactValue")]);
        let title = match (email, inbound) {
            (true, _) => first([s(&d, "subject"), "Email".into()]),
            (false, true) => format!("Call from {who}"),
            (false, false) => format!("Call to {who}"),
        };
        let summary = d
            .get_document("summary")
            .ok()
            .and_then(|x| x.get_str("summary").ok())
            .unwrap_or_default()
            .to_owned();
        let lead = s(&d, "lead");
        out.push(Line {
            kind: if email { "email" } else { "call" },
            id: s(&d, "_id"),
            at: st(&iso(&d, "createdAt")),
            title,
            detail: if email { s(&d, "body") } else { summary },
            status: s(&d, "status").to_lowercase(),
            by: if inbound { who } else { s(&d, "createdBy") },
            link: if lead.is_empty() {
                String::new()
            } else {
                format!("/leads/{lead}?selectedtab=communications")
            },
        });
    }
    if people.is_empty() {
        return Ok(());
    }
    let mine = doc! { "org": org, "email": { "$in": people } };
    for d in read(records, social::RESPONSES, mine.clone(), "receivedAt").await? {
        out.push(Line {
            kind: "form",
            id: s(&d, "source"),
            at: st(&iso(&d, "receivedAt")),
            title: first([s(&d, "subject"), "Website form".into()]),
            detail: s(&d, "message"),
            status: s(&d, "status"),
            by: first([s(&d, "name"), s(&d, "email")]),
            link: String::new(),
        });
    }
    for d in read(records, visits::COPIES, mine.clone(), "startsAt").await? {
        out.push(Line {
            kind: "meeting",
            id: s(&d, "_id"),
            at: s(&d, "startsAt"),
            title: format!("Booking {} {}", s(&d, "number"), s(&d, "what")),
            detail: s(&d, "resultNote"),
            status: first([s(&d, "result"), s(&d, "status")]),
            by: first([s(&d, "name"), s(&d, "email")]),
            link: String::new(),
        });
    }
    let support = portal_engine::config::portal_url("support");
    for d in read(records, TOUCHES, mine, "at").await? {
        let ticket = s(&d, "kind") == "ticket";
        let section = if ticket { "tickets" } else { "live-chat" };
        out.push(Line {
            kind: if ticket { "ticket" } else { "chat" },
            id: s(&d, "source"),
            at: s(&d, "at"),
            title: s(&d, "title"),
            detail: s(&d, "detail"),
            status: s(&d, "status"),
            by: s(&d, "email"),
            link: format!("{support}/o/{org}/{section}"),
        });
    }
    Ok(())
}

pub async fn view(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    viewer: &notes::Author,
) -> ApiResult<Value> {
    let mut k = known(records, org, module, id).await?;
    let mut lines = Vec::new();
    let acts = activities(records, org, &k).await?;
    for a in &acts {
        let get = |key: &str| text(&a.values, key).unwrap_or_default();
        let kind = match get("kind").as_str() {
            "note" => "note",
            "call" => "call",
            "meeting" => "meeting",
            _ => "task",
        };
        lines.push(Line {
            kind,
            id: a.id.clone(),
            at: first([get("dueAt"), a.created_at.clone()]),
            title: get("title"),
            detail: get("notes"),
            status: get("status"),
            by: first([get("assignedTo"), a.created_by.clone()]),
            link: String::new(),
        });
    }
    if module != DEALS {
        for d in &k.deals {
            let name = text(&d.values, "name").unwrap_or_default();
            lines.push(Line {
                kind: "deal",
                id: d.id.clone(),
                at: d.created_at.clone(),
                title: format!("Deal: {name}"),
                detail: money(&d.values["value"]),
                status: text(&d.values, "stage").unwrap_or_default(),
                by: d.created_by.clone(),
                link: format!("/deals/{}", d.id),
            });
        }
    }
    of_leads(records, org, &k.leads, viewer, &mut lines).await?;
    of_people(records, org, &k, &mut lines).await?;
    lines.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
    let total = lines.len();
    let sum = |won: bool| -> f64 {
        k.deals
            .iter()
            .filter(|d| {
                let stage = text(&d.values, "stage").unwrap_or_default();
                if won {
                    stage == "won"
                } else {
                    stage != "won" && stage != "lost"
                }
            })
            .filter_map(|d| d.values.get("value").and_then(Value::as_f64))
            .sum()
    };
    let (open, won) = (sum(false), sum(true));
    let mut one = [k.record];
    records
        .with_refs(org, records.module(module)?, &mut one)
        .await?;
    for (m, list) in [(CONTACTS, &mut k.contacts), (DEALS, &mut k.deals)] {
        records.with_refs(org, records.module(m)?, list).await?;
    }
    let leads: Vec<Value> = k
        .leads
        .iter()
        .map(|l| json!({ "id": l.id, "name": text(&l.values, "name"), "stage": text(&l.values, "stage") }))
        .collect();
    Ok(json!({
        "record": one[0].json(), "companies": k.companies, "contacts": k.contacts, "deals": k.deals, "leads": leads,
        "activities": acts, "totals": { "open": open, "won": won, "timeline": total },
        "timeline": lines.iter().take(MOST).map(Line::json).collect::<Vec<_>>(),
    }))
}

pub fn router() -> Router<AppState> {
    let mut r = Router::new();
    for module in [COMPANIES, CONTACTS, DEALS] {
        r = r.route(
            &format!("/o/{{org}}/crm/{module}/{{id}}/page"),
            get(
                move |State(state): State<AppState>,
                      headers: HeaderMap,
                      Path((org, id)): Path<(String, String)>| async move {
                    let (user, access) = state.org(&headers, &org).await?;
                    let viewer = notes::Author {
                        manager: user.admin || matches!(access.role.as_str(), "owner" | "admin"),
                        name: user.name,
                        email: user.email,
                    };
                    view(&state.records, &org, module, &id, &viewer)
                        .await
                        .map(Json)
                },
            ),
        );
    }
    r
}
