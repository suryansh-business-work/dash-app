//! Questions a person waits for that only a provider can answer: what is in the Slack workspace, what was said in a
//! channel. The question goes to Integrations as `communications.provider-requests.created`, which does it once and
//! answers with `integrations.provider-answers.created`. No key comes along, and both are `secret`: no other portal
//! keeps what they hold.

use mongodb::IndexModel;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{Actor, Records};
use serde_json::{Value, json};
use std::time::Duration;

/// The questions and their answers, until somebody read them.
pub const ASKS: &str = "_provider_asks";
const ASKED: &str = "communications.provider-requests.created";
pub const ANSWER: &str = "integrations.provider-answers.created";
const PREFIX: &str = "communications.provider-requests:";
const POLL: Duration = Duration::from_millis(100);
/// Integrations starts nothing that waited longer than 35 seconds, so what times out here does not happen later.
const WAIT: Duration = Duration::from_secs(50);
/// What Integrations knows without asking a provider is there at once, or Integrations is not.
const LOOK: Duration = Duration::from_secs(10);
/// What a page can do without does not hold it up for long.
const GLANCE: Duration = Duration::from_secs(4);

pub async fn ensure(records: &Records) -> Result<(), String> {
    let forget = IndexOptions::builder()
        .expire_after(Duration::from_secs(600))
        .build();
    let index = IndexModel::builder()
        .keys(doc! { "createdAt": 1 })
        .options(forget)
        .build();
    let coll = records.db.collection::<Document>(ASKS);
    coll.create_index(index).await.map_err(|e| e.to_string())?;
    Ok(())
}

/// Asks and waits. What the provider refuses comes back as a 400 with its reason.
pub async fn ask(
    records: &Records,
    org: &str,
    kind: &str,
    args: Value,
    actor: &Actor,
) -> ApiResult<Value> {
    wait(records, org, kind, args, actor, WAIT).await
}

/// Asks for a list Integrations keeps itself.
pub async fn look(records: &Records, org: &str, kind: &str, actor: &Actor) -> ApiResult<Value> {
    wait(records, org, kind, json!({}), actor, LOOK).await
}

/// Asks for a list a page can do without: none when Integrations does not answer soon.
pub async fn glance(
    records: &Records,
    org: &str,
    kind: &str,
    actor: &Actor,
) -> ApiResult<Option<Value>> {
    match wait(records, org, kind, json!({}), actor, GLANCE).await {
        Err(e) if e.status == axum::http::StatusCode::GATEWAY_TIMEOUT => Ok(None),
        said => said.map(Some),
    }
}

async fn wait(
    records: &Records,
    org: &str,
    kind: &str,
    args: Value,
    actor: &Actor,
    most: Duration,
) -> ApiResult<Value> {
    let id = uuid();
    let coll = records.db.collection::<Document>(ASKS);
    coll.insert_one(doc! {
        "_id": &id, "orgId": org, "kind": kind, "status": "queued", "answer": Bson::Null, "createdAt": DateTime::now(),
    })
    .await?;
    let values = json!({ "status": "queued", "kind": kind, "args": args, "secret": true });
    let data = json!({ "id": id, "title": kind, "values": values, "changed": [], "source": null });
    let ev = Envelope::new(ASKED, "communications", org, &actor.email, actor.hops, data);
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await?;
    records.outbox_ready.notify_one();
    let deadline = tokio::time::Instant::now() + most;
    while tokio::time::Instant::now() < deadline {
        let row = coll.find_one(doc! { "_id": &id, "orgId": org }).await?;
        let row = row.unwrap_or_default();
        let answer = row.get_str("answer").unwrap_or_default();
        match row.get_str("status").unwrap_or_default() {
            "queued" => tokio::time::sleep(POLL).await,
            done => {
                // What was said in a channel does not stay here.
                coll.delete_one(doc! { "_id": &id }).await?;
                return if done == "completed" {
                    serde_json::from_str(answer).map_err(|e| ApiError::internal(&e))
                } else {
                    Err(ApiError::bad_request(answer))
                };
            }
        }
    }
    Err(ApiError::new(
        axum::http::StatusCode::GATEWAY_TIMEOUT,
        "Integrations did not answer in time. Refresh to see what was done before you try again.",
    ))
}

fn uuid() -> String {
    mongodb::bson::oid::ObjectId::new().to_hex()
}

pub fn is_answer(ev: &Envelope) -> bool {
    ev.kind == ANSWER && ev.source == "integrations"
}

/// Keeps the answer for the one who waits. Only the first counts, and only for the organization that asked.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let source = ev.data["source"].as_str().unwrap_or_default();
    let Some(id) = source.strip_prefix(PREFIX) else {
        return Ok(());
    };
    let v = &ev.data["values"];
    let (status, answer) = if v["status"] == "completed" {
        ("completed", v["data"].to_string())
    } else {
        let why = v["error"].as_str().filter(|e| !e.is_empty());
        (
            "failed",
            why.unwrap_or("The provider refused this.").to_owned(),
        )
    };
    records
        .db
        .collection::<Document>(ASKS)
        .update_one(
            doc! { "_id": id, "orgId": &ev.org_id, "status": "queued" },
            doc! { "$set": { "status": status, "answer": answer } },
        )
        .await?;
    Ok(())
}
