//! The Note Taker as dashapp runs it for everyone. The Tech portal's platform team sets the switch, the switch and the
//! name per portal that asks, the most that any organization may use, and says when the server has no room
//! (`tech.notetaker.snapshot`). In return Tech hears how the note taker is doing (`ai.notetaker-health.snapshot`): the
//! capture service, the meetings by state and what their notes cost. Numbers only, never a title, a link or a word.

use super::settings::{BOT, LANGUAGES, Settings};
use super::store::MEETINGS;
use super::worker::{self, WorkerError};
use crate::util::{iso, now_ms, text, text_or};
use mongodb::Collection;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

pub const HEARD: &str = "tech.notetaker.snapshot";
const TOLD: &str = "ai.notetaker-health.snapshot";
const KEPT: &str = "_notetaker_platform";
/// A meeting that no portal asked for is this portal's own.
const OWN: &str = "ai";
const DAY_MS: i64 = 24 * 3_600_000;
/// News that says nothing new is told again after this long.
const AGAIN_MS: i64 = 60_000;
const LIVE: [&str; 3] = ["joining", "waiting-admission", "recording"];

/// What Tech set. A number of 0 and an empty text set nothing.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Rules {
    off: bool,
    /// Why no meeting may be joined for now; the running ones go on.
    paused: String,
    off_portals: Vec<String>,
    names: BTreeMap<String, String>,
    max_active: u64,
    max_minutes: i64,
    max_queue: i64,
    audio_retention_hours: i64,
    transcript_retention_days: i64,
    segment_seconds: i64,
    alone_minutes: i64,
    default_language: String,
    consent_message: String,
}

fn kept(records: &Records) -> Collection<Document> {
    records.db.collection(KEPT)
}

/// The portal a meeting is for.
pub fn portal_of(v: &Map<String, Value>) -> String {
    text(v, "linkedPortal").unwrap_or_else(|| OWN.into())
}

impl Rules {
    pub async fn load(records: &Records) -> ApiResult<Self> {
        let row = kept(records).find_one(doc! { "_id": "rules" }).await?;
        let said = row.as_ref().and_then(|d| d.get_str("said").ok());
        Ok(said
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default())
    }

    /// Whether meetings of this portal are switched off.
    pub fn off_for(&self, portal: &str) -> bool {
        self.off_portals.iter().any(|p| p == portal)
    }

    /// Holds an organization's settings to these rules; `own` is what it saved itself.
    pub fn hold(&self, s: &mut Settings, own: Option<&Map<String, Value>>) {
        let unset = |key: &str| own.is_none_or(|v| v.get(key).is_none_or(Value::is_null));
        let cap = |value: &mut i64, most: i64| {
            if most > 0 {
                *value = (*value).min(most);
            }
        };
        s.enabled &= !self.off;
        cap(&mut s.max_minutes, self.max_minutes);
        cap(&mut s.max_queue, self.max_queue);
        cap(&mut s.audio_hours, self.audio_retention_hours);
        // 0 keeps the words for ever, which is longer than any number of days.
        if s.transcript_days == 0 {
            s.transcript_days = self.transcript_retention_days;
        }
        cap(&mut s.transcript_days, self.transcript_retention_days);
        if unset("segmentSeconds") && self.segment_seconds > 0 {
            s.segment_seconds = self.segment_seconds;
        }
        if unset("aloneMinutes") && self.alone_minutes > 0 {
            s.alone_minutes = self.alone_minutes;
        }
        if unset("defaultLanguage") && LANGUAGES.contains(&self.default_language.as_str()) {
            s.default_language.clone_from(&self.default_language);
        }
        if s.consent_message.is_empty() {
            s.consent_message.clone_from(&self.consent_message);
        }
    }

    /// The settings of a meeting of `portal`: its own name for the bot, unless the organization chose one.
    pub fn named(&self, s: &Settings, portal: &str) -> Settings {
        let mut s = s.clone();
        if let Some(name) = self.names.get(portal).filter(|_| s.bot_name == BOT) {
            s.bot_name.clone_from(name);
        }
        s
    }

    /// Why a meeting of `portal` cannot be joined now.
    pub async fn holds(&self, records: &Records, portal: &str) -> ApiResult<Option<String>> {
        if self.off_for(portal) {
            return Ok(Some(
                "The note taker is switched off for meetings of this portal.".into(),
            ));
        }
        if !self.paused.is_empty() {
            return Ok(Some(self.paused.clone()));
        }
        if self.max_active == 0 {
            return Ok(None);
        }
        let live = doc! { "deletedAt": Bson::Null, "values.status": { "$in": LIVE.to_vec() } };
        let now = records.coll(MEETINGS).count_documents(live).await?;
        Ok((now >= self.max_active)
            .then(|| "The note taker is in as many meetings as it may join at once.".into()))
    }
}

/// Keeps what Tech set.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    if ev.source != "tech" {
        return Ok(());
    }
    let rules = serde_json::from_value::<Rules>(ev.data.clone());
    rules.map_err(|e| format!("unreadable note taker rules: {e}"))?;
    let set = doc! { "$set": { "said": ev.data.to_string() } };
    kept(records)
        .update_one(doc! { "_id": "rules" }, set)
        .upsert(true)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn number(d: &Document, key: &str) -> f64 {
    match d.get(key) {
        Some(Bson::Double(n)) => *n,
        Some(Bson::Int32(n)) => f64::from(*n),
        #[allow(clippy::cast_precision_loss)]
        Some(Bson::Int64(n)) => *n as f64,
        _ => 0.0,
    }
}

/// Meetings of every organization that match, by the value of one field.
async fn counted(records: &Records, filter: Document, by: &str) -> ApiResult<HashMap<String, f64>> {
    let mut wanted = doc! { "deletedAt": Bson::Null };
    wanted.extend(filter);
    let group = doc! { "$group": { "_id": format!("$values.{by}"), "n": { "$sum": 1 } } };
    let mut rows = records
        .coll(MEETINGS)
        .aggregate([doc! { "$match": wanted }, group])
        .await?;
    let mut out = HashMap::new();
    while rows.advance().await? {
        let d = rows.deserialize_current()?;
        let name = d.get_str("_id").unwrap_or_default().to_owned();
        out.insert(name, number(&d, "n"));
    }
    Ok(out)
}

/// What the notes of every organization cost since `from`.
async fn cost(records: &Records, from: &str) -> ApiResult<f64> {
    let key = doc! { "values.key": { "$regex": r"(^|\.)notetaker\." } };
    let ids = records.coll("features").distinct("_id", key).await?;
    let spent = doc! { "deletedAt": Bson::Null, "values.feature": { "$in": ids }, "values.at": { "$gte": from } };
    let sum = doc! { "$group": { "_id": Bson::Null, "cost": { "$sum": "$values.cost" } } };
    let mut rows = records
        .coll("usage")
        .aggregate([doc! { "$match": spent }, sum])
        .await?;
    if !rows.advance().await? {
        return Ok(0.0);
    }
    Ok(crate::util::round6(number(
        &rows.deserialize_current()?,
        "cost",
    )))
}

async fn health(records: &Records) -> ApiResult<Value> {
    let answer = worker::open(records).health().await;
    let service = match &answer {
        Ok(h) => json!({ "configured": true, "reachable": true, "active": h.active, "max": h.max }),
        Err(e) => {
            json!({ "configured": !matches!(e, WorkerError::NotConfigured), "reachable": false, "why": e.text() })
        }
    };
    let mut open = LIVE.to_vec();
    open.extend(["scheduled", "queued", "processing"]);
    let now = counted(records, doc! { "values.status": { "$in": open } }, "status").await?;
    let day = iso(now_ms() - DAY_MS);
    let since = doc! { "values.scheduledAt": { "$gte": &day, "$lte": iso(now_ms()) } };
    let recent = counted(records, since.clone(), "status").await?;
    let mut failed = since;
    failed.insert("values.status", "failed");
    let reasons = counted(records, failed, "failureCode").await?;
    Ok(json!({
        "service": service, "now": now, "lastDay": recent, "failures": reasons, "costUsd": cost(records, &day).await?,
    }))
}

/// Tells Tech how the note taker is doing, when that changed or a minute passed.
pub async fn tell(records: Records) -> Result<(), String> {
    tell_now(&records).await.map_err(|e: ApiError| e.message)
}

async fn tell_now(records: &Records) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let (mut data, now) = (health(records).await?, now_ms());
    let said = data.to_string();
    let last = kept(records).find_one(doc! { "_id": "told" }).await?;
    let same = last.is_some_and(|d| {
        d.get_str("said") == Ok(&said) && d.get_i64("at").is_ok_and(|at| now - at < AGAIN_MS)
    });
    if same {
        return Ok(());
    }
    data["at"] = json!(iso(now));
    let ev = Envelope::new(TOLD, "ai", "platform", "", 0, data);
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    kept(records)
        .update_one(
            doc! { "_id": "told" },
            doc! { "$set": { "said": said, "at": now } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// Whether a meeting waited so long for its turn that joining makes no sense any more.
pub fn too_late(v: &Map<String, Value>, after_ms: i64) -> bool {
    crate::util::instant_ms(&text_or(v, "scheduledAt")).is_some_and(|t| now_ms() - t > after_ms)
}
