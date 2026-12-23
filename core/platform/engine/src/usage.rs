//! How DashApp's own pages are used (README "Use of DashApp itself"): the shell (`ui/src/feedback/usage.ts`) sends
//! what a signed-in person did on a portal's pages, in batches, here; the portal tells the Analytics portal with
//! `<portal>.usage.created` under the organization. Analytics counts pages and clicks, and keeps the steps of a visit
//! for a replay only where the organization switched that on.
//!
//! Nothing typed leaves the browser: a field says only that it was changed. Of the person only a hash goes along, and
//! emails and long numbers in any text are masked here once more.

use crate::error::{ApiError, ApiResult};
use crate::events::{Envelope, OUTBOX};
use crate::http::AppState;
use crate::links::token_hash;
use crate::ratelimit::{Limit, client_ip};
use crate::records::Records;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use mongodb::bson::Document;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

/// A batch every few seconds from each open page.
const CALLS: Limit = Limit::per_minute(30, 3000);
/// Steps one batch carries at most, and boxes one picture of a page.
pub const MOST_STEPS: usize = 300;
pub const MOST_BOXES: usize = 200;
const MOST_TEXT: usize = 120;
const DEEPEST: usize = 4;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    /// The visit, made up by the page: a random id per tab.
    session: String,
    steps: Vec<Value>,
}

/// Text without emails and long numbers, cut short.
pub fn masked(text: &str) -> String {
    static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"[^\s@<>"'(/]+@[^\s@<>"')/]+\.[A-Za-z]{2,}"#).expect("a pattern")
    });
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d{6,}").expect("a pattern"));
    let text: String = text.chars().take(MOST_TEXT).collect();
    let text = EMAIL.replace_all(&text, "[email]");
    NUMBER.replace_all(&text, "#").into_owned()
}

/// A step as it may travel: known shapes only, short texts, few boxes, nothing deep.
pub fn clean(v: &Value, depth: usize) -> Value {
    match v {
        Value::String(s) => Value::String(masked(s)),
        Value::Number(_) | Value::Bool(_) | Value::Null => v.clone(),
        _ if depth >= DEEPEST => Value::Null,
        Value::Array(list) => Value::Array(
            list.iter()
                .take(MOST_BOXES)
                .map(|x| clean(x, depth + 1))
                .collect(),
        ),
        Value::Object(m) => Value::Object(
            m.iter()
                .take(24)
                .map(|(k, x)| (k.chars().take(24).collect(), clean(x, depth + 1)))
                .collect::<Map<String, Value>>(),
        ),
    }
}

async fn tell(records: &Records, org: &str, values: Value) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let me = &records.def.id;
    let data = json!({ "title": "Use of DashApp", "values": values, "changed": [] });
    let ev = Envelope::new(&format!("{me}.usage.created"), me, org, "usage", 0, data);
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await?;
    records.outbox_ready.notify_one();
    Ok(())
}

async fn report(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(sent): Json<Batch>,
) -> ApiResult<StatusCode> {
    let (user, _) = state.org(&headers, &org).await?;
    let ip = client_ip(&headers);
    state.limiter.check("usage", ip.as_deref(), &org, CALLS)?;
    let session: String = sent.session.chars().take(40).collect();
    if session.trim().is_empty() || sent.steps.is_empty() {
        return Err(ApiError::bad_request(
            "Send a session and at least one step.",
        ));
    }
    let steps: Vec<Value> = sent
        .steps
        .iter()
        .filter(|s| s.get("k").and_then(Value::as_str).is_some())
        .take(MOST_STEPS)
        .map(|s| clean(s, 0))
        .collect();
    let person = token_hash(&format!("{org}|{}", user.email.to_lowercase()));
    let values = json!({ "session": session, "person": person, "steps": steps });
    tell(&state.records, &org, values).await?;
    Ok(StatusCode::ACCEPTED)
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/o/{org}/usage", post(report))
}

/// Whether an event is a portal's batch of use (`<portal>.usage.created`).
pub fn is_usage(kind: &str, source: &str) -> bool {
    kind.strip_prefix(source) == Some(".usage.created")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Harness, member_event, org_event, sso};
    use axum::http::Method;

    #[test]
    fn steps_carry_no_people_and_little_text() {
        assert_eq!(
            masked("Mail asha@acme.com about 9876543210"),
            "Mail [email] about #"
        );
        let deep =
            json!({ "k": "frame", "boxes": [[1, 2, { "a": { "b": [1] } }]], "x": "y".repeat(300) });
        let c = clean(&deep, 0);
        assert_eq!(c["boxes"][0][2]["a"], Value::Null, "too deep");
        assert_eq!(c["x"].as_str().unwrap().len(), MOST_TEXT);
        let many = Value::Array(vec![json!(1); 500]);
        assert_eq!(clean(&many, 0).as_array().unwrap().len(), MOST_BOXES);
        assert!(is_usage("crm.usage.created", "crm") && !is_usage("crm.usage.created", "hr"));
    }

    #[tokio::test]
    async fn a_page_tells_how_it_is_used() {
        let h = Harness::new(crate::testdata::SAMPLE, true, true).await;
        h.send(org_event("acme", 1, "Acme")).await;
        h.send(member_event("acme", "max@acme.com", "member", &["crm"], 1))
            .await;
        let path = "/api/o/acme/usage";
        let batch = json!({ "session": "s1", "steps": [
            { "k": "view", "t": 1, "page": "/o/:org/m/deals", "w": 1280, "h": 800 },
            { "k": "click", "t": 2, "label": "Write to asha@acme.com", "x": 10, "y": 20 },
            { "no": "kind" },
        ] });
        let (s, _) = h.call(Method::POST, path, Some(batch.clone()), None).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        let max = sso("max@acme.com", false);
        let (s, _) = h
            .call(
                Method::POST,
                path,
                Some(json!({ "session": " ", "steps": [] })),
                Some(&max),
            )
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        let (s, _) = h.call(Method::POST, path, Some(batch), Some(&max)).await;
        assert_eq!(s, StatusCode::ACCEPTED);
        let told = h.told("crm.usage.created").await;
        assert_eq!(told.len(), 1);
        let steps = told[0]["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[1]["label"], "Write to [email]");
        assert_eq!(told[0]["person"].as_str().unwrap().len(), 64);
        assert!(!told[0].to_string().contains("max@acme.com"));
        h.drop().await;
    }
}
