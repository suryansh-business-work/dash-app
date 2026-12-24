//! What the team answers a visitor's request: a few words, a date, or both. The answer stays on the submission and the
//! visitor gets it by email. A second answer takes the place of the first, and the visitor is told again.

use crate::audience::NO_SUBMISSION;
use crate::mail::Letter;
use crate::routes::{live, member, view};
use crate::rules::{self, Errors, text};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

const SUBMISSIONS: &str = "submissions";
const TEXT_MAX: usize = 4000;
/// "Today" of the team may be yesterday here, in UTC.
const HALF_DAY_MS: i64 = 12 * 3_600_000;

pub fn routes() -> Router<AppState> {
    Router::new().route("/o/{org}/submissions/{id}/reply", post(route))
}

/// The answer; one of `text` and `date` is needed.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Reply {
    text: Option<String>,
    /// `2027-01-04`.
    date: Option<String>,
    /// `10:30`, only with a date.
    time: Option<String>,
    /// The version of the submission the writer saw: a second click never sends a second email.
    version: Option<i64>,
}

/// What is said, checked: the text, the date and the time, each blank for none.
struct Said {
    text: String,
    date: String,
    time: String,
}

fn is_time(s: &str) -> bool {
    let part = |p: &str, below: u8| p.len() == 2 && p.parse::<u8>().is_ok_and(|n| n < below);
    s.split_once(':')
        .is_some_and(|(h, m)| part(h, 24) && part(m, 60))
}

impl Reply {
    fn settle(&self, now: i64) -> Result<Said, Errors> {
        let trimmed = |v: &Option<String>| v.as_deref().unwrap_or_default().trim().to_owned();
        let said = Said {
            text: trimmed(&self.text),
            date: trimmed(&self.date),
            time: trimmed(&self.time),
        };
        let mut e = Errors::new();
        if said.text.is_empty() && said.date.is_empty() {
            e.insert("text".into(), "Write an answer or give a date.".into());
        }
        if said.text.chars().count() > TEXT_MAX {
            e.insert("text".into(), format!("Use {TEXT_MAX} characters or fewer"));
        }
        if !said.date.is_empty() {
            let today = rules::rfc3339(now - HALF_DAY_MS);
            let real = said.date.len() == 10
                && rules::instant(&format!("{}T00:00:00Z", said.date)).is_some();
            if !real {
                e.insert("date".into(), "Choose a date".into());
            } else if said.date.as_str() < &today[..10] {
                e.insert("date".into(), "Choose a day from today on".into());
            }
        }
        if !said.time.is_empty() {
            if said.date.is_empty() {
                e.insert("date".into(), "Choose the day of this time".into());
            } else if !is_time(&said.time) {
                e.insert("time".into(), "Use a time like 10:30".into());
            }
        }
        if e.is_empty() { Ok(said) } else { Err(e) }
    }
}

fn letter(s: &RecordView, said: &Said, moved: bool) -> Letter {
    let of = |key: &str| text(&s.values, key).unwrap_or_default();
    let about = of("subject");
    let mut lines: Vec<String> = said
        .text
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    if moved {
        lines.insert(0, "The date of your request has changed.".into());
    } else if lines.is_empty() {
        lines.push("We have a date for your request.".into());
    }
    Letter {
        kind: "visitor-answer",
        category: "transactional",
        subject: if about.is_empty() {
            "About your request".into()
        } else {
            format!("Re: {about}")
        },
        name: of("name"),
        lines,
        quote: of("message"),
        facts: vec![
            (
                "Date",
                if said.date.is_empty() {
                    String::new()
                } else {
                    rules::long_day(&said.date)
                },
            ),
            ("Time", said.time.clone()),
        ],
        ..Letter::default()
    }
}

/// Keeps the answer on the submission and emails it to the visitor.
pub async fn reply(
    records: &Records,
    org: &str,
    id: &str,
    given: &Reply,
    by: &str,
) -> ApiResult<RecordView> {
    let current = live(records, org, SUBMISSIONS, id, NO_SUBMISSION).await?;
    if text(&current.values, "status").as_deref() == Some("spam") {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "This is marked as spam. Change its status before you answer it.",
        ));
    }
    let said = given
        .settle(rules::now_millis())
        .map_err(ApiError::invalid)?;
    let when = (
        text(&current.values, "answerDate").unwrap_or_default(),
        text(&current.values, "answerTime").unwrap_or_default(),
    );
    let moved =
        !when.0.is_empty() && !said.date.is_empty() && (when.0 != said.date || when.1 != said.time);
    let mut values = current.values.clone();
    let or_none = |s: &str| if s.is_empty() { Value::Null } else { json!(s) };
    // A request with a date still has something to do.
    let status = if said.date.is_empty() {
        "resolved"
    } else {
        "in-progress"
    };
    for (key, value) in [
        ("answer", or_none(&said.text)),
        ("answerDate", or_none(&said.date)),
        ("answerTime", or_none(&said.time)),
        ("answeredAt", json!(rules::now_rfc3339())),
        ("answeredBy", json!(by)),
        ("status", json!(status)),
    ] {
        values.insert(key.into(), value);
    }
    let version = given.version.unwrap_or(current.version);
    let who = Actor::person(by);
    let saved = match records
        .update(org, SUBMISSIONS, id, &values, version, &who)
        .await?
    {
        Outcome::Done(saved) => saved,
        Outcome::Conflict(now) => return Err(ApiError::conflict(view(&now))),
        Outcome::NotFound => return Err(ApiError::not_found(NO_SUBMISSION)),
    };
    let to = text(&saved.values, "email").unwrap_or_default();
    letter(&saved, &said, moved)
        .send(records, org, &to, by)
        .await?;
    Ok(saved)
}

async fn route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(given): Json<Reply>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let saved = reply(&state.records, &org, &id, &given, &user.email).await?;
    Ok(Json(view(&saved)))
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ReplyArgs {
    /// The submission's record id.
    submission: String,
    /// What the visitor reads; an empty line starts a new paragraph. Needed without a date.
    #[serde(default)]
    text: Option<String>,
    /// The day given to the visitor, like 2027-01-04.
    #[serde(default)]
    date: Option<String>,
    /// The time on that day, like 10:30.
    #[serde(default)]
    time: Option<String>,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "reply_to_submission",
            "Answers a visitor's request with a text, a date or both. The visitor gets it by email at once; an earlier answer is replaced.",
            |call: ToolCall, a: ReplyArgs| async move {
                let given = Reply {
                    text: a.text,
                    date: a.date,
                    time: a.time,
                    version: None,
                };
                let (records, by) = (&call.state.records, &call.actor.email);
                let saved = reply(records, &call.org, &a.submission, &given, by).await?;
                Ok(view(&saved))
            },
        )
        .confirmed()
        .for_members(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_has_words_or_a_real_day_to_come() {
        let now = rules::instant("2026-12-24T06:00:00Z").unwrap();
        let of = |text: &str, date: &str, time: &str| {
            let some = |s: &str| Some(s.to_owned());
            let r = Reply {
                text: some(text),
                date: some(date),
                time: some(time),
                version: None,
            };
            r.settle(now)
                .map(|s| (s.text, s.date, s.time))
                .map_err(|e| e.into_keys().collect::<Vec<_>>())
        };
        assert_eq!(
            of(" Yes ", "2026-12-24", "09:05").unwrap(),
            ("Yes".into(), "2026-12-24".into(), "09:05".into())
        );
        // It is still the 23rd somewhere.
        assert!(of("", "2026-12-23", "").is_ok());
        for (text, date, time, wrong) in [
            (" ", "", "", "text"),
            (&"x".repeat(4001), "", "", "text"),
            ("", "2026-12-22", "", "date"),
            ("", "2027-02-30", "", "date"),
            ("", "tomorrow", "", "date"),
            ("Yes", "", "10:30", "date"),
            ("", "2027-01-04", "24:00", "time"),
            ("", "2027-01-04", "9:5", "time"),
            ("", "2027-01-04", "noon", "time"),
        ] {
            assert_eq!(of(text, date, time).unwrap_err(), [wrong], "{text} {date}");
        }
    }
}
