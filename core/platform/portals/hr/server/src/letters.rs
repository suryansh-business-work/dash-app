//! Letters to employees: an offer, a confirmation, a certificate of employment. HR keeps its own templates
//! (`_letters`), with the person's details as `{{variables}}`; a finished letter is a PDF on the person's documents,
//! which the Employee portal shows them, and can go out by email too.

use crate::mails::{self, Draft, address_of, paragraphs};
use crate::routes::desk_user;
use crate::routes::people::pay_now;
use crate::rules::amount::{plain, short};
use crate::rules::input::Check;
use crate::rules::to_paise;
use crate::store::{self, changed_under_you, conflict, opt, put_versioned, s, today};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use mongodb::bson::doc;
use mongodb::bson::oid::ObjectId;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::http::AppState;
use portal_engine::pdf::{self, Block, Kind, Pdf, Run};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::tenancy::org_name;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const STORE: &str = "_letters";
const TEXT_MAX: usize = 20_000;
const TEMPLATES_MAX: usize = 60;

/// What a template can fill in, and what the form calls it.
const VARIABLES: [(&str, &str); 16] = [
    ("name", "Full name"),
    ("firstName", "First name"),
    ("employeeCode", "Employee code"),
    ("jobTitle", "Job title"),
    ("department", "Department"),
    ("location", "Location"),
    ("manager", "Manager"),
    ("joinDate", "Joining date"),
    ("probationEndDate", "End of probation"),
    ("noticePeriodDays", "Notice period in days"),
    ("exitDate", "Last working day"),
    ("address", "Home address"),
    ("salaryMonthly", "Gross pay a month"),
    ("salaryYearly", "Pay a year with employer cost"),
    ("organization", "Organization"),
    ("today", "Today"),
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Template {
    pub id: String,
    pub name: String,
    /// One of the organization's kinds of documents.
    pub kind: String,
    /// What stands above the letter.
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Letters {
    #[serde(rename = "_id")]
    org: String,
    version: i64,
    templates: Vec<Template>,
}

/// What every organization starts with: id, name, kind, title and text. Its own wording replaces these.
const STARTERS: [[&str; 5]; 3] = [
    [
        "offer",
        "Offer of employment",
        "offer-letter",
        "Offer of employment",
        "Dear {{name}},\n\nWe are happy to offer you the position of {{jobTitle}} at {{organization}}, starting on {{joinDate}}. Your gross pay is {{salaryMonthly}} a month.\n\nThe notice period is {{noticePeriodDays}} days.\n\nPlease tell us that you accept this offer.\n\n{{organization}}",
    ],
    [
        "employment",
        "Certificate of employment",
        "letter",
        "Certificate of employment",
        "{{today}}\n\nThis is to confirm that {{name}} (employee code {{employeeCode}}) has worked at {{organization}} as {{jobTitle}} since {{joinDate}}.\n\nThis certificate is issued at the request of the employee.\n\n{{organization}}",
    ],
    [
        "experience",
        "Letter of experience",
        "letter",
        "Letter of experience",
        "{{today}}\n\nThis is to confirm that {{name}} worked at {{organization}} from {{joinDate}} to {{exitDate}}, last as {{jobTitle}}.\n\nWe thank {{firstName}} and wish them well.\n\n{{organization}}",
    ],
];

impl Default for Letters {
    fn default() -> Self {
        let templates = STARTERS.map(|t| {
            let [id, name, kind, title, text] = t.map(str::to_owned);
            Template {
                id,
                name,
                kind,
                title,
                text,
            }
        });
        Self {
            org: String::new(),
            version: 0,
            templates: templates.into(),
        }
    }
}

async fn letters(records: &Records, org: &str) -> ApiResult<Letters> {
    let all = records.db.collection::<Letters>(STORE);
    let found = all.find_one(doc! { "_id": org }).await?;
    Ok(found.unwrap_or_else(|| Letters {
        org: org.to_owned(),
        ..Letters::default()
    }))
}

/// The names between double braces of a text.
fn variables_in(text: &str) -> Vec<&str> {
    let parts = text.split("{{").skip(1);
    parts
        .filter_map(|p| p.split_once("}}").map(|(name, _)| name.trim()))
        .collect()
}

pub async fn read_all(records: &Records, org: &str) -> ApiResult<Value> {
    let l = letters(records, org).await?;
    Ok(json!({
        "version": l.version, "templates": l.templates,
        "variables": VARIABLES.map(|(value, label)| json!({ "value": value, "label": label })),
    }))
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct TemplateInput {
    pub version: Option<i64>,
    pub name: String,
    pub kind: String,
    pub title: String,
    pub text: String,
}

fn check_words(records: &Records, org: &str, kind: &str, title: &str, text: &str) -> Check {
    let mut c = Check::default();
    let kinds = records.choices(org, "documents", "kind");
    c.choice("kind", kind, &kinds, "Choose a kind from the list");
    c.required("title", title, "A title", 120);
    c.required("text", text, "The text", TEXT_MAX);
    c
}

/// Adds or changes a template.
pub async fn save_template(
    records: &Records,
    org: &str,
    id: Option<&str>,
    i: &TemplateInput,
) -> ApiResult<Template> {
    let mut l = letters(records, org).await?;
    if i.version.is_some_and(|v| v != l.version) {
        return Err(changed_under_you());
    }
    let mut c = check_words(records, org, &i.kind, &i.title, &i.text);
    let words = format!("{}{}", i.title, i.text);
    let mut used = variables_in(&words).into_iter();
    if let Some(other) = used.find(|n| !VARIABLES.iter().any(|(v, _)| v == n)) {
        c.fail("text", format!("There is no variable {{{{{other}}}}}"));
    }
    let name = i.name.trim();
    c.required("name", name, "A name", 80);
    let same = |t: &Template| Some(t.id.as_str()) != id && t.name.eq_ignore_ascii_case(name);
    if l.templates.iter().any(same) {
        c.fail("name", "There is already a template with this name");
    }
    if id.is_none() && l.templates.len() >= TEMPLATES_MAX {
        c.fail("name", "Keep at most 60 templates");
    }
    c.done()?;
    let t = Template {
        id: id.map_or_else(|| ObjectId::new().to_hex(), str::to_owned),
        name: name.to_owned(),
        kind: i.kind.clone(),
        title: i.title.trim().to_owned(),
        text: i.text.trim().to_owned(),
    };
    match id {
        None => l.templates.push(t.clone()),
        Some(id) => {
            let at = l.templates.iter_mut().find(|x| x.id == id);
            *at.ok_or_else(no_template)? = t.clone();
        }
    }
    keep(records, l).await?;
    Ok(t)
}

fn no_template() -> ApiError {
    ApiError::not_found("No such template.")
}

async fn keep(records: &Records, mut l: Letters) -> ApiResult<()> {
    let (id, read) = (l.org.clone(), l.version);
    l.version += 1;
    put_versioned(records.db.collection(STORE), (&id, read), &l).await
}

pub async fn drop_template(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let mut l = letters(records, org).await?;
    let at = l.templates.iter().position(|t| t.id == id);
    let gone = l.templates.remove(at.ok_or_else(no_template)?);
    keep(records, l).await?;
    Ok(json!({ "removed": gone.name }))
}

/// A day as people write it in a letter: `5 March 2026`.
fn long_day(day: &str) -> String {
    let month = day.get(..7).map(portal_engine::calendar::month_name);
    match (month, day.get(8..10).and_then(|d| d.parse::<u32>().ok())) {
        (Some(month), Some(d)) => format!("{d} {month}"),
        _ => day.to_owned(),
    }
}

async fn values_of(
    records: &Records,
    org: &str,
    emp: &RecordView,
) -> ApiResult<Map<String, Value>> {
    let v = &emp.values;
    let manager = match opt(v, "manager") {
        Some(id) => records.get(org, "employees", id).await?,
        None => None,
    };
    let pay = pay_now(records, org, &emp.id).await?;
    let currency = records.currency(org);
    let amount = |key: &str| {
        let x = to_paise(pay.as_ref()?[key].as_f64()?);
        (x > 0).then(|| format!("{currency} {}", plain(x)))
    };
    let organization = org_name(&records.db, org).await?;
    let day = long_day(&today(records, org).await);
    let mut out = Map::new();
    for (key, _) in VARIABLES {
        let text = match key {
            "firstName" => s(v, "name").split_whitespace().next().map(str::to_owned),
            "manager" => manager.as_ref().map(|m| s(&m.values, "name").to_owned()),
            "organization" => Some(organization.clone()),
            "today" => Some(day.clone()),
            "joinDate" | "exitDate" | "probationEndDate" => opt(v, key).map(long_day),
            "noticePeriodDays" => v.get(key).and_then(Value::as_f64).map(short),
            "salaryMonthly" => amount("gross"),
            "salaryYearly" => amount("annualCtc"),
            _ => opt(v, key).map(str::to_owned),
        };
        out.insert(key.into(), json!(text));
    }
    Ok(out)
}

/// A template with the person's details in it; what the record does not know stays as `{{name}}` and is listed.
pub async fn draft(
    records: &Records,
    org: &str,
    template: &str,
    emp: &RecordView,
) -> ApiResult<LetterInput> {
    let l = letters(records, org).await?;
    let t = l.templates.iter().find(|t| t.id == template);
    let t = t.ok_or_else(no_template)?;
    let values = values_of(records, org, emp).await?;
    let fill = |text: &str| {
        let mut out = text.to_owned();
        for (key, value) in &values {
            if let Some(value) = value.as_str() {
                out = out.replace(&format!("{{{{{key}}}}}"), value);
            }
        }
        out
    };
    Ok(LetterInput {
        employee: emp.id.clone(),
        kind: t.kind.clone(),
        title: fill(&t.title),
        text: fill(&t.text),
        ..LetterInput::default()
    })
}

/// The variables of a letter nobody has filled in yet.
pub fn missing(i: &LetterInput) -> Vec<String> {
    let words = format!("{}{}", i.title, i.text);
    let mut out: Vec<String> = variables_in(&words)
        .into_iter()
        .map(str::to_owned)
        .collect();
    out.sort();
    out.dedup();
    out
}

#[derive(Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LetterInput {
    /// The employee record's id.
    pub employee: String,
    pub kind: String,
    pub title: String,
    pub text: String,
    /// The employee sees it on the Employee portal.
    pub share: bool,
    /// It goes out by email as well.
    pub email: bool,
}

/// Every line is a paragraph; `# ` starts a heading and `- ` a list item.
fn blocks(text: &str) -> Vec<Block> {
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines
        .map(|line| {
            let (kind, words) = if let Some(rest) = line.strip_prefix("# ") {
                (Kind::Heading, rest)
            } else if let Some(rest) = line.strip_prefix("- ") {
                (Kind::Item("•".into()), rest)
            } else {
                (Kind::Text, line)
            };
            let bold = matches!(kind, Kind::Heading);
            let text = words.to_owned();
            Block {
                kind,
                runs: vec![Run { text, bold }],
            }
        })
        .collect()
}

async fn paper(records: &Records, org: &str, i: &LetterInput) -> ApiResult<Vec<u8>> {
    let mut c = check_words(records, org, &i.kind, &i.title, &i.text);
    if let Some(open) = missing(i).first() {
        c.fail(
            "text",
            format!("Replace {{{{{open}}}}} with the right words"),
        );
    }
    c.done()?;
    let organization = org_name(&records.db, org).await?;
    let title = i.title.trim();
    let print = || {
        let mut p = Pdf::new();
        p.line(&organization, true, 13.0)?;
        p.rule();
        p.down(14.0);
        p.line(title, true, 16.0)?;
        p.down(8.0);
        for b in blocks(&i.text) {
            p.block(&b)?;
        }
        p.finish(&organization, title)
    };
    pdf::or_print(print(), "letter")
}

/// Writes a letter: the PDF goes on the person's documents, and by email when asked.
pub async fn issue(
    records: &Records,
    org: &str,
    actor: &Actor,
    i: &LetterInput,
) -> ApiResult<Value> {
    let emp = store::employee(records, org, &i.employee).await?;
    let bytes = paper(records, org, i).await?;
    let to = if i.email {
        let to = address_of(&emp, false);
        Some(to.ok_or_else(|| conflict("There is no email address on this record"))?)
    } else {
        None
    };
    let (title, name) = (i.title.trim(), s(&emp.values, "name"));
    let file_name = format!("{title} {name}.pdf");
    let file = files::store(
        &records.db,
        org,
        &actor.email,
        &file_name,
        "application/pdf",
        &bytes,
    )
    .await?;
    let values = json!({
        "title": title, "employee": s(&emp.values, "email"), "area": "document", "kind": i.kind,
        "file": file.json(), "issuedOn": today(records, org).await, "shared": i.share,
    });
    let values = values.as_object().cloned().unwrap_or_default();
    let document = records
        .create(org, "documents", &values, None, actor)
        .await?;
    if let Some(to) = &to {
        let organization = org_name(&records.db, org).await?;
        let text = format!(
            "Hello {name},\n\nA letter from {organization} is attached: {title}.\n\n{organization}"
        );
        let d = Draft {
            kind: "letter",
            category: "transactional",
            subject: title,
            body: paragraphs(&text),
            keep: "",
            about: &document.id,
            file: Some(("document", &document.id)),
        };
        mails::queue(records, org, actor, (&emp, to), d).await?;
    }
    Ok(json!({ "document": document.id, "title": title, "shared": i.share, "emailedTo": to }))
}

// ---- routes ----

pub async fn list(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    read_all(&st.records, &org).await.map(Json)
}

pub async fn add_template(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<TemplateInput>,
) -> ApiResult<Response> {
    desk_user(&st, &headers, &org).await?;
    let t = save_template(&st.records, &org, None, &i).await?;
    Ok((StatusCode::CREATED, Json(t)).into_response())
}

pub async fn put_template(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(i): Json<TemplateInput>,
) -> ApiResult<Json<Template>> {
    desk_user(&st, &headers, &org).await?;
    let t = save_template(&st.records, &org, Some(&id), &i).await?;
    Ok(Json(t))
}

pub async fn remove_template(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    drop_template(&st.records, &org, &id).await.map(Json)
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct DraftInput {
    pub employee: String,
    pub template: String,
}

pub async fn draft_one(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<DraftInput>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    let emp = store::employee(&st.records, &org, &i.employee).await?;
    let d = draft(&st.records, &org, &i.template, &emp).await?;
    Ok(Json(json!({ "missing": missing(&d), "letter": d })))
}

pub async fn preview(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<LetterInput>,
) -> ApiResult<Response> {
    desk_user(&st, &headers, &org).await?;
    let bytes = paper(&st.records, &org, &i).await?;
    Ok(files::made("letter.pdf", "application/pdf", bytes))
}

pub async fn send(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<LetterInput>,
) -> ApiResult<Response> {
    let actor = desk_user(&st, &headers, &org).await?;
    let made = issue(&st.records, &org, &actor, &i).await?;
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_variables_and_the_shape_of_a_letter() {
        assert_eq!(variables_in("Dear {{ name }}, {{x"), ["name"]);
        assert_eq!(long_day("2026-03-05"), "5 March 2026");
        assert_eq!(long_day("soon"), "soon");
        let b = blocks("# Pay\n- one\n\nA line");
        assert!(matches!(b[0].kind, Kind::Heading) && b[0].runs[0].bold);
        assert!(matches!(b[1].kind, Kind::Item(_)) && b[1].runs[0].text == "one");
        assert!(matches!(b[2].kind, Kind::Text) && b.len() == 3);
    }
}
