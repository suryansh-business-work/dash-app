//! The health of an account: everyone starts with 100 points, and owners and admins give or take points with a reason
//! the person sees. Nothing is deleted: what was corrected keeps what it was, and what was taken back no longer counts.
//! Each entry has a number; an appeal in the Legal portal that quotes it shows here, and an accepted one lifts it.
//! Kept in `member_points`, apart from the records, and it follows a person who changes their email.

use crate::access;
use crate::people::{self, Caller};
use crate::routes::{invalid, now_rfc3339, one};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mongodb::bson::{Document, doc, oid::ObjectId};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::tenancy;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const POINTS: &str = "member_points";
/// Every change of an appeal in the Legal portal.
pub const APPEALS: &str = "legal.appeals.";
const BASE: i64 = 100;
/// At least this much is good, and at least this much is fair; anything less is low.
const GOOD: i64 = 70;
const FAIR: i64 = 40;

pub fn router() -> Router<AppState> {
    let one = "/o/{org}/admin/members/{email}/health/{id}";
    Router::new()
        .route(
            "/o/{org}/admin/members/{email}/health",
            get(read_route).post(give_route),
        )
        .route(one, put(correct_route))
        .route(&format!("{one}/remove"), post(remove_route))
}

pub fn bindings() -> [String; 1] {
    [format!("{APPEALS}*")]
}

/// Points given or taken once.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(rename(deserialize = "_id"))]
    id: String,
    /// What an appeal quotes.
    number: String,
    points: i64,
    reason: String,
    by: String,
    at: String,
    /// What it was before each correction, the oldest first.
    #[serde(default)]
    was: Vec<Before>,
    /// Taken back or lifted: it stays in the list and no longer counts.
    removed: Option<Removed>,
    appeal: Option<Appeal>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Before {
    points: i64,
    reason: String,
    by: String,
    at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Removed {
    at: String,
    by: String,
    reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Appeal {
    number: String,
    /// pending, accepted or denied.
    status: String,
    note: String,
}

fn entries(records: &Records) -> Collection<Document> {
    records.db.collection(POINTS)
}

pub async fn ensure(records: &Records) -> Result<(), mongodb::error::Error> {
    let once = IndexOptions::builder().unique(true).build();
    entries(records)
        .create_indexes([
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "email": 1, "at": -1 })
                .build(),
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "number": 1 })
                .options(once)
                .build(),
        ])
        .await
        .map(|_| ())
}

/// The entries of `email` belong to `to` now.
pub async fn rename(records: &Records, org: &str, from: &str, to: &str) -> ApiResult<()> {
    let theirs = doc! { "orgId": org, "email": from };
    entries(records)
        .update_many(theirs, doc! { "$set": { "email": to } })
        .await?;
    Ok(())
}

async fn list(records: &Records, org: &str, email: &str) -> ApiResult<Vec<Entry>> {
    let mut rows = records
        .db
        .collection::<Entry>(POINTS)
        .find(doc! { "orgId": org, "email": email })
        .sort(doc! { "at": -1, "_id": -1 })
        .await?;
    let mut all = Vec::new();
    while rows.advance().await? {
        all.push(rows.deserialize_current()?);
    }
    Ok(all)
}

/// The points that count, the score from 0 to 100 and its band.
fn score(all: &[Entry]) -> (i64, i64, &'static str) {
    let counted = all.iter().filter(|e| e.removed.is_none());
    let sum = counted.map(|e| e.points).sum::<i64>();
    let score = (BASE + sum).clamp(0, BASE);
    let band = match score {
        GOOD.. => "good",
        FAIR.. => "fair",
        _ => "low",
    };
    (sum, score, band)
}

// ---- Reading ----

/// People see their own; owners and admins everyone's.
pub async fn read(records: &Records, org: &str, who: &Caller, email: &str) -> ApiResult<Value> {
    let email = email.trim().to_lowercase();
    let missing = || ApiError::not_found("This person is not in the organization.");
    if email != who.email.to_lowercase() && !who.rank.manages() {
        return Err(missing());
    }
    who.must_see(records, org, &email).await?;
    let members = tenancy::members(&records.db, org).await?;
    let here = members.iter().any(|m| m.email == email);
    if !here && people::profile_of(records, org, &email).await?.is_none() {
        return Err(missing());
    }
    let items = list(records, org, &email).await?;
    let (sum, score, band) = score(&items);
    Ok(
        json!({ "email": email, "base": BASE, "sum": sum, "score": score, "band": band, "items": items }),
    )
}

// ---- Changing ----

#[derive(Debug, Deserialize)]
pub struct Points {
    /// 1 to 100 gives points, -1 to -100 takes them.
    pub points: i64,
    #[serde(default)]
    pub reason: String,
}

impl Points {
    fn checked(&self) -> ApiResult<(i64, String)> {
        let mut wrong = FieldErrors::new();
        if self.points == 0 || self.points.abs() > BASE {
            let message = "Use a whole number from 1 to 100.";
            wrong.insert("points".into(), message.into());
        }
        match access::reason(&self.reason) {
            Ok(reason) if wrong.is_empty() => return Ok((self.points, reason)),
            Ok(_) => {}
            Err(more) => wrong.extend(more),
        }
        Err(invalid(wrong))
    }
}

/// Nobody changes their own points while someone else could.
async fn may(records: &Records, org: &str, who: &Caller, email: &str) -> ApiResult<String> {
    who.must_manage()?;
    let email = email.trim().to_lowercase();
    let what = "change your own points";
    who.must_change(records, org, &email).await?;
    tenancy::not_your_own(&records.db, org, &who.email, &email, what).await?;
    Ok(email)
}

pub async fn give(
    records: &Records,
    org: &str,
    who: &Caller,
    email: &str,
    input: &Points,
) -> ApiResult<Value> {
    let email = may(records, org, who, email).await?;
    let (points, reason) = input.checked()?;
    read(records, org, who, &email).await?; // whether there is such a person
    let id = ObjectId::new().to_hex();
    let number = format!("P-{}", id[16..].to_uppercase());
    let row = doc! {
        "_id": id, "orgId": org, "email": &email, "number": number, "points": points, "reason": reason,
        "by": people::address(&who.email), "at": now_rfc3339(), "was": [],
    };
    entries(records).insert_one(row).await?;
    read(records, org, who, &email).await
}

/// The entry that still counts, or why it cannot change any more.
async fn counted(records: &Records, org: &str, email: &str, id: &str) -> ApiResult<Entry> {
    let all = list(records, org, email).await?;
    let found = all.into_iter().find(|e| e.id == id);
    let entry = found.ok_or_else(|| ApiError::not_found("These points are not there any more."))?;
    if entry.removed.is_some() {
        return Err(gone());
    }
    Ok(entry)
}

fn gone() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "These points were taken back already.",
    )
}

/// Changes an entry that still is as `entry` was read.
async fn change(records: &Records, org: &str, entry: &Entry, update: Document) -> ApiResult<()> {
    let same = doc! { "_id": &entry.id, "orgId": org, "points": entry.points, "reason": &entry.reason, "removed": null };
    let done = entries(records).update_one(same, update).await?;
    if done.matched_count == 0 {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "Someone changed these points meanwhile. Look again.",
        ));
    }
    Ok(())
}

pub async fn correct(
    records: &Records,
    org: &str,
    who: &Caller,
    (email, id): (&str, &str),
    input: &Points,
) -> ApiResult<Value> {
    let email = may(records, org, who, email).await?;
    let (points, reason) = input.checked()?;
    let entry = counted(records, org, &email, id).await?;
    if entry.points == points && entry.reason == reason {
        return Err(one("points", "Nothing changed."));
    }
    let before = doc! { "points": entry.points, "reason": &entry.reason, "by": people::address(&who.email), "at": now_rfc3339() };
    let update =
        doc! { "$set": { "points": points, "reason": reason }, "$push": { "was": before } };
    change(records, org, &entry, update).await?;
    read(records, org, who, &email).await
}

pub async fn remove(
    records: &Records,
    org: &str,
    who: &Caller,
    (email, id): (&str, &str),
    reason: &str,
) -> ApiResult<Value> {
    let email = may(records, org, who, email).await?;
    let reason = access::reason(reason).map_err(invalid)?;
    let entry = counted(records, org, &email, id).await?;
    let removed = doc! { "at": now_rfc3339(), "by": people::address(&who.email), "reason": reason };
    change(
        records,
        org,
        &entry,
        doc! { "$set": { "removed": removed } },
    )
    .await?;
    read(records, org, who, &email).await
}

// ---- Appeals ----

/// An appeal that quotes the number of a deduction of the one who appeals: its state shows with the points, and once
/// it is accepted they no longer count.
pub async fn on_appeal(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let text = |k: &str| ev.data["values"][k].as_str().unwrap_or_default().trim();
    let email = text("appellantEmail").to_lowercase();
    let said = ["subject", "account", "remark", "message"].map(text);
    let said = said.join(" ").to_uppercase();
    if ev.org_id.is_empty() || email.is_empty() || !said.contains("P-") {
        return Ok(());
    }
    let news = Appeal {
        number: text("appealNo").to_owned(),
        status: text("status").to_owned(),
        note: text("decisionNote").to_owned(),
    };
    for entry in list(records, &ev.org_id, &email).await? {
        if entry.points > 0 || !said.contains(&entry.number) {
            continue;
        }
        // News may come late: what was decided is not waiting again.
        let decided = entry
            .appeal
            .as_ref()
            .is_some_and(|a| a.number == news.number && a.status != "pending");
        if decided {
            continue;
        }
        let mut set = doc! { "appeal": { "number": &news.number, "status": &news.status, "note": &news.note } };
        if news.status == "accepted" && entry.removed.is_none() {
            let by = people::address(text("decidedBy"));
            let reason = format!("Appeal {} was accepted.", news.number);
            set.insert(
                "removed",
                doc! { "at": now_rfc3339(), "by": by, "reason": reason },
            );
        }
        entries(records)
            .update_one(
                doc! { "_id": &entry.id, "orgId": &ev.org_id },
                doc! { "$set": set },
            )
            .await?;
    }
    Ok(())
}

// ---- Routes ----

async fn read_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(read(&state.records, &org, &who, &email).await?))
}

async fn give_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
    Json(input): Json<Points>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let now = give(&state.records, &org, &who, &email, &input).await?;
    Ok((StatusCode::CREATED, Json(now)))
}

async fn correct_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email, id)): Path<(String, String, String)>,
    Json(input): Json<Points>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let which = (email.as_str(), id.as_str());
    Ok(Json(
        correct(&state.records, &org, &who, which, &input).await?,
    ))
}

#[derive(Deserialize)]
struct Why {
    #[serde(default)]
    reason: String,
}

async fn remove_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email, id)): Path<(String, String, String)>,
    Json(input): Json<Why>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let which = (email.as_str(), id.as_str());
    Ok(Json(
        remove(&state.records, &org, &who, which, &input.reason).await?,
    ))
}
