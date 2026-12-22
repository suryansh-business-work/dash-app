//! The channels of the organization's Slack workspace, so an alert rule is pointed at one by choosing it. Finance holds
//! no key: it asks Integrations (`finance.connection-requests.created`, kind `slack.channels`) and hears the answer as
//! `integrations.connection-answers.created`, whose `source` is `finance.connection-requests:<id>`.

use axum::http::StatusCode;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::Records;
use portal_engine::seal::token;
use serde_json::{Value, json};
use std::time::Duration;

const ASKS: &str = "finance_connection_requests";
/// What Integrations says about a request.
pub const HEARD: &str = "integrations.connection-answers.created";
const SOURCE: &str = "finance.connection-requests:";
/// Integrations does not do a request older than 35 seconds, so nobody waits longer.
const WAIT: Duration = Duration::from_secs(32);
const POLL: Duration = Duration::from_millis(100);

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(ASKS)
}

/// Answers are kept for a day, so the one waiting can read them.
pub async fn ensure_indexes(records: &Records) -> ApiResult<()> {
    let keep = mongodb::options::IndexOptions::builder()
        .expire_after(Duration::from_secs(86_400))
        .build();
    let by_time = IndexModel::builder()
        .keys(doc! { "at": 1 })
        .options(keep)
        .build();
    table(records).create_index(by_time).await?;
    Ok(())
}

fn unreachable(why: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::BAD_GATEWAY, why)
}

/// Asks Integrations for the workspace's channels and waits for the answer: `{ team, channels: [{ id, name, private, member }] }`.
/// A refusal says what Integrations or Slack said (no Slack connection, a bad token).
pub async fn channels(records: &Records, org: &str, by: &str) -> ApiResult<Value> {
    if !records.events {
        return Err(unreachable(
            "Integrations is not reachable here: this portal runs without events.",
        ));
    }
    let id = token(12);
    let values =
        json!({ "status": "queued", "kind": "slack.channels", "connection": "", "args": {} });
    table(records)
        .insert_one(doc! { "_id": &id, "orgId": org, "status": "queued", "asked": values.to_string(), "at": DateTime::now() })
        .await?;
    let data = json!({ "id": id, "title": "slack.channels", "values": values, "changed": [], "source": null });
    let ask = Envelope::new(
        "finance.connection-requests.created",
        "finance",
        org,
        by,
        0,
        data,
    );
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ask.outbox_doc())
        .await?;
    records.outbox_ready.notify_one();
    let end = tokio::time::Instant::now() + WAIT;
    loop {
        let row = table(records)
            .find_one(doc! { "_id": &id })
            .await?
            .unwrap_or_default();
        match row.get_str("status").unwrap_or_default() {
            "answered" => {
                let said = serde_json::from_str(row.get_str("answer").unwrap_or("null"));
                return said.map_err(|_| unreachable("The answer was unreadable. Try again."));
            }
            "failed" => {
                let why = row.get_str("error").unwrap_or_default();
                return Err(unreachable(if why.is_empty() {
                    "Slack could not be asked."
                } else {
                    why
                }));
            }
            _ => {}
        }
        if tokio::time::Instant::now() >= end {
            return Err(unreachable(
                "Integrations did not answer in time. Check the Slack connection there and try again.",
            ));
        }
        tokio::time::sleep(POLL).await;
    }
}

/// Keeps Integrations' answer to one of this portal's requests.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some(id) = ev.data["source"]
        .as_str()
        .and_then(|s| s.strip_prefix(SOURCE))
    else {
        return Ok(());
    };
    let v = &ev.data["values"];
    let set = if v["status"] == "completed" {
        doc! { "status": "answered", "answer": v["data"].to_string() }
    } else {
        doc! { "status": "failed", "error": v["error"].as_str().unwrap_or("Slack could not be asked.") }
    };
    let which = doc! { "_id": id, "orgId": &ev.org_id, "status": "queued" };
    table(records)
        .update_one(which, doc! { "$set": set })
        .await?;
    Ok(())
}

/// What a rule's destination must look like for its channel; `None` when it is fine. A Slack destination is the id of
/// a channel chosen from the workspace (older rules may hold a name like `#finance`).
pub fn destination_problem(channel: &str, to: &str) -> Option<&'static str> {
    let to = to.trim();
    match channel {
        "email" if !to.contains('@') || to.contains(char::is_whitespace) => {
            Some("Enter an email address.")
        }
        "slack" if to.is_empty() || to.contains(char::is_whitespace) => {
            Some("Choose a Slack channel.")
        }
        "whatsapp"
            if to.trim_start_matches('+').len() < 8
                || !to
                    .trim_start_matches('+')
                    .chars()
                    .all(|c| c.is_ascii_digit()) =>
        {
            Some("Enter a WhatsApp number with its country code.")
        }
        _ => None,
    }
}

/// For tests: while `work` runs, answers every request of `org` the way Integrations would. Gives back what `work`
/// gave and the `{ kind, connection, args }` of every request, oldest first.
#[cfg(test)]
pub async fn serve<T>(
    h: &portal_engine::testing::Harness,
    org: &str,
    work: impl std::future::Future<Output = T>,
    brain: impl Fn(&Value) -> Result<Value, String>,
) -> (T, Vec<Value>) {
    let mut asked = Vec::new();
    let mut work = std::pin::pin!(work);
    loop {
        tokio::select! {
            out = &mut work => return (out, asked),
            id = next(h, org) => {
                let values = sent(h, &id).await;
                let back = match brain(&values) {
                    Ok(data) => json!({ "kind": values["kind"], "status": "completed", "data": data, "secret": true }),
                    Err(why) => json!({ "kind": values["kind"], "status": "failed", "error": why, "secret": true }),
                };
                asked.push(values);
                let data = json!({ "id": token(12), "title": "Connection answer", "values": back, "changed": [],
                    "source": format!("{SOURCE}{id}") });
                h.send(Envelope::new(HEARD, "integrations", org, "integrations@events", 1, data)).await;
            }
        }
    }
}

#[cfg(test)]
async fn next(h: &portal_engine::testing::Harness, org: &str) -> String {
    loop {
        let row = table(&h.records)
            .find_one(doc! { "orgId": org, "status": "queued" })
            .await
            .unwrap();
        if let Some(d) = row {
            return d.get_str("_id").unwrap().to_owned();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// What the request said when it went out (it is kept with the request).
#[cfg(test)]
async fn sent(h: &portal_engine::testing::Harness, id: &str) -> Value {
    let row = table(&h.records)
        .find_one(doc! { "_id": id })
        .await
        .unwrap()
        .unwrap();
    serde_json::from_str(row.get_str("asked").unwrap()).unwrap()
}
