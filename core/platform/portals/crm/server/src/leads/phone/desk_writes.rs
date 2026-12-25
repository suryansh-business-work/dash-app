//! What the phone's screens over the whole portal call: `GET lists/search|dial`, `POST leads-many[/find]`,
//! `POST leads-import`, `GET/POST leads/{id}/whatsapp`, `POST leads/{id}/pictures|survey-links`,
//! `POST leads/{id}/ai/{message}/{action}` under `crm/phone/`, and `POST/DELETE crm/ask`.

use super::lead::whatsapp_number;
use super::writes::page_of;
use super::{Page, list, s};
use crate::leads::audience::{BulkEdit, Selector};
use crate::leads::media::{self, AddMedia};
use crate::leads::reminders::ReminderInput;
use crate::leads::whatsapp::{self, SendWhatsapp};
use crate::leads::{ai, audience, desk, detail, import, reminders, service, surveys};
use crate::quality::recalc;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::kit::invalid;
use portal_engine::records::ListQuery;
use portal_engine::sheets;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

type Res = ApiResult<Json<Value>>;
/// The most leads a paste makes at once.
const IMPORT_MAX: usize = 500;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/crm/phone/{path}");
    Router::new()
        .route("/o/{org}/crm/ask", post(ask_all).delete(clear_all))
        .route(&at("lists/search"), get(search))
        .route(&at("lists/dial"), get(dial))
        .route(&at("leads-many/find"), post(find_many))
        .route(&at("leads-many"), post(change_many))
        .route(&at("leads-import"), post(paste))
        .route(&at("leads/{id}/whatsapp"), get(chat).post(answer))
        .route(&at("leads/{id}/pictures"), post(add_picture))
        .route(&at("leads/{id}/survey-links"), post(survey_link))
        .route(&at("leads/{id}/ai/{message}/{action}"), post(proposal))
}

async fn search(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let words = q.get("q").map_or("", String::as_str);
    Ok(Json(p.found(words, page_of(&q)).await?))
}

async fn dial(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let typed = q.get("q").map_or("", String::as_str);
    Ok(Json(p.dialled(typed, page_of(&q)).await?))
}

/* ------------------------------------------------- the assistant ------------------------------------------------- */

#[derive(Deserialize)]
struct Question {
    message: String,
}

async fn ask_all(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(q): Json<Question>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let found = p.records_about(&q.message).await?;
    Ok(Json(
        desk::ask(p.records, &org, &p.who.email, &q.message, &found).await?,
    ))
}

async fn clear_all(State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    Ok(Json(desk::clear(p.records, &org, &p.who.email).await?))
}

impl Page<'_> {
    /// Lines about the deals, contacts and companies the question's words are found in, as far as this person may see them.
    async fn records_about(&self, question: &str) -> ApiResult<Vec<String>> {
        let mut seen: Vec<String> = vec![];
        let mut out = vec![];
        for id in ["deals", "contacts", "companies"] {
            let Ok((m, owner)) = self.module(id).await else {
                continue;
            };
            for word in desk::words(question).into_iter().take(6) {
                let ask = ListQuery {
                    q: Some(word),
                    page: 0,
                    page_size: 10,
                    sort: None,
                    dir: None,
                    filters: vec![],
                    deleted: false,
                    owner: owner.clone(),
                    shareable: false,
                };
                let (rows, _) = self.records.list(self.org, id, &ask).await?;
                for r in rows {
                    if seen.contains(&r.id) {
                        continue;
                    }
                    let facts: Vec<String> = m
                        .fields
                        .iter()
                        .filter(|f| f.list)
                        .filter_map(|f| {
                            let said = super::lead_forms::said(r.values.get(&f.key)?);
                            (!said.is_empty()).then(|| format!("{}: {said}", f.label))
                        })
                        .collect();
                    out.push(format!("{}: {}", m.singular, facts.join("; ")));
                    seen.push(r.id);
                }
            }
        }
        out.truncate(40);
        Ok(out)
    }
}

#[derive(Deserialize)]
struct Yes {
    #[serde(rename = "do")]
    yes: bool,
}

/// Does what the assistant proposed about a lead, or leaves it out.
async fn proposal(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, message, action)): Path<(String, String, String, String)>,
    Json(Yes { yes }): Json<Yes>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let me = &p.who.email;
    let v = ai::thread(p.records, &org, &id, me).await?;
    let a = list(&v, "messages")
        .iter()
        .filter(|m| s(m, "id") == message)
        .flat_map(|m| list(m, "actions"))
        .find(|a| s(a, "id") == action && s(a, "status") == ai::PROPOSED)
        .cloned()
        .ok_or_else(|| ApiError::not_found("This proposal was dealt with already."))?;
    if yes {
        let told = &a["payload"];
        let given = |k: &str| told[k].as_str().map(str::to_owned);
        match s(&a, "type") {
            ai::EMAIL_DRAFT => {
                let mail = detail::SendEmail {
                    to: s(told, "to").to_owned(),
                    subject: s(told, "subject").to_owned(),
                    body: s(told, "body").to_owned(),
                    mode: "text".into(),
                    ..Default::default()
                };
                detail::send_email(&st, &org, &id, &mail, &p.who).await?;
            }
            kind => {
                let input = ReminderInput {
                    due_at: given("dueAt"),
                    title: given("title"),
                    notes: given("notes"),
                    status: given("status"),
                    ..Default::default()
                };
                if kind == ai::CREATE_REMINDER {
                    let input = ReminderInput {
                        lead: Some(id.clone()),
                        assigned_to: Some(me.clone()),
                        ..input
                    };
                    reminders::create(p.records, &org, &input, me).await?;
                } else {
                    reminders::update(p.records, &org, s(told, "reminderId"), &input, me).await?;
                }
            }
        }
    }
    let status = if yes { ai::DONE } else { ai::DISMISSED };
    Ok(Json(
        ai::set_action(p.records, &org, &id, me, &message, &action, status, None).await?,
    ))
}

/* ------------------------------------------------- one lead ------------------------------------------------- */

/// The chat as the phone's conversation reads it.
async fn chat(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let v = whatsapp::thread(p.records, &org, &id).await?;
    let messages: Vec<Value> = list(&v, "messages")
        .iter()
        .map(|m| {
            let ours = m["direction"] == "OUT";
            let mut body = s(m, "text").to_owned();
            for extra in [s(m, "mediaUrl"), s(m, "error")] {
                if !extra.is_empty() {
                    body = format!("{body}\n{extra}").trim().to_owned();
                }
            }
            let name = if ours { s(m, "by") } else { s(m, "name") };
            json!({
                "id": m["id"], "body": body, "at": m["at"], "mine": ours, "authorName": name,
                "role": if ours { "team" } else { "client" },
            })
        })
        .collect();
    let open = to_answer(&v).is_some();
    Ok(Json(json!({ "messages": messages, "canSend": open })))
}

/// The number a plain message may go to: one that wrote in the last 24 hours, the latest first.
fn to_answer(v: &Value) -> Option<String> {
    if v["doNotContact"] == true {
        return None;
    }
    list(v, "numbers")
        .iter()
        .filter(|n| n["windowOpen"] == true && n["optedOut"] != true)
        .max_by_key(|n| s(n, "lastHeardAt"))
        .map(|n| s(n, "number").to_owned())
}

#[derive(Deserialize)]
struct Said {
    body: String,
}

async fn answer(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<Said>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let v = whatsapp::thread(p.records, &org, &id).await?;
    let to = to_answer(&v).ok_or_else(|| {
        ApiError::bad_request("They have not written in the last 24 hours. Send a template.")
    })?;
    let message = SendWhatsapp {
        to,
        mode: "text".into(),
        text: b.body,
        ..Default::default()
    };
    Ok(Json(
        whatsapp::send(p.records, &org, &id, &message, &p.who.email).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Picture {
    /// What the camera's upload answered: `{ id, name, … }`; empty text before a picture was taken.
    photo: Value,
    group: String,
    name: String,
}

async fn add_picture(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<Picture>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let file = s(&b.photo, "id");
    if file.is_empty() {
        return Err(invalid("fileId", "Take a picture first"));
    }
    let add = AddMedia {
        lead: id,
        group: b.group,
        file_id: Some(file.to_owned()),
        url: None,
        name: Some(b.name).filter(|n| !n.trim().is_empty()),
    };
    Ok(Json(media::add(p.records, &org, &add, &p.who.email).await?))
}

#[derive(Deserialize)]
struct Survey {
    survey: String,
}

/// A link to the survey for this lead, and the WhatsApp message that takes it there.
async fn survey_link(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<Survey>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let lead = service::lead(p.records, &org, &id).await?;
    let mut made = surveys::create_link(p.records, &org, &id, &b.survey, &p.who.email).await?;
    let to = crate::leads::model::contacts_of(&lead.values)
        .into_iter()
        .map(|c| {
            if c.whatsapp.is_empty() {
                c.phone
            } else {
                c.whatsapp
            }
        })
        .find(|n| !n.is_empty())
        .map(|n| whatsapp_number(&n))
        .unwrap_or_default();
    let said = format!("{}: {}", s(&made["entry"], "surveyTitle"), s(&made, "url"));
    let share = url::Url::parse_with_params(&format!("https://wa.me/{to}"), [("text", said)])
        .map_err(|e| ApiError::internal(&e))?;
    made["whatsapp"] = json!(share.as_str());
    Ok(Json(made))
}

/* ------------------------------------------------- many leads ------------------------------------------------- */

#[derive(Deserialize)]
struct Find {
    q: String,
}

/// The screen with the leads the words are in.
async fn find_many(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Find>,
) -> Res {
    Page::of(&st, &h, &org).await?;
    let words: String = b.q.split(['/', '?', '#']).collect::<Vec<_>>().join(" ");
    let words = words.trim();
    Ok(Json(
        json!({ "route": format!("leads-many/{words}").trim_end_matches('/') }),
    ))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Many {
    /// Lead id: ticked or not.
    ids: HashMap<String, bool>,
    assignee: String,
    priority: String,
    add_tags: String,
    remove_tags: String,
    /// "yes" recalculates the quality score.
    score: String,
}

fn tags(t: &str) -> Vec<String> {
    t.split(',')
        .map(|x| x.trim().to_owned())
        .filter(|x| !x.is_empty())
        .collect()
}

async fn change_many(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Many>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let me = &p.who.email;
    let mut ids: Vec<String> = b
        .ids
        .into_iter()
        .filter(|(_, on)| *on)
        .map(|(id, _)| id)
        .collect();
    ids.sort();
    if ids.is_empty() {
        return Err(ApiError::bad_request("Tick a lead first."));
    }
    let edit = BulkEdit {
        add_tags: tags(&b.add_tags),
        remove_tags: tags(&b.remove_tags),
        ..Default::default()
    };
    let mut patch = Map::new();
    for (k, v) in [("assignee", &b.assignee), ("priority", &b.priority)] {
        if !v.is_empty() {
            patch.insert(k.into(), json!(v));
        }
    }
    let tagged = !edit.add_tags.is_empty() || !edit.remove_tags.is_empty();
    if patch.is_empty() && !tagged && b.score != "yes" {
        return Err(ApiError::bad_request("Pick what to change."));
    }
    let mut failed = vec![];
    if !patch.is_empty() {
        for id in &ids {
            if let Err(e) = service::update(p.records, &org, id, &patch, None, me).await {
                failed.push(e.message);
            }
        }
    }
    if tagged {
        let ticked = Selector {
            ids: ids.clone(),
            ..Default::default()
        };
        audience::bulk_edit(p.records, &org, &ticked, &edit, me).await?;
    }
    if b.score == "yes" {
        let these = recalc::Params {
            ids: ids.clone(),
            ..Default::default()
        };
        recalc::start(p.records, &org, me, these, "Recalculate the ticked leads").await?;
    }
    let done = ids.len() - failed.len();
    let mut said = format!(
        "{done} {} changed",
        if done == 1 { "lead" } else { "leads" }
    );
    if let Some(why) = failed.first() {
        said = format!("{said}, {} not: {why}", failed.len());
    }
    Ok(Json(
        json!({ "changed": done, "failed": failed.len(), "said": said }),
    ))
}

#[derive(Deserialize)]
struct Paste {
    text: String,
}

/// Rows copied from a sheet or a CSV file with their headings; None when the first line names no lead's name.
fn table_of(t: &str) -> Option<Vec<Map<String, Value>>> {
    let sheet = sheets::read(t.trim_start().as_bytes(), "pasted.csv").ok()?;
    let map = import::auto_map(&sheet.headers);
    if !map.values().any(|k| k == "name") {
        return None;
    }
    let rows = sheet.rows.iter().map(|r| {
        sheet
            .headers
            .iter()
            .zip(r)
            .filter_map(|(head, cell)| Some((map.get(head)?.clone(), json!(cell))))
            .collect::<Map<String, Value>>()
    });
    Some(rows.filter(|r| r.values().any(|v| v != "")).collect())
}

async fn paste(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Paste>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let me = &p.who.email;
    let rows = match table_of(&b.text) {
        Some(rows) => rows,
        None => {
            let found = import::parse(p.records, &org, &b.text, me).await?;
            list(&found, "records")
                .iter()
                .filter_map(|r| r.as_object().cloned())
                .collect()
        }
    };
    if rows.is_empty() {
        return Err(invalid("text", "No lead was found in this text."));
    }
    if rows.len() > IMPORT_MAX {
        let why = format!("Paste at most {IMPORT_MAX} rows; import a longer file on the web.");
        return Err(invalid("text", &why));
    }
    let mut v = import::import(p.records, &org, &rows, 1, import::Mode::Both, me).await?;
    let n = |k: &str| v[k].as_u64().unwrap_or(0);
    let mut said = format!("{} added, {} filled in", n("inserted"), n("updated"));
    if n("failed") > 0 {
        let first = &v["errors"][0];
        said = format!(
            "{said}, {} not. Row {}: {}",
            n("failed"),
            first["row"],
            s(first, "message")
        );
    }
    if n("inserted") + n("updated") == 0 {
        return Err(invalid("text", &said));
    }
    v["said"] = json!(said);
    Ok(Json(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_rows_are_read_by_their_headings() {
        let rows = table_of("Name\tPhone\tCity\nBlue Cafe\t98765 43210\tLucknow\n\t\t\n").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (&rows[0]["name"], &rows[0]["city"]),
            (&json!("Blue Cafe"), &json!("Lucknow"))
        );
        assert_eq!(
            table_of("name,city\n\"Cafe, Blue\",Pune").unwrap()[0]["name"],
            "Cafe, Blue"
        );
        // No heading a lead's name goes by, or no table at all.
        assert!(table_of("Blue Cafe, Lucknow, 98765 43210").is_none());
        assert!(table_of("met Asha of Blue Cafe").is_none());
        assert_eq!(tags(" tea, ,milk "), ["tea", "milk"]);
    }
}
