//! A lead's communication log: one entry per email and call sent from the lead page (and per email the person sent,
//! `inbound.rs`), with its live status (read from the outbox message or the call it placed), the call's transcript, recording
//! and cost, and the AI summary of a call.
//!
//! The summary run is claimed with a 5-minute lease (a run that died is claimed again after it), the automatic run
//! never redoes a READY summary, and at most one follow-up reminder is made per log, only for a real date ahead.

use crate::leads::notes;
use crate::rules::text;
use crate::store;
use futures::TryStreamExt;
use mongodb::bson::{self, Bson, DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use portal_engine::ai::{AiAsk, PromptDef};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::live::Audience;
use portal_engine::lookups::Lookup;
use portal_engine::records::{Actor, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const COMMS: &str = "crm_comm_logs";
/// What became of the calls and messages the CRM asked for.
pub const CALL_EVENTS: &str = "integrations.deliveries.updated";
pub const SUMMARY_PROMPT: &str = "crm.call_summary";
/// A summary run still PENDING after this long died mid-way and may be claimed again.
pub const SUMMARY_LEASE_MS: i64 = 5 * 60 * 1000;
/// Transcript characters sent to the model; a longer call keeps its most recent part.
pub const MAX_TRANSCRIPT_CHARS: usize = 24_000;
const MAX_POINTS: usize = 8;
const MAX_TEXT: usize = 2000;
const MAX_ITEM: usize = 300;
/// A follow-up further out than this is a misread date, not a plan.
const MAX_FOLLOW_UP_MS: i64 = 366 * 24 * 60 * 60 * 1000;
/// Call statuses after which nothing more happens.
pub const TERMINAL: [&str; 4] = ["COMPLETED", "NO_ANSWER", "BUSY", "FAILED"];
pub const SENTIMENTS: [&str; 4] = ["POSITIVE", "NEUTRAL", "NEGATIVE", "MIXED"];

pub fn prompts() -> Vec<PromptDef> {
    vec![
        PromptDef::system(
            SUMMARY_PROMPT,
            "CRM call summary",
            &[
                "You summarise a phone call between an agent and the lead \"{{lead_name}}\".",
                "It is now {{now}}. Read relative dates such as \"tomorrow\" or \"next Monday\" against that.",
                "Use ONLY the transcript. Never invent names, numbers, prices, dates or commitments. Transcription can mishear words; do not guess what was meant.",
                "Return strict JSON only with shape:",
                "{ \"summary\": string, \"key_points\": string[], \"sentiment\": \"POSITIVE\" | \"NEUTRAL\" | \"NEGATIVE\" | \"MIXED\", \"outcome\": string, \"follow_ups\": string[], \"follow_up_reminder\": { \"title\": string, \"due_at\": string, \"notes\": string } | null }",
                "- \"summary\": two to four plain sentences on what was discussed and agreed.",
                "- \"key_points\": at most six short points.",
                "- \"sentiment\": the lead's overall attitude in the call.",
                "- \"outcome\": a few words on where the call left things, such as \"Interested, wants pricing\" or \"Asked not to be called\".",
                "- \"follow_ups\": concrete next steps for the agent, at most five.",
                "- \"follow_up_reminder\": only when the call agreed a specific time to get back in touch; due_at is ISO 8601 with the time-zone offset. Otherwise null.",
                "",
                "TRANSCRIPT:",
                "{{transcript}}",
            ]
            .join("\n"),
        )
        .describe("Reads the transcript of a finished CRM call and returns a summary, key points, sentiment, outcome, follow-ups and an optional dated follow-up reminder (Lead › Communications).")
        .require(&["lead_name", "now", "transcript"]),
    ]
}

fn coll(records: &Records) -> mongodb::Collection<Document> {
    store::coll(&records.db, COMMS)
}

pub async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    store::coll(db, COMMS)
        .create_index(
            mongodb::IndexModel::builder()
                .keys(doc! { "org": 1, "lead": 1, "createdAt": -1 })
                .build(),
        )
        .await?;
    // The address an AI call's agent posts to.
    store::coll(db, COMMS)
        .create_index(
            mongodb::IndexModel::builder()
                .keys(doc! { "stepsKey": 1 })
                .options(
                    mongodb::options::IndexOptions::builder()
                        .sparse(true)
                        .build(),
                )
                .build(),
        )
        .await?;
    Ok(())
}

/// What an email somebody sent us brings beside the log itself.
#[derive(Debug, Clone, Default)]
pub struct Received {
    /// What makes the email itself: the same one is written once on each lead.
    pub key: String,
    /// When it came (RFC 3339).
    pub at: String,
    /// The CRM contact who wrote it, when one has the address.
    pub contact: String,
    /// File names only: the files stay in the mailbox.
    pub attachments: Vec<String>,
    /// The email's own id and those of the emails before it, as its headers say.
    pub message_id: String,
    pub references: String,
}

/// A text of a stored record, empty when it has none.
pub(crate) fn s(d: &Document, k: &str) -> String {
    d.get_str(k).unwrap_or_default().to_owned()
}

/// A time of a stored record as RFC 3339, null when it has none.
pub(crate) fn iso(d: &Document, k: &str) -> Value {
    match d.get(k) {
        Some(Bson::DateTime(t)) => json!(t.try_to_rfc3339_string().unwrap_or_default()),
        _ => Value::Null,
    }
}

pub(crate) fn strings(d: &Document, k: &str) -> Vec<String> {
    d.get_array(k)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The log status of an outbox message's or a call's status.
pub fn status_of(kind: &str, record_status: &str) -> &'static str {
    match (kind, record_status) {
        (_, "queued" | "draft") => "QUEUED",
        ("EMAIL", "sent") => "SENT",
        ("EMAIL", "delivered" | "read") => "DELIVERED",
        ("EMAIL", "skipped") => "FAILED",
        ("CALL", "initiated") => "INITIATED",
        ("CALL", "ringing") => "RINGING",
        ("CALL", "in-progress") => "IN_PROGRESS",
        ("CALL", "completed") => "COMPLETED",
        ("CALL", "no-answer") => "NO_ANSWER",
        ("CALL", "busy") => "BUSY",
        (_, "failed") => "FAILED",
        _ => "QUEUED",
    }
}

pub fn is_live(status: &str) -> bool {
    !TERMINAL.contains(&status)
}

/// One finished utterance of a call.
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Segment {
    pub seq: i64,
    /// AGENT or LEAD.
    pub speaker: String,
    pub text: String,
    pub at: Option<String>,
}

fn segments(d: &Document) -> Vec<Segment> {
    let mut list: Vec<Segment> = d
        .get_array("segments")
        .map(|a| {
            a.iter()
                .filter_map(|x| bson::from_bson::<Segment>(x.clone()).ok())
                .collect()
        })
        .unwrap_or_default();
    list.sort_by_key(|x| x.seq);
    list
}

/// "Agent: …" / "Lead: …" lines.
pub fn transcript_text(list: &[Segment]) -> String {
    list.iter()
        .map(|x| {
            format!(
                "{}: {}",
                if x.speaker == "AGENT" {
                    "Agent"
                } else {
                    "Lead"
                },
                x.text.trim()
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What the model reads: the transcript (or the live lines), its last 24,000 characters.
pub fn transcript_for_ai(d: &Document) -> String {
    let full = s(d, "transcript");
    let full = if full.trim().is_empty() {
        transcript_text(&segments(d))
    } else {
        full
    };
    let full = full.trim();
    let n = full.chars().count();
    if n > MAX_TRANSCRIPT_CHARS {
        full.chars().skip(n - MAX_TRANSCRIPT_CHARS).collect()
    } else {
        full.to_owned()
    }
}

fn summary_view(d: &Document) -> Value {
    let empty = Document::new();
    let x = d.get_document("summary").unwrap_or(&empty);
    json!({
        "status": x.get_str("status").unwrap_or("NONE"),
        "text": s(x, "text"),
        "keyPoints": strings(x, "keyPoints"),
        "sentiment": x.get_str("sentiment").ok(),
        "outcome": s(x, "outcome"),
        "followUps": strings(x, "followUps"),
        "reminderId": x.get_str("reminderId").ok(),
        "error": s(x, "error"),
        "generatedAt": iso(x, "generatedAt"),
    })
}

/// A log as the page and the MCP tools read it.
pub fn view(d: &Document) -> Value {
    let cost = d.get_document("cost").ok();
    let num = |k: &str| cost.and_then(|c| c.get(k)).and_then(Bson::as_f64);
    json!({
        "id": s(d, "_id"),
        "type": s(d, "type"),
        "direction": d.get_str("direction").unwrap_or("OUTBOUND"),
        "mode": s(d, "mode"),
        "lead": s(d, "lead"),
        "contact": s(d, "contact"),
        "attachments": strings(d, "attachments"),
        "providerName": s(d, "providerName"),
        "cc": s(d, "cc"),
        "contactName": s(d, "contactName"),
        "contactValue": s(d, "contactValue"),
        "subject": s(d, "subject"),
        "body": s(d, "body"),
        "status": d.get_str("status").unwrap_or("QUEUED"),
        "errorMessage": s(d, "error"),
        "record": d.get_str("record").ok(),
        "recordingUrl": s(d, "recordingUrl"),
        "transcript": s(d, "transcript"),
        "transcriptStatus": d.get_str("transcriptStatus").unwrap_or("NONE"),
        "transcriptSegments": segments(d),
        "summary": summary_view(d),
        // What the AI did on a call while it talked.
        "steps": crate::leads::call_steps::view(d),
        "fromNumber": d.get_str("fromNumber").ok().filter(|x| !x.is_empty()),
        "callProvider": d.get_str("callProvider").ok().filter(|x| !x.is_empty()),
        "costAmount": num("amount"),
        "costCurrency": cost.and_then(|c| c.get_str("currency").ok()),
        "billedSeconds": num("billedSeconds"),
        "hangupCause": cost.and_then(|c| c.get_str("hangupCause").ok()),
        // How long the two talked, as the phone carrier says; null until it does.
        "talkSeconds": d.get_i64("talkSeconds").ok(),
        // Who rings and that both talk, as the carrier or the browser says; null when nobody does.
        "phase": d.get_str("phase").ok(),
        "answeredAt": iso(d, "answeredAt"),
        "muted": d.get_bool("muted").unwrap_or(false),
        "onHold": d.get_bool("onHold").unwrap_or(false),
        "ended": d.get_bool("ended").unwrap_or(false),
        "live": d.get_str("type").ok() == Some("CALL") && is_live(d.get_str("status").unwrap_or("QUEUED")),
        "createdBy": if s(d, "createdBy").is_empty() { s(d, "answeredBy") } else { s(d, "createdBy") },
        "createdAt": iso(d, "createdAt"),
        "updatedAt": iso(d, "updatedAt"),
    })
}

/// A new log entry.
#[derive(Debug, Clone, Default)]
pub struct NewLog {
    /// EMAIL or CALL.
    pub kind: String,
    pub lead: String,
    pub contact_name: String,
    pub contact_value: String,
    pub subject: String,
    pub body: String,
    pub status: String,
    pub error: String,
    pub provider: String,
    pub call_provider: String,
    /// The outbox message or call record it follows.
    pub record: Option<String>,
    pub from_number: String,
    pub by: String,
    /// OUTBOUND (the default) or INBOUND.
    pub direction: String,
    /// How a call was made: empty for click-to-call, BROWSER, DEVICE (the agent's own phone) or AI.
    pub mode: String,
    /// Who else got an email.
    pub cc: String,
    /// The names of the files that went with it.
    pub files: Vec<String>,
}

/// Writes a log (and the lead's EMAIL / CALL activity entry) and tells the lead page.
pub async fn create(records: &Records, org: &str, n: NewLog) -> ApiResult<Value> {
    let d = document(org, &n);
    coll(records).insert_one(d.clone()).await?;
    written(records, org, &n, &d, &line(&n)).await?;
    Ok(view(&d))
}

/// What the lead's activity says of a new log.
fn line(n: &NewLog) -> String {
    match (n.kind.as_str(), n.direction.as_str()) {
        ("EMAIL", _) => format!("Email to {}: {}", n.contact_value, n.subject),
        (_, "INBOUND") => format!("Call from {}", n.contact_value),
        _ => format!("Call to {}", n.contact_value),
    }
}

/// Writes a log once for `key` (a call the carrier or a phone reports again is the same log): the log, and whether
/// it is new.
pub async fn create_once(
    records: &Records,
    org: &str,
    n: NewLog,
    key: &str,
) -> ApiResult<(Value, bool)> {
    let id = portal_engine::links::token_hash(&format!("{org}|{key}|{}", n.lead));
    let mut d = document(org, &n);
    d.remove("_id");
    let first = coll(records)
        .update_one(doc! { "_id": &id }, doc! { "$setOnInsert": d })
        .upsert(true)
        .await?
        .upserted_id
        .is_some();
    let d = get_doc(records, org, &id).await?;
    if first {
        written(records, org, &n, &d, &line(&n)).await?;
    }
    Ok((view(&d), first))
}

/// Writes an email somebody sent on their lead's log, once.
pub async fn receive(records: &Records, org: &str, n: NewLog, r: &Received) -> ApiResult<()> {
    let id = portal_engine::links::token_hash(&format!("{}|{}", r.key, n.lead));
    let mut d = document(org, &n);
    let now = DateTime::now();
    // A clock ahead of ours would keep the email on top of everything for good.
    let at = DateTime::parse_rfc3339_str(&r.at).map_or(now, |t| t.min(now));
    d.extend(doc! {
        "_id": id, "direction": "INBOUND", "contact": &r.contact,
        "attachments": &r.attachments, "createdAt": at, "messageId": &r.message_id, "references": &r.references,
    });
    let known = doc! { "_id": s(&d, "_id") };
    if coll(records).count_documents(known).await? > 0 {
        return Ok(());
    }
    coll(records).insert_one(d.clone()).await?;
    let what = format!("Email from {}: {}", n.contact_value, n.subject);
    written(records, org, &n, &d, &what).await
}

/// The lead's activity entry for a new log, and the news for its open pages.
async fn written(
    records: &Records,
    org: &str,
    n: &NewLog,
    d: &Document,
    what: &str,
) -> ApiResult<()> {
    let id = s(d, "_id");
    notes::record_activity(records, org, &n.lead, &n.kind, &id, what, &n.by).await?;
    changed(records, org, &n.lead, &id).await;
    Ok(())
}

fn document(org: &str, n: &NewLog) -> Document {
    let now = DateTime::now();
    doc! {
        "_id": uuid::Uuid::new_v4().simple().to_string(), "org": org, "lead": &n.lead, "type": &n.kind,
        "direction": if n.direction.is_empty() { "OUTBOUND" } else { n.direction.as_str() }, "mode": &n.mode,
        "contactName": &n.contact_name, "contactValue": &n.contact_value, "subject": &n.subject, "body": &n.body,
        "status": if n.status.is_empty() { "QUEUED" } else { n.status.as_str() }, "error": &n.error,
        "providerName": &n.provider, "callProvider": &n.call_provider,
        "record": n.record.clone().map_or(Bson::Null, Bson::String), "fromNumber": &n.from_number,
        "recordingUrl": "", "transcript": "", "transcriptStatus": "NONE", "segments": [],
        "cc": &n.cc, "attachments": &n.files,
        "summary": { "status": "NONE" }, "createdBy": &n.by, "createdAt": now, "updatedAt": now,
    }
}

/// Pushes "this lead's log changed" to the organization's open pages.
pub async fn changed(records: &Records, org: &str, lead: &str, id: &str) {
    records
        .live()
        .publish(
            org,
            "comms",
            json!({ "lead": lead, "log": id }),
            Audience::everyone(),
        )
        .await;
}

/// Writes on a call's log what the phone carrier says of it: who rings, that both talk, and how long they talked.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    if ev.kind != CALL_EVENTS || ev.source != "integrations" {
        return Ok(());
    }
    let prefix = format!("{}.calls:", records.def.id);
    let call = ev.data["source"]
        .as_str()
        .and_then(|s| s.strip_prefix(&prefix));
    let Some(call) = call else { return Ok(()) };
    let values = &ev.data["values"];
    let mut set = doc! { "updatedAt": DateTime::now() };
    if let Some(seconds) = talk_seconds(values) {
        set.insert("talkSeconds", seconds);
    }
    let mut which = doc! { "org": &ev.org_id, "type": "CALL", "record": call };
    if let Some(phase) = phase(values) {
        // The same step is told again with every later change of the delivery.
        which.insert("phase", doc! { "$ne": phase });
        set.insert("phase", phase);
        if phase == "TALKING" {
            set.insert("answeredAt", DateTime::now());
        }
    }
    if let Some(amount) = values["cost"].as_f64() {
        let currency = values["currency"].as_str().unwrap_or_default();
        set.insert("cost", doc! { "amount": amount, "currency": currency });
    }
    if let Some(url) = values["recordingUrl"].as_str().filter(|u| !u.is_empty()) {
        set.insert("recordingUrl", url);
    }
    if set.len() == 1 {
        return Ok(());
    }
    if let Some(from) = values["fromNumber"].as_str() {
        set.insert("fromNumber", from);
    }
    let found = coll(records)
        .find_one_and_update(which, doc! { "$set": set })
        .return_document(ReturnDocument::After)
        .await
        .map_err(|e| e.to_string())?;
    let Some(d) = found else { return Ok(()) };
    let (lead, id) = (s(&d, "lead"), s(&d, "_id"));
    changed(records, &ev.org_id, &lead, &id).await;
    if s(&d, "transcriptStatus") == "PENDING" && !s(&d, "recordingUrl").is_empty() {
        // Somebody asked for the transcript before there was a recording. Reading a long one takes minutes, and the
        // other events do not wait for it.
        let (records, org, log) = (records.clone(), ev.org_id.clone(), id.clone());
        tokio::spawn(async move {
            // What went wrong is written on the call itself.
            let _ = request_transcript(&records, &org, &log).await;
        });
    }
    let news = json!({ "lead": lead, "log": id, "status": s(&d, "status"), "phase": d.get_str("phase").ok() });
    records
        .live()
        .publish(
            &ev.org_id,
            "call",
            news,
            Audience::people([s(&d, "createdBy")]),
        )
        .await;
    Ok(())
}

/// The step of a call that goes on.
fn phase(v: &Value) -> Option<&'static str> {
    if v["status"].as_str() != Some("initiated") {
        return None;
    }
    match v["phase"].as_str()? {
        "agent-ringing" => Some("AGENT_RINGING"),
        "customer-ringing" => Some("CUSTOMER_RINGING"),
        "talking" => Some("TALKING"),
        _ => None,
    }
}

/// The talk time of a finished call. `durationMs` is how long the request to the carrier took until the carrier
/// reports the call's length, which is always in whole seconds.
fn talk_seconds(v: &Value) -> Option<i64> {
    let ms = v["durationMs"]
        .as_i64()
        .or_else(|| v["durationMs"].as_f64().map(|f| f as i64))?;
    (v["status"].as_str() == Some("completed") && ms > 0 && ms % 1000 == 0).then_some(ms / 1000)
}

/// The log's status from the message or call it follows (stored when it moved), so a log never lags the outbox.
async fn sync(records: &Records, org: &str, d: Document) -> ApiResult<Document> {
    let Ok(record) = d.get_str("record") else {
        return Ok(d);
    };
    let kind = s(&d, "type");
    let module = if kind == "EMAIL" {
        "broadcast-messages"
    } else {
        "calls"
    };
    let Some(r) = records.get(org, module, record).await? else {
        return Ok(d);
    };
    let mut status = status_of(&kind, &text(&r.values, "status").unwrap_or_default()).to_owned();
    if d.get_bool("ended").unwrap_or(false) && is_live(&status) {
        status = "COMPLETED".into();
    }
    let error = text(&r.values, "error").unwrap_or_default();
    if status == s(&d, "status") && error == s(&d, "error") {
        return Ok(d);
    }
    let updated = coll(records)
        .find_one_and_update(
            doc! { "_id": d.get_str("_id").unwrap_or_default(), "org": org },
            doc! { "$set": { "status": &status, "error": &error, "updatedAt": DateTime::now() } },
        )
        .return_document(ReturnDocument::After)
        .await?;
    Ok(updated.unwrap_or(d))
}

/// One log, synced.
pub async fn get_doc(records: &Records, org: &str, id: &str) -> ApiResult<Document> {
    let d = coll(records)
        .find_one(doc! { "_id": id, "org": org })
        .await?
        .ok_or_else(|| ApiError::not_found("Log not found."))?;
    sync(records, org, d).await
}

pub async fn get(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    Ok(view(&get_doc(records, org, id).await?))
}

/// What the Communications tab asks for.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Filter {
    /// The lead's id (all leads when empty).
    pub lead: String,
    /// EMAIL or CALL (both when empty).
    #[serde(rename = "type")]
    pub kind: String,
    /// A status, such as SENT, FAILED or RECEIVED.
    pub status: String,
    /// INBOUND (sent by the person) or OUTBOUND (both when empty).
    pub direction: String,
    /// Words in the contact, subject, body or transcript.
    pub search: String,
    /// 1 to 200 (default 50).
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

fn escape_regex(s: &str) -> String {
    regex::escape(s.trim())
}

/// Logs newest first, with the total and how many are emails and calls (for the filter chips).
pub async fn list(records: &Records, org: &str, f: &Filter) -> ApiResult<Value> {
    let mut base = doc! { "org": org };
    if !f.lead.is_empty() {
        base.insert("lead", &f.lead);
    }
    if !f.search.trim().is_empty() {
        let rx = doc! { "$regex": escape_regex(&f.search), "$options": "i" };
        base.insert(
            "$or",
            vec![
                doc! { "contactValue": rx.clone() },
                doc! { "contactName": rx.clone() },
                doc! { "subject": rx.clone() },
                doc! { "body": rx.clone() },
                doc! { "transcript": rx },
            ],
        );
    }
    let counts = json!({
        "EMAIL": coll(records).count_documents({ let mut q = base.clone(); q.insert("type", "EMAIL"); q }).await?,
        "CALL": coll(records).count_documents({ let mut q = base.clone(); q.insert("type", "CALL"); q }).await?,
    });
    let mut q = base;
    if !f.kind.is_empty() {
        q.insert("type", f.kind.to_uppercase());
    }
    if !f.status.is_empty() {
        q.insert("status", f.status.to_uppercase());
    }
    if !f.direction.is_empty() {
        q.insert("direction", f.direction.to_uppercase());
    }
    let limit = f.limit.unwrap_or(50).clamp(1, 200);
    let offset = f.offset.unwrap_or(0);
    let total = coll(records).count_documents(q.clone()).await?;
    #[allow(clippy::cast_possible_wrap)]
    let docs: Vec<Document> = coll(records)
        .find(q)
        .sort(doc! { "createdAt": -1, "_id": -1 })
        .skip(offset)
        .limit(limit as i64)
        .await?
        .try_collect()
        .await?;
    let mut items = Vec::with_capacity(docs.len());
    for d in docs {
        items.push(view(&sync(records, org, d).await?));
    }
    Ok(json!({ "items": items, "total": total, "counts": counts }))
}

/// How many logs a lead has.
pub async fn count(records: &Records, org: &str, lead: &str) -> ApiResult<u64> {
    Ok(coll(records)
        .count_documents(doc! { "org": org, "lead": lead })
        .await?)
}

/// Why a recording could not be turned into text, when the organization has no transcription connected.
const NOT_CONNECTED: &str = "Transcribing recordings is not connected for this organization yet.";

/// Asks for a call's transcript. Without a recording it waits (PENDING) for one. A recording is read by the
/// organization's transcription connection (the `transcript` lookup of Integrations) and the text is saved like a pasted
/// one; when none is connected, or it fails, the request is refused on the log with the reason.
pub async fn request_transcript(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let d = get_doc(records, org, id).await?;
    if s(&d, "type") != "CALL" {
        return Err(ApiError::bad_request(
            "Transcripts are only available for call logs.",
        ));
    }
    let url = s(&d, "recordingUrl");
    let set = if url.is_empty() {
        doc! { "transcriptStatus": "PENDING", "updatedAt": DateTime::now() }
    } else {
        let lookups = records.lookups();
        let said = if lookups.available(org).await.contains("transcript") {
            lookups
                .ask(org, Lookup::new("transcript", &url))
                .await
                .map(|v| v["text"].as_str().unwrap_or_default().trim().to_owned())
                .map_err(|e| e.message)
                .and_then(|t| {
                    if t.is_empty() {
                        Err("There is no speech in the recording.".to_owned())
                    } else {
                        Ok(t)
                    }
                })
        } else {
            Err(NOT_CONNECTED.to_owned())
        };
        match said {
            Ok(text) => return save_transcript(records, org, id, &text, &[]).await,
            Err(why) => {
                doc! { "transcriptStatus": "FAILED", "error": why, "updatedAt": DateTime::now() }
            }
        }
    };
    coll(records)
        .update_one(doc! { "_id": id, "org": org }, doc! { "$set": set })
        .await?;
    changed(records, org, &s(&d, "lead"), id).await;
    get(records, org, id).await
}

/// Saves where a call's recording can be heard (an https address, such as the carrier's or a file in storage), so its
/// transcript can be asked for. A transcript that failed is given another chance.
pub async fn set_recording(records: &Records, org: &str, id: &str, url: &str) -> ApiResult<Value> {
    let d = get_doc(records, org, id).await?;
    if s(&d, "type") != "CALL" {
        return Err(ApiError::bad_request("A recording belongs to a call log."));
    }
    let url = url.trim();
    if !url.starts_with("https://") || url.len() > 2000 || url.chars().any(char::is_whitespace) {
        return Err(ApiError::invalid(
            [(
                "url".to_owned(),
                "Enter a full link starting with https://".to_owned(),
            )]
            .into_iter()
            .collect(),
        ));
    }
    let mut set = doc! { "recordingUrl": url, "updatedAt": DateTime::now() };
    if s(&d, "transcriptStatus") == "FAILED" {
        set.insert("transcriptStatus", "NONE");
        set.insert("error", "");
    }
    coll(records)
        .update_one(doc! { "_id": id, "org": org }, doc! { "$set": set })
        .await?;
    changed(records, org, &s(&d, "lead"), id).await;
    get(records, org, id).await
}

/// Stores a call's transcript (whole text, or the lines as they were spoken), then runs the automatic summary.
pub async fn save_transcript(
    records: &Records,
    org: &str,
    id: &str,
    transcript: &str,
    segs: &[Segment],
) -> ApiResult<Value> {
    let d = get_doc(records, org, id).await?;
    if s(&d, "type") != "CALL" {
        return Err(ApiError::bad_request(
            "Transcripts are only available for call logs.",
        ));
    }
    let text = if transcript.trim().is_empty() {
        transcript_text(segs)
    } else {
        transcript.trim().to_owned()
    };
    if text.trim().is_empty() {
        return Err(ApiError::bad_request("The transcript is empty."));
    }
    let segs = bson::to_bson(segs).map_err(|e| ApiError::internal(&e))?;
    coll(records)
        .update_one(
            doc! { "_id": id, "org": org },
            doc! { "$set": { "transcript": &text, "segments": segs, "transcriptStatus": "READY", "updatedAt": DateTime::now() } },
        )
        .await?;
    changed(records, org, &s(&d, "lead"), id).await;
    get(records, org, id).await
}

/// The model's answer, as asked for.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct RawSummary {
    pub summary: String,
    pub key_points: Vec<String>,
    pub sentiment: Option<String>,
    pub outcome: String,
    pub follow_ups: Vec<String>,
    pub follow_up_reminder: Option<RawReminder>,
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct RawReminder {
    pub title: String,
    pub due_at: String,
    pub notes: String,
}

/// A summary worth storing: fields trimmed and capped, an unknown sentiment dropped, and a reminder only for a date
/// ahead of now and within a year.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub text: String,
    pub key_points: Vec<String>,
    pub sentiment: Option<String>,
    pub outcome: String,
    pub follow_ups: Vec<String>,
    pub reminder: Option<(String, String, String)>,
}

fn cap(s: &str, n: usize) -> String {
    s.trim().chars().take(n).collect()
}

fn capped_list(list: &[String]) -> Vec<String> {
    list.iter()
        .map(|x| cap(x, MAX_ITEM))
        .filter(|x| !x.is_empty())
        .take(MAX_POINTS)
        .collect()
}

pub fn parse_summary(raw: &RawSummary, now_ms: i64) -> Option<Parsed> {
    let text = cap(&raw.summary, MAX_TEXT);
    if text.is_empty() {
        return None;
    }
    let sentiment = raw
        .sentiment
        .as_deref()
        .map(|x| x.trim().to_uppercase())
        .filter(|x| SENTIMENTS.contains(&x.as_str()));
    let reminder = raw.follow_up_reminder.as_ref().and_then(|r| {
        let title = cap(&r.title, 200);
        let due = DateTime::parse_rfc3339_str(r.due_at.trim()).ok()?;
        let ahead = due.timestamp_millis() - now_ms;
        if title.is_empty() || ahead <= 0 || ahead > MAX_FOLLOW_UP_MS {
            return None;
        }
        Some((
            title,
            due.try_to_rfc3339_string().unwrap_or_default(),
            cap(&r.notes, MAX_TEXT),
        ))
    });
    Some(Parsed {
        text,
        key_points: capped_list(&raw.key_points),
        sentiment,
        outcome: cap(&raw.outcome, MAX_ITEM),
        follow_ups: capped_list(&raw.follow_ups),
        reminder,
    })
}

/// Claims the summary run: one at a time; `force` (Generate / Retry) redoes a READY one, the automatic run does not.
async fn claim(records: &Records, org: &str, id: &str, force: bool) -> ApiResult<Option<Document>> {
    let blocked: Vec<&str> = if force {
        vec!["PENDING"]
    } else {
        vec!["PENDING", "READY"]
    };
    let abandoned = DateTime::from_millis(DateTime::now().timestamp_millis() - SUMMARY_LEASE_MS);
    Ok(coll(records)
        .find_one_and_update(
            doc! { "_id": id, "org": org, "type": "CALL", "$or": [
                { "summary.status": { "$nin": blocked } },
                { "summary.status": "PENDING", "summary.claimedAt": { "$lt": abandoned } },
            ] },
            doc! { "$set": { "summary.status": "PENDING", "summary.error": "", "summary.claimedAt": DateTime::now() } },
        )
        .return_document(ReturnDocument::After)
        .await?)
}

async fn fail_summary(records: &Records, org: &str, id: &str, why: &str) -> ApiResult<()> {
    coll(records)
        .update_one(
            doc! { "_id": id, "org": org },
            doc! { "$set": { "summary.status": "FAILED", "summary.error": cap(why, 500) } },
        )
        .await?;
    Ok(())
}

/// The follow-up reminder for whoever placed the call, made once per log.
async fn follow_up(
    records: &Records,
    org: &str,
    d: &Document,
    r: &(String, String, String),
) -> ApiResult<()> {
    let id = s(d, "_id");
    let has = coll(records)
        .find_one(doc! { "_id": &id, "org": org, "summary.reminderId": { "$type": "string" } })
        .await?;
    if has.is_some() {
        return Ok(());
    }
    let owner = s(d, "createdBy");
    let mut values = Map::new();
    values.insert("title".into(), json!(r.0));
    values.insert("dueAt".into(), json!(r.1));
    values.insert("lead".into(), json!(s(d, "lead")));
    values.insert("status".into(), json!("pending"));
    if portal_engine::values::is_email(&owner) {
        values.insert("assignedTo".into(), json!(owner));
    }
    if !r.2.is_empty() {
        values.insert("notes".into(), json!(r.2));
    }
    let by = if owner.is_empty() {
        "crm@system".to_owned()
    } else {
        owner
    };
    let made = records
        .create(org, "reminders", &values, None, &Actor::person(&by))
        .await?;
    let set = coll(records)
        .update_one(
            doc! { "_id": &id, "org": org, "summary.reminderId": { "$not": { "$type": "string" } } },
            doc! { "$set": { "summary.reminderId": &made.id } },
        )
        .await?;
    if set.modified_count == 0 {
        // Another run set one meanwhile: keep theirs.
        records
            .set_deleted(org, "reminders", &made.id, true, None, &Actor::person(&by))
            .await?;
    }
    Ok(())
}

/// Summarises a call from its transcript. Failures are stored on the log so the page can show them and offer a retry.
pub async fn summarize(
    records: &Records,
    org: &str,
    id: &str,
    force: bool,
    by: Option<&str>,
) -> ApiResult<Value> {
    let current = get_doc(records, org, id).await?;
    if s(&current, "type") != "CALL" {
        return Err(ApiError::bad_request("Only calls have a summary."));
    }
    let Some(claimed) = claim(records, org, id, force).await? else {
        return Ok(view(&current));
    };
    let transcript = transcript_for_ai(&claimed);
    let lead = s(&claimed, "lead");
    let failure = if transcript.is_empty() {
        Some("There is no transcript to summarise yet.".to_owned())
    } else {
        let name = match crate::leads::service::lead(records, org, &lead).await {
            Ok(l) => text(&l.values, "name").unwrap_or_default(),
            Err(_) => String::new(),
        };
        let lead_name = if s(&claimed, "contactName").is_empty() {
            name
        } else {
            s(&claimed, "contactName")
        };
        let mut ask = AiAsk::new(SUMMARY_PROMPT)
            .var(
                "lead_name",
                if lead_name.is_empty() {
                    s(&claimed, "contactValue")
                } else {
                    lead_name
                },
            )
            .var("now", store::now_iso())
            .var("transcript", transcript);
        if let Some(b) = by {
            ask = ask.by(b);
        }
        match records.ai().ask_json::<RawSummary>(org, ask).await {
            Err(e) => Some(e.message),
            Ok(raw) => match parse_summary(&raw, DateTime::now().timestamp_millis()) {
                None => Some("The AI answer could not be read. Try again.".to_owned()),
                Some(p) => {
                    coll(records)
                        .update_one(
                            doc! { "_id": id, "org": org },
                            doc! { "$set": {
                                "summary.status": "READY", "summary.text": &p.text, "summary.keyPoints": &p.key_points,
                                "summary.sentiment": p.sentiment.clone().map_or(Bson::Null, Bson::String), "summary.outcome": &p.outcome,
                                "summary.followUps": &p.follow_ups, "summary.error": "", "summary.generatedAt": DateTime::now(),
                            } },
                        )
                        .await?;
                    if let Some(r) = &p.reminder {
                        follow_up(records, org, &claimed, r).await?;
                    }
                    None
                }
            },
        }
    };
    if let Some(why) = failure {
        fail_summary(records, org, id, &why).await?;
    }
    changed(records, org, &lead, id).await;
    get(records, org, id).await
}

/// Changes a call log's own fields (ended, muted, on hold).
pub async fn set_flags(records: &Records, org: &str, id: &str, set: Document) -> ApiResult<()> {
    let mut set = set;
    set.insert("updatedAt", DateTime::now());
    coll(records)
        .update_one(doc! { "_id": id, "org": org }, doc! { "$set": set })
        .await?;
    Ok(())
}

/// The person's newest call that is still live, placed in the last 3 hours (restores the call window after a reload).
pub async fn active_call(records: &Records, org: &str, by: &str) -> ApiResult<Option<Value>> {
    let since = DateTime::from_millis(DateTime::now().timestamp_millis() - 3 * 60 * 60 * 1000);
    let docs: Vec<Document> = coll(records)
        .find(doc! { "org": org, "createdBy": by, "type": "CALL", "createdAt": { "$gte": since } })
        .sort(doc! { "createdAt": -1 })
        .limit(5)
        .await?
        .try_collect()
        .await?;
    for d in docs {
        let d = sync(records, org, d).await?;
        if is_live(&s(&d, "status")) {
            return Ok(Some(view(&d)));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn statuses_follow_the_outbox_and_the_call() {
        assert_eq!(status_of("EMAIL", "queued"), "QUEUED");
        assert_eq!(status_of("EMAIL", "sent"), "SENT");
        assert_eq!(status_of("EMAIL", "read"), "DELIVERED");
        assert_eq!(status_of("EMAIL", "failed"), "FAILED");
        assert_eq!(status_of("CALL", "initiated"), "INITIATED");
        assert_eq!(status_of("CALL", "completed"), "COMPLETED");
        assert_eq!(status_of("CALL", "what"), "QUEUED");
        assert!(is_live("INITIATED"));
        assert!(!is_live("BUSY"));
    }

    #[test]
    fn a_summary_keeps_only_what_can_be_trusted() {
        let now = DateTime::parse_rfc3339_str("2026-12-13T10:00:00Z")
            .unwrap()
            .timestamp_millis();
        assert!(parse_summary(&RawSummary::default(), now).is_none());
        let raw = RawSummary {
            summary: "  Talked about prices. ".into(),
            key_points: (0..12)
                .map(|i| format!("p{i}"))
                .chain([String::new()])
                .collect(),
            sentiment: Some("positive".into()),
            outcome: "Interested".into(),
            follow_ups: vec!["Send menu".into()],
            follow_up_reminder: Some(RawReminder {
                title: "Call back".into(),
                due_at: "2026-12-15T10:00:00+05:30".into(),
                notes: "n".into(),
            }),
        };
        let p = parse_summary(&raw, now).unwrap();
        assert_eq!(p.text, "Talked about prices.");
        assert_eq!(p.key_points.len(), MAX_POINTS);
        assert_eq!(p.sentiment.as_deref(), Some("POSITIVE"));
        assert_eq!(p.reminder.as_ref().unwrap().0, "Call back");
        let past = RawSummary {
            sentiment: Some("happy".into()),
            follow_up_reminder: Some(RawReminder {
                title: "x".into(),
                due_at: "2026-12-01T10:00:00Z".into(),
                notes: String::new(),
            }),
            ..raw.clone()
        };
        let p = parse_summary(&past, now).unwrap();
        assert!(p.sentiment.is_none());
        assert!(p.reminder.is_none());
        let far = RawSummary {
            follow_up_reminder: Some(RawReminder {
                title: "x".into(),
                due_at: "2028-12-01T10:00:00Z".into(),
                notes: String::new(),
            }),
            ..raw.clone()
        };
        assert!(parse_summary(&far, now).unwrap().reminder.is_none());
        let bad = RawSummary {
            follow_up_reminder: Some(RawReminder {
                title: "x".into(),
                due_at: "next week".into(),
                notes: String::new(),
            }),
            ..raw
        };
        assert!(parse_summary(&bad, now).unwrap().reminder.is_none());
    }

    #[test]
    fn the_transcript_for_the_model_is_the_last_part() {
        let segs = vec![
            Segment {
                seq: 2,
                speaker: "LEAD".into(),
                text: "Call me Monday".into(),
                at: None,
            },
            Segment {
                seq: 1,
                speaker: "AGENT".into(),
                text: "Hi".into(),
                at: None,
            },
        ];
        let d = doc! { "segments": bson::to_bson(&segs).unwrap(), "transcript": "" };
        assert_eq!(transcript_for_ai(&d), "Agent: Hi\nLead: Call me Monday");
        let long = doc! { "transcript": "x".repeat(MAX_TRANSCRIPT_CHARS + 10) };
        assert_eq!(
            transcript_for_ai(&long).chars().count(),
            MAX_TRANSCRIPT_CHARS
        );
    }
}
