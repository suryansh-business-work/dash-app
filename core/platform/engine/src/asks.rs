//! A portal's questions to Integrations. A portal holds no provider key: it asks (`<portal>.connection-requests.created`),
//! Integrations does the work with the organization's connection and answers with
//! `integrations.connection-answers.created`, whose `source` is `<portal>.connection-requests:<id>`. The request row is
//! kept for a day, so the one waiting can read the answer.

use crate::events::{Envelope, OUTBOX};
use crate::records::Records;
use crate::seal::token;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::{Collection, Database, IndexModel};
use serde_json::{Value, json};
use std::time::Duration;

/// What Integrations says about a request.
pub const HEARD: &str = "integrations.connection-answers.created";
/// Integrations does not do a request older than 35 seconds, so nobody waits longer.
const WAIT: Duration = Duration::from_secs(32);
const POLL: Duration = Duration::from_millis(100);

/// One portal's way of asking: who it is, where its requests are kept, and what it says when a refusal has no words.
#[derive(Debug, Clone, Copy)]
pub struct Line {
    pub portal: &'static str,
    pub table: &'static str,
    pub fallback: &'static str,
}

/// What is asked of Integrations: the kind of work, the connection (empty: the one Integrations picks), its
/// arguments, and who asks.
#[derive(Debug, Clone)]
pub struct Asked<'a> {
    pub kind: &'a str,
    pub connection: &'a str,
    pub args: Value,
    pub by: &'a str,
}

/// Why a request has no answer: what Integrations or the provider said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<Refused> for crate::error::ApiError {
    fn from(Refused(why): Refused) -> Self {
        Self::new(axum::http::StatusCode::BAD_GATEWAY, why)
    }
}

impl Line {
    fn rows(&self, db: &Database) -> Collection<Document> {
        db.collection(self.table)
    }

    fn source(&self, id: &str) -> String {
        format!("{}.connection-requests:{id}", self.portal)
    }

    pub async fn ensure_indexes(&self, db: &Database) -> mongodb::error::Result<()> {
        let keep = mongodb::options::IndexOptions::builder()
            .expire_after(Duration::from_secs(86_400))
            .build();
        let by_time = IndexModel::builder()
            .keys(doc! { "at": 1 })
            .options(keep)
            .build();
        self.rows(db).create_index(by_time).await?;
        Ok(())
    }

    /// Asks one kind of work (`slack.channels`, `dns.records` ...) and waits for the answer's `data`. `connection`
    /// names one connection of Integrations; without it the default of the kind's slot answers.
    pub async fn ask(
        &self,
        records: &Records,
        org: &str,
        kind: &str,
        connection: &str,
        args: Value,
        by: &str,
    ) -> Result<Value, Refused> {
        let asked = Asked {
            kind,
            connection,
            args,
            by,
        };
        self.ask_within(records, org, asked, WAIT).await
    }

    /// [`Self::ask`] for work that takes longer than a question: a picture made, a recording written down.
    /// Integrations starts a request within 35 seconds or never; the work itself may then take `wait`.
    pub async fn ask_within(
        &self,
        records: &Records,
        org: &str,
        asked: Asked<'_>,
        wait: Duration,
    ) -> Result<Value, Refused> {
        let Asked {
            kind,
            connection,
            args,
            by,
        } = asked;
        if !records.events {
            return Err(Refused(
                "Integrations is not reachable here: this portal runs without events.".into(),
            ));
        }
        let trouble = |e: mongodb::error::Error| {
            tracing::error!(error = %e, "a connection request could not be stored");
            Refused("Something went wrong. Try again.".into())
        };
        let rows = self.rows(&records.db);
        let id = token(12);
        let values =
            json!({ "status": "queued", "kind": kind, "connection": connection, "args": args });
        // What was asked stays with the row, so what a request said can be read back.
        rows.insert_one(doc! { "_id": &id, "orgId": org, "kind": kind, "status": "queued", "asked": values.to_string(), "at": DateTime::now() })
            .await
            .map_err(trouble)?;
        let data =
            json!({ "id": id, "title": kind, "values": values, "changed": [], "source": null });
        let ev = Envelope::new(
            &format!("{}.connection-requests.created", self.portal),
            self.portal,
            org,
            by,
            0,
            data,
        );
        records
            .db
            .collection::<Document>(OUTBOX)
            .insert_one(ev.outbox_doc())
            .await
            .map_err(trouble)?;
        records.outbox_ready.notify_one();
        let end = tokio::time::Instant::now() + wait;
        loop {
            let row = rows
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
                        self.fallback.into()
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

    /// The channels of the organization's Slack workspace: `{ team, channels: [{ id, name, private, member }] }`.
    pub async fn channels(&self, records: &Records, org: &str, by: &str) -> Result<Value, Refused> {
        self.ask(records, org, "slack.channels", "", json!({}), by)
            .await
    }

    /// Keeps Integrations' answer to one of this portal's requests.
    pub async fn heard(&self, records: &Records, ev: &Envelope) -> Result<(), String> {
        if ev.kind != HEARD {
            return Ok(());
        }
        let Some(id) = ev.data["source"]
            .as_str()
            .and_then(|s| s.strip_prefix(&self.source("")))
        else {
            return Ok(());
        };
        let v = &ev.data["values"];
        let set = if v["status"] == "completed" {
            doc! { "status": "answered", "answer": v["data"].to_string() }
        } else {
            let why = v["error"].as_str().unwrap_or(self.fallback);
            doc! { "status": "failed", "error": why }
        };
        let which = doc! { "_id": id, "orgId": &ev.org_id, "status": "queued" };
        self.rows(&records.db)
            .update_one(which, doc! { "$set": set })
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// A file Integrations made and sent back inside its answer (`file: { name, mime, size, data }`, base64): its
/// name, type and bytes.
pub fn file_of(data: &Value) -> Result<(String, String, Vec<u8>), Refused> {
    use base64::Engine;
    let f = &data["file"];
    let bytes = f["data"]
        .as_str()
        .and_then(|d| base64::engine::general_purpose::STANDARD.decode(d).ok())
        .filter(|b| !b.is_empty())
        .ok_or_else(|| Refused("Integrations sent back no file.".into()))?;
    let text = |k: &str, or: &str| {
        f[k].as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(or)
            .to_owned()
    };
    Ok((
        text("name", "file"),
        text("mime", "application/octet-stream"),
        bytes,
    ))
}

/// For tests: while `work` runs, answers every request of `org` the way Integrations would, by what `brain` says of its
/// `{ kind, connection, args }`. Gives back what `work` gave and every request that was asked, oldest first.
#[cfg(any(test, feature = "testing"))]
pub async fn serve<T>(
    line: &Line,
    h: &crate::testing::Harness,
    org: &str,
    work: impl std::future::Future<Output = T>,
    brain: impl Fn(&Value) -> Result<Value, String>,
) -> (T, Vec<Value>) {
    let mut asked = Vec::new();
    let mut work = std::pin::pin!(work);
    loop {
        tokio::select! {
            out = &mut work => return (out, asked),
            id = next(line, h, org) => {
                let values = sent(line, h, &id).await;
                let back = match brain(&values) {
                    Ok(data) => json!({ "kind": values["kind"], "status": "completed", "data": data, "secret": true }),
                    Err(why) => json!({ "kind": values["kind"], "status": "failed", "error": why, "secret": true }),
                };
                asked.push(values);
                let data = json!({ "id": token(12), "title": "Connection answer", "values": back, "changed": [],
                    "source": line.source(&id) });
                h.send(Envelope::new(HEARD, "integrations", org, "integrations@events", 1, data)).await;
            }
        }
    }
}

#[cfg(any(test, feature = "testing"))]
async fn next(line: &Line, h: &crate::testing::Harness, org: &str) -> String {
    loop {
        let row = line
            .rows(&h.records.db)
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
#[cfg(any(test, feature = "testing"))]
async fn sent(line: &Line, h: &crate::testing::Harness, id: &str) -> Value {
    let row = line
        .rows(&h.records.db)
        .find_one(doc! { "_id": id })
        .await
        .unwrap()
        .unwrap();
    serde_json::from_str(row.get_str("asked").unwrap()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_comes_out_of_an_answer() {
        let sent =
            json!({ "file": { "name": "voice.mp3", "mime": "audio/mpeg", "data": "c291bmQ=" } });
        let (name, mime, bytes) = file_of(&sent).unwrap();
        assert_eq!((name.as_str(), mime.as_str()), ("voice.mp3", "audio/mpeg"));
        assert_eq!(bytes, b"sound");
        let bare = file_of(&json!({ "file": { "name": " ", "data": "c291bmQ=" } })).unwrap();
        assert_eq!(
            (bare.0.as_str(), bare.1.as_str()),
            ("file", "application/octet-stream")
        );
        let no = Refused("Integrations sent back no file.".into());
        for wrong in [
            json!({}),
            json!({ "file": { "data": "" } }),
            json!({ "file": { "data": "%%" } }),
        ] {
            assert_eq!(file_of(&wrong).unwrap_err(), no);
        }
        assert_eq!(no.to_string(), "Integrations sent back no file.");
    }
}
