//! Telling the people who wait for a membership plan that it is open: one email to each of them, once per plan (`mails`,
//! as marketing: never to somebody who unsubscribed, and with a link to do so). Who was told is kept apart from the list,
//! so a second click sends only to those who joined since.

use crate::mails::{self, Letter, paragraph};
use crate::onboarding::say;
use crate::people::Caller;
use crate::routes::{invalid, one, str_of};
use crate::waitlist::{links, typed};
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::mcp::schemars;
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};

const ROWS: &str = "_plan_letters";
const PLANS: &str = "membership-plans";
const SUBSCRIBERS: &str = "membership-subscribers";
/// Emails of one go; a second click sends the rest.
const AT_ONCE: usize = 5000;

fn rows(records: &Records) -> Collection<Document> {
    records.db.collection(ROWS)
}

pub async fn ensure(records: &Records) -> ApiResult<()> {
    let once = IndexOptions::builder().unique(true).build();
    let person = doc! { "orgId": 1, "plan": 1, "email": 1 };
    let person = IndexModel::builder().keys(person).options(once).build();
    let letter = IndexModel::builder().keys(doc! { "letter": 1 }).build();
    rows(records).create_indexes([person, letter]).await?;
    Ok(())
}

/// Whether an event tells what became of one of these letters; the row of its address is marked with it.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if let Some((id, status, why)) = mails::result(ev) {
        let mine = doc! { "orgId": &ev.org_id, "letter": id };
        let set = doc! { "$set": { "status": status, "error": why.chars().take(300).collect::<String>() } };
        rows(records).update_one(mine, set).await?;
    }
    Ok(())
}

/// How many were told about each plan (by its id), and how many of them did not get it: `(told, not reached)`.
pub async fn told(records: &Records, org: &str) -> ApiResult<BTreeMap<String, (i64, i64)>> {
    let group = [
        doc! { "$match": { "orgId": org } },
        doc! { "$group": { "_id": { "plan": "$plan", "status": "$status" }, "n": { "$sum": 1 } } },
    ];
    let mut found = rows(records).aggregate(group).await?;
    let mut out: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    while found.advance().await? {
        let d = found.deserialize_current()?;
        let id = d.get_document("_id").cloned().unwrap_or_default();
        let n = i64::from(d.get_i32("n").unwrap_or_default());
        let line = out
            .entry(id.get_str("plan").unwrap_or_default().to_owned())
            .or_default();
        match id.get_str("status").unwrap_or_default() {
            "skipped" | "failed" => line.1 += n,
            _ => line.0 += n,
        }
    }
    Ok(out)
}

/// The people of one plan who wait to hear, and have not been told yet.
async fn waiting(records: &Records, org: &str, plan: &str) -> ApiResult<Vec<(String, String)>> {
    let matching = Map::from_iter([
        ("plan".to_owned(), json!(plan)),
        ("status".to_owned(), json!("subscribed")),
    ]);
    let all = records.all(org, SUBSCRIBERS, &matching).await?;
    let mut have: HashSet<String> = HashSet::new();
    let mut found = rows(records)
        .find(doc! { "orgId": org, "plan": plan })
        .await?;
    while found.advance().await? {
        have.insert(
            found
                .deserialize_current()?
                .get_str("email")
                .unwrap_or_default()
                .to_owned(),
        );
    }
    Ok(all
        .iter()
        .map(|s| {
            (
                str_of(&s.values, "email").to_lowercase(),
                str_of(&s.values, "name").to_owned(),
            )
        })
        .filter(|(email, _)| !email.is_empty() && !have.contains(email))
        .collect())
}

/// How many wait to be told about a plan.
pub async fn to_tell(records: &Records, org: &str, plan: &str) -> ApiResult<usize> {
    Ok(waiting(records, org, plan).await?.len())
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default)]
pub struct Tell {
    /// The id of the plan.
    pub plan: String,
    /// The subject of the email.
    pub subject: String,
    /// Its text. `{{name}}` is the person's name and `{{plan}}` the name of the plan.
    pub text: String,
}

/// Emails everybody who waits to hear about this plan and was not told yet, once each. Says how many that were, and how
/// many are left for another time.
pub async fn tell(records: &Records, org: &str, who: &Caller, input: &Tell) -> ApiResult<Value> {
    who.must_manage()?;
    let (subject, text) = (input.subject.trim(), input.text.trim());
    let mut wrong = FieldErrors::new();
    if subject.is_empty() || subject.chars().count() > 150 {
        wrong.insert("subject".into(), "Use from 1 to 150 characters.".into());
    }
    if text.is_empty() || text.chars().count() > 4000 {
        wrong.insert("text".into(), "Use from 1 to 4000 characters.".into());
    }
    if !wrong.is_empty() {
        return Err(invalid(wrong));
    }
    let plan = match records.get(org, PLANS, input.plan.trim()).await? {
        Some(p) if p.deleted_at.is_none() => p,
        _ => return Err(one("plan", "Choose a plan of the list.")),
    };
    if !records.events {
        let m = "Emails cannot be sent from this server now.";
        return Err(ApiError::new(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            m,
        ));
    }
    let called = str_of(&plan.values, "name").to_owned();
    let mut sent = 0;
    let mut letters = Vec::new();
    for (email, name) in waiting(records, org, &plan.id)
        .await?
        .into_iter()
        .take(AT_ONCE)
    {
        let id = mails::new_id();
        // Marked first, and only once: two clicks at the same time do not send two emails.
        let mine = doc! { "orgId": org, "plan": &plan.id, "email": &email };
        let row = doc! { "$setOnInsert": { "letter": &id, "status": "queued", "at": DateTime::now(), "by": &who.email } };
        if rows(records)
            .update_one(mine, row)
            .upsert(true)
            .await?
            .upserted_id
            .is_none()
        {
            continue;
        }
        // What somebody typed is repeated to an address somebody else may have typed: no link goes through.
        let name = Some(typed(&name)).filter(|n| !n.is_empty() && !links(n));
        let fill = |t: &str| {
            t.replace("{{name}}", name.as_deref().unwrap_or("there"))
                .replace("{{plan}}", &called)
        };
        let body = fill(text)
            .split("\n\n")
            .map(paragraph)
            .collect::<Vec<_>>()
            .concat();
        let letter = Letter {
            to: &email,
            category: "marketing",
            subject: &fill(subject),
            body,
        };
        letters.push(mails::envelope(org, &who.email, &id, &letter));
        sent += 1;
    }
    say(records, letters).await?;
    let left = to_tell(records, org, &plan.id).await?;
    Ok(json!({ "sent": sent, "left": left }))
}
