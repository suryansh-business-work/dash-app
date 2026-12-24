//! What the organization's own apps and websites ask with a key (`apikeys.rs`), under `/api/legal/v1`:
//!
//! - `POST policies/pending`, `POST policies/accept`: what a person still has to accept, and that they did;
//! - `GET reports/reasons`, `POST reports`, `GET reports/verdicts`: content people report, and what to take down;
//! - `POST blocks`: one account blocked another, or stopped.
//!
//! The app answers for who its people are: keep the key on its server, never in a page or a phone.

use crate::apikeys::{BLOCKS, POLICIES, REPORTS, caller};
use crate::content_check::{self, CheckInput};
use crate::intake::read_form;
use crate::reports::{self, ReportInput};
use crate::routes::{self, clash, field_error, having, outstanding, record_acceptance, wording};
use crate::rules::{self, AcceptanceInput, text};
use axum::extract::{Query, State};
use axum::{Json, Router, http::HeaderMap, http::StatusCode, routing::get, routing::post};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// Who a call with a key is written down as.
const APP: &str = "app@legal";
pub const CHANGED: &str = "The wording has changed since. Ask for the pending policies again.";
const BLOCKED: &str = "blocked-accounts";
const VERDICTS: usize = 200;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/legal/v1/policies/pending", post(pending))
        .route("/legal/v1/policies/accept", post(accept))
        .route("/legal/v1/reports/reasons", get(reasons))
        .route("/legal/v1/reports/verdicts", get(verdicts))
        .route("/legal/v1/reports", post(report))
        .route("/legal/v1/content/check", post(content_check))
        .route("/legal/v1/blocks", post(block))
}

// ---- Policies ----

/// The published policies for everyone that `email` has not accepted in their current wording, in their order;
/// consent forms are personal and never asked for here.
async fn still_to_accept(records: &Records, org: &str, email: &str) -> ApiResult<Vec<Value>> {
    let mine = having(records, org, "acceptances", "email", email).await?;
    let mut left = outstanding(records, org, &mine).await?;
    left.retain(|p| {
        text(&p.values, "category").as_deref() != Some("consent")
            && rules::audience(&p.values) == rules::EVERYONE
    });
    let order = |p: &RecordView| {
        let at = p.values.get("sortOrder").and_then(Value::as_f64);
        at.unwrap_or_default()
    };
    left.sort_by(|a, b| order(a).total_cmp(&order(b)));
    let shown = |p: &RecordView| {
        let of = |k: &str| text(&p.values, k);
        let this = Some(p.id.as_str());
        json!({
            "id": p.id, "title": of("title"), "slug": of("slug"), "category": of("category"),
            "effectiveDate": of("effectiveDate"), "url": of("url"), "content": wording(&p.values),
            "contentHash": rules::content_hash(wording(&p.values)),
            // They accepted an earlier wording: the app can say that it changed.
            "acceptedBefore": mine.iter().any(|a| text(&a.values, "policy").as_deref() == this),
        })
    };
    Ok(left.iter().map(shown).collect())
}

#[derive(Deserialize)]
struct Whose {
    #[serde(default)]
    email: String,
}

async fn pending(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    let org = caller(&state, &headers, POLICIES).await?;
    let whose: Whose = read_form(body)?;
    let email = whose.email.trim().to_lowercase();
    if !rules::is_grievance_email(&email) {
        return Err(field_error("email", "Enter a valid email address"));
    }
    let left = still_to_accept(&state.records, &org, &email).await?;
    Ok(Json(json!({ "policies": left })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    id: String,
    /// The fingerprint of the wording the person was shown.
    content_hash: String,
}

#[derive(Deserialize)]
struct Yes {
    #[serde(default)]
    policies: Vec<Shown>,
    #[serde(flatten)]
    who: AcceptanceInput,
}

/// A person accepted the wordings they were shown. A wording that changed in between is not accepted: 409.
async fn accept(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let org = caller(&state, &headers, POLICIES).await?;
    let records = &state.records;
    let Yes { policies, mut who } = read_form(body)?;
    for p in &policies {
        let now = records.get(&org, "policies", &p.id).await?;
        // An internal policy is not there for an app.
        if now
            .as_ref()
            .is_some_and(|r| rules::audience(&r.values) != rules::EVERYONE)
        {
            return Err(field_error("policyIds", routes::POLICY_NOT_FOUND));
        }
        if now.is_some_and(|r| rules::content_hash(wording(&r.values)) != p.content_hash) {
            return Err(clash(CHANGED));
        }
    }
    who.policy_ids = Some(policies.into_iter().map(|p| p.id).collect());
    // Staff recorded nothing here: the person did it themselves.
    if who.method.as_deref().is_none_or(|m| m == "manual") {
        who.method = Some("account".into());
    }
    let saved = record_acceptance(records, &org, APP, &who).await?;
    let email = who.email.unwrap_or_default().trim().to_lowercase();
    let left = still_to_accept(records, &org, &email).await?;
    let answer = json!({ "accepted": saved.len(), "policies": left });
    Ok((StatusCode::CREATED, Json(answer)))
}

// ---- Reports ----

async fn reasons(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let org = caller(&state, &headers, REPORTS).await?;
    Ok(Json(reports::choices(&state.records, &org).await?))
}

/// Checks the text of a listing before the app publishes it: what was found, so the app can warn the person.
async fn content_check(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    let org = caller(&state, &headers, REPORTS).await?;
    let input: CheckInput = read_form(body)?;
    Ok(Json(
        content_check::check(&state.records, &org, APP, "app", &input).await?,
    ))
}

async fn report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let org = caller(&state, &headers, REPORTS).await?;
    let input: ReportInput = read_form(body)?;
    let r = reports::receive(&state.records, &org, APP, &input, "app").await?;
    let answer = json!({ "reference": text(&r.values, "reportNo") });
    Ok((StatusCode::CREATED, Json(answer)))
}

#[derive(Deserialize)]
struct Since {
    /// The `next` of the answer before; nothing starts at the beginning.
    #[serde(default)]
    after: String,
}

/// The state of content that was decided on, oldest first: what to take down, and what to show again.
async fn verdicts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(since): Query<Since>,
) -> ApiResult<Json<Value>> {
    let org = caller(&state, &headers, REPORTS).await?;
    let all = state
        .records
        .all(&org, reports::MODULE, &Map::new())
        .await?;
    let now = rules::now_rfc3339();
    Ok(Json(reports::verdicts(&all, &since.after, &now, VERDICTS)))
}

// ---- Blocked accounts ----

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Block {
    /// `block` or `unblock`.
    action: String,
    blocker_id: String,
    blocker_name: String,
    blocker_email: String,
    blocked_id: String,
    blocked_name: String,
    blocked_email: String,
}

impl Block {
    fn check(&self) -> Result<(), FieldErrors> {
        let mut e = FieldErrors::new();
        if !["block", "unblock"].contains(&self.action.as_str()) {
            e.insert("action".into(), "Send block or unblock".into());
        }
        for (side, id, name, email) in [
            (
                "blocker",
                &self.blocker_id,
                &self.blocker_name,
                &self.blocker_email,
            ),
            (
                "blocked",
                &self.blocked_id,
                &self.blocked_name,
                &self.blocked_email,
            ),
        ] {
            if id.trim().is_empty() || id.chars().count() > 200 {
                let say = "Send the account's id in your app".into();
                e.insert(format!("{side}Id"), say);
            }
            if name.chars().count() > 200 {
                let say = "Keep it under 200 characters".into();
                e.insert(format!("{side}Name"), say);
            }
            if !email.is_empty() && !rules::is_grievance_email(email) {
                let say = "Enter a valid email address".into();
                e.insert(format!("{side}Email"), say);
            }
        }
        if e.is_empty() && self.blocker_id.trim() == self.blocked_id.trim() {
            e.insert("blockedId".into(), "Nobody can block themselves".into());
        }
        if e.is_empty() { Ok(()) } else { Err(e) }
    }
}

/// Writes down that one account blocked another, or stopped. Each block is its own entry, so the log keeps every time
/// it happened; saying the same thing twice changes nothing.
async fn block(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    let org = caller(&state, &headers, BLOCKS).await?;
    let b: Block = read_form(body)?;
    b.check().map_err(ApiError::invalid)?;
    let records = &state.records;
    let (one, other) = (b.blocker_id.trim(), b.blocked_id.trim());
    let standing = Map::from_iter([
        ("blockerId".to_owned(), json!(one)),
        ("blockedId".to_owned(), json!(other)),
        ("active".to_owned(), json!(true)),
    ]);
    let now = records.all(&org, BLOCKED, &standing).await?;
    if b.action == "unblock" {
        for r in &now {
            let set = Map::from_iter([
                ("active".to_owned(), json!(false)),
                ("unblockedAt".to_owned(), json!(rules::now_rfc3339())),
            ]);
            routes::save(records, &org, BLOCKED, r, set, None, APP).await?;
        }
    } else if now.is_empty() {
        let named = |name: &str, id: &str| {
            let name = name.trim();
            if name.is_empty() { id } else { name }.to_owned()
        };
        let who = named(&b.blocker_name, one);
        let whom = named(&b.blocked_name, other);
        let mut values = standing;
        for (key, value) in [
            ("title", format!("{who} blocked {whom}")),
            ("blockerName", who),
            ("blockerEmail", b.blocker_email.to_lowercase()),
            ("blockedName", whom),
            ("blockedEmail", b.blocked_email.to_lowercase()),
            ("blockedAt", rules::now_rfc3339()),
        ] {
            values.insert(key.into(), json!(value));
        }
        let by = Actor::person(APP);
        records.create(&org, BLOCKED, &values, None, &by).await?;
    }
    Ok(Json(json!({ "blocked": b.action == "block" })))
}
