//! A lead becomes a contact, a company and a deal, linked to each other and to the lead, and moves to the won stage.
//!
//! `GET /api/o/{org}/crm/leads/{id}/convert` answers what would be made, with the company and contact the CRM already
//! has; `POST` makes it. Doing it again makes nothing twice: what came from the lead is found by its `source`.

use super::{COMPANIES, CONTACTS, DEALS, field_error, named, patch};
use crate::leads::inbound::{exactly, matching};
use crate::leads::model::contacts_of;
use crate::leads::service;
use crate::rules::text;
use crate::store;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};

fn source(lead: &str) -> String {
    format!("crm.leads:{lead}")
}

/// What was already made from the lead, or is there under the same address or name.
struct Found {
    company: Option<RecordView>,
    contact: Option<RecordView>,
    deal: Option<RecordView>,
}

async fn found(records: &Records, org: &str, l: &RecordView) -> ApiResult<Found> {
    let from = source(&l.id);
    let mut contact = records.find_by_source(org, CONTACTS, &from).await?;
    let person = contacts_of(&l.values)
        .into_iter()
        .next()
        .unwrap_or_default();
    let email = person.email.trim();
    if contact.is_none() && !email.is_empty() {
        contact = matching(
            records,
            org,
            CONTACTS,
            doc! { "values.email": exactly(email) },
        )
        .await?
        .into_iter()
        .next();
    }
    let mut company = records.find_by_source(org, COMPANIES, &from).await?;
    if company.is_none()
        && let Some(name) = text(&l.values, "company")
    {
        company = named(records, org, COMPANIES, &name).await?;
    }
    if company.is_none()
        && let Some(c) = &contact
    {
        company = super::linked(records, org, COMPANIES, &c.values, "account").await?;
    }
    let deal = records.find_by_source(org, DEALS, &from).await?;
    Ok(Found {
        company,
        contact,
        deal,
    })
}

fn brief(r: Option<&RecordView>) -> Value {
    r.map_or(
        Value::Null,
        |r| json!({ "id": r.id, "name": text(&r.values, "name") }),
    )
}

pub async fn preview(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let l = service::lead(records, org, id).await?;
    let f = found(records, org, &l).await?;
    let person = contacts_of(&l.values)
        .into_iter()
        .next()
        .unwrap_or_default();
    let name = text(&l.values, "name").unwrap_or_default();
    let who = person.name.trim();
    Ok(json!({
        "company": text(&l.values, "company"),
        "contact": if who.is_empty() { name.as_str() } else { who },
        "email": person.email, "phone": person.phone,
        "deal": name, "value": l.values.get("value").and_then(Value::as_f64),
        "found": { "company": brief(f.company.as_ref()), "contact": brief(f.contact.as_ref()), "deal": brief(f.deal.as_ref()) },
        "converted": text(&l.values, "stage").as_deref() == Some("converted"),
    }))
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Convert {
    /// The company's name; empty makes none (a private customer).
    pub company: String,
    /// The contact's name.
    pub contact: String,
    /// Also open a deal.
    pub with_deal: bool,
    /// The deal's name (the lead's when empty).
    pub deal: String,
    /// What the deal is worth.
    pub value: Option<f64>,
    /// When it should close, YYYY-MM-DD.
    pub expected_close: String,
}

/// Fills `set` from the lead's values: `(field here, field of the lead)`.
fn copy(set: &mut Map<String, Value>, l: &RecordView, keys: &[(&str, &str)]) {
    for (to, from) in keys {
        if let Some(v) = l.values.get(*from).filter(|v| !v.is_null()) {
            set.insert((*to).to_owned(), v.clone());
        }
    }
}

/// Makes the record, or completes the one that is there with the links it does not have.
async fn make(
    records: &Records,
    org: &str,
    module: &str,
    there: Option<RecordView>,
    mut values: Map<String, Value>,
    lead: &str,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let Some(r) = there else {
        super::complete(records, org, module, &mut values).await?;
        let from = Some(source(lead));
        return records.create(org, module, &values, from, actor).await;
    };
    values.retain(|k, _| {
        matches!(k.as_str(), "account" | "person" | "lead") && text(&r.values, k).is_none()
    });
    if values.is_empty() {
        return Ok(r);
    }
    Ok(patch(records, org, module, &r.id, &values, actor)
        .await?
        .unwrap_or(r))
}

pub async fn convert(
    records: &Records,
    org: &str,
    id: &str,
    c: &Convert,
    by: &str,
) -> ApiResult<Value> {
    let l = service::lead(records, org, id).await?;
    let who = c.contact.trim();
    if who.is_empty() {
        return Err(field_error("contact", "Enter the contact's name."));
    }
    let f = found(records, org, &l).await?;
    let actor = Actor::person(by);
    let person = contacts_of(&l.values)
        .into_iter()
        .next()
        .unwrap_or_default();
    let lead_name = text(&l.values, "name").unwrap_or_default();
    let origin = format!("Lead: {lead_name}");
    let mut company = None;
    let name = c.company.trim();
    if !name.is_empty() {
        let there = match f.company {
            Some(r) if text(&r.values, "name").is_some_and(|n| n.eq_ignore_ascii_case(name)) => {
                Some(r)
            }
            _ => named(records, org, COMPANIES, name).await?,
        };
        let mut v = Map::new();
        v.insert("name".into(), json!(name));
        v.insert("lead".into(), json!(l.id));
        v.insert("origin".into(), json!(origin));
        let same = [
            ("website", "website"),
            ("city", "city"),
            ("industry", "category"),
            ("owner", "assignee"),
        ];
        copy(&mut v, &l, &same);
        company = Some(make(records, org, COMPANIES, there, v, &l.id, &actor).await?);
    }
    let account = company.as_ref().map(|r| json!(r.id)).unwrap_or_default();
    let mut v = Map::new();
    v.insert("name".into(), json!(who));
    v.insert("account".into(), account.clone());
    v.insert("lead".into(), json!(l.id));
    v.insert("origin".into(), json!(origin));
    for (k, x) in [("email", &person.email), ("phone", &person.phone)] {
        if !x.trim().is_empty() {
            v.insert(k.into(), json!(x.trim()));
        }
    }
    copy(&mut v, &l, &[("city", "city"), ("tags", "tags")]);
    v.retain(|_, x| !x.is_null());
    let contact = make(records, org, CONTACTS, f.contact, v, &l.id, &actor).await?;
    let mut deal = f.deal;
    if c.with_deal {
        let title = Some(c.deal.trim()).filter(|d| !d.is_empty());
        let mut v = Map::new();
        v.insert("name".into(), json!(title.unwrap_or(&lead_name)));
        // A private customer is their own billing name.
        v.insert(
            "company".into(),
            json!(if name.is_empty() { who } else { name }),
        );
        v.insert("account".into(), account);
        v.insert("person".into(), json!(contact.id));
        v.insert("lead".into(), json!(l.id));
        let worth = c
            .value
            .or_else(|| l.values.get("value").and_then(Value::as_f64));
        v.insert("value".into(), json!(worth.unwrap_or(0.0)));
        if !c.expected_close.trim().is_empty() {
            v.insert("expectedClose".into(), json!(c.expected_close.trim()));
        }
        copy(&mut v, &l, &[("owner", "assignee")]);
        v.retain(|_, x| !x.is_null());
        deal = Some(make(records, org, DEALS, deal, v, &l.id, &actor).await?);
    }
    // The lead is won: its pipeline's first won stage.
    if text(&l.values, "stage").as_deref() != Some("converted") {
        let pipelines = store::pipelines_of(&records.db, org).await?;
        let stages = service::stages_for(&pipelines, &l);
        if let Some(won) = stages.iter().find(|s| s.outcome == "won") {
            service::set_status(records, org, id, &won.key, None, None, by).await?;
        }
    }
    Ok(json!({
        "company": brief(company.as_ref()), "contact": brief(Some(&contact)), "deal": brief(deal.as_ref()),
    }))
}

async fn preview_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    preview(&state.records, &org, &id).await.map(Json)
}

async fn convert_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<Convert>,
) -> ApiResult<Json<Value>> {
    let (user, _) = state.org(&headers, &org).await?;
    convert(&state.records, &org, &id, &body, &user.email)
        .await
        .map(Json)
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct LeadArg {
    /// The lead's id.
    id: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ConvertArgs {
    /// The lead's id.
    id: String,
    #[serde(flatten)]
    what: Convert,
}

pub fn mcp_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "crm_preview_lead_conversion",
            "What converting a lead would make (company, contact, deal) and which of them are there already.",
            |call: ToolCall, a: LeadArg| async move {
                preview(&call.state.records, &call.org, &a.id).await
            },
        ),
        McpTool::write(
            "crm_convert_lead",
            "Converts a lead into a company (none for a private customer), a contact and, with withDeal, a deal. Records that exist are linked, not made twice. Read crm_preview_lead_conversion first.",
            |call: ToolCall, a: ConvertArgs| async move {
                convert(
                    &call.state.records,
                    &call.org,
                    &a.id,
                    &a.what,
                    &call.actor.email,
                )
                .await
            },
        ),
    ]
}

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/o/{org}/crm/leads/{id}/convert",
        get(preview_route).post(convert_route),
    )
}
