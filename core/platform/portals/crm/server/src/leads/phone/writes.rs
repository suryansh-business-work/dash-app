//! What the phone's forms and lists call: the web's own functions behind a flat form of texts.
//!
//! Under `/api/o/{org}/crm/phone/`: `GET lists/leads`, `GET lists/records/{module}`, `POST leads`, `PUT leads/{id}`,
//! `POST leads/{id}/notes`, `PUT leads/{id}/notes/{note}`, `POST leads/{id}/calls`, `POST leads/{id}/note-taker`,
//! `POST reminders`, `PUT reminders/{id}`.

use super::{Page, desk_writes, joined, s, stage_tone};
use crate::leads::calling::{self, DeviceCall};
use crate::leads::detail::text_to_html;
use crate::leads::meetings::{self, NoteTaker};
use crate::leads::model::contacts_of;
use crate::leads::notes::{self, NoteInput};
use crate::leads::reminders::{self, ReminderInput};
use crate::leads::table::{self, Filter};
use crate::leads::{service, settings};
use crate::rules::{CustomField, text as value};
use crate::store;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use dashapp_sdui::{Action, Badge, ListItem, list_page};
use portal_engine::calendar::{add_days, day_label};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::kit::invalid;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

type Res = ApiResult<Json<Value>>;
type Texts = HashMap<String, String>;

pub fn router() -> Router<AppState> {
    let at = |path: &str| format!("/o/{{org}}/crm/phone/{path}");
    Router::new()
        .route(&at("lists/leads"), get(leads))
        .route(&at("lists/records/{module}"), get(records))
        .route(&at("leads"), post(add_lead))
        .route(&at("leads/{id}"), put(change_lead))
        .route(&at("leads/{id}/notes"), post(add_note))
        .route(&at("leads/{id}/notes/{note}"), put(change_note))
        .route(&at("leads/{id}/calls"), post(add_call))
        .route(&at("leads/{id}/note-taker"), post(note_taker))
        .merge(desk_writes::router())
        .route(&at("reminders"), post(add_reminder))
        .route(&at("reminders/{id}"), put(change_reminder))
}

pub fn page_of(q: &Texts) -> u64 {
    q.get("page").and_then(|p| p.parse().ok()).unwrap_or(0)
}

async fn records(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, module)): Path<(String, String)>,
    Query(q): Query<Texts>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let words = q.get("q").map_or("", String::as_str);
    Ok(Json(p.record_rows(&module, words, page_of(&q)).await?))
}

async fn leads(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Texts>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let now = p.clock.now().await?;
    let is = |field: &str, op: &str, value: &str| Filter {
        field: field.into(),
        op: op.into(),
        value: Some(value.into()),
        values: None,
    };
    let given = |k: &str| q.get(k).map_or("", String::as_str);
    let mut filters = vec![
        is("pipelineStage", "eq", given("stage")),
        is("priority", "eq", given("priority")),
        is("leadType", "eq", given("type")),
        is("leadSource", "eq", given("source")),
        is("assignee", "eq", given("owner")),
    ];
    match given("score") {
        "" => {}
        "none" => filters.push(is("score", "empty", "")),
        "low" => filters.push(is("score", "lte", "48.99")),
        least => filters.push(is("score", "gte", least)),
    }
    if let Ok(days) = given("added").parse::<i64>() {
        // The day begins when it does for the organization, and records are stamped in UTC.
        let day = add_days(&now[..10], 1 - days.clamp(1, 366));
        if let Some(since) = p.clock.at(&day, "00:00").await? {
            filters.push(is("createdAt", "gte", &since));
        }
    }
    match given("show") {
        "mine" => filters.push(is("assignee", "eq", &p.who.email)),
        "late" => filters.push(is("nextFollowUp", "lte", &now[..10])),
        "free" => filters.push(is("assignee", "empty", "")),
        _ => {}
    }
    let page = page_of(&q);
    let ask = table::Query {
        q: given("q").to_owned(),
        page: usize::try_from(page).unwrap_or(0) + 1,
        page_size: 25,
        filters,
        ..Default::default()
    };
    let found = service::table(p.records, &org, &ask, None).await?;
    let pipelines = store::pipelines_of(&p.records.db, &org).await?;
    let items = super::list(&found, "items")
        .iter()
        .map(|r| {
            let v = &r["values"];
            let stage = pipelines
                .of(s(v, "leadType"))
                .iter()
                .find(|x| x.key == s(v, "pipelineStage"));
            let next = s(v, "nextFollowUp");
            let mut meta = vec![s(r, "assigneeName").to_owned()];
            if !next.is_empty() {
                let word = if next < &now[..10] {
                    "Late since"
                } else {
                    "Follow-up"
                };
                meta.push(format!("{word} {}", day_label(next)));
            }
            meta.retain(|x| !x.is_empty());
            ListItem {
                id: s(r, "id").to_owned(),
                title: s(v, "name").to_owned(),
                subtitle: Some(joined([s(v, "company"), s(v, "category"), s(v, "city")]))
                    .filter(|x| !x.is_empty()),
                meta,
                badge: stage.map(|x| Badge::new(&x.name, stage_tone(&x.tone))),
                on_click: vec![Action::navigate(format!("lead/{}", s(r, "id")))],
                ..Default::default()
            }
        })
        .collect();
    Ok(Json(list_page(
        items,
        found["total"].as_u64().unwrap_or(0),
        page,
        25,
    )))
}

/// A lead as the phone's form sends it: texts, with the first contact's fields beside the lead's.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct LeadForm {
    name: String,
    company: String,
    lead_type: String,
    category: String,
    contact_name: String,
    phone: String,
    whatsapp: String,
    email: String,
    website: String,
    city: String,
    area: String,
    priority: String,
    lead_source: String,
    assignee: String,
    next_follow_up: String,
    value: String,
    notes: String,
    /// "yes" or "no"; left out when nothing is said about it.
    do_not_contact: Option<String>,
    /// The organization's own fields by key.
    custom: Map<String, Value>,
    version: Option<i64>,
}

/// An own field's text as the value the lead keeps; null when nothing was typed.
fn own_value(f: &CustomField, raw: &Value) -> Value {
    let t = raw.as_str().unwrap_or_default().trim();
    match f.kind.as_str() {
        _ if t.is_empty() => Value::Null,
        // What is no number stays text, which the lead's own check refuses with the field's name.
        "number" => t
            .replace(',', "")
            .parse::<f64>()
            .map_or_else(|_| json!(t), |n| json!(n)),
        "boolean" => json!(t == "true"),
        "select" if f.multi => {
            let picked = t.split(',').map(str::trim).filter(|x| !x.is_empty());
            // People type the names they see.
            let known = |x: &str| {
                f.options
                    .iter()
                    .find(|o| o.value == x || o.label.eq_ignore_ascii_case(x))
                    .map_or_else(|| x.to_owned(), |o| o.value.clone())
            };
            json!(picked.map(known).collect::<Vec<_>>())
        }
        _ => json!(t),
    }
}

impl LeadForm {
    /// What changes on the lead: its other contacts, the details the form does not show and its status stay.
    fn values(
        &self,
        was: &Map<String, Value>,
        fields: &[CustomField],
    ) -> ApiResult<Map<String, Value>> {
        if self.category.trim().is_empty() {
            return Err(invalid("category", "Category is required"));
        }
        let amount = match self.value.trim().replace(',', "") {
            t if t.is_empty() => Value::Null,
            t => match t.parse::<f64>() {
                Ok(n) => json!(n),
                Err(_) => return Err(invalid("value", "Enter a number")),
            },
        };
        let mut contacts = contacts_of(was);
        if contacts.is_empty() {
            contacts.push(Default::default());
        }
        contacts[0].name.clone_from(&self.contact_name);
        contacts[0].phone.clone_from(&self.phone);
        contacts[0].whatsapp.clone_from(&self.whatsapp);
        contacts[0].email.clone_from(&self.email);
        let own: Map<String, Value> = fields
            .iter()
            .filter(|f| f.active)
            .filter(|f| f.lead_types.is_empty() || f.lead_types.contains(&self.lead_type))
            .filter_map(|f| Some((f.key.clone(), own_value(f, self.custom.get(&f.key)?))))
            .collect();
        let values = json!({
            "name": self.name, "company": self.company, "leadType": self.lead_type, "category": self.category,
            "contacts": contacts, "website": self.website, "city": self.city, "area": self.area,
            "priority": self.priority, "leadSource": self.lead_source, "assignee": self.assignee,
            "nextFollowUp": self.next_follow_up, "value": amount, "notes": self.notes, "customValues": own,
        });
        let Value::Object(mut values) = values else {
            return Ok(Map::new());
        };
        if let Some(asked) = &self.do_not_contact {
            values.insert("doNotContact".into(), json!(asked == "yes"));
        }
        Ok(values)
    }
}

async fn add_lead(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(form): Json<LeadForm>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let p = Page::of(&st, &h, &org).await?;
    let (fields, _) = settings::fields(p.records, &org).await?;
    let values = form.values(&Map::new(), &fields)?;
    let lead = service::create(p.records, &org, &values, &p.who.email).await?;
    let answer = json!({ "id": lead.id, "route": format!("lead/{}", lead.id) });
    Ok((StatusCode::CREATED, Json(answer)))
}

async fn change_lead(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(form): Json<LeadForm>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let (fields, _) = settings::fields(p.records, &org).await?;
    let was = service::lead(p.records, &org, &id).await?;
    let values = form.values(&was.values, &fields)?;
    let lead = service::update(p.records, &org, &id, &values, form.version, &p.who.email).await?;
    Ok(Json(json!({ "id": lead.id, "version": lead.version })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NoteForm {
    summary: String,
    body: String,
}

impl NoteForm {
    fn note(&self) -> NoteInput {
        let body = self.body.trim();
        NoteInput {
            summary: self.summary.clone(),
            body_html: if body.is_empty() {
                String::new()
            } else {
                format!("<p>{}</p>", text_to_html(body))
            },
            body_text: body.to_owned(),
        }
    }
}

async fn add_note(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(form): Json<NoteForm>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let note = notes::create(p.records, &org, &id, &form.note(), &p.who).await?;
    Ok(Json(note))
}

async fn change_note(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id, note)): Path<(String, String, String)>,
    Json(form): Json<NoteForm>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let note = notes::update(p.records, &org, &id, &note, &form.note(), &p.who).await?;
    Ok(Json(note))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct CallForm {
    number: String,
    direction: String,
    outcome: String,
    minutes: String,
    note: String,
    client_call_id: String,
    /// The stage the lead moves to; empty leaves it where it is.
    stage: String,
    /// What to be reminded of; empty makes no reminder.
    todo: String,
    day: String,
    time: String,
}

async fn add_call(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(form): Json<CallForm>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let minutes = match form.minutes.trim() {
        "" => 0.0,
        t => t
            .parse::<f64>()
            .ok()
            .filter(|n| (0.0..=1440.0).contains(n))
            .ok_or_else(|| invalid("durationSeconds", "Enter the minutes as a number"))?,
    };
    #[allow(clippy::cast_possible_truncation)]
    let seconds = (minutes * 60.0).round() as i64;
    let lead = service::lead(p.records, &org, &id).await?;
    let contact = contacts_of(&lead.values)
        .into_iter()
        .find(|c| c.phone == form.number);
    let todo = form.todo.trim().to_owned();
    let due = if todo.is_empty() {
        String::new()
    } else if form.day.trim().is_empty() {
        return Err(invalid("dueAt", "Pick the day of the reminder"));
    } else {
        instant(&p, &form.day, &form.time, "dueAt").await?
    };
    let call = DeviceCall {
        client_call_id: form.client_call_id,
        number: form.number,
        direction: form.direction,
        duration_seconds: if form.outcome == "COMPLETED" {
            seconds
        } else {
            0
        },
        outcome: form.outcome,
        lead: id,
        contact_name: contact.map(|c| c.name).unwrap_or_default(),
        note: form.note,
    };
    let saved = calling::log_device(p.records, &org, &call, &p.who.email).await?;
    // The call is one call however often the form is sent, so what follows can be put right and sent again.
    let stage = form.stage.trim();
    if !stage.is_empty() && value(&lead.values, "pipelineStage").as_deref() != Some(stage) {
        service::set_status(p.records, &org, &call.lead, stage, None, None, &p.who.email).await?;
    }
    if !todo.is_empty() {
        let input = ReminderInput {
            due_at: Some(due),
            title: Some(todo),
            lead: Some(call.lead.clone()),
            assigned_to: Some(p.who.email.clone()),
            ..Default::default()
        };
        reminders::create(p.records, &org, &input, &p.who.email).await?;
    }
    Ok(Json(saved))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct AskForm {
    meet_url: String,
    title: String,
    day: String,
    time: String,
    #[serde(rename = "use")]
    kind: String,
    language: String,
    consent: String,
}

/// The instant a form's day and time say; empty when no day was given.
pub async fn instant(p: &Page<'_>, day: &str, time: &str, field: &str) -> ApiResult<String> {
    if day.trim().is_empty() {
        return Ok(String::new());
    }
    p.clock.at(day, time).await?.ok_or_else(|| {
        invalid(
            field,
            "Give the day like 2026-12-31 and the time like 15:30.",
        )
    })
}

async fn note_taker(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(form): Json<AskForm>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let ask = NoteTaker {
        scheduled_at: instant(&p, &form.day, &form.time, "scheduledAt").await?,
        title: form.title,
        meet_url: form.meet_url,
        language: form.language,
        kind: form.kind,
        consent: form.consent == "yes",
    };
    Ok(Json(
        meetings::send(p.records, &org, &id, &ask, &p.who.email).await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct ReminderForm {
    title: String,
    day: String,
    time: String,
    notes: String,
    lead: Option<String>,
    assigned_to: String,
}

impl ReminderForm {
    async fn reminder(self, p: &Page<'_>) -> ApiResult<ReminderInput> {
        if self.day.trim().is_empty() {
            return Err(invalid("dueAt", "Due date is required"));
        }
        Ok(ReminderInput {
            due_at: Some(instant(p, &self.day, &self.time, "dueAt").await?),
            title: Some(self.title),
            notes: Some(self.notes),
            lead: self.lead,
            status: None,
            assigned_to: Some(self.assigned_to),
        })
    }
}

async fn add_reminder(
    State(st): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(form): Json<ReminderForm>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let input = form.reminder(&p).await?;
    Ok(Json(
        reminders::create(p.records, &org, &input, &p.who.email).await?,
    ))
}

async fn change_reminder(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(form): Json<ReminderForm>,
) -> Res {
    let p = Page::of(&st, &h, &org).await?;
    let input = form.reminder(&p).await?;
    Ok(Json(
        reminders::update(p.records, &org, &id, &input, &p.who.email).await?,
    ))
}
