//! Questions a portal asks an outside data service (README "Lookups"): a places search, a web search, an email check.
//!
//! Portals never hold provider keys. A question goes the way an AI call goes (`ai.rs`): the portal queues a
//! `<portal>.lookup-requests.created` event, the Integrations portal asks the organization's default connection of that
//! kind and answers with `integrations.lookup-answers.created`, whose `source` is `<portal>.lookup-requests:<id>`.
//! A portal turns this on with [`crate::extension::Extension::lookups`].
//!
//! ```ignore
//! let l = records.lookups();
//! if l.available(&org).await.contains("places") {
//!     let found = l.ask(&org, Lookup::new("places", "Blue Cafe Pune").limit(8).by(&user.email)).await?;
//!     for place in found["items"].as_array().into_iter().flatten() { … }
//! }
//! ```

use crate::events::{Envelope, OUTBOX};
use crate::records::Records;
use mongodb::IndexModel;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const REQUESTS: &str = "_lookup_requests";
/// Places by name, category or area: `{ items: [{ title, address, category, phoneNumber, website, rating,
/// ratingCount, url, lat, lng }] }`. With [`Lookup::near`], the ones around a point first.
pub const PLACES: &str = "places";
/// Web pages: `{ items: [{ title, link, snippet }] }`.
pub const WEB: &str = "web";
/// One email address: `{ status, validFormat, hasMailServer, canConnectSmtp, deliverable, catchAll, fullInbox,
/// disabled, disposable, roleAccount, suggestion }`.
pub const EMAIL: &str = "email";
/// Which of the kinds the organization connected: `{ kinds: [] }`. Asked by [`Lookups::available`] only.
pub const STATUS: &str = "status";

const ANSWER: &str = "integrations.lookup-answers.created";
const POLL: Duration = Duration::from_millis(100);
/// An email check talks to the mailbox's own server, which may keep it waiting.
const WAIT: Duration = Duration::from_secs(70);
const STATUS_WAIT_MS: u64 = 5_000;
/// How long "what is connected" is believed before it is asked again.
const FRESH: Duration = Duration::from_secs(60);

type Known = HashMap<String, (Instant, BTreeSet<String>)>;

/// What each organization has connected, as last answered.
pub(crate) struct State {
    known: Mutex<Known>,
    pub(crate) status_wait_ms: AtomicU64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            known: Mutex::new(HashMap::new()),
            status_wait_ms: AtomicU64::new(STATUS_WAIT_MS),
        }
    }
}

impl State {
    pub(crate) fn remember(&self, org: &str, kinds: BTreeSet<String>) {
        if let Ok(mut known) = self.known.lock() {
            known.retain(|_, (at, _)| at.elapsed() < FRESH);
            known.insert(org.to_owned(), (Instant::now(), kinds));
        }
    }

    fn fresh(&self, org: &str) -> Option<BTreeSet<String>> {
        let known = self.known.lock().ok()?;
        let (at, kinds) = known.get(org)?;
        (at.elapsed() < FRESH).then(|| kinds.clone())
    }
}

/// One question.
#[derive(Debug, Clone)]
pub struct Lookup {
    kind: String,
    query: String,
    limit: u32,
    by: Option<String>,
    near: Option<(f64, f64, f64)>,
    page: u32,
}

impl Lookup {
    pub fn new(kind: &str, query: &str) -> Self {
        Self {
            kind: kind.into(),
            query: query.into(),
            limit: 10,
            by: None,
            near: None,
            page: 1,
        }
    }

    /// A places search around this point, over this many metres. Results may still lie outside.
    #[must_use]
    pub fn near(mut self, lat: f64, lng: f64, metres: f64) -> Self {
        self.near = Some((lat, lng, metres));
        self
    }

    /// The next results of a places search around a point (1 to 5).
    #[must_use]
    pub fn page(mut self, n: u32) -> Self {
        self.page = n.clamp(1, 5);
        self
    }

    /// At most this many items (1 to 20; 10 when not said).
    #[must_use]
    pub fn limit(mut self, n: u32) -> Self {
        self.limit = n.clamp(1, 20);
        self
    }

    /// Who asks, for the log in Integrations.
    #[must_use]
    pub fn by(mut self, email: &str) -> Self {
        self.by = Some(email.into());
        self
    }
}

/// Why a question has no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupError {
    /// The HTTP status the provider refused with, when it answered at all.
    pub http: Option<u16>,
    pub message: String,
}

impl LookupError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            http: None,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for LookupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// The portal's lookups: `records.lookups()`.
pub struct Lookups<'a> {
    records: &'a Records,
}

impl Records {
    /// Questions to the organization's search and checking services.
    pub fn lookups(&self) -> Lookups<'_> {
        Lookups { records: self }
    }
}

pub(crate) async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    // Answers hold what others wrote about third parties, and nobody reads them after the caller did.
    db.collection::<Document>(REQUESTS)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "createdAt": 1 })
                .options(
                    IndexOptions::builder()
                        .expire_after(Duration::from_secs(86_400))
                        .build(),
                )
                .build(),
        )
        .await?;
    Ok(())
}

impl Lookups<'_> {
    fn on(&self) -> bool {
        self.records.events && self.records.hooks.lookups
    }

    /// The kinds the organization connected a provider for and shares with this portal. Nothing when Integrations
    /// does not answer.
    pub async fn available(&self, org: &str) -> BTreeSet<String> {
        if !self.on() {
            return BTreeSet::new();
        }
        let state: &Arc<State> = &self.records.lookup_state;
        if let Some(kinds) = state.fresh(org) {
            return kinds;
        }
        let wait = Duration::from_millis(state.status_wait_ms.load(Ordering::Relaxed));
        let kinds: BTreeSet<String> = match self.send(org, &Lookup::new(STATUS, ""), wait).await {
            Ok(v) => v["kinds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|k| k.as_str().map(str::to_owned))
                .collect(),
            Err(e) => {
                tracing::warn!(org, error = %e, "asking which lookups are connected failed");
                BTreeSet::new()
            }
        };
        state.remember(org, kinds.clone());
        kinds
    }

    /// Asks and waits for the answer.
    pub async fn ask(&self, org: &str, l: Lookup) -> Result<Value, LookupError> {
        if !self.on() {
            return Err(LookupError::new(
                "Lookups are not available: this portal runs without events.",
            ));
        }
        self.send(org, &l, WAIT).await
    }

    async fn send(&self, org: &str, l: &Lookup, wait: Duration) -> Result<Value, LookupError> {
        let trouble = |e: mongodb::error::Error| {
            tracing::error!(error = %e, "a lookup could not be stored");
            LookupError::new("Something went wrong. Try again.")
        };
        let portal = &self.records.def.id;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let coll = self.records.db.collection::<Document>(REQUESTS);
        coll.insert_one(doc! {
            "_id": &id, "orgId": org, "kind": &l.kind, "status": "queued", "answer": Bson::Null, "createdAt": DateTime::now(),
        })
        .await
        .map_err(trouble)?;
        let actor = l.by.clone().unwrap_or_else(|| format!("lookups@{portal}"));
        let mut values = json!({
            "status": "queued", "channel": "lookup", "kind": l.kind, "query": l.query, "limit": l.limit, "person": l.by,
        });
        if let Some((lat, lng, metres)) = l.near {
            values["near"] = json!({ "lat": lat, "lng": lng, "metres": metres, "page": l.page });
        }
        let ev = Envelope::new(
            &format!("{portal}.lookup-requests.created"),
            portal,
            org,
            &actor,
            0,
            json!({ "id": id, "title": l.kind, "values": values, "changed": [], "source": null }),
        );
        self.records
            .db
            .collection::<Document>(OUTBOX)
            .insert_one(ev.outbox_doc())
            .await
            .map_err(trouble)?;
        self.records.outbox_ready.notify_one();
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let row = coll
                .find_one(doc! { "_id": &id })
                .await
                .map_err(trouble)?
                .unwrap_or_default();
            match row.get_str("status").unwrap_or_default() {
                "answered" => {
                    return serde_json::from_str(row.get_str("answer").unwrap_or("null"))
                        .map_err(|_| LookupError::new("The answer was unreadable. Try again."));
                }
                "failed" => {
                    return Err(LookupError {
                        http: row.get_i32("http").ok().and_then(|n| u16::try_from(n).ok()),
                        message: row
                            .get_str("error")
                            .unwrap_or("The lookup failed.")
                            .to_owned(),
                    });
                }
                _ => {}
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(LookupError::new(
                    "Integrations did not answer in time. Try again.",
                ));
            }
            tokio::time::sleep(POLL).await;
        }
    }
}

/// The binding that brings answers back.
pub(crate) fn bindings(records: &Records) -> Vec<String> {
    if records.hooks.lookups {
        vec![ANSWER.to_owned()]
    } else {
        Vec::new()
    }
}

/// Stores Integrations' answer to one of this portal's questions.
pub(crate) async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    if ev.kind != ANSWER || ev.source != "integrations" {
        return Ok(());
    }
    let prefix = format!("{}.lookup-requests:", records.def.id);
    let Some(id) = ev.data["source"]
        .as_str()
        .and_then(|s| s.strip_prefix(&prefix))
    else {
        return Ok(());
    };
    let v = &ev.data["values"];
    let set = if v["status"] == "completed" {
        doc! { "status": "answered", "answer": v["data"].to_string() }
    } else {
        doc! {
            "status": "failed", "error": v["error"].as_str().unwrap_or("The lookup failed."),
            "http": v["http"].as_i64().and_then(|n| i32::try_from(n).ok()).map_or(Bson::Null, Bson::Int32),
        }
    };
    records
        .db
        .collection::<Document>(REQUESTS)
        .update_one(
            doc! { "_id": id, "orgId": &ev.org_id, "status": "queued" },
            doc! { "$set": set },
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}
