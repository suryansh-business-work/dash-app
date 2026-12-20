//! Looking at a contact: one person at a time, with a reason, written down before it is shown. The log keeps who, when,
//! why and whose, never the number itself, for two years.

use super::{partner, people, posts};
use crate::rules::now_millis;
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::stamp;
use serde::Deserialize;
use serde_json::{Value, json};

pub const LOG: &str = "_gig_contact_log";
const DAY_MS: i64 = 24 * 3_600_000;
const KEEP_DAYS: i64 = 730;
/// Contacts one person may open in a day: enough to staff a job, not to copy the directory.
const A_DAY: u64 = 50;
/// The rows the log shows.
const SHOWN: i64 = 200;

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct Whose {
    /// A freelancer's id. Without it: the partner who posted the gig.
    freelancer: String,
    /// The gig it is about.
    gig: String,
}

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(LOG)
}

/// Writes down that `by` looks at `name`'s contact now, or refuses.
async fn write(
    records: &Records,
    org: &str,
    by: &str,
    (kind, id, name): (&str, &str, &str),
    gig: Option<&RecordView>,
    reason: &str,
) -> ApiResult<()> {
    let reason = reason.trim();
    if !(3..=500).contains(&reason.chars().count()) {
        let help = "Say why you need it, in 3 to 500 characters".to_owned();
        return Err(ApiError::invalid([("reason".to_owned(), help)].into()));
    }
    let since = DateTime::from_millis(now_millis() - DAY_MS);
    let today = doc! { "org": org, "by": by, "at": { "$gte": since } };
    if table(records).count_documents(today).await? >= A_DAY {
        let enough = format!("You looked at {A_DAY} contacts in a day. Go on tomorrow.");
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, enough));
    }
    let row = doc! {
        "org": org, "by": by, "kind": kind, "whose": id, "name": name, "reason": reason, "at": DateTime::now(),
        "gig": gig.map(|g| g.id.clone()), "gigTitle": gig.map(posts::title),
        "expireAt": DateTime::from_millis(now_millis() + KEEP_DAYS * DAY_MS),
    };
    table(records).insert_one(row).await?;
    Ok(())
}

/// A contact for someone of the team, when the settings let them see it.
pub async fn by_staff(
    records: &Records,
    org: &str,
    by: &str,
    manages: bool,
    whose: &Whose,
    reason: &str,
) -> ApiResult<Value> {
    let s = super::setup::load(records, org).await?;
    if !s.may_reveal(manages) {
        let no = "Only the organization's owners and admins can look at contacts.";
        return Err(ApiError::forbidden(no));
    }
    let gig = match whose.gig.as_str() {
        "" => None,
        id => Some(posts::live(records, org, id).await?),
    };
    if whose.freelancer.is_empty() {
        let gig = gig.ok_or_else(|| ApiError::not_found("Say whose contact you need."))?;
        let p = partner::of(records, org, &gig.id).await?;
        let p = p.ok_or_else(|| ApiError::not_found("The team posted this gig itself."))?;
        let it = ("partner", p.email.as_str(), p.name.as_str());
        write(records, org, by, it, Some(&gig), reason).await?;
        return Ok(json!({ "name": p.name, "email": p.email, "phone": p.phone }));
    }
    of_freelancer(records, org, by, &whose.freelancer, gig.as_ref(), reason).await
}

pub async fn of_freelancer(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    gig: Option<&RecordView>,
    reason: &str,
) -> ApiResult<Value> {
    let p = people::get(records, org, id).await?;
    let it = ("freelancer", p.id.as_str(), p.profile.name.as_str());
    write(records, org, by, it, gig, reason).await?;
    Ok(json!({ "name": p.profile.name, "email": p.email, "phone": p.profile.phone }))
}

/// Who looked at whose contact, the newest first.
pub async fn log(records: &Records, org: &str) -> ApiResult<Value> {
    let table = table(records);
    let rows = table
        .find(doc! { "org": org })
        .sort(doc! { "at": -1 })
        .limit(SHOWN);
    let rows: Vec<Document> = rows.await?.try_collect().await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            let of = |key: &str| r.get_str(key).unwrap_or_default();
            json!({
                "id": r.get_object_id("_id").map(|id| id.to_hex()).ok(), "by": of("by"), "kind": of("kind"), "name": of("name"),
                "reason": of("reason"), "gigTitle": of("gigTitle"), "at": r.get_datetime("at").ok().map(|at| stamp(*at)),
            })
        })
        .collect();
    Ok(json!({ "items": items }))
}

/// The name of someone who took their profile down leaves the log too.
pub async fn unname(records: &Records, org: &str, id: &str) -> ApiResult<()> {
    let theirs = doc! { "org": org, "kind": "freelancer", "whose": id };
    let set = doc! { "$set": { "name": "Someone who left" } };
    table(records).update_many(theirs, set).await?;
    Ok(())
}
