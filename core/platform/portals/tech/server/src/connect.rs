//! Work through the organization's connections in Integrations: the channels of its Slack workspace and the records of
//! its DNS provider. Tech holds no key. A question goes out as `tech.connection-requests.created`; Integrations does it
//! with the connection of that kind and answers with `integrations.connection-answers.created`, whose `source` is
//! `tech.connection-requests:<id>`. The answer is kept for a day so the one waiting can read it.

use mongodb::bson::{DateTime, Document, doc};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::Records;
use portal_engine::seal::token;
use serde_json::{Value, json};
use std::time::Duration;

pub const ASKS: &str = "tech_connection_requests";
/// What Integrations says about a request.
pub const HEARD: &str = "integrations.connection-answers.created";
/// Integrations does not do a request older than 35 seconds, so nobody waits longer.
const WAIT: Duration = Duration::from_secs(32);
const POLL: Duration = Duration::from_millis(100);

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(ASKS)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let keep = Duration::from_secs(86_400);
    let expire = mongodb::options::IndexOptions::builder()
        .expire_after(keep)
        .build();
    db.collection::<Document>(ASKS)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "at": 1 })
                .options(expire)
                .build(),
        )
        .await?;
    Ok(())
}

/// Why a request has no answer: what Integrations or the provider said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<Refused> for portal_engine::error::ApiError {
    fn from(Refused(why): Refused) -> Self {
        Self::new(axum::http::StatusCode::BAD_GATEWAY, why)
    }
}

/// Asks one kind of work (`slack.channels`, `dns.records` ...) and waits for the answer's `data`.
/// `connection` names one connection of Integrations; without it the default of the kind's slot answers.
pub async fn ask(
    records: &Records,
    org: &str,
    kind: &str,
    connection: &str,
    args: Value,
    by: &str,
) -> Result<Value, Refused> {
    if !records.events {
        return Err(Refused(
            "Integrations is not reachable here: this portal runs without events.".into(),
        ));
    }
    let trouble = |e: mongodb::error::Error| {
        tracing::error!(error = %e, "a connection request could not be stored");
        Refused("Something went wrong. Try again.".into())
    };
    let id = token(12);
    let values =
        json!({ "status": "queued", "kind": kind, "connection": connection, "args": args });
    // What was asked stays with the row, so what a request said can be read back.
    table(records)
        .insert_one(doc! { "_id": &id, "orgId": org, "kind": kind, "status": "queued", "asked": values.to_string(), "at": DateTime::now() })
        .await
        .map_err(trouble)?;
    let data = json!({ "id": id, "title": kind, "values": values, "changed": [], "source": null });
    let ev = Envelope::new("tech.connection-requests.created", "tech", org, by, 0, data);
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await
        .map_err(trouble)?;
    records.outbox_ready.notify_one();
    let end = tokio::time::Instant::now() + WAIT;
    loop {
        let row = table(records)
            .find_one(doc! { "_id": &id })
            .await
            .map_err(trouble)?
            .unwrap_or_default();
        match row.get_str("status").unwrap_or_default() {
            "answered" => {
                return serde_json::from_str(row.get_str("answer").unwrap_or("null"))
                    .map_err(|_| Refused("The answer was unreadable. Try again.".into()));
            }
            "failed" => {
                let why = row.get_str("error").unwrap_or_default();
                return Err(Refused(if why.is_empty() {
                    "The connection could not do this.".into()
                } else {
                    why.to_owned()
                }));
            }
            _ => {}
        }
        if tokio::time::Instant::now() >= end {
            return Err(Refused(
                "Integrations did not answer in time. Check the connection there and try again."
                    .into(),
            ));
        }
        tokio::time::sleep(POLL).await;
    }
}

/// Keeps Integrations' answer to one of this portal's requests.
pub async fn heard(records: &Records, ev: &Envelope) -> Result<(), String> {
    if ev.kind != HEARD {
        return Ok(());
    }
    let Some(id) = ev.data["source"]
        .as_str()
        .and_then(|s| s.strip_prefix("tech.connection-requests:"))
    else {
        return Ok(());
    };
    let v = &ev.data["values"];
    let set = if v["status"] == "completed" {
        doc! { "status": "answered", "answer": v["data"].to_string() }
    } else {
        let why = v["error"]
            .as_str()
            .unwrap_or("The connection could not do this.");
        doc! { "status": "failed", "error": why }
    };
    let which = doc! { "_id": id, "orgId": &ev.org_id, "status": "queued" };
    table(records)
        .update_one(which, doc! { "$set": set })
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// For tests: while `work` runs, answers every request of `org` the way Integrations would, by what `brain` says of its
/// `{ kind, connection, args }`. Gives back what `work` gave and every request that was asked, oldest first.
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
                let values_back = match brain(&values) {
                    Ok(data) => json!({ "kind": values["kind"], "status": "completed", "data": data, "secret": true }),
                    Err(why) => json!({ "kind": values["kind"], "status": "failed", "error": why, "secret": true }),
                };
                asked.push(values);
                let data = json!({ "id": token(12), "title": "Connection answer", "values": values_back, "changed": [],
                    "source": format!("tech.connection-requests:{id}") });
                h.send(Envelope::new(HEARD, "integrations", org, "integrations@events", 1, data)).await;
            }
        }
    }
}

#[cfg(test)]
async fn next(h: &portal_engine::testing::Harness, org: &str) -> String {
    loop {
        let row = h
            .records
            .db
            .collection::<Document>(ASKS)
            .find_one(doc! { "orgId": org, "status": "queued" })
            .await
            .unwrap();
        if let Some(d) = row {
            return d.get_str("_id").unwrap().to_owned();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// What the request said when it went out.
#[cfg(test)]
async fn sent(h: &portal_engine::testing::Harness, id: &str) -> Value {
    let row = h
        .records
        .db
        .collection::<Document>(ASKS)
        .find_one(doc! { "_id": id })
        .await
        .unwrap()
        .unwrap();
    serde_json::from_str(row.get_str("asked").unwrap()).unwrap()
}
