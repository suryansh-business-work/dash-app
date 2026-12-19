//! What somebody outside asks and what became of it: an application, a document to check, another service, a question.
//! All are `partner-cases` records with a conversation. The organization answers in Admin ([`super::hear`]); Admin hears
//! of each change here by the record's own events.

use super::{Paper, Question, text, uploads};
use crate::fmt::today;
use crate::mirror::SYSTEM;
use crate::store::{Values, field_error, next_number, refuse, save};
use portal_engine::error::ApiResult;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::is_date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const MODULE: &str = "partner-cases";
/// States nobody leaves by writing.
const DECIDED: [&str; 3] = ["approved", "declined", "withdrawn"];
const LINES: usize = 200;

/// Something said about a case.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    /// `them` (outside) or `team`.
    pub from: String,
    pub by: String,
    pub text: String,
    pub at: String,
}

impl Line {
    pub fn new(from: &str, by: &str, text: &str) -> Self {
        Self {
            from: from.into(),
            by: by.into(),
            text: text.into(),
            at: portal_engine::values::stamp(mongodb::bson::DateTime::now()),
        }
    }
}

pub fn get<'a>(r: &'a RecordView, key: &str) -> &'a str {
    r.values
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
}

pub fn lines(r: &RecordView) -> Vec<Line> {
    serde_json::from_str(get(r, "thread")).unwrap_or_default()
}

/// The conversation with one more line.
pub fn with(r: &RecordView, line: Line) -> Value {
    let mut all = lines(r);
    all.push(line);
    json!(serde_json::to_string(&all).unwrap_or_default())
}

/// What somebody asks for, before it is a record.
#[derive(Debug, Default)]
pub struct Ask {
    pub kind: &'static str,
    pub title: String,
    pub email: String,
    /// The partner's id; empty for an applicant.
    pub partner: String,
    pub about: String,
    pub more: Values,
    pub files: Vec<Value>,
    pub message: String,
}

pub async fn open(records: &Records, org: &str, ask: Ask) -> ApiResult<RecordView> {
    let number = next_number(records, org, MODULE).await?;
    let mut v = ask.more;
    for (k, value) in [
        ("title", json!(ask.title)),
        ("number", json!(format!("P-{number:04}"))),
        ("kind", json!(ask.kind)),
        ("status", json!("open")),
        ("email", json!(ask.email)),
        ("about", json!(ask.about)),
        ("files", json!(ask.files)),
    ] {
        v.insert(k.into(), value);
    }
    if !ask.partner.is_empty() {
        v.insert("partner".into(), json!(ask.partner));
    }
    if !ask.message.is_empty() {
        let first = [Line::new("them", &ask.email, &ask.message)];
        let first = serde_json::to_string(&first).unwrap_or_default();
        v.insert("thread".into(), json!(first));
    }
    let by = Actor::person(&ask.email);
    records.create(org, MODULE, &v, None, &by).await
}

/// What the person it is about may read of it: never who in the team wrote.
pub fn shown(r: &RecordView) -> Value {
    let said: Vec<Value> = lines(r)
        .iter()
        .map(|l| {
            let by = if l.from == "team" { "" } else { &l.by };
            json!({ "from": l.from, "by": by, "text": l.text, "at": l.at })
        })
        .collect();
    let answers: Value = serde_json::from_str(get(r, "answers")).unwrap_or(Value::Null);
    let mut out = json!({
        "id": r.id, "version": r.version, "createdAt": r.created_at, "updatedAt": r.updated_at, "thread": said,
        "answers": answers, "files": r.values.get("files").filter(|f| f.is_array()).cloned().unwrap_or(json!([])),
    });
    for key in [
        "number", "kind", "title", "status", "about", "name", "company",
    ] {
        out[key] = json!(get(r, key));
    }
    out
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Reply {
    pub text: String,
    /// Ids of files sent before.
    pub files: Vec<String>,
}

/// The person writes again: an answer to a question puts the case back with the team.
pub async fn reply(
    records: &Records,
    org: &str,
    case: &RecordView,
    email: &str,
    said: &Reply,
) -> ApiResult<RecordView> {
    if DECIDED.contains(&get(case, "status")) {
        return Err(refuse("This is decided. Send a new request."));
    }
    let words = text("text", &said.text, 4000, Some("Write a message."))?;
    if lines(case).len() >= LINES {
        return Err(refuse("This conversation is full. Send a new request."));
    }
    let more = uploads::own(records, org, email, &said.files).await?;
    let mut set = Map::from_iter([(
        "thread".to_owned(),
        with(case, Line::new("them", email, &words)),
    )]);
    if !more.is_empty() {
        let mut all = case.values.get("files").and_then(Value::as_array).cloned();
        let all = all.get_or_insert_default();
        all.extend(more);
        if all.len() > uploads::MAX_FILES * 2 {
            return Err(field_error("files", "This request has enough files."));
        }
        set.insert("files".into(), json!(all));
    }
    let next = match get(case, "status") {
        "waiting" => "in-review",
        "closed" => "open",
        same => same,
    };
    set.insert("status".into(), json!(next));
    save(records, org, MODULE, case, set, email).await
}

/// The person takes it back while nobody decided.
pub async fn withdraw(
    records: &Records,
    org: &str,
    case: &RecordView,
    email: &str,
) -> ApiResult<RecordView> {
    if DECIDED.contains(&get(case, "status")) || get(case, "status") == "closed" {
        return Err(refuse("This is decided, so it cannot be taken back."));
    }
    let set = Map::from_iter([("status".to_owned(), json!("withdrawn"))]);
    save(records, org, MODULE, case, set, email).await
}

/// The decision or the words of the team, as Admin told them. Answers the case as it is now, or none when somebody wrote
/// at the same moment.
pub async fn answered(
    records: &Records,
    org: &str,
    case: &RecordView,
    said: &Value,
    hops: u32,
) -> ApiResult<Option<RecordView>> {
    let word = |k: &str| said[k].as_str().unwrap_or_default();
    let mut set = Values::new();
    if !word("text").is_empty() {
        set.insert(
            "thread".into(),
            with(case, Line::new("team", "", word("text"))),
        );
    }
    if !word("status").is_empty() {
        set.insert("status".into(), json!(word("status")));
        if DECIDED.contains(&word("status")) {
            set.insert("decidedOn".into(), json!(today().to_string()));
        }
    }
    if !word("partner").is_empty() {
        set.insert("partner".into(), json!(word("partner")));
    }
    let mut values = case.values.clone();
    values.extend(set);
    let by = Actor {
        email: SYSTEM.into(),
        hops: hops + 1,
    };
    let saved = records.update(org, MODULE, &case.id, &values, case.version, &by);
    match saved.await? {
        Outcome::Done(r) => Ok(Some(r)),
        _ => Ok(None),
    }
}

/// The answers to the organization's own questions, checked, as `[{ label, value }]`: the questions may change later.
pub fn answers(questions: &[Question], given: &Map<String, Value>) -> ApiResult<Value> {
    let mut out = Vec::new();
    for q in questions {
        let key = format!("answers.{}", q.key);
        let raw = match given.get(&q.key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        let max = if q.kind == "longtext" { 4000 } else { 300 };
        let need = q.required.then_some("Answer this question.");
        let said = text(&key, &raw, max, need)?;
        if said.is_empty() {
            continue;
        }
        let wrong = match q.kind.as_str() {
            "number" => (
                said.parse::<f64>().is_ok_and(f64::is_finite),
                "Enter a number.",
            ),
            "date" => (is_date(&said), "Choose a date."),
            "url" => (
                said.starts_with("https://") || said.starts_with("http://"),
                "Enter an address that starts with https://.",
            ),
            "select" => (q.options.contains(&said), "Choose one of the answers."),
            _ => (true, ""),
        };
        if !wrong.0 {
            return Err(field_error(&key, wrong.1));
        }
        out.push(json!({ "label": q.label, "value": said }));
    }
    Ok(json!(serde_json::to_string(&out).unwrap_or_default()))
}

/// Where each asked document stands: `missing`, or the state of the newest one sent.
pub fn papers(asked: &[Paper], sent: &[RecordView]) -> Vec<Value> {
    let state = |p: &Paper| {
        let mut all = sent.iter().filter(|r| get(r, "about") == p.key);
        let newest = all.rfind(|r| get(r, "status") != "withdrawn");
        newest.map_or(("missing", ""), |r| (get(r, "status"), r.id.as_str()))
    };
    let line = |p: &Paper| {
        let (status, case) = state(p);
        json!({ "key": p.key, "label": p.label, "required": p.required, "status": status, "case": case })
    };
    asked.iter().map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(key: &str, kind: &str, required: bool) -> Question {
        Question {
            key: key.into(),
            label: key.to_uppercase(),
            kind: kind.into(),
            required,
            options: vec!["Red".into()],
            ..Question::default()
        }
    }

    fn given(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn answers_are_checked_by_their_kind_and_keep_the_question() {
        let all = [
            q("n", "number", true),
            q("d", "date", false),
            q("u", "url", false),
            q("s", "select", false),
            q("t", "text", false),
        ];
        let good =
            json!({ "n": 4, "d": "2026-12-01", "u": "https://a.example", "s": "Red", "x": "y" });
        let kept = answers(&all, &given(good)).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(kept.as_str().unwrap()).unwrap()[0],
            json!({ "label": "N", "value": "4" })
        );
        assert!(!kept.as_str().unwrap().contains("\"y\""));
        for bad in [
            json!({}),
            json!({ "n": "four" }),
            json!({ "n": "1", "d": "tomorrow" }),
            json!({ "n": "1", "u": "javascript:alert(1)" }),
            json!({ "n": "1", "s": "Blue" }),
            json!({ "n": "1", "t": "x".repeat(301) }),
        ] {
            assert!(answers(&all, &given(bad.clone())).is_err(), "{bad}");
        }
    }
}
