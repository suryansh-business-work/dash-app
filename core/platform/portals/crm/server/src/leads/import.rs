//! Lead import, export and "Fill with AI". The file is read by the engine (`POST /api/o/{org}/sheets/inspect` answers
//! its
//! headers and rows); the page matches columns to the import fields below (and lets the person change them), then
//! sends the mapped rows here. Each row is created like the lead form creates one (same checks, duplicates refused
//! per row). The AI reads pasted text into rows of the same shape.
//!
//! Routes under `/api/o/{org}/crm/leads/…`: `GET import-fields`, `GET import-template` (xlsx), `POST import`
//! (`{ rows: [{ field: value }] }`), `GET export?format=xlsx|csv&type=`, `POST parse` (`{ text }`).

use crate::leads::service;
use crate::rules::text;
use crate::store;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::ai::{AiAsk, PromptDef};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub const MAX_IMPORT: usize = 2000;
pub const PARSE_PROMPT: &str = "crm.leads.parse";
pub const TEXT_MAX: usize = 20_000;
pub const MAX_PARSED: usize = 50;

/// What a row does: make a new record, change the one that is there, or whichever fits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Create,
    Update,
    Both,
}

/// What one row became.
pub(crate) enum Done {
    Made(String),
    Changed,
}

/// Why a row that only changes records did nothing.
pub(crate) const NOT_HERE: &str = "Nothing here matches this row, so nothing was changed.";
/// Why a row changed nothing where several records match.
pub(crate) const SEVERAL: &str = "Several records match this row, so nothing was changed.";

/// One import field: key, label, required, other header names it is matched by.
pub struct ImportField {
    pub key: &'static str,
    pub label: &'static str,
    pub required: bool,
    pub aliases: &'static [&'static str],
}

pub const FIELDS: &[ImportField] = &[
    ImportField {
        key: "name",
        label: "Name",
        required: true,
        aliases: &["lead name", "business name", "full name", "title"],
    },
    ImportField {
        key: "company",
        label: "Company",
        required: false,
        aliases: &["organisation", "organization", "business"],
    },
    ImportField {
        key: "leadType",
        label: "Lead type",
        required: false,
        aliases: &["type", "lead type", "kind"],
    },
    ImportField {
        key: "category",
        label: "Category",
        required: false,
        aliases: &["industry", "segment", "super category"],
    },
    ImportField {
        key: "contactName",
        label: "Contact name",
        required: false,
        aliases: &["contact", "contact person", "person", "poc"],
    },
    ImportField {
        key: "phone",
        label: "Phone",
        required: false,
        aliases: &[
            "mobile",
            "phone number",
            "contact number",
            "tel",
            "telephone",
        ],
    },
    ImportField {
        key: "whatsapp",
        label: "WhatsApp",
        required: false,
        aliases: &["whatsapp number", "wa"],
    },
    ImportField {
        key: "email",
        label: "Email",
        required: false,
        aliases: &["email address", "e-mail", "mail"],
    },
    ImportField {
        key: "website",
        label: "Website",
        required: false,
        aliases: &["url", "site", "web"],
    },
    ImportField {
        key: "socialProfile",
        label: "Social profile",
        required: false,
        aliases: &["instagram", "social", "profile link"],
    },
    ImportField {
        key: "city",
        label: "City",
        required: false,
        aliases: &["town", "location"],
    },
    ImportField {
        key: "area",
        label: "Area",
        required: false,
        aliases: &["locality", "neighbourhood", "neighborhood"],
    },
    ImportField {
        key: "mapLink",
        label: "Map link",
        required: false,
        aliases: &["google maps", "maps link", "map"],
    },
    ImportField {
        key: "platform",
        label: "Platform",
        required: false,
        aliases: &[],
    },
    ImportField {
        key: "tags",
        label: "Tags",
        required: false,
        aliases: &["labels"],
    },
    ImportField {
        key: "pipelineStage",
        label: "Stage",
        required: false,
        aliases: &["status", "lead status", "pipeline stage"],
    },
    ImportField {
        key: "priority",
        label: "Priority",
        required: false,
        aliases: &[],
    },
    ImportField {
        key: "leadSource",
        label: "Source",
        required: false,
        aliases: &["lead source", "channel"],
    },
    ImportField {
        key: "assignee",
        label: "Assignee",
        required: false,
        aliases: &["assigned to", "owner email"],
    },
    ImportField {
        key: "nextFollowUp",
        label: "Next follow-up",
        required: false,
        aliases: &["follow up", "follow-up", "next follow up"],
    },
    ImportField {
        key: "value",
        label: "Value",
        required: false,
        aliases: &["deal value", "amount"],
    },
    ImportField {
        key: "notes",
        label: "Notes",
        required: false,
        aliases: &["note", "comments", "description"],
    },
];

pub(crate) fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The import fields as the page shows them.
pub fn fields() -> Value {
    json!({
        "fields": FIELDS.iter().map(|f| json!({ "key": f.key, "label": f.label, "required": f.required, "aliases": f.aliases })).collect::<Vec<_>>(),
        "maxRows": MAX_IMPORT,
    })
}

/// Matches each header to an import field by its key, label or another usual name (the first match wins).
pub fn auto_map(headers: &[String]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for h in headers {
        let n = norm(h);
        if n.is_empty() {
            continue;
        }
        if let Some(f) = FIELDS.iter().find(|f| {
            norm(f.key) == n || norm(f.label) == n || f.aliases.iter().any(|a| norm(a) == n)
        }) && !out.values().any(|v: &String| v == f.key)
        {
            out.insert(h.clone(), f.key.to_owned());
        }
    }
    out
}

/// Maps a choice written as its label (or value, any case) to the stored value.
pub(crate) fn choice(options: &[(String, String)], raw: &str) -> String {
    let n = norm(raw);
    options
        .iter()
        .find(|(v, l)| norm(v) == n || norm(l) == n)
        .map_or_else(|| raw.trim().to_owned(), |(v, _)| v.clone())
}

pub struct Choices {
    pub types: Vec<(String, String)>,
    pub priorities: Vec<(String, String)>,
    pub sources: Vec<(String, String)>,
    /// Every pipeline's stages: a lead type the file does not name right still finds its stage.
    pub stages: Vec<(String, String)>,
}

impl Choices {
    pub async fn of(records: &Records, org: &str) -> ApiResult<Self> {
        let stage_list = store::pipelines_of(&records.db, org).await?.merged();
        Ok(Self {
            types: service::labelled(records, org, "leadType"),
            priorities: service::labelled(records, org, "priority"),
            sources: service::labelled(records, org, "leadSource"),
            stages: stage_list
                .iter()
                .map(|s| (s.key.clone(), s.name.clone()))
                .collect(),
        })
    }
}

/// One mapped row (`field key → text`) as the lead form's input.
pub fn row_input(row: &Map<String, Value>, c: &Choices) -> Map<String, Value> {
    let get = |k: &str| -> String {
        match row.get(k) {
            Some(Value::String(s)) => s.trim().to_owned(),
            Some(Value::Null) | None => String::new(),
            Some(v) => v.to_string(),
        }
    };
    let mut out = Map::new();
    for k in [
        "name",
        "company",
        "category",
        "website",
        "socialProfile",
        "city",
        "area",
        "mapLink",
        "platform",
        "assignee",
        "notes",
    ] {
        let v = get(k);
        if !v.is_empty() {
            out.insert(k.into(), json!(v));
        }
    }
    for (k, opts) in [
        ("leadType", &c.types),
        ("priority", &c.priorities),
        ("leadSource", &c.sources),
        ("pipelineStage", &c.stages),
    ] {
        let v = get(k);
        if !v.is_empty() {
            out.insert(k.into(), json!(choice(opts, &v)));
        }
    }
    let follow = get("nextFollowUp");
    if !follow.is_empty() {
        out.insert(
            "nextFollowUp".into(),
            json!(follow.chars().take(10).collect::<String>()),
        );
    }
    let value = get("value");
    if !value.is_empty() {
        let cleaned: String = value
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
            .collect();
        out.insert(
            "value".into(),
            cleaned.parse::<f64>().map_or(json!(value), |n| json!(n)),
        );
    }
    let tags = get("tags");
    if !tags.is_empty() {
        let list: Vec<String> = tags
            .split([',', ';', '|'])
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .collect();
        out.insert("tags".into(), json!(list));
    }
    let contact = json!({ "name": get("contactName"), "phone": get("phone"), "whatsapp": get("whatsapp"), "email": get("email") });
    if contact.as_object().is_some_and(|m| {
        m.values()
            .any(|v| v.as_str().is_some_and(|s| !s.is_empty()))
    }) {
        out.insert("contacts".into(), json!([contact]));
    }
    out
}

pub(crate) fn row_error(e: &ApiError) -> String {
    let fields: Vec<String> = e
        .extra
        .as_ref()
        .and_then(|(_, v)| v.as_object())
        .map(|m| {
            m.iter()
                .map(|(k, v)| {
                    format!(
                        "\"{k}\" {}",
                        v.as_str()
                            .unwrap_or("is not valid")
                            .trim_end_matches('.')
                            .to_lowercase()
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    if fields.is_empty() {
        e.message.clone()
    } else {
        format!("Fix these fields: {}.", fields.join("; "))
    }
}

/// Creates a lead per row: `{ inserted, failed, errors: [{ row, message }], ids }`. `first_row` is the number the
/// person sees for the first row (2 for a file under its header line, 1 for the AI grid).
pub async fn import(
    records: &Records,
    org: &str,
    rows: &[Map<String, Value>],
    first_row: usize,
    mode: Mode,
    by: &str,
) -> ApiResult<Value> {
    if rows.is_empty() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "The file has no rows to import.",
        ));
    }
    if rows.len() > MAX_IMPORT {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "This file has {} rows. Split it into files of up to {MAX_IMPORT}.",
                rows.len()
            ),
        ));
    }
    let c = Choices::of(records, org).await?;
    let (mut updated, mut errors, mut ids) = (0, Vec::new(), Vec::new());
    for (i, row) in rows.iter().enumerate() {
        let n = i + first_row;
        let input = row_input(row, &c);
        if mode == Mode::Create && text(&input, "name").is_none() {
            errors.push(json!({ "row": n, "message": "Name is required." }));
            continue;
        }
        match one(records, org, input, mode, by).await {
            Ok(Done::Made(id)) => ids.push(id),
            Ok(Done::Changed) => updated += 1,
            Err(e) => errors.push(json!({ "row": n, "message": row_error(&e) })),
        }
    }
    Ok(
        json!({ "inserted": ids.len(), "updated": updated, "failed": errors.len(), "errors": errors, "ids": ids }),
    )
}

/// Makes one lead, or changes the one with the same phone, email or website. Its contacts stay as they are.
async fn one(
    records: &Records,
    org: &str,
    mut input: Map<String, Value>,
    mode: Mode,
    by: &str,
) -> ApiResult<Done> {
    if mode != Mode::Create {
        let contacts: Vec<crate::leads::model::Contact> = input
            .get("contacts")
            .and_then(|c| serde_json::from_value(c.clone()).ok())
            .unwrap_or_default();
        let site = text(&input, "website").unwrap_or_default();
        let known = service::duplicates_check(records, org, &contacts, &site, None).await?;
        let mut ids: Vec<&str> = known.iter().filter_map(|d| d["id"].as_str()).collect();
        ids.dedup();
        match ids[..] {
            [id] => {
                input.remove("contacts");
                service::update(records, org, id, &input, None, by).await?;
                return Ok(Done::Changed);
            }
            [] if mode == Mode::Update => return Err(ApiError::bad_request(NOT_HERE)),
            [] => {}
            _ => return Err(ApiError::bad_request(SEVERAL)),
        }
    }
    Ok(Done::Made(
        service::create(records, org, &input, by).await?.id,
    ))
}

/// The leads as export rows (one per lead, its first contact flattened), newest first.
pub async fn export_rows(
    records: &Records,
    org: &str,
    lead_type: &str,
) -> ApiResult<Vec<Vec<Value>>> {
    let mut all =
        service::every_lead(records, org, crate::leads::insights::MAX_FUNNEL_LEADS).await?;
    all.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    let lt = lead_type.trim();
    Ok(all
        .iter()
        .filter(|l| lt.is_empty() || text(&l.values, "leadType").as_deref() == Some(lt))
        .map(|l| {
            let first = l
                .values
                .get("contacts")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            FIELDS
                .iter()
                .map(|f| match f.key {
                    "contactName" => json!(text(&first, "name").unwrap_or_default()),
                    "phone" => json!(
                        text(&l.values, "phone")
                            .or_else(|| text(&first, "phone"))
                            .unwrap_or_default()
                    ),
                    "whatsapp" => json!(
                        text(&l.values, "whatsapp")
                            .or_else(|| text(&first, "whatsapp"))
                            .unwrap_or_default()
                    ),
                    "email" => json!(
                        text(&l.values, "email")
                            .or_else(|| text(&first, "email"))
                            .unwrap_or_default()
                    ),
                    "tags" => match l.values.get("tags") {
                        Some(Value::Array(a)) => json!(
                            a.iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        Some(v) => v.clone(),
                        None => json!(""),
                    },
                    k => l.values.get(k).cloned().unwrap_or(json!("")),
                })
                .collect()
        })
        .collect())
}

pub fn headers() -> Vec<&'static str> {
    FIELDS.iter().map(|f| f.label).collect()
}

// ---- AI fill ----

pub fn prompts() -> Vec<PromptDef> {
    vec![
        PromptDef::system(
            PARSE_PROMPT,
            "CRM leads from text",
            &[
                "You read text a sales team pasted (a list, a web page, notes, a table) and pull out the leads in it: the businesses or people the team may sell to.",
                "Lead types the CRM uses: {{types}}.",
                "Use ONLY what the text says. Never invent a phone number, email, website or name; leave a field as an empty string when the text does not give it.",
                "Return strict JSON only: { \"records\": [{ \"name\": string, \"company\": string, \"leadType\": string, \"category\": string, \"contactName\": string, \"phone\": string, \"whatsapp\": string, \"email\": string, \"website\": string, \"socialProfile\": string, \"city\": string, \"area\": string, \"notes\": string }] } with at most {{max}} records.",
                "",
                "{{text}}",
            ]
            .join("\n"),
        )
        .describe("Reads pasted text into lead rows (Leads › Fill with AI).")
        .require(&["text", "types", "max"]),
    ]
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct ParsedLead {
    pub name: String,
    pub company: String,
    pub lead_type: String,
    pub category: String,
    pub contact_name: String,
    pub phone: String,
    pub whatsapp: String,
    pub email: String,
    pub website: String,
    pub social_profile: String,
    pub city: String,
    pub area: String,
    pub notes: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Parsed {
    pub records: Vec<ParsedLead>,
}

/// The AI's rows: only rows with a name, at most 50, each cut to the lead form's sizes.
pub fn clean_parsed(p: Parsed) -> Vec<Value> {
    let cap = |s: &str, n: usize| s.trim().chars().take(n).collect::<String>();
    p.records
        .into_iter()
        .filter(|r| !r.name.trim().is_empty())
        .take(MAX_PARSED)
        .map(|r| {
            json!({
                "name": cap(&r.name, 120), "company": cap(&r.company, 120), "leadType": cap(&r.lead_type, 40),
                "category": cap(&r.category, 120), "contactName": cap(&r.contact_name, 80), "phone": cap(&r.phone, 20),
                "whatsapp": cap(&r.whatsapp, 20), "email": cap(&r.email, 254), "website": cap(&r.website, 2048),
                "socialProfile": cap(&r.social_profile, 2048), "city": cap(&r.city, 80), "area": cap(&r.area, 80),
                "notes": cap(&r.notes, 2000),
            })
        })
        .collect()
}

pub async fn parse(records: &Records, org: &str, text_in: &str, by: &str) -> ApiResult<Value> {
    let t = text_in.trim();
    let mut e = FieldErrors::new();
    if t.is_empty() {
        e.insert("text".into(), "Paste some text first.".into());
    } else if t.chars().count() > TEXT_MAX {
        e.insert(
            "text".into(),
            format!("Keep it under {TEXT_MAX} characters."),
        );
    }
    if let Some(m) = e.values().next().cloned() {
        return Err(ApiError {
            message: m,
            ..ApiError::invalid(e)
        });
    }
    let types = service::labelled(records, org, "leadType")
        .iter()
        .map(|(v, l)| format!("{v} ({l})"))
        .collect::<Vec<_>>()
        .join(", ");
    let p: Parsed = records
        .ai()
        .ask_json(
            org,
            AiAsk::new(PARSE_PROMPT)
                .var("text", t)
                .var("types", types)
                .var("max", MAX_PARSED.to_string())
                .by(by),
        )
        .await?;
    let rows = clean_parsed(p);
    Ok(json!({ "records": rows, "count": rows.len() }))
}

// ---- Routes ----

type Res = ApiResult<Json<Value>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/crm/leads/import-fields", get(fields_route))
        .route("/o/{org}/crm/leads/import-template", get(template_route))
        .route("/o/{org}/crm/leads/import", post(import_route))
        .route("/o/{org}/crm/leads/export", get(export_route))
        .route("/o/{org}/crm/leads/parse", post(parse_route))
}

pub(crate) async fn member(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let (user, _) = state.org(headers, org).await?;
    Ok(user.email)
}

async fn fields_route(State(s): State<AppState>, h: HeaderMap, Path(org): Path<String>) -> Res {
    member(&s, &h, &org).await?;
    Ok(Json(fields()))
}

pub(crate) fn file(bytes: Vec<u8>, kind: &'static str, name: &str) -> Response {
    let mut r = (StatusCode::OK, bytes).into_response();
    r.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        r.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    r
}

pub(crate) const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

async fn template_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Response> {
    member(&s, &h, &org).await?;
    let example: Vec<Value> = FIELDS
        .iter()
        .map(|f| match f.key {
            "name" => json!("Blue Door Cafe"),
            "phone" => json!("+919876543210"),
            "email" => json!("hello@example.com"),
            "city" => json!("Lucknow"),
            "priority" => json!("Medium"),
            _ => json!(""),
        })
        .collect();
    let bytes = portal_engine::sheets::write_xlsx("Leads", &headers(), &[example])
        .map_err(|e| ApiError::internal(&e))?;
    Ok(file(bytes, XLSX, "leads-import-template.xlsx"))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct ImportBody {
    rows: Vec<Map<String, Value>>,
    /// 2 (rows of a file under its header) by default.
    first_row: Option<usize>,
    mode: Mode,
}

async fn import_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<ImportBody>,
) -> Res {
    let by = member(&s, &h, &org).await?;
    Ok(Json(
        import(
            &s.records,
            &org,
            &b.rows,
            b.first_row.unwrap_or(2),
            b.mode,
            &by,
        )
        .await?,
    ))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct ExportQuery {
    format: String,
    #[serde(rename = "type")]
    lead_type: String,
}

async fn export_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<ExportQuery>,
) -> ApiResult<Response> {
    member(&s, &h, &org).await?;
    let rows = export_rows(&s.records, &org, &q.lead_type).await?;
    if q.format == "csv" {
        let bytes = portal_engine::sheets::write_csv(&headers(), &rows)
            .map_err(|e| ApiError::internal(&e))?;
        Ok(file(bytes, "text/csv; charset=utf-8", "leads.csv"))
    } else {
        let bytes = portal_engine::sheets::write_xlsx("Leads", &headers(), &rows)
            .map_err(|e| ApiError::internal(&e))?;
        Ok(file(bytes, XLSX, "leads.xlsx"))
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ParseBody {
    text: String,
}

async fn parse_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<ParseBody>,
) -> Res {
    let by = member(&s, &h, &org).await?;
    Ok(Json(parse(&s.records, &org, &b.text, &by).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_are_matched_by_key_label_or_alias() {
        let h: Vec<String> = [
            "Business Name",
            "Mobile",
            "E-mail",
            "City",
            "Whatever",
            "Lead Type",
            "Name",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let m = auto_map(&h);
        assert_eq!(m.get("Business Name").map(String::as_str), Some("name"));
        assert_eq!(m.get("Mobile").map(String::as_str), Some("phone"));
        assert_eq!(m.get("E-mail").map(String::as_str), Some("email"));
        assert_eq!(m.get("Lead Type").map(String::as_str), Some("leadType"));
        assert!(!m.contains_key("Whatever"));
        // A field is mapped once: the second "Name" column is left for the person to choose.
        assert!(!m.contains_key("Name"));
    }

    #[test]
    fn a_row_becomes_the_lead_form_input() {
        let c = Choices {
            types: vec![("business".into(), "Business".into())],
            priorities: vec![("high".into(), "High".into())],
            sources: vec![],
            stages: vec![("new".into(), "New".into())],
        };
        let row = json!({ "name": " Cafe ", "leadType": "Business", "priority": "HIGH", "pipelineStage": "New",
            "phone": "+91 98765 43210", "tags": "a, b;c", "value": "₹1,200", "nextFollowUp": "2026-12-20T10:00" });
        let out = row_input(row.as_object().unwrap(), &c);
        assert_eq!(out["name"], "Cafe");
        assert_eq!(out["leadType"], "business");
        assert_eq!(out["priority"], "high");
        assert_eq!(out["pipelineStage"], "new");
        assert_eq!(out["tags"], json!(["a", "b", "c"]));
        assert_eq!(out["value"], json!(1200.0));
        assert_eq!(out["nextFollowUp"], "2026-12-20");
        assert_eq!(out["contacts"][0]["phone"], "+91 98765 43210");
        let empty = row_input(json!({ "name": "X" }).as_object().unwrap(), &c);
        assert!(!empty.contains_key("contacts"));
    }

    #[test]
    fn parsed_rows_need_a_name_and_are_capped() {
        let p = Parsed {
            records: (0..60)
                .map(|i| ParsedLead {
                    name: if i == 0 {
                        String::new()
                    } else {
                        format!("L{i}")
                    },
                    ..ParsedLead::default()
                })
                .collect(),
        };
        let rows = clean_parsed(p);
        assert_eq!(rows.len(), MAX_PARSED);
        assert_eq!(rows[0]["name"], "L1");
    }
}
