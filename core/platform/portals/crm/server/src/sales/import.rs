//! Companies, contacts and deals from a file. The page reads the file (`POST /api/o/{org}/sheets/inspect`), matches its
//! columns to the module's own fields and sends the rows here; each row is made like the form makes it, so a wrong one
//! is told by its number and the rest goes in.
//!
//! `GET /api/o/{org}/crm/import/{module}` (fields), `GET …/template` (xlsx), `POST …` (`{ rows, firstRow, mode }`; `mode` is
//! `create`, `update` or `both`: a contact is found by its email, a company by its website or name, a deal by its name
//! and company, and only the cells that say something change it).

use super::{COMPANIES, CONTACTS, DEALS, named};
use crate::leads::import::{
    Done, MAX_IMPORT, Mode, NOT_HERE, SEVERAL, XLSX, choice, file, member, norm, row_error,
};
use crate::leads::inbound::{exactly, matching};
use crate::rules::{email_key, text};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use mongodb::bson::doc;
use portal_engine::def::{Field, FieldType};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// Other headers a column is known by.
fn aliases(key: &str) -> &'static [&'static str] {
    match key {
        "name" => &[
            "full name",
            "title",
            "company name",
            "contact name",
            "deal name",
        ],
        "company" => &[
            "organisation",
            "organization",
            "account",
            "business",
            "billing name",
        ],
        "email" => &["email address", "e-mail", "mail"],
        "phone" => &[
            "mobile",
            "phone number",
            "contact number",
            "tel",
            "telephone",
        ],
        "website" => &["url", "site", "web", "domain"],
        "taxId" => &["gstin", "gst", "gst number", "vat", "ein", "abn"],
        "size" => &["employees", "company size", "headcount"],
        "revenue" => &["annual revenue", "turnover"],
        "jobTitle" => &["designation", "role", "position"],
        "contact" => &["person", "contact person", "contact email"],
        "value" => &["amount", "deal value", "price"],
        "expectedClose" => &["close date", "closing date"],
        "stage" => &["status", "deal stage"],
        "owner" => &["assigned to", "account manager"],
        "notes" => &["note", "comments", "description"],
        _ => &[],
    }
}

fn known(module: &str) -> ApiResult<&str> {
    if [COMPANIES, CONTACTS, DEALS].contains(&module) {
        Ok(module)
    } else {
        Err(ApiError::not_found(
            "This list is not imported from a file.",
        ))
    }
}

/// The columns a file can fill: every field a person types, not links and files.
fn columns(records: &Records, org: &str, module: &str) -> ApiResult<Vec<Field>> {
    let def = records.def_for(org);
    let m = portal_engine::records::module_of(&def, module)?;
    Ok(m.fields
        .iter()
        .filter(|f| !matches!(f.kind, FieldType::Ref | FieldType::File))
        .cloned()
        .collect())
}

/// A deal cannot do without its company, whatever its form says of the name.
fn required(module: &str, f: &Field) -> bool {
    (f.required && f.default_value.is_none()) || (module == DEALS && f.key == "company")
}

/// `31/12/2026`, `31-12-2026` and `2026-12-31T…` as `2026-12-31`; anything else as it is.
fn day(raw: &str) -> String {
    let parts: Vec<&str> = raw.split(['/', '-', '.']).collect();
    if let [d, m, y] = parts[..]
        && y.len() == 4
        && d.len() <= 2
        && m.len() <= 2
    {
        return format!("{y}-{m:0>2}-{d:0>2}");
    }
    raw.chars().take(10).collect()
}

fn value(f: &Field, raw: &str) -> Value {
    match f.kind {
        FieldType::Number | FieldType::Currency => {
            let n: String = raw
                .chars()
                .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                .collect();
            n.parse::<f64>().map_or(json!(raw), |n| json!(n))
        }
        FieldType::Date => json!(day(raw)),
        FieldType::Url if !raw.contains("://") => json!(format!("https://{raw}")),
        FieldType::Select => {
            let options: Vec<(String, String)> = f
                .options
                .iter()
                .map(|o| (o.value.clone(), o.label.clone()))
                .collect();
            json!(choice(&options, raw))
        }
        FieldType::Tags | FieldType::Multiselect => json!(
            raw.split([',', ';', '|'])
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
        ),
        FieldType::Boolean => json!(matches!(norm(raw).as_str(), "yes" | "true" | "1" | "y")),
        _ => json!(raw),
    }
}

/// The records a row is about.
async fn same(
    records: &Records,
    org: &str,
    module: &str,
    values: &Map<String, Value>,
) -> ApiResult<Vec<RecordView>> {
    let of = |k: &str| text(values, k).unwrap_or_default();
    let by = match module {
        CONTACTS => match email_key(&of("email")) {
            Some(email) => {
                doc! { "$or": [{ "values.email": exactly(&email) }, { "values.moreEmails": exactly(&email) }] }
            }
            None => return Ok(Vec::new()),
        },
        COMPANIES => {
            let site = of("website").to_lowercase();
            let host = site.split("://").last().unwrap_or_default();
            let host = host.trim_start_matches("www.");
            let host = host.split(['/', '?', '#']).next().unwrap_or_default();
            if !host.is_empty() {
                let at = format!("^(https?://)?(www\\.)?{}([/?#]|$)", regex::escape(host));
                let by = doc! { "values.website": { "$regex": at, "$options": "i" } };
                let found = matching(records, org, module, by).await?;
                if !found.is_empty() {
                    return Ok(found);
                }
            }
            doc! { "values.name": exactly(&of("name")) }
        }
        _ => {
            doc! { "values.name": exactly(&of("name")), "values.company": exactly(&of("company")) }
        }
    };
    matching(records, org, module, by).await
}

/// Makes one row; a company it names is linked, and made when the CRM does not have it.
async fn one(
    records: &Records,
    org: &str,
    module: &str,
    fields: &[Field],
    row: &Map<String, Value>,
    mode: Mode,
    actor: &Actor,
) -> ApiResult<Done> {
    let mut values = Map::new();
    for f in fields {
        if let Some(raw) = text(row, &f.key) {
            values.insert(f.key.clone(), value(f, raw.trim()));
        }
    }
    if mode != Mode::Create {
        match &same(records, org, module, &values).await?[..] {
            [there] => {
                let mut all = there.values.clone();
                all.extend(values);
                super::complete(records, org, module, &mut all).await?;
                return match records
                    .update(org, module, &there.id, &all, there.version, actor)
                    .await?
                {
                    Outcome::Done(_) => Ok(Done::Changed),
                    Outcome::Conflict(r) => Err(ApiError::conflict(r.json())),
                    Outcome::NotFound => Err(ApiError::bad_request(NOT_HERE)),
                };
            }
            [] if mode == Mode::Update => return Err(ApiError::bad_request(NOT_HERE)),
            [] => {}
            _ => return Err(ApiError::bad_request(SEVERAL)),
        }
    }
    let origin = format!("A file {} imported", actor.email);
    if module == COMPANIES {
        let name = text(&values, "name").unwrap_or_default();
        if !name.is_empty() && named(records, org, COMPANIES, &name).await?.is_some() {
            return Err(super::field_error("name", "is already a company here."));
        }
    } else if let Some(name) = text(&values, "company")
        && named(records, org, COMPANIES, &name).await?.is_none()
    {
        let mut c = Map::new();
        c.insert("name".into(), json!(name));
        c.insert("origin".into(), json!(origin));
        let made = records.create(org, COMPANIES, &c, None, actor).await?;
        values.insert("account".into(), json!(made.id));
    }
    if module == DEALS
        && let Some(who) = text(&values, "contact")
    {
        let by = if who.contains('@') { "email" } else { "name" };
        let found = matching(
            records,
            org,
            CONTACTS,
            doc! { format!("values.{by}"): exactly(&who) },
        )
        .await?;
        if let [person] = &found[..] {
            values.insert("person".into(), json!(person.id));
        }
    }
    if module != DEALS {
        values.insert("origin".into(), json!(origin));
    }
    super::complete(records, org, module, &mut values).await?;
    let made = records.create(org, module, &values, None, actor).await?;
    Ok(Done::Made(made.id))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Body {
    rows: Vec<Map<String, Value>>,
    first_row: Option<usize>,
    mode: Mode,
}

async fn rows(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, module)): Path<(String, String)>,
    Json(b): Json<Body>,
) -> ApiResult<Json<Value>> {
    let by = member(&s, &h, &org).await?;
    let module = known(&module)?;
    let n = b.rows.len();
    if n == 0 || n > MAX_IMPORT {
        let message = if n == 0 {
            "The file has no rows to import.".to_owned()
        } else {
            format!("This file has {n} rows. Split it into files of up to {MAX_IMPORT}.")
        };
        return Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message));
    }
    let fields = columns(&s.records, &org, module)?;
    let actor = Actor::person(&by);
    let (mut updated, mut ids, mut errors) = (0, Vec::new(), Vec::new());
    for (i, row) in b.rows.iter().enumerate() {
        match one(&s.records, &org, module, &fields, row, b.mode, &actor).await {
            Ok(Done::Made(id)) => ids.push(id),
            Ok(Done::Changed) => updated += 1,
            Err(e) => errors
                .push(json!({ "row": i + b.first_row.unwrap_or(2), "message": row_error(&e) })),
        }
    }
    Ok(Json(
        json!({ "inserted": ids.len(), "updated": updated, "failed": errors.len(), "errors": errors, "ids": ids }),
    ))
}

async fn fields(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, module)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    member(&s, &h, &org).await?;
    let module = known(&module)?;
    let list: Vec<Value> = columns(&s.records, &org, module)?
        .iter()
        .map(|f| json!({ "key": f.key, "label": f.label, "required": required(module, f), "aliases": aliases(&f.key) }))
        .collect();
    Ok(Json(json!({ "fields": list, "maxRows": MAX_IMPORT })))
}

async fn template(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, module)): Path<(String, String)>,
) -> ApiResult<Response> {
    member(&s, &h, &org).await?;
    let module = known(&module)?;
    let list = columns(&s.records, &org, module)?;
    let heads: Vec<&str> = list.iter().map(|f| f.label.as_str()).collect();
    let bytes = portal_engine::sheets::write_xlsx("Import", &heads, &[])
        .map_err(|e| ApiError::internal(&e))?;
    Ok(file(bytes, XLSX, &format!("{module}-import-template.xlsx")))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/crm/import/{module}", get(fields).post(rows))
        .route("/o/{org}/crm/import/{module}/template", get(template))
}

#[cfg(test)]
mod tests {
    use super::day;

    #[test]
    fn days_are_read_as_people_write_them() {
        assert_eq!(day("31/12/2026"), "2026-12-31");
        assert_eq!(day("1-2-2027"), "2027-02-01");
        assert_eq!(day("2026-12-31T10:00"), "2026-12-31");
        assert_eq!(day("soon"), "soon");
    }
}
