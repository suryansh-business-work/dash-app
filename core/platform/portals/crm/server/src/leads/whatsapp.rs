//! WhatsApp with one lead. People write to the organization's WhatsApp number; Integrations tells the CRM
//! (`integrations.inbound-messages.created`) and the message lands on every lead with that number. What the team writes
//! goes out as a `broadcast-messages` record (Communications sends it, and the status comes back the way it does for
//! every message). WhatsApp's own rules hold: free text only within 24 hours of the lead's last message, otherwise an
//! approved template; nobody who said STOP, or who asked not to be contacted, is written to.
//!
//! The approved templates are the CRM's copy of `integrations.templates.*`; while it has none, a template is taken as
//! typed and Integrations refuses what the provider would.

use super::social::{digits, phone_tail, vs};
use super::{chats, conversations, model, service};
use crate::rules::text;
use crate::store;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::IndexModel;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::live::Audience;
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub const MESSAGES: &str = "crm_wa_messages";
const TEMPLATES: &str = "crm_wa_templates";
pub const EVENT: &str = "integrations.inbound-messages.created";
pub const TEMPLATE_EVENTS: &str = "integrations.templates.*";
/// Free text may follow the lead's last message for this long.
pub const WINDOW_MS: i64 = 24 * 60 * 60 * 1000;
const TEXT_MAX: usize = 1000;
const VALUES_MAX: usize = 20;
const STOP: [&str; 4] = ["stop", "unsubscribe", "cancel", "end"];
const START: [&str; 2] = ["start", "unstop"];

pub async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    store::coll(db, MESSAGES)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "org": 1, "lead": 1, "atMs": 1 })
                .build(),
        )
        .await?;
    store::coll(db, TEMPLATES)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "org": 1, "name": 1 })
                .build(),
        )
        .await?;
    Ok(())
}

fn now_ms() -> i64 {
    DateTime::now().timestamp_millis()
}

fn stored(d: &Document, key: &str) -> String {
    d.get_str(key).unwrap_or_default().to_owned()
}

fn ms_of(at: &str) -> i64 {
    DateTime::parse_rfc3339_str(at).map_or_else(|_| now_ms(), DateTime::timestamp_millis)
}

fn invalid(field: &str, why: &str) -> ApiError {
    service::invalid(BTreeMap::from([(field.to_owned(), why.to_owned())]))
}

async fn changed(records: &Records, org: &str, lead: &str) {
    records
        .live()
        .publish(
            org,
            "whatsapp",
            json!({ "lead": lead }),
            Audience::everyone(),
        )
        .await;
}

/// What Integrations tells: a message to the number, and the provider's templates.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    if ev.kind == EVENT {
        return heard(records, ev).await.map_err(|e| e.message);
    }
    if let Some(what) = ev.kind.strip_prefix("integrations.templates.") {
        return keep_template(records, ev, what == "deleted")
            .await
            .map_err(|e| e.to_string());
    }
    Ok(())
}

async fn keep_template(
    records: &Records,
    ev: &Envelope,
    gone: bool,
) -> Result<(), mongodb::error::Error> {
    let Some(id) = ev.data.get("id").and_then(Value::as_str) else {
        return Ok(());
    };
    let key = doc! { "_id": format!("{}:{id}", ev.org_id) };
    let c = store::coll(&records.db, TEMPLATES);
    if gone {
        c.delete_one(key).await?;
        return Ok(());
    }
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let names: Vec<String> = v
        .get("variableNames")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|n| n.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let set = doc! {
        "org": &ev.org_id, "name": vs(v, "name"), "language": vs(v, "language"), "status": vs(v, "status"),
        "category": vs(v, "category"), "body": vs(v, "body"), "header": vs(v, "header"),
        "variables": v.get("variables").and_then(Value::as_i64).unwrap_or(0), "variableNames": names,
    };
    c.update_one(key, doc! { "$set": set }).upsert(true).await?;
    Ok(())
}

/// Puts the message on every lead that has the sender's number.
async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let org = &ev.org_id;
    let Some(tail) = phone_tail(&vs(v, "from")) else {
        return Ok(());
    };
    let id = ev.data["id"].as_str().unwrap_or(&ev.id);
    let at = vs(v, "at");
    for lead in chats::leads_with_phone(records, org, &tail).await? {
        let key = doc! { "_id": format!("{org}:{id}:{}", lead.id) };
        let set = doc! {
            "org": org, "lead": &lead.id, "tail": &tail, "direction": "IN", "from": vs(v, "from"), "name": vs(v, "name"),
            "kind": vs(v, "kind"), "text": vs(v, "text"), "mediaUrl": vs(v, "mediaUrl"), "mediaType": vs(v, "mediaType"),
            "at": &at, "atMs": ms_of(&at),
        };
        let first = store::coll(&records.db, MESSAGES)
            .update_one(key, doc! { "$setOnInsert": set })
            .upsert(true)
            .await?
            .upserted_id
            .is_some();
        if first {
            changed(records, org, &lead.id).await;
        }
    }
    Ok(())
}

/// The numbers of a lead's contacts that take WhatsApp, each once (a WhatsApp number first, else the phone).
fn numbers_of(values: &Map<String, Value>) -> Vec<Value> {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for c in model::contacts_of(values) {
        let number = if c.whatsapp.trim().is_empty() {
            c.phone.trim()
        } else {
            c.whatsapp.trim()
        };
        let Some(tail) = phone_tail(number) else {
            continue;
        };
        if seen.contains(&tail) {
            continue;
        }
        seen.push(tail.clone());
        out.push(json!({ "number": number, "tail": tail, "name": c.name }));
    }
    out
}

struct Chat {
    messages: Vec<Value>,
    /// The last message each number sent, in milliseconds.
    heard: BTreeMap<String, i64>,
    opted_out: BTreeMap<String, bool>,
}

async fn chat_of(records: &Records, org: &str, lead: &str) -> ApiResult<Chat> {
    let inbound: Vec<Document> = store::coll(&records.db, MESSAGES)
        .find(doc! { "org": org, "lead": lead })
        .sort(doc! { "atMs": 1 })
        .limit(500)
        .await?
        .try_collect()
        .await?;
    let mut rows: Vec<(i64, Value)> = Vec::new();
    let (mut heard, mut opted_out) = (BTreeMap::new(), BTreeMap::new());
    for d in &inbound {
        let (at, tail) = (d.get_i64("atMs").unwrap_or_default(), stored(d, "tail"));
        let said = stored(d, "text").trim().to_lowercase();
        if STOP.contains(&said.as_str()) {
            opted_out.insert(tail.clone(), true);
        } else if START.contains(&said.as_str()) {
            opted_out.insert(tail.clone(), false);
        }
        heard.insert(tail.clone(), at);
        rows.push((
            at,
            json!({ "id": stored(d, "_id"), "direction": "IN", "number": stored(d, "from"), "tail": tail, "text": stored(d, "text"),
                "kind": stored(d, "kind"), "mediaUrl": stored(d, "mediaUrl"), "mediaType": stored(d, "mediaType"), "at": stored(d, "at"), "name": stored(d, "name") }),
        ));
    }
    let by_lead = Map::from_iter([
        ("lead".to_owned(), json!(lead)),
        ("channel".to_owned(), json!("whatsapp")),
    ]);
    for m in records.all(org, "broadcast-messages", &by_lead).await? {
        let number = text(&m.values, "recipient").unwrap_or_default();
        let at = ms_of(&m.created_at);
        rows.push((
            at,
            json!({ "id": m.id, "direction": "OUT", "number": number, "tail": phone_tail(&number), "text": text(&m.values, "body").unwrap_or_default(),
                "template": text(&m.values, "template"), "status": text(&m.values, "status").unwrap_or_default(),
                "error": text(&m.values, "error"), "mediaUrl": text(&m.values, "mediaUrl"), "at": m.created_at, "by": m.created_by }),
        ));
    }
    rows.sort_by_key(|(at, _)| *at);
    Ok(Chat {
        messages: rows.into_iter().map(|(_, v)| v).collect(),
        heard,
        opted_out,
    })
}

/// The chat as text, oldest first, for the AI.
pub async fn talk(records: &Records, org: &str, lead: &str) -> ApiResult<String> {
    let chat = chat_of(records, org, lead).await?;
    let lines = chat.messages.iter().filter_map(|m| {
        let who = if m["direction"] == "IN" {
            "Lead"
        } else {
            "Team"
        };
        let said = m["text"].as_str().filter(|t| !t.is_empty())?;
        Some(format!("{who}: {said}"))
    });
    Ok(lines.collect::<Vec<_>>().join("\n"))
}

/// The approved templates the CRM knows, by name.
async fn templates(records: &Records, org: &str) -> ApiResult<Vec<Document>> {
    Ok(store::coll(&records.db, TEMPLATES)
        .find(doc! { "org": org })
        .sort(doc! { "name": 1 })
        .limit(300)
        .await?
        .try_collect()
        .await?)
}

fn template_json(d: &Document) -> Value {
    json!({ "name": stored(d, "name"), "language": stored(d, "language"), "status": stored(d, "status"), "category": stored(d, "category"),
        "body": stored(d, "body"), "variables": d.get_i64("variables").unwrap_or(0), "variableNames": d.get_array("variableNames").map(|a| a.iter().filter_map(|b| b.as_str().map(str::to_owned)).collect::<Vec<_>>()).unwrap_or_default() })
}

/// A lead's WhatsApp chat: the numbers it can be written to (with whether the 24-hour window is open), the messages
/// oldest first, and the templates for when it is closed.
pub async fn thread(records: &Records, org: &str, lead: &str) -> ApiResult<Value> {
    let l = service::lead(records, org, lead).await?;
    let chat = chat_of(records, org, lead).await?;
    let now = now_ms();
    let numbers: Vec<Value> = numbers_of(&l.values)
        .into_iter()
        .map(|mut n| {
            let tail = n["tail"].as_str().unwrap_or_default().to_owned();
            let last = chat.heard.get(&tail).copied();
            n["lastHeardAt"] =
                json!(last.and_then(|ms| DateTime::from_millis(ms).try_to_rfc3339_string().ok()));
            n["windowOpen"] = json!(last.is_some_and(|ms| now - ms < WINDOW_MS));
            n["closesAt"] = json!(last.filter(|ms| now - ms < WINDOW_MS).and_then(|ms| {
                DateTime::from_millis(ms + WINDOW_MS)
                    .try_to_rfc3339_string()
                    .ok()
            }));
            n["optedOut"] = json!(chat.opted_out.get(&tail).copied().unwrap_or(false));
            n
        })
        .collect();
    let known = templates(records, org).await?;
    Ok(json!({
        "numbers": numbers, "messages": chat.messages,
        "doNotContact": l.values.get("doNotContact").and_then(Value::as_bool) == Some(true),
        "templates": known.iter().map(template_json).collect::<Vec<_>>(),
    }))
}

/// How many messages a lead's chat has.
pub async fn count(records: &Records, org: &str, lead: &str) -> ApiResult<u64> {
    let by_lead = Map::from_iter([
        ("lead".to_owned(), json!(lead)),
        ("channel".to_owned(), json!("whatsapp")),
    ]);
    let sent = records
        .all(org, "broadcast-messages", &by_lead)
        .await?
        .len() as u64;
    let heard = store::coll(&records.db, MESSAGES)
        .count_documents(doc! { "org": org, "lead": lead })
        .await?;
    Ok(sent + heard)
}

/// A message to write.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct SendWhatsapp {
    /// One of the lead's numbers.
    pub to: String,
    /// `text` (only within 24 hours of the lead's last message) or `template`.
    pub mode: String,
    /// The message (mode text), at most 1000 characters.
    pub text: String,
    /// The template's name (mode template).
    pub template: String,
    /// The template's language; empty takes the one it has.
    pub language: String,
    /// The values of the template's placeholders, in order.
    pub variables: Vec<String>,
    /// A picture, video or document on top of the message: an https address.
    pub media_url: String,
    /// The id of an uploaded file to send instead of a link.
    pub file: String,
}

/// `{{1}}` or `{{name}}` filled by position.
fn filled(body: &str, names: &[String], values: &[String]) -> String {
    let mut out = body.to_owned();
    for (i, v) in values.iter().enumerate() {
        let number = format!("{{{{{}}}}}", i + 1);
        out = out.replace(&number, v);
        if let Some(n) = names.get(i) {
            out = out.replace(&format!("{{{{{n}}}}}"), v);
        }
    }
    out
}

/// Writes to a lead's number through the outbox (Communications sends it), after WhatsApp's rules.
pub async fn send(
    records: &Records,
    org: &str,
    lead: &str,
    input: &SendWhatsapp,
    by: &str,
) -> ApiResult<Value> {
    let l = service::lead(records, org, lead).await?;
    if l.values.get("doNotContact").and_then(Value::as_bool) == Some(true) {
        return Err(ApiError::bad_request(
            "This lead asked not to be contacted.",
        ));
    }
    let to = input.to.trim();
    let Some(tail) = phone_tail(to) else {
        return Err(invalid("to", "Pick one of the lead's numbers."));
    };
    let Some(number) = numbers_of(&l.values)
        .into_iter()
        .find(|n| n["tail"] == json!(tail))
    else {
        return Err(invalid("to", "Pick one of the lead's numbers."));
    };
    let chat = chat_of(records, org, lead).await?;
    if chat.opted_out.get(&tail).copied().unwrap_or(false) {
        return Err(ApiError::bad_request(
            "This person wrote STOP. Nothing can be sent until they write START.",
        ));
    }
    let mut values = Map::new();
    let body = match input.mode.as_str() {
        "text" | "" => {
            let body = input.text.trim();
            if body.is_empty() {
                return Err(invalid("text", "Write the message."));
            }
            if body.chars().count() > TEXT_MAX {
                return Err(invalid("text", "Keep the message under 1000 characters."));
            }
            if !chat
                .heard
                .get(&tail)
                .is_some_and(|ms| now_ms() - ms < WINDOW_MS)
            {
                return Err(invalid(
                    "mode",
                    "The 24-hour window is closed: this person has not written in the last 24 hours. Send an approved template.",
                ));
            }
            body.to_owned()
        }
        "template" => {
            let name = input.template.trim();
            if name.is_empty() {
                return Err(invalid("template", "Pick a template."));
            }
            let known = templates(records, org).await?;
            let found = known.iter().find(|d| {
                stored(d, "name").eq_ignore_ascii_case(name)
                    && (input.language.trim().is_empty()
                        || stored(d, "language").eq_ignore_ascii_case(input.language.trim()))
            });
            let mut shown = format!("Template: {name}");
            if let Some(d) = found {
                if stored(d, "status") != "approved" {
                    return Err(invalid(
                        "template",
                        &format!(
                            "This template is {}. Only an approved template can be sent.",
                            stored(d, "status")
                        ),
                    ));
                }
                let wants = usize::try_from(d.get_i64("variables").unwrap_or(0)).unwrap_or(0);
                if input
                    .variables
                    .iter()
                    .filter(|v| !v.trim().is_empty())
                    .count()
                    < wants
                {
                    return Err(invalid(
                        "variables",
                        &format!(
                            "This template needs {wants} value{}.",
                            if wants == 1 { "" } else { "s" }
                        ),
                    ));
                }
                let names: Vec<String> = d
                    .get_array("variableNames")
                    .map(|a| {
                        a.iter()
                            .filter_map(|b| b.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                shown = filled(&stored(d, "body"), &names, &input.variables);
                values.insert("templateLanguage".into(), json!(stored(d, "language")));
            } else if !known.is_empty() {
                return Err(invalid("template", "Pick one of the approved templates."));
            } else if !input.language.trim().is_empty() {
                values.insert("templateLanguage".into(), json!(input.language.trim()));
            }
            if input.variables.len() > VALUES_MAX
                || input.variables.iter().any(|v| v.chars().count() > 300)
            {
                return Err(invalid(
                    "variables",
                    "Use at most 20 values of 300 characters.",
                ));
            }
            // The provider knows a template by the name it was made with, whichever way it was typed.
            values.insert(
                "template".into(),
                json!(found.map_or_else(|| name.to_owned(), |d| stored(d, "name"))),
            );
            if !input.variables.is_empty() {
                values.insert(
                    "variables".into(),
                    json!(json!(input.variables).to_string()),
                );
            }
            shown
        }
        _ => return Err(invalid("mode", "Pick Text or Template.")),
    };
    let media = input.media_url.trim();
    if !media.is_empty() {
        if !media.starts_with("https://")
            || media.chars().any(char::is_whitespace)
            || media.len() > 2000
        {
            return Err(invalid(
                "mediaUrl",
                "Enter a full link starting with https://",
            ));
        }
        values.insert("mediaUrl".into(), json!(media));
    }
    if !input.file.is_empty() {
        let at = conversations::chat_file(records, org, &input.file, by).await?;
        values.insert("mediaUrl".into(), json!(at));
    }
    values.insert(
        "recipient".into(),
        json!(digits(number["number"].as_str().unwrap_or(to))),
    );
    values.insert("channel".into(), json!("whatsapp"));
    values.insert("body".into(), json!(body));
    values.insert("status".into(), json!("queued"));
    values.insert("lead".into(), json!(l.id));
    let msg: RecordView = records
        .create(org, "broadcast-messages", &values, None, &Actor::person(by))
        .await?;
    changed(records, org, lead).await;
    Ok(json!({ "ok": true, "message": format!("WhatsApp message to {to} queued."), "id": msg.id }))
}

async fn member(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let (user, _) = state.org(headers, org).await?;
    Ok(user.email)
}

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/crm/leads/{id}/whatsapp", get(read).post(write))
}

async fn read(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(thread(&state.records, &org, &id).await?))
}

async fn write(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<SendWhatsapp>,
) -> ApiResult<Json<Value>> {
    let by = member(&state, &headers, &org).await?;
    Ok(Json(send(&state.records, &org, &id, &input, &by).await?))
}
