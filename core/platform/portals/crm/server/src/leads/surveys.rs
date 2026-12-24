//! Lead surveys: the organization's surveys (Settings › Lead surveys: questions in sections,
//! picked by lead type and category), and per lead every generation of one: filled by a teammate (MANUAL), sent as a
//! public link (LINK), filled in an app (APP), or sent through the survey's open link (OPEN, `open_surveys.rs`).
//!
//! - A link is an engine public page (`lead-survey`) good for one submission; the address is shown once, when made.
//!   Revoking it stops it; an answered or revoked link answers "no longer available".
//! - Answers are checked against the survey: a required question needs an answer ("Please answer <label>"), a choice
//!   must be one of the options, a single choice is one value.

use crate::leads::comms::{iso, s};
use crate::leads::model::valid_phone;
use crate::leads::{open_surveys, service};
use crate::rules::text;
use crate::store;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::links::{NewLink, PageCtx, PublicPage};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const SURVEYS: &str = "crm_lead_surveys";
pub const ENTRIES: &str = "crm_lead_survey_entries";
pub const PAGE: &str = "lead-survey";
pub const KINDS: [&str; 12] = [
    "SECTION", "TEXT", "TEXTAREA", "EMAIL", "PHONE", "NUMBER", "DATE", "MCQ", "DROPDOWN", "YESNO",
    "RATING", "NPS",
];
/// A rating goes from 1 to 5 unless the question says another end; "would you recommend us" (NPS) from 0 to 10.
const RATING_MAX: i64 = 5;
const RATING_ENDS: std::ops::RangeInclusive<i64> = 3..=10;
const PLACEHOLDER_MAX: usize = 200;
pub const NPS_MAX: i64 = 10;
pub const TITLE_MAX: usize = 200;
pub const LABEL_MAX: usize = 500;
pub const ANSWER_MAX: usize = 5000;
pub const QUESTIONS_MAX: usize = 200;
const PICTURE_MAX: usize = 2000;
const BUTTON_MAX: usize = 60;

/// One question (a SECTION starts a new step).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Question {
    /// Stable id; made from the position when left out.
    pub qid: String,
    /// SECTION, TEXT, TEXTAREA, EMAIL, PHONE, NUMBER, DATE (answered as YYYY-MM-DD), MCQ, DROPDOWN (one of the options), YESNO, RATING (1 to `max`) or NPS (0 to 10: how likely to recommend).
    #[serde(rename = "type")]
    pub kind: String,
    pub label: String,
    pub help: String,
    pub required: bool,
    /// MCQ only: more than one option may be picked.
    pub multi: bool,
    /// MCQ and DROPDOWN only.
    pub options: Vec<String>,
    /// MCQ only: the https address of a picture for each option, in the same order; empty for one without.
    pub pictures: Vec<String>,
    /// An example shown in the empty box of a question that is typed.
    pub placeholder: String,
    /// NUMBER only: the smallest answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    /// NUMBER: the largest answer. RATING: the end of the scale, 3 to 10 (5 when left out).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

impl Question {
    #[allow(clippy::cast_possible_truncation)]
    fn scale(&self) -> i64 {
        self.max.map_or(RATING_MAX, |m| m as i64)
    }
}

const TYPED: [&str; 5] = ["TEXT", "TEXTAREA", "EMAIL", "PHONE", "NUMBER"];

/// A survey as Settings saves it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct SurveyInput {
    pub title: String,
    pub description: String,
    /// A lead type (business, creator, …) or empty for every type.
    pub category: String,
    /// A lead category within the type, or empty.
    pub sub_category: String,
    pub active: Option<bool>,
    /// The https address of a wide picture above the survey, or empty.
    pub cover: String,
    /// The heading of the page after sending, or empty for the usual thank you.
    pub thanks_title: String,
    /// The words on a button of that page; needs `thanksLink`.
    pub thanks_button: String,
    /// The https address the button opens.
    pub thanks_link: String,
    /// Shows a bar with how much is answered.
    pub progress: bool,
    pub questions: Vec<Question>,
}

fn coll(records: &Records, name: &str) -> mongodb::Collection<Document> {
    store::coll(&records.db, name)
}

pub async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    store::coll(db, ENTRIES)
        .create_index(
            mongodb::IndexModel::builder()
                .keys(doc! { "org": 1, "lead": 1, "generatedAt": -1 })
                .build(),
        )
        .await?;
    Ok(())
}

/// What one can pick for a question; nothing for a question answered in words.
pub fn options_of(q: &Question) -> Vec<String> {
    match q.kind.as_str() {
        "MCQ" | "DROPDOWN" => q.options.clone(),
        "YESNO" => vec!["Yes".to_owned(), "No".to_owned()],
        "RATING" => (1..=q.scale()).map(|n| n.to_string()).collect(),
        "NPS" => (0..=NPS_MAX).map(|n| n.to_string()).collect(),
        _ => Vec::new(),
    }
}

/// An address on a public page (a picture, a button): https, or empty.
fn address(given: &str, of: &str) -> ApiResult<String> {
    let url = given.trim();
    let plain = url.len() <= PICTURE_MAX && !url.contains(|c: char| c.is_whitespace() || c == '"');
    if url.is_empty() || (plain && url.len() > 8 && url.starts_with("https://")) {
        return Ok(url.to_owned());
    }
    Err(ApiError::bad_request(format!(
        "{of} is an address that starts with https://"
    )))
}

fn short(given: &str, max: usize, of: &str) -> ApiResult<String> {
    let v = given.trim();
    if v.chars().count() > max {
        return Err(ApiError::bad_request(format!(
            "{of}: keep it under {max} characters."
        )));
    }
    Ok(v.to_owned())
}

/// The bounds a question keeps: a number's smallest and largest answer, the end of a rating.
#[allow(clippy::cast_precision_loss)]
fn bounds(q: &mut Question, at: usize) -> ApiResult<()> {
    let wrong = |what: &str| Err(ApiError::bad_request(format!("Question {at}: {what}")));
    match q.kind.as_str() {
        "NUMBER" => {
            if let (Some(min), Some(max)) = (q.min, q.max)
                && min > max
            {
                return wrong("the smallest number is above the largest.");
            }
        }
        "RATING" => {
            q.min = None;
            let whole = q
                .max
                .is_none_or(|m| m.fract() == 0.0 && RATING_ENDS.contains(&(q.scale())));
            if !whole {
                return wrong("a rating ends at a whole number from 3 to 10.");
            }
            q.max = q.max.filter(|m| *m != RATING_MAX as f64);
        }
        _ => {
            q.min = None;
            q.max = None;
        }
    }
    Ok(())
}

/// Checks and tidies a survey.
pub fn check(input: &SurveyInput) -> ApiResult<SurveyInput> {
    let mut out = input.clone();
    out.title = input.title.trim().to_owned();
    if out.title.is_empty() {
        return Err(ApiError::bad_request("Give the survey a title."));
    }
    if out.title.chars().count() > TITLE_MAX {
        return Err(ApiError::bad_request(format!(
            "Keep the title under {TITLE_MAX} characters."
        )));
    }
    out.cover = address(&input.cover, "Cover: a picture")?;
    out.thanks_title = short(&input.thanks_title, TITLE_MAX, "Thank-you title")?;
    out.thanks_button = short(&input.thanks_button, BUTTON_MAX, "Button")?;
    out.thanks_link = address(&input.thanks_link, "Button: its link")?;
    if out.thanks_button.is_empty() != out.thanks_link.is_empty() {
        return Err(ApiError::bad_request(
            "A button on the thank-you page needs both its words and its link.",
        ));
    }
    if input.questions.len() > QUESTIONS_MAX {
        return Err(ApiError::bad_request(format!(
            "A survey has at most {QUESTIONS_MAX} questions."
        )));
    }
    let mut seen = std::collections::HashSet::new();
    out.questions = Vec::new();
    for (i, q) in input.questions.iter().enumerate() {
        let mut q = q.clone();
        q.kind = q.kind.trim().to_uppercase();
        if !KINDS.contains(&q.kind.as_str()) {
            return Err(ApiError::bad_request(format!(
                "Question {}: pick Section, Text, Long text, Email, Phone, Number, Date, Choice, Dropdown, Yes or no, Rating or Recommendation.",
                i + 1
            )));
        }
        q.label = q.label.trim().to_owned();
        if q.label.is_empty() {
            return Err(ApiError::bad_request(format!(
                "Question {} needs a label.",
                i + 1
            )));
        }
        if q.label.chars().count() > LABEL_MAX {
            return Err(ApiError::bad_request(format!(
                "Question {}: keep the label under {LABEL_MAX} characters.",
                i + 1
            )));
        }
        q.qid = q.qid.trim().to_owned();
        if q.qid.is_empty() {
            q.qid = format!("q{}", i + 1);
        }
        while !seen.insert(q.qid.clone()) {
            q.qid = format!("{}_{}", q.qid, i + 1);
        }
        let given = std::mem::take(&mut q.options);
        let pictures = std::mem::take(&mut q.pictures);
        for (at, option) in given.iter().map(|o| o.trim()).enumerate() {
            if !option.is_empty() && !q.options.iter().any(|o| o == option) {
                q.options.push(option.to_owned());
                let url = pictures.get(at).map_or("", String::as_str);
                q.pictures
                    .push(address(url, &format!("Question {}: a picture", i + 1))?);
            }
        }
        let picks = matches!(q.kind.as_str(), "MCQ" | "DROPDOWN");
        if picks && q.options.len() < 2 {
            return Err(ApiError::bad_request(format!(
                "Question {}: a choice needs at least two options.",
                i + 1
            )));
        }
        if !picks {
            q.options.clear();
        }
        if q.kind != "MCQ" {
            q.multi = false;
            q.pictures.clear();
        }
        q.placeholder = if TYPED.contains(&q.kind.as_str()) {
            short(
                &q.placeholder,
                PLACEHOLDER_MAX,
                &format!("Question {}, example", i + 1),
            )?
        } else {
            String::new()
        };
        bounds(&mut q, i + 1)?;
        if q.options.is_empty() || q.pictures.iter().all(String::is_empty) {
            q.pictures.clear();
        }
        if q.kind == "SECTION" {
            q.required = false;
        }
        out.questions.push(q);
    }
    if !out.questions.iter().any(|q| q.kind != "SECTION") {
        return Err(ApiError::bad_request("Add at least one question."));
    }
    Ok(out)
}

/// The stepper's sections: a SECTION starts one; questions before the first go in a section named after the survey.
pub fn sections(title: &str, questions: &[Question]) -> Vec<Value> {
    let mut out: Vec<(String, String, Vec<Value>)> = Vec::new();
    for q in questions {
        if q.kind == "SECTION" {
            out.push((q.qid.clone(), q.label.clone(), Vec::new()));
            continue;
        }
        if out.is_empty() {
            out.push(("intro".into(), title.to_owned(), Vec::new()));
        }
        let kind = match (q.kind.as_str(), q.multi) {
            ("TEXTAREA", _) => "textarea",
            ("DATE", _) => "date",
            ("EMAIL", _) => "email",
            ("PHONE", _) => "phone",
            ("NUMBER", _) => "number",
            ("DROPDOWN", _) => "dropdown",
            ("MCQ", true) => "multi",
            ("MCQ" | "YESNO" | "RATING" | "NPS", _) => "single",
            _ => "text",
        };
        out.last_mut().expect("pushed").2.push(json!({
            "key": q.qid, "label": q.label, "kind": kind, "required": q.required, "options": options_of(q),
            "pictures": q.pictures,
            "hint": if q.help.is_empty() { Value::Null } else { json!(q.help) },
            "placeholder": q.placeholder, "min": if kind == "number" { json!(q.min) } else { Value::Null },
            "max": if kind == "number" { json!(q.max) } else { Value::Null },
        }));
    }
    out.into_iter()
        .filter(|(_, _, qs)| !qs.is_empty())
        .map(
            |(key, title, questions)| json!({ "key": key, "title": title, "questions": questions }),
        )
        .collect()
}

/// A real day as `YYYY-MM-DD`.
fn is_day(v: &str) -> bool {
    v.len() == 10 && DateTime::parse_rfc3339_str(format!("{v}T00:00:00Z")).is_ok()
}

/// What is wrong with a typed answer that has a form of its own: a day, an address, a number.
fn misfit(q: &Question, v: &str) -> Option<String> {
    let of = &q.label;
    match q.kind.as_str() {
        "DATE" if !is_day(v) => Some(format!("Pick a day for {of}")),
        "EMAIL" if !portal_engine::values::is_email(v) => {
            Some(format!("Enter an email address for {of}"))
        }
        "PHONE" if !valid_phone(v) => Some(format!("Enter a phone number for {of}")),
        "NUMBER" => match v.parse::<f64>().ok().filter(|n| n.is_finite()) {
            None => Some(format!("Enter a number for {of}")),
            Some(n) if q.min.is_some_and(|m| n < m) => {
                Some(format!("{of} is at least {}", q.min.unwrap_or_default()))
            }
            Some(n) if q.max.is_some_and(|m| n > m) => {
                Some(format!("{of} is at most {}", q.max.unwrap_or_default()))
            }
            Some(_) => None,
        },
        _ => None,
    }
}

/// Checks answers against the questions; returns only the known ones.
pub fn check_answers(
    questions: &[Question],
    answers: &Map<String, Value>,
) -> ApiResult<Map<String, Value>> {
    let mut out = Map::new();
    for q in questions.iter().filter(|q| q.kind != "SECTION") {
        let a = answers.get(&q.qid).cloned().unwrap_or(Value::Null);
        let value = match (q.kind.as_str(), q.multi) {
            ("MCQ", true) => {
                let list: Vec<String> = match &a {
                    Value::Array(x) => x
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect(),
                    Value::String(x) if !x.is_empty() => vec![x.clone()],
                    _ => Vec::new(),
                };
                if list.iter().any(|v| !q.options.contains(v)) {
                    return Err(ApiError::bad_request(format!(
                        "Pick from the options for {}",
                        q.label
                    )));
                }
                if list.is_empty() {
                    Value::Null
                } else {
                    json!(list)
                }
            }
            ("MCQ" | "DROPDOWN" | "YESNO" | "RATING" | "NPS", _) => {
                let v = a.as_str().unwrap_or_default().trim().to_owned();
                if !v.is_empty() && !options_of(q).contains(&v) {
                    return Err(ApiError::bad_request(format!(
                        "Pick from the options for {}",
                        q.label
                    )));
                }
                if v.is_empty() { Value::Null } else { json!(v) }
            }
            _ => {
                let v = a.as_str().unwrap_or_default().trim().to_owned();
                if v.chars().count() > ANSWER_MAX {
                    return Err(ApiError::bad_request(format!(
                        "Keep the answer to {} under {ANSWER_MAX} characters",
                        q.label
                    )));
                }
                if v.is_empty() {
                    Value::Null
                } else if let Some(wrong) = misfit(q, &v) {
                    return Err(ApiError::bad_request(wrong));
                } else {
                    json!(v)
                }
            }
        };
        if value.is_null() {
            if q.required {
                return Err(ApiError::bad_request(format!("Please answer {}", q.label)));
            }
            continue;
        }
        out.insert(q.qid.clone(), value);
    }
    Ok(out)
}

pub fn questions_of(d: &Document) -> Vec<Question> {
    d.get_array("questions")
        .ok()
        .and_then(|a| serde_json::to_value(a).ok())
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

pub fn survey_view(d: &Document) -> Value {
    let qs = questions_of(d);
    json!({
        "id": s(d, "_id"), "title": s(d, "title"), "description": s(d, "description"), "category": s(d, "category"),
        "subCategory": s(d, "subCategory"), "active": d.get_bool("active").unwrap_or(true), "cover": s(d, "cover"),
        "thanksTitle": s(d, "thanksTitle"), "thanksButton": s(d, "thanksButton"), "thanksLink": s(d, "thanksLink"),
        "progress": d.get_bool("progress").unwrap_or(false),
        "questions": qs, "sections": sections(&s(d, "title"), &qs), "share": open_surveys::share_view(d),
        "createdAt": iso(d, "createdAt"), "updatedAt": iso(d, "updatedAt"),
    })
}

/// Every survey of the organization.
pub async fn list_surveys(records: &Records, org: &str) -> ApiResult<Value> {
    let docs: Vec<Document> = coll(records, SURVEYS)
        .find(doc! { "org": org })
        .sort(doc! { "title": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(json!({ "surveys": docs.iter().map(survey_view).collect::<Vec<_>>() }))
}

pub async fn survey_doc(records: &Records, org: &str, id: &str) -> ApiResult<Document> {
    coll(records, SURVEYS)
        .find_one(doc! { "_id": id, "org": org })
        .await?
        .ok_or_else(|| ApiError::not_found("Survey not found"))
}

/// Creates a survey (no id) or replaces one.
pub async fn save_survey(
    records: &Records,
    org: &str,
    id: Option<&str>,
    input: &SurveyInput,
    by: &str,
) -> ApiResult<Value> {
    let c = check(input)?;
    let qs = mongodb::bson::to_bson(&c.questions).map_err(|e| ApiError::internal(&e))?;
    let now = DateTime::now();
    let set = doc! {
        "title": &c.title, "description": c.description.trim(), "category": c.category.trim(),
        "subCategory": c.sub_category.trim(), "active": c.active.unwrap_or(true), "questions": qs, "cover": &c.cover,
        "thanksTitle": &c.thanks_title, "thanksButton": &c.thanks_button, "thanksLink": &c.thanks_link, "progress": c.progress,
        "updatedAt": now, "updatedBy": by,
    };
    let id = match id {
        Some(id) => {
            let r = coll(records, SURVEYS)
                .update_one(doc! { "_id": id, "org": org }, doc! { "$set": set })
                .await?;
            if r.matched_count == 0 {
                return Err(ApiError::not_found("Survey not found"));
            }
            id.to_owned()
        }
        None => {
            let id = uuid::Uuid::new_v4().simple().to_string();
            let mut d = set;
            d.insert("_id", &id);
            d.insert("org", org);
            d.insert("createdAt", now);
            d.insert("createdBy", by);
            coll(records, SURVEYS).insert_one(d).await?;
            id
        }
    };
    Ok(survey_view(&survey_doc(records, org, &id).await?))
}

/// Deletes a survey with its open link and what came in through that; what leads answered stays in their logs.
pub async fn delete_survey(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let d = survey_doc(records, org, id).await?;
    open_surveys::forget_survey(records, org, &d).await?;
    coll(records, SURVEYS)
        .delete_one(doc! { "_id": id, "org": org })
        .await?;
    Ok(json!({ "ok": true }))
}

pub fn entry_view(d: &Document) -> Value {
    let answers = d
        .get_document("answers")
        .ok()
        .map(|a| Bson::Document(a.clone()).into_relaxed_extjson())
        .unwrap_or_else(|| json!({}));
    json!({
        "id": s(d, "_id"), "lead": s(d, "lead"), "survey": s(d, "survey"), "surveyTitle": s(d, "surveyTitle"),
        "source": s(d, "source"), "status": s(d, "status"), "link": d.get_str("link").ok(), "answers": answers,
        "generatedBy": s(d, "generatedBy"), "generatedAt": iso(d, "generatedAt"),
        "submittedBy": d.get_str("submittedBy").ok(), "submittedAt": iso(d, "submittedAt"),
        "revokedAt": iso(d, "revokedAt"),
    })
}

/// The surveys that fit the lead (active; same type or every type) and every generation for it, newest first.
pub async fn lead_surveys(records: &Records, org: &str, lead: &str) -> ApiResult<Value> {
    let l = service::lead(records, org, lead).await?;
    let kind = text(&l.values, "leadType").unwrap_or_default();
    let category = text(&l.values, "category").unwrap_or_default();
    let all: Vec<Document> = coll(records, SURVEYS)
        .find(doc! { "org": org, "active": true })
        .sort(doc! { "title": 1 })
        .await?
        .try_collect()
        .await?;
    let fits: Vec<Value> = all
        .iter()
        .filter(|d| {
            let c = s(d, "category");
            c.is_empty() || c.eq_ignore_ascii_case(&kind)
        })
        .map(survey_view)
        .collect();
    let suggested = all
        .iter()
        .find(|d| {
            s(d, "category").eq_ignore_ascii_case(&kind)
                && !category.is_empty()
                && s(d, "subCategory").eq_ignore_ascii_case(&category)
        })
        .or_else(|| {
            all.iter()
                .find(|d| s(d, "category").eq_ignore_ascii_case(&kind))
        })
        .map(|d| s(d, "_id"));
    let entries: Vec<Document> = coll(records, ENTRIES)
        .find(doc! { "org": org, "lead": lead })
        .sort(doc! { "generatedAt": -1 })
        .await?
        .try_collect()
        .await?;
    Ok(json!({
        "surveys": fits, "suggested": suggested, "leadType": kind, "category": category,
        "entries": entries.iter().map(entry_view).collect::<Vec<_>>(),
    }))
}

async fn entry_doc(records: &Records, org: &str, id: &str) -> ApiResult<Document> {
    coll(records, ENTRIES)
        .find_one(doc! { "_id": id, "org": org })
        .await?
        .ok_or_else(|| ApiError::not_found("Survey entry not found"))
}

/// Saves answers a teammate filled (a new MANUAL entry, or a change to an entry).
pub async fn save_response(
    records: &Records,
    org: &str,
    lead: &str,
    survey: &str,
    entry: Option<&str>,
    answers: &Map<String, Value>,
    by: &str,
) -> ApiResult<Value> {
    service::lead(records, org, lead).await?;
    let sd = survey_doc(records, org, survey).await?;
    let clean = check_answers(&questions_of(&sd), answers)?;
    let ans = mongodb::bson::to_document(&clean).map_err(|e| ApiError::internal(&e))?;
    let now = DateTime::now();
    let id = match entry {
        Some(e) => {
            let d = entry_doc(records, org, e).await?;
            if s(&d, "lead") != lead {
                return Err(ApiError::not_found("Survey entry not found"));
            }
            coll(records, ENTRIES)
                .update_one(doc! { "_id": e, "org": org }, doc! { "$set": { "answers": ans, "status": "filled", "submittedAt": now, "submittedBy": by } })
                .await?;
            e.to_owned()
        }
        None => {
            let id = uuid::Uuid::new_v4().simple().to_string();
            coll(records, ENTRIES)
                .insert_one(doc! {
                    "_id": &id, "org": org, "lead": lead, "survey": survey, "surveyTitle": s(&sd, "title"),
                    "source": "MANUAL", "status": "filled", "link": Bson::Null, "answers": ans,
                    "generatedBy": by, "generatedAt": now, "submittedBy": by, "submittedAt": now,
                })
                .await?;
            id
        }
    };
    Ok(entry_view(&entry_doc(records, org, &id).await?))
}

/// Makes a one-use public link to a survey for the lead; the address is in this answer only.
pub async fn create_link(
    records: &Records,
    org: &str,
    lead: &str,
    survey: &str,
    by: &str,
) -> ApiResult<Value> {
    service::lead(records, org, lead).await?;
    let sd = survey_doc(records, org, survey).await?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    let link = records
        .links()
        .create(
            org,
            NewLink::new(PAGE, &id, by)
                .max_uses(1)
                .data(json!({ "entry": id, "lead": lead, "survey": survey })),
        )
        .await?;
    coll(records, ENTRIES)
        .insert_one(doc! {
            "_id": &id, "org": org, "lead": lead, "survey": survey, "surveyTitle": s(&sd, "title"),
            "source": "LINK", "status": "pending", "link": &link.id, "answers": {},
            "generatedBy": by, "generatedAt": DateTime::now(), "submittedBy": Bson::Null, "submittedAt": Bson::Null,
        })
        .await?;
    let entry = entry_view(&entry_doc(records, org, &id).await?);
    Ok(json!({ "entry": entry, "url": link.url }))
}

/// Stops a pending link working.
pub async fn revoke_link(records: &Records, org: &str, entry: &str) -> ApiResult<Value> {
    let d = entry_doc(records, org, entry).await?;
    let Some(link) = d.get_str("link").ok().map(str::to_owned) else {
        return Err(ApiError::bad_request("This entry has no link."));
    };
    if s(&d, "status") != "pending" {
        return Err(ApiError::bad_request(
            "Only a link that is waiting for an answer can be revoked.",
        ));
    }
    records.links().revoke(org, &link).await?;
    coll(records, ENTRIES)
        .update_one(
            doc! { "_id": entry, "org": org },
            doc! { "$set": { "status": "revoked", "revokedAt": DateTime::now() } },
        )
        .await?;
    Ok(entry_view(&entry_doc(records, org, entry).await?))
}

/// Removes an entry (its link stops working too).
pub async fn delete_entry(records: &Records, org: &str, entry: &str) -> ApiResult<Value> {
    let d = entry_doc(records, org, entry).await?;
    if let Ok(link) = d.get_str("link")
        && s(&d, "status") == "pending"
    {
        records.links().revoke(org, link).await?;
    }
    coll(records, ENTRIES)
        .delete_one(doc! { "_id": entry, "org": org })
        .await?;
    Ok(json!({ "ok": true }))
}

pub async fn count(records: &Records, org: &str, lead: &str) -> ApiResult<u64> {
    Ok(coll(records, ENTRIES)
        .count_documents(doc! { "org": org, "lead": lead })
        .await?)
}

/// A deleted lead's entries (and their links) go with it.
pub async fn forget(records: &Records, org: &str, lead: &str) -> ApiResult<()> {
    let pending: Vec<Document> = coll(records, ENTRIES)
        .find(doc! { "org": org, "lead": lead, "status": "pending" })
        .await?
        .try_collect()
        .await?;
    for d in pending {
        if let Ok(link) = d.get_str("link") {
            let _ = records.links().revoke(org, link).await;
        }
    }
    coll(records, ENTRIES)
        .delete_many(doc! { "org": org, "lead": lead })
        .await?;
    open_surveys::forget_lead(records, org, lead).await
}

async fn page_survey(ctx: &PageCtx) -> ApiResult<(Document, Document)> {
    let entry = ctx.data["entry"].as_str().unwrap_or_default();
    let e = coll(&ctx.records, ENTRIES)
        .find_one(doc! { "_id": entry, "org": &ctx.org })
        .await?
        .ok_or_else(|| ApiError::not_found("This survey link is invalid or has been revoked."))?;
    if s(&e, "status") == "revoked" {
        return Err(ApiError::not_found(
            "This survey link is invalid or has been revoked.",
        ));
    }
    let sd = survey_doc(&ctx.records, &ctx.org, &s(&e, "survey"))
        .await
        .map_err(|_| ApiError::not_found("This survey link is invalid or has been revoked."))?;
    Ok((e, sd))
}

/// What a public page says of a survey, whoever may answer it.
pub fn face(d: &Document, questions: &[Question]) -> Value {
    json!({
        "title": s(d, "title"), "description": s(d, "description"), "cover": s(d, "cover"),
        "thanksTitle": s(d, "thanksTitle"), "thanksButton": s(d, "thanksButton"), "thanksLink": s(d, "thanksLink"),
        "progress": d.get_bool("progress").unwrap_or(false), "sections": sections(&s(d, "title"), questions),
    })
}

/// The public survey page (`/s/<token>`): its title, steps and whether it was answered.
pub fn public_page() -> PublicPage {
    PublicPage::new(PAGE, |ctx: PageCtx| async move {
        let (e, sd) = page_survey(&ctx).await?;
        let mut page = face(&sd, &questions_of(&sd));
        page["submitted"] = json!(s(&e, "status") == "filled");
        Ok(page)
    })
    .on_submit(|ctx: PageCtx, body: Value| async move {
        let (e, sd) = page_survey(&ctx).await?;
        if s(&e, "status") == "filled" {
            return Err(ApiError::bad_request("This survey has already been submitted."));
        }
        let empty = Map::new();
        let answers = body.get("answers").and_then(Value::as_object).unwrap_or(&empty);
        let clean = check_answers(&questions_of(&sd), answers)?;
        let ans = mongodb::bson::to_document(&clean).map_err(|e| ApiError::internal(&e))?;
        coll(&ctx.records, ENTRIES)
            .update_one(
                doc! { "_id": s(&e, "_id"), "org": &ctx.org },
                doc! { "$set": { "answers": ans, "status": "filled", "submittedAt": DateTime::now(), "submittedBy": "link" } },
            )
            .await?;
        let who = match service::lead(&ctx.records, &ctx.org, &s(&e, "lead")).await {
            Ok(lead) => text(&lead.values, "name").unwrap_or_default(),
            Err(_) => String::new(),
        };
        open_surveys::answered(&ctx.records, &ctx.org, &s(&sd, "title"), "link", &who).await;
        Ok(json!({ "ok": true }))
    })
}

#[cfg(test)]
mod unit {
    use super::*;

    fn q(kind: &str, label: &str, required: bool, multi: bool, options: &[&str]) -> Question {
        Question {
            kind: kind.into(),
            label: label.into(),
            required,
            multi,
            options: options.iter().map(|o| (*o).to_owned()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn surveys_sections_and_answers() {
        let input = SurveyInput {
            title: " Venue fit ".into(),
            questions: vec![
                q("text", "Your name", true, false, &[]),
                q("SECTION", "Space", false, false, &[]),
                q("MCQ", "Seats", true, false, &["10", "20", "20"]),
                q("MCQ", "Days", false, true, &["Sat", "Sun"]),
                q("TEXTAREA", "Anything else", false, false, &["ignored"]),
            ],
            ..Default::default()
        };
        let c = check(&input).unwrap();
        assert_eq!(c.title, "Venue fit");
        assert_eq!(c.questions[0].qid, "q1");
        assert_eq!(c.questions[2].options, vec!["10", "20"]);
        assert!(c.questions[4].options.is_empty());
        let secs = sections(&c.title, &c.questions);
        assert_eq!(secs.len(), 2);
        assert_eq!(secs[0]["title"], "Venue fit");
        assert_eq!(secs[1]["questions"][1]["kind"], "multi");
        let mut a = Map::new();
        a.insert("q1".into(), json!("Asha"));
        assert_eq!(
            check_answers(&c.questions, &a).unwrap_err().message,
            "Please answer Seats"
        );
        a.insert("q3".into(), json!("99"));
        assert!(check_answers(&c.questions, &a).is_err());
        a.insert("q3".into(), json!("20"));
        a.insert("q4".into(), json!(["Sun"]));
        a.insert("zz".into(), json!("dropped"));
        let ok = check_answers(&c.questions, &a).unwrap();
        assert_eq!(
            Value::Object(ok),
            json!({ "q1": "Asha", "q3": "20", "q4": ["Sun"] })
        );
        let mut bikes = q("MCQ", "Bike", false, false, &["Red", "", "Red", "Blue"]);
        bikes.pictures = ["", "", "", " https://cdn.test/blue.jpg "]
            .map(str::to_owned)
            .into();
        let shown = |question: Question, cover: &str| {
            check(&SurveyInput {
                title: "x".into(),
                cover: cover.into(),
                questions: vec![question],
                ..Default::default()
            })
        };
        let kept = shown(bikes.clone(), " https://cdn.test/top.jpg ").unwrap();
        assert_eq!(kept.cover, "https://cdn.test/top.jpg");
        assert_eq!(kept.questions[0].options, ["Red", "Blue"]);
        assert_eq!(
            sections("x", &kept.questions)[0]["questions"][0]["pictures"],
            json!(["", "https://cdn.test/blue.jpg"])
        );
        assert!(shown(bikes.clone(), "http://cdn.test/top.jpg").is_err());
        bikes.pictures[3] = "javascript:alert(1)".into();
        assert_eq!(
            shown(bikes, "").unwrap_err().message,
            "Question 1: a picture is an address that starts with https://"
        );
        let scales = check(&SurveyInput {
            title: "x".into(),
            questions: vec![
                q("rating", "Stars", true, true, &["ignored"]),
                q("NPS", "Recommend us?", false, false, &[]),
            ],
            ..Default::default()
        })
        .unwrap()
        .questions;
        assert!(!scales[0].multi && scales[0].options.is_empty());
        let shown = sections("x", &scales);
        assert_eq!(
            shown[0]["questions"][0]["options"],
            json!(["1", "2", "3", "4", "5"])
        );
        assert_eq!(shown[0]["questions"][1]["kind"], "single");
        let given = |stars: &str, nps: &str| {
            let a = json!({ "q1": stars, "q2": nps });
            check_answers(&scales, a.as_object().unwrap()).is_ok()
        };
        assert!(given("5", "0") && given("1", ""));
        assert!(!given("6", "0") && !given("5", "11") && !given("", "3"));
        let days = check(&SurveyInput {
            title: "x".into(),
            questions: vec![q("date", "Opening day", true, true, &["ignored"])],
            ..Default::default()
        })
        .unwrap()
        .questions;
        assert_eq!(sections("x", &days)[0]["questions"][0]["kind"], "date");
        let day = |v: &str| check_answers(&days, json!({ "q1": v }).as_object().unwrap());
        assert_eq!(
            Value::Object(day(" 2028-02-29 ").unwrap()),
            json!({ "q1": "2028-02-29" })
        );
        let fits = |question: Question| {
            check(&SurveyInput {
                title: "x".into(),
                questions: vec![question],
                ..Default::default()
            })
        };
        for (label, kind, good, bad) in [
            ("Mail", "email", "asha@green.test", "asha at green"),
            ("Phone", "phone", "+91 98765 43210", "call me"),
            ("Pick", "dropdown", "b", "c"),
            ("Open", "yesno", "Yes", "Maybe"),
        ] {
            let mut one = q(kind, label, false, true, &["a", "b"]);
            one.placeholder = "example".into();
            let kept = fits(one).unwrap().questions;
            let given = |v: &str| check_answers(&kept, json!({ "q1": v }).as_object().unwrap());
            assert_eq!(given(good).unwrap()["q1"], good);
            assert!(given(bad).is_err(), "{label}");
            assert!(!kept[0].multi);
            assert_eq!(
                kept[0].placeholder.is_empty(),
                kept[0].kind != "EMAIL" && kept[0].kind != "PHONE"
            );
        }
        let mut seats = q("NUMBER", "Seats", false, false, &[]);
        (seats.min, seats.max) = (Some(10.0), Some(99.5));
        let kept = fits(seats.clone()).unwrap().questions;
        assert_eq!(sections("x", &kept)[0]["questions"][0]["max"], 99.5);
        let given = |v: &str| {
            check_answers(&kept, json!({ "q1": v }).as_object().unwrap())
                .map_or_else(|e| e.message, |ok| ok["q1"].as_str().unwrap().to_owned())
        };
        assert_eq!(given(" 20 "), "20");
        assert_eq!(given("9"), "Seats is at least 10");
        assert_eq!(given("100"), "Seats is at most 99.5");
        assert_eq!(given("NaN"), "Enter a number for Seats");
        seats.max = Some(1.0);
        assert!(fits(seats).is_err());
        let mut stars = q("RATING", "Stars", false, false, &[]);
        stars.max = Some(3.0);
        assert_eq!(
            options_of(&fits(stars.clone()).unwrap().questions[0]).len(),
            3
        );
        for end in [2.0, 3.5, 11.0] {
            stars.max = Some(end);
            assert!(fits(stars.clone()).is_err());
        }
        let after = |button: &str, link: &str| {
            check(&SurveyInput {
                title: "x".into(),
                thanks_button: button.into(),
                thanks_link: link.into(),
                questions: vec![q("TEXT", "Name", false, false, &[])],
                ..Default::default()
            })
        };
        assert!(after("See our work", "https://green.test").is_ok());
        assert!(after("See our work", "").is_err());
        assert!(after("See our work", "javascript:alert(1)").is_err());
        for wrong in ["2027-02-29", "29/02/2028", "soon"] {
            assert_eq!(
                day(wrong).unwrap_err().message,
                "Pick a day for Opening day"
            );
        }
        assert_eq!(day("").unwrap_err().message, "Please answer Opening day");
        assert!(
            check(&SurveyInput {
                title: "x".into(),
                questions: vec![q("MCQ", "One", false, false, &["a"])],
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            check(&SurveyInput {
                title: "x".into(),
                questions: vec![q("SECTION", "S", false, false, &[])],
                ..Default::default()
            })
            .is_err()
        );
    }
}
