//! Broadcasts with a sending plan: a
//! broadcast goes from DRAFT to RUNNING ("I agree" ticked), can be PAUSED, RESUMED or CANCELLED, and is DONE when
//! nothing is left to send. Each recipient waits in the engine's throttled queue (sender kind `broadcast`: daily and
//! hourly caps, quiet hours, a random gap between two sends, "Pause all"); when its turn comes it becomes a
//! `broadcast-messages` record that Communications delivers. Replies and opt-outs are recorded per recipient; an
//! opt-out leaves the lead out of every later broadcast, and too many opt-outs pause the broadcast.

use crate::leads::audience::{self, Selector, Tree};
use crate::leads::{conversations, service};
use crate::rules::{self, text};
use crate::store;
use axum::http::StatusCode;
use mongodb::bson::{Document, doc};
use portal_engine::ai::{AiAsk, PromptDef};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::schedule::Schedule;
use portal_engine::sender::{Outgoing, SendPolicy, SenderKind};
use portal_engine::values::FieldErrors;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

pub const MODULE: &str = "broadcasts";
pub const MESSAGES: &str = "broadcast-messages";
/// Replies and opt-outs per broadcast and lead.
pub const OUTCOMES: &str = "crm_broadcast_outcomes";
/// The engine sender kind every broadcast message waits in.
pub const SENDER: &str = "broadcast";
pub const WRITE_PROMPT: &str = "crm.broadcast.write";
pub const SAFETY: &str = "broadcast-safety";
pub const NAME_MAX: usize = 120;
pub const MAX_RECIPIENTS: usize = 10_000;
/// Auto-pause: opt-outs at or above this share of what was sent…
pub const HIGH_OPT_OUT: f64 = 0.05;
/// …once at least this many were sent.
pub const MIN_SENT_FOR_RATE: u64 = 20;
pub const GOAL_MAX: usize = 600;
pub const SAMPLES: usize = 3;

/// The WhatsApp safety defaults: 60 a day, a 45 to 120 second gap, quiet from 21:00 to 09:00.
pub fn default_policy() -> SendPolicy {
    SendPolicy {
        daily_cap: 60,
        hourly_cap: 0,
        min_gap_seconds: 45,
        max_gap_seconds: 120,
        quiet_start: "21:00".into(),
        quiet_end: "09:00".into(),
        utc_offset_minutes: portal_engine::ai::DEFAULT_OFFSET,
        paused: false,
        version: 0,
    }
}

pub fn sender_kind() -> SenderKind {
    SenderKind::new(SENDER, deliver).defaults(default_policy())
}

/// One queued recipient's turn: the lead is read again (it may have asked to stop since), then its message is
/// written to the broadcast outbox.
async fn deliver(records: Records, o: Outgoing) -> Result<(), String> {
    let lead = records
        .get(&o.org, service::MODULE, &o.key)
        .await
        .map_err(|e| e.message)?
        .filter(|l| l.deleted_at.is_none())
        .ok_or("The lead was deleted.")?;
    if lead.values.get("doNotContact").and_then(Value::as_bool) == Some(true) {
        return Err("The lead asked not to be contacted.".into());
    }
    let values = o.payload.as_object().cloned().unwrap_or_default();
    records
        .create(
            &o.org,
            MESSAGES,
            &values,
            Some(format!("crm.broadcasts:{}", o.batch)),
            &Actor::person(&o.enqueued_by),
        )
        .await
        .map_err(|e| e.message)?;
    Ok(())
}

pub fn schedules() -> Vec<Schedule> {
    vec![Schedule::every(
        "crm.broadcasts",
        Duration::from_secs(60),
        |records| async move { sweep(&records).await.map_err(|e| e.message) },
    )]
}

// ---- Outcomes ----

/// Every lead that replied to a broadcast.
pub async fn replied_leads(records: &Records, org: &str) -> ApiResult<HashSet<String>> {
    let docs: Vec<Document> = futures::TryStreamExt::try_collect(
        store::coll(&records.db, OUTCOMES)
            .find(doc! { "org": org, "outcome": "replied" })
            .await?,
    )
    .await?;
    Ok(docs
        .iter()
        .filter_map(|d| d.get_str("lead").ok().map(str::to_owned))
        .collect())
}

async fn outcome_counts(records: &Records, org: &str, id: &str) -> ApiResult<(u64, u64)> {
    let c = store::coll(&records.db, OUTCOMES);
    Ok((
        c.count_documents(doc! { "org": org, "broadcast": id, "outcome": "replied" })
            .await?,
        c.count_documents(doc! { "org": org, "broadcast": id, "outcome": "opted-out" })
            .await?,
    ))
}

/// Records a recipient's reply or opt-out (`clear` removes it). An opt-out leaves the lead out of every campaign.
pub async fn set_outcome(
    records: &Records,
    org: &str,
    id: &str,
    lead: &str,
    outcome: &str,
    by: &str,
) -> ApiResult<Value> {
    let b = broadcast(records, org, id).await?;
    if !matches!(outcome, "replied" | "opted-out" | "clear") {
        return Err(field(
            "outcome",
            "outcome must be replied, opted-out or clear.",
        ));
    }
    let queued = store::coll(&records.db, portal_engine::sender::QUEUE)
        .count_documents(doc! { "orgId": org, "kind": SENDER, "batch": id, "key": lead })
        .await?;
    let messaged = records
        .all(
            org,
            MESSAGES,
            &obj(json!({ "broadcast": id, "lead": lead })),
        )
        .await?;
    if queued == 0 && messaged.is_empty() {
        return Err(ApiError::not_found(
            "This lead is not a recipient of this broadcast.",
        ));
    }
    let key = format!("{org}:{id}:{lead}");
    let c = store::coll(&records.db, OUTCOMES);
    if outcome == "clear" {
        c.delete_one(doc! { "_id": &key }).await?;
    } else {
        c.update_one(
            doc! { "_id": &key },
            doc! { "$set": { "org": org, "broadcast": id, "lead": lead, "outcome": outcome, "at": store::now_iso(), "by": by } },
        )
        .upsert(true)
        .await?;
    }
    if outcome == "opted-out" {
        audience::set_left_out(records, org, lead, true, by).await?;
        if let Some(q) = queue_id(records, org, id, lead).await? {
            records
                .sender()
                .skip(org, &q, "The lead asked to stop.")
                .await?;
        }
    }
    let (replied, opted_out) = outcome_counts(records, org, id).await?;
    let mut values = b.values.clone();
    values.insert("replied".into(), json!(replied));
    values.insert("optedOut".into(), json!(opted_out));
    save(records, org, &b, values, by).await?;
    Ok(json!({ "lead": lead, "outcome": outcome, "replied": replied, "optedOut": opted_out }))
}

async fn queue_id(records: &Records, org: &str, id: &str, lead: &str) -> ApiResult<Option<String>> {
    Ok(store::coll(&records.db, portal_engine::sender::QUEUE)
        .find_one(doc! { "orgId": org, "kind": SENDER, "batch": id, "key": lead, "status": { "$in": ["pending", "paused"] } })
        .await?
        .and_then(|d| d.get_str("_id").ok().map(str::to_owned)))
}

// ---- The broadcast ----

fn obj(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

fn field(key: &str, message: impl Into<String>) -> ApiError {
    let message = message.into();
    let mut f = FieldErrors::new();
    f.insert(key.into(), message.clone());
    ApiError {
        message,
        ..ApiError::invalid(f)
    }
}

fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

pub async fn broadcast(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, MODULE, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("No such broadcast."))
}

async fn save(
    records: &Records,
    org: &str,
    b: &RecordView,
    values: Map<String, Value>,
    by: &str,
) -> ApiResult<RecordView> {
    match records
        .update(org, MODULE, &b.id, &values, b.version, &Actor::person(by))
        .await?
    {
        Outcome::Done(r) => Ok(r),
        Outcome::NotFound => Err(ApiError::not_found("No such broadcast.")),
        Outcome::Conflict(r) => Err(ApiError::conflict(r.json())),
    }
}

/// The status a broadcast shows: draft, running (also an older "queued" one), paused, done or cancelled.
pub fn state_of(values: &Map<String, Value>) -> String {
    match text(values, "status").as_deref() {
        Some("queued") => "running".into(),
        Some(s) => s.to_owned(),
        None => "draft".into(),
    }
}

/// What can be done in each state: DRAFT → START or CANCEL; RUNNING → PAUSE or CANCEL; PAUSED → RESUME or CANCEL.
pub fn allowed(state: &str) -> &'static [&'static str] {
    match state {
        "draft" => &["start", "cancel"],
        "running" => &["pause", "cancel"],
        "paused" => &["resume", "cancel"],
        _ => &[],
    }
}

/// What a broadcast warns about before it starts.
pub fn warnings(message: &str, recipients: usize, strangers: usize) -> Vec<&'static str> {
    let mut w = Vec::new();
    let lower = message.to_lowercase();
    if lower.contains("http://") || lower.contains("https://") || lower.contains("www.") {
        w.push("HAS_LINK");
    }
    if !rules::placeholders(message)
        .iter()
        .any(|p| p == "first_name" || p == "name")
    {
        w.push("NO_NAME");
    }
    if recipients > 0 && strangers * 2 > recipients {
        w.push("MOSTLY_STRANGERS");
    }
    w
}

/// Days the queue needs at the daily cap (0 = no cap: as fast as the gaps allow).
pub fn days_needed(pending: u64, daily_cap: u32) -> u64 {
    if daily_cap == 0 || pending == 0 {
        0
    } else {
        pending.div_ceil(u64::from(daily_cap))
    }
}

/// Should a running broadcast pause itself (opt-outs at 5% or more of at least 20 sent)?
pub fn too_many_opt_outs(sent: u64, opted_out: u64) -> bool {
    sent >= MIN_SENT_FOR_RATE && (opted_out as f64) / (sent as f64) >= HIGH_OPT_OUT
}

fn address(l: &RecordView, channel: &str) -> Option<String> {
    match channel {
        "email" => text(&l.values, "email").filter(|e| portal_engine::values::is_email(e)),
        "whatsapp" => text(&l.values, "whatsapp").or_else(|| text(&l.values, "phone")),
        _ => text(&l.values, "phone").or_else(|| text(&l.values, "whatsapp")),
    }
}

/// Who a broadcast reaches: its saved list or filter, else the older lead type and stage fields.
pub struct Audience {
    pub eligible: Vec<(RecordView, String)>,
    pub skipped: BTreeMap<&'static str, usize>,
    pub matched: usize,
    /// Recipients who never got a broadcast or replied.
    pub strangers: usize,
}

fn filter_of(values: &Map<String, Value>) -> ApiResult<Option<Tree>> {
    match values.get("audienceFilter") {
        Some(Value::String(s)) if !s.trim().is_empty() => {
            serde_json::from_str::<Tree>(s).map(Some).map_err(|_| {
                field(
                    "audienceFilter",
                    "The saved filter is not valid. Set it again.",
                )
            })
        }
        Some(Value::Object(o)) => serde_json::from_value::<Tree>(Value::Object(o.clone()))
            .map(Some)
            .map_err(|_| {
                field(
                    "audienceFilter",
                    "The saved filter is not valid. Set it again.",
                )
            }),
        _ => Ok(None),
    }
}

pub async fn audience_of(records: &Records, org: &str, b: &RecordView) -> ApiResult<Audience> {
    let channel = text(&b.values, "channel").unwrap_or_else(|| "email".into());
    let mut sel = Selector {
        list: text(&b.values, "audienceList"),
        filter: filter_of(&b.values)?,
        ..Selector::default()
    };
    if sel.filter.as_ref().is_some_and(Tree::is_empty) {
        sel.filter = None;
    }
    let kind = text(&b.values, "audienceType").filter(|k| k != "any");
    let stage = text(&b.values, "audienceStage");
    let picked: Vec<(RecordView, audience::Contact)> = audience::select(records, org, &sel)
        .await?
        .into_iter()
        .filter(|(l, _)| {
            kind.as_ref()
                .is_none_or(|k| text(&l.values, "leadType").as_ref() == Some(k))
        })
        .filter(|(l, _)| {
            stage
                .as_ref()
                .is_none_or(|s| text(&l.values, "pipelineStage").as_ref() == Some(s))
        })
        .collect();
    if picked.len() > MAX_RECIPIENTS {
        return Err(refuse(format!(
            "One broadcast takes up to {MAX_RECIPIENTS} leads. Narrow the filter."
        )));
    }
    let matched = picked.len();
    let mut skipped: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut eligible = Vec::new();
    let mut strangers = 0;
    for (l, c) in picked {
        let flag = |k: &str| c.flags.get(k).copied().unwrap_or(false);
        let reason = if flag("doNotContact") || flag("optedOut") {
            Some("do-not-contact")
        } else {
            match address(&l, &channel) {
                None => Some("no-address"),
                Some(a) if !seen.insert(a.to_lowercase()) => Some("same-address"),
                Some(a) => {
                    if !flag("messaged") && !flag("replied") {
                        strangers += 1;
                    }
                    eligible.push((l, a));
                    None
                }
            }
        };
        if let Some(r) = reason {
            *skipped.entry(r).or_default() += 1;
        }
    }
    Ok(Audience {
        eligible,
        skipped,
        matched,
        strangers,
    })
}

async fn content(records: &Records, org: &str, b: &RecordView) -> ApiResult<(String, String)> {
    let mut subject = text(&b.values, "subject").unwrap_or_default();
    let mut body = text(&b.values, "message").unwrap_or_default();
    if let Some(t) = text(&b.values, "template")
        && let Some(tpl) = records
            .get(org, "email-templates", &t)
            .await?
            .filter(|r| r.deleted_at.is_none())
    {
        if subject.is_empty() {
            subject = text(&tpl.values, "subject").unwrap_or_default();
        }
        if body.is_empty() {
            body = text(&tpl.values, "body").unwrap_or_default();
        }
    }
    Ok((subject, body))
}

fn check_ready(b: &RecordView, subject: &str, body: &str) -> ApiResult<()> {
    let mut e = FieldErrors::new();
    let name = text(&b.values, "name").unwrap_or_default();
    if name.trim().is_empty() {
        e.insert("name".into(), "Give the broadcast a name.".into());
    } else if name.chars().count() > NAME_MAX {
        e.insert(
            "name".into(),
            format!("Keep the name under {NAME_MAX} characters."),
        );
    }
    if body.trim().is_empty() {
        e.insert("message".into(), "Write a message first.".into());
    }
    let channel = text(&b.values, "channel").unwrap_or_else(|| "email".into());
    if channel == "email" && subject.trim().is_empty() {
        e.insert(
            "subject".into(),
            "Add a subject for an email broadcast.".into(),
        );
    }
    if e.is_empty() {
        Ok(())
    } else {
        let first = e.values().next().cloned().unwrap_or_default();
        Err(ApiError {
            message: first,
            ..ApiError::invalid(e)
        })
    }
}

struct Renderer {
    pipelines: crate::stages::Pipelines,
    types: Vec<(String, String)>,
    from_name: String,
    signature: String,
    footer: String,
}

impl Renderer {
    async fn new(records: &Records, org: &str) -> ApiResult<Self> {
        let pipelines = store::pipelines_of(&records.db, org).await?;
        let (data, _) = store::setting(&records.db, org, "email").await?;
        let d = data
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        Ok(Self {
            pipelines,
            types: service::labelled(records, org, "leadType"),
            from_name: text(&d, "fromName").unwrap_or_default(),
            signature: text(&d, "signature").unwrap_or_default(),
            footer: text(&d, "footer").unwrap_or_default(),
        })
    }

    fn render(&self, l: &RecordView, subject: &str, body: &str) -> (String, String) {
        let stage_key = text(&l.values, "pipelineStage").unwrap_or_default();
        let kind = text(&l.values, "leadType").unwrap_or_default();
        let stage = self.pipelines.name(&kind, &stage_key);
        let label = self
            .types
            .iter()
            .find(|(v, _)| *v == kind)
            .map_or(kind.clone(), |(_, l)| l.clone());
        let vars = rules::lead_variables(&l.values, &stage, &label, &self.from_name);
        let mut out = rules::render(body, &vars);
        for part in [&self.signature, &self.footer] {
            if !part.is_empty() && !out.contains(part.as_str()) {
                out.push_str("\n\n");
                out.push_str(part);
            }
        }
        (
            rules::render(subject, &vars).chars().take(500).collect(),
            out.chars().take(10_000).collect(),
        )
    }
}

/// The check before START: who it reaches, who is left out and why, a few rendered samples, the days it takes at
/// the daily cap and the warnings.
pub async fn preview(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let b = broadcast(records, org, id).await?;
    let (subject, body) = content(records, org, &b).await?;
    let a = audience_of(records, org, &b).await?;
    let r = Renderer::new(records, org).await?;
    let samples: Vec<Value> = a
        .eligible
        .iter()
        .take(SAMPLES)
        .map(|(l, to)| {
            let (s, m) = r.render(l, &subject, &body);
            json!({ "lead": l.id, "name": text(&l.values, "name"), "recipient": to, "subject": s, "body": m })
        })
        .collect();
    let policy = records.sender().policy(org, SENDER).await?;
    let ready = check_ready(&b, &subject, &body).err().map(|e| e.message);
    Ok(json!({
        "broadcast": b.json(),
        "matched": a.matched,
        "eligible": a.eligible.len(),
        "skipped": a.skipped,
        "strangers": a.strangers,
        "samples": samples,
        "perDay": policy.daily_cap,
        "days": days_needed(a.eligible.len() as u64, policy.daily_cap),
        "warnings": warnings(&body, a.eligible.len(), a.strangers),
        "problem": ready,
        "maxRecipients": MAX_RECIPIENTS,
    }))
}

/// A status change: `start` (needs `agree`), `pause`, `resume` or `cancel`.
pub async fn set_status(
    records: &Records,
    org: &str,
    id: &str,
    action: &str,
    agree: bool,
    by: &str,
) -> ApiResult<Value> {
    let b = broadcast(records, org, id).await?;
    let state = state_of(&b.values);
    if !["start", "pause", "resume", "cancel"].contains(&action) {
        return Err(field(
            "action",
            "action must be start, pause, resume or cancel.",
        ));
    }
    if !allowed(&state).contains(&action) {
        return Err(refuse(format!("A {state} broadcast cannot {action}.")));
    }
    let mut values = b.values.clone();
    let s = records.sender();
    let mut extra = json!({});
    match action {
        "start" => {
            if !agree {
                return Err(field("agree", "Tick the box first."));
            }
            let (subject, body) = content(records, org, &b).await?;
            check_ready(&b, &subject, &body)?;
            let a = audience_of(records, org, &b).await?;
            if a.eligible.is_empty() {
                return Err(refuse(
                    "Nobody would get this message. Change who it is for.",
                ));
            }
            let channel = text(&b.values, "channel").unwrap_or_else(|| "email".into());
            let r = Renderer::new(records, org).await?;
            // Claim it first, so two people pressing Start at once cannot send twice.
            values.insert("status".into(), json!("running"));
            values.insert("total".into(), json!(a.eligible.len()));
            values.insert("skipped".into(), json!(a.skipped.values().sum::<usize>()));
            values.insert("startedAt".into(), json!(store::now_iso()));
            values.insert("queuedAt".into(), json!(store::now_iso()));
            // One file for everybody, on top of a WhatsApp message.
            let file = values.get("file").and_then(|f| f["id"].as_str());
            let media = match file.filter(|_| channel == "whatsapp") {
                Some(file) => Some(conversations::chat_file(records, org, file, by).await?),
                None => None,
            };
            let claimed = save(records, org, &b, values, by).await?;
            let items: Vec<(String, Value)> = a
                .eligible
                .iter()
                .map(|(l, to)| {
                    let (s, m) = r.render(l, &subject, &body);
                    let mut message = json!({ "recipient": to, "broadcast": id, "lead": l.id, "channel": channel, "subject": s, "body": m, "status": "queued" });
                    if let Some(at) = &media {
                        message["mediaUrl"] = json!(at);
                    }
                    (l.id.clone(), message)
                })
                .collect();
            let queued = s.enqueue(org, SENDER, id, items, by).await?;
            extra = json!({ "queued": queued, "skipped": a.skipped });
            return Ok(json!({ "broadcast": claimed.json(), "result": extra }));
        }
        "pause" => {
            let n = s.pause_batch(org, SENDER, id).await?;
            values.insert("status".into(), json!("paused"));
            values.insert("pausedReason".into(), json!("Paused by hand."));
            extra = json!({ "paused": n });
        }
        "resume" => {
            let n = s.resume_batch(org, SENDER, id).await?;
            values.insert("status".into(), json!("running"));
            values.remove("pausedReason");
            extra = json!({ "resumed": n });
        }
        _ => {
            let n = s.cancel_batch(org, SENDER, id).await?;
            // An older broadcast wrote its messages at once: stop the ones still waiting.
            let mut stopped = 0;
            for m in records
                .all(
                    org,
                    MESSAGES,
                    &obj(json!({ "broadcast": id, "status": "queued" })),
                )
                .await?
            {
                let mut mv = m.values.clone();
                mv.insert("status".into(), json!("skipped"));
                mv.insert("error".into(), json!("Broadcast cancelled."));
                if let Outcome::Done(_) = records
                    .update(org, MESSAGES, &m.id, &mv, m.version, &Actor::person(by))
                    .await?
                {
                    stopped += 1;
                }
            }
            values.insert("status".into(), json!("cancelled"));
            values.insert("finishedAt".into(), json!(store::now_iso()));
            extra = json!({ "cancelled": n, "stopped": stopped });
        }
    }
    let saved = save(records, org, &b, values, by).await?;
    Ok(json!({ "broadcast": saved.json(), "result": extra }))
}

/// "Pause all" (or turn it off): nothing in any broadcast is sent while it is on.
pub async fn pause_all(records: &Records, org: &str, on: bool) -> ApiResult<Value> {
    let s = records.sender();
    let p = s.policy(org, SENDER).await?;
    let saved = s
        .save_policy(org, SENDER, &SendPolicy { paused: on, ..p })
        .await?;
    Ok(json!({ "paused": saved.paused, "policy": saved }))
}

/// The counters of one broadcast: sent, pending, paused, failed, skipped, cancelled, replied, opted out, days left.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let b = broadcast(records, org, id).await?;
    let s = records.sender();
    let counts = s.batch(org, SENDER, id).await?;
    let policy = s.policy(org, SENDER).await?;
    let (replied, opted_out) = outcome_counts(records, org, id).await?;
    let state = state_of(&b.values);
    // An older broadcast's messages were written at once; count those too.
    let old = records
        .all(org, MESSAGES, &obj(json!({ "broadcast": id })))
        .await?;
    let delivered = old
        .iter()
        .filter(|m| {
            matches!(
                text(&m.values, "status").as_deref(),
                Some("sent" | "delivered" | "read")
            )
        })
        .count() as u64;
    let left = counts.pending + counts.paused + counts.sending;
    Ok(json!({
        "broadcast": b.json(),
        "state": state,
        "actions": allowed(&state),
        "counters": {
            "total": counts.total,
            "sent": counts.sent,
            "pending": counts.pending,
            "paused": counts.paused,
            "sending": counts.sending,
            "failed": counts.failed,
            "skipped": counts.skipped,
            "cancelled": counts.cancelled,
            "delivered": delivered,
            "replied": replied,
            "optedOut": opted_out,
        },
        "daysLeft": days_needed(left, policy.daily_cap),
        "perDay": policy.daily_cap,
        "allPaused": policy.paused,
    }))
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct RecipientQuery {
    /// pending, paused, sending, sent, failed, skipped or cancelled; blank for every one.
    pub status: String,
    /// 1-based.
    pub page: u64,
    /// 1 to 100 (default 25).
    pub page_size: u64,
}

/// The recipients table: each queued lead with its address, status, error and reply or opt-out.
pub async fn recipients(
    records: &Records,
    org: &str,
    id: &str,
    q: &RecipientQuery,
) -> ApiResult<Value> {
    broadcast(records, org, id).await?;
    let size = if q.page_size == 0 {
        25
    } else {
        q.page_size.clamp(1, 100)
    };
    let page = q.page.max(1);
    let mut filter = doc! { "orgId": org, "kind": SENDER, "batch": id };
    if !q.status.is_empty() {
        filter.insert("status", &q.status);
    }
    let c = store::coll(&records.db, portal_engine::sender::QUEUE);
    let total = c.count_documents(filter.clone()).await?;
    let docs: Vec<Document> = futures::TryStreamExt::try_collect(
        c.find(filter)
            .sort(doc! { "_id": 1 })
            .skip((page - 1) * size)
            .limit(size as i64)
            .await?,
    )
    .await?;
    let outs: Vec<Document> = futures::TryStreamExt::try_collect(
        store::coll(&records.db, OUTCOMES)
            .find(doc! { "org": org, "broadcast": id })
            .await?,
    )
    .await?;
    let outcome_of = |lead: &str| {
        outs.iter()
            .find(|d| d.get_str("lead").ok() == Some(lead))
            .and_then(|d| d.get_str("outcome").ok().map(str::to_owned))
    };
    let items: Vec<Value> = docs
        .iter()
        .map(|d| {
            let lead = d.get_str("key").unwrap_or_default();
            let payload: Value = match d.get("payload") {
                Some(mongodb::bson::Bson::String(s)) => serde_json::from_str(s).unwrap_or(Value::Null),
                Some(other) => store::to_json(Some(other)),
                None => Value::Null,
            };
            json!({
                "lead": lead,
                "recipient": payload.get("recipient"),
                "status": d.get_str("status").unwrap_or_default(),
                "error": d.get_str("error").ok(),
                "doneAt": d.get_datetime("doneAt").ok().and_then(|t| t.try_to_rfc3339_string().ok()),
                "outcome": outcome_of(lead),
            })
        })
        .collect();
    Ok(json!({ "items": items, "total": total, "page": page, "pageSize": size }))
}

// ---- Safety ----

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct SafetyInput {
    pub daily_cap: u32,
    pub hourly_cap: u32,
    pub min_gap_seconds: u32,
    pub max_gap_seconds: u32,
    /// "HH:mm"; the same start and end means no quiet hours.
    pub quiet_start: String,
    pub quiet_end: String,
    pub utc_offset_minutes: Option<i32>,
    /// "Pause all".
    pub paused: bool,
    /// Pause a broadcast by itself when opt-outs reach 5% of 20 or more sent.
    pub auto_pause: bool,
    /// The version read (409 when someone saved since).
    pub version: i64,
}

async fn auto_pause_on(records: &Records, org: &str) -> ApiResult<bool> {
    let (data, _) = store::setting(&records.db, org, SAFETY).await?;
    Ok(data
        .and_then(|d| d.get("autoPause").and_then(Value::as_bool))
        .unwrap_or(true))
}

/// The safety settings with where sending stands now.
pub async fn safety(records: &Records, org: &str) -> ApiResult<Value> {
    let status = records.sender().status(org, SENDER).await?;
    Ok(json!({
        "policy": status["policy"],
        "autoPause": auto_pause_on(records, org).await?,
        "highOptOut": HIGH_OPT_OUT,
        "minSentForRate": MIN_SENT_FOR_RATE,
        "status": status,
    }))
}

pub async fn save_safety(
    records: &Records,
    org: &str,
    input: &SafetyInput,
    by: &str,
) -> ApiResult<Value> {
    let current = records.sender().policy(org, SENDER).await?;
    let p = SendPolicy {
        daily_cap: input.daily_cap,
        hourly_cap: input.hourly_cap,
        min_gap_seconds: input.min_gap_seconds,
        max_gap_seconds: input.max_gap_seconds,
        quiet_start: if input.quiet_start.is_empty() {
            current.quiet_start.clone()
        } else {
            input.quiet_start.clone()
        },
        quiet_end: if input.quiet_end.is_empty() {
            current.quiet_end.clone()
        } else {
            input.quiet_end.clone()
        },
        utc_offset_minutes: input
            .utc_offset_minutes
            .unwrap_or(current.utc_offset_minutes),
        paused: input.paused,
        version: input.version,
    };
    records.sender().save_policy(org, SENDER, &p).await?;
    let (_, revision) = store::setting(&records.db, org, SAFETY).await?;
    store::save_setting(
        &records.db,
        org,
        SAFETY,
        &json!({ "autoPause": input.auto_pause }),
        revision,
        by,
    )
    .await?;
    safety(records, org).await
}

// ---- The minute sweep ----

/// Marks finished broadcasts done and pauses those with too many opt-outs.
pub async fn sweep(records: &Records) -> ApiResult<()> {
    let docs: Vec<Document> = futures::TryStreamExt::try_collect(
        records
            .coll(MODULE)
            .find(doc! { "deletedAt": null, "values.status": "running" })
            .await?,
    )
    .await?;
    let s = records.sender();
    for d in docs {
        let org = d.get_str("orgId").unwrap_or_default().to_owned();
        let b = RecordView::from_doc(&d);
        let id = b.id.clone();
        let counts = s.batch(&org, SENDER, &id).await?;
        let (replied, opted_out) = outcome_counts(records, &org, &id).await?;
        let mut values = b.values.clone();
        values.insert("sent".into(), json!(counts.sent));
        values.insert("failed".into(), json!(counts.failed));
        values.insert("replied".into(), json!(replied));
        values.insert("optedOut".into(), json!(opted_out));
        let by = if b.updated_by.is_empty() {
            "system".to_owned()
        } else {
            b.updated_by.clone()
        };
        if counts.pending + counts.paused + counts.sending == 0 {
            values.insert("status".into(), json!("done"));
            values.insert("finishedAt".into(), json!(store::now_iso()));
        } else if too_many_opt_outs(counts.sent, opted_out) && auto_pause_on(records, &org).await? {
            s.pause_batch(&org, SENDER, &id).await?;
            values.insert("status".into(), json!("paused"));
            values.insert(
                "pausedReason".into(),
                json!(format!(
                    "Paused by itself: {opted_out} of {} asked to stop.",
                    counts.sent
                )),
            );
        }
        if values != b.values {
            save(records, &org, &b, values, &by).await.ok();
        }
    }
    Ok(())
}

// ---- AI: write the message ----

pub fn prompts() -> Vec<PromptDef> {
    vec![
        PromptDef::system(
            WRITE_PROMPT,
            "CRM broadcast message writer",
            &[
                "You write one short outreach message that a small team sends to many of its leads at once over {{channel}}.",
                "What the team wants: {{goal}}",
                "Write like a person, not an advert: short sentences, no hype, one clear ask, no links unless the goal gives one, no emojis.",
                "Greet the reader with {{ first_name }} (keep the braces exactly) so each lead sees their own name. You may also use {{ company }}, {{ city }} and {{ sender_name }}.",
                "Keep it under 600 characters for WhatsApp or SMS, under 1200 for email.",
                "Return strict JSON only: { \"subject\": string, \"message\": string }. The subject is for email (under 80 characters); for other channels give an empty string.",
            ]
            .join("\n"),
        )
        .describe("Writes a broadcast message from a goal (Broadcasts › Write with AI).")
        .require(&["channel", "goal"]),
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Written {
    pub subject: String,
    pub message: String,
}

pub async fn write_message(
    records: &Records,
    org: &str,
    goal: &str,
    channel: &str,
    by: &str,
) -> ApiResult<Value> {
    let goal = goal.trim();
    if goal.is_empty() {
        return Err(field("goal", "Say what the message is for."));
    }
    if goal.chars().count() > GOAL_MAX {
        return Err(field(
            "goal",
            format!("Keep it under {GOAL_MAX} characters."),
        ));
    }
    let channel = if channel.is_empty() { "email" } else { channel };
    if !["email", "sms", "whatsapp"].contains(&channel) {
        return Err(field("channel", "channel must be email, sms or whatsapp."));
    }
    let w: Written = records
        .ai()
        .ask_json(
            org,
            AiAsk::new(WRITE_PROMPT)
                .var("channel", channel)
                .var("goal", goal)
                .by(by),
        )
        .await?;
    let message = w.message.trim().chars().take(10_000).collect::<String>();
    if message.is_empty() {
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            "The AI answer was not in the expected format. Try again.",
        ));
    }
    Ok(json!({
        "subject": if channel == "email" { w.subject.trim().chars().take(200).collect::<String>() } else { String::new() },
        "message": message,
        "warnings": warnings(&message, 0, 0),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_state_allows_its_own_actions() {
        assert_eq!(allowed("draft"), &["start", "cancel"]);
        assert_eq!(allowed("running"), &["pause", "cancel"]);
        assert_eq!(allowed("paused"), &["resume", "cancel"]);
        assert!(allowed("done").is_empty());
        assert!(allowed("cancelled").is_empty());
        let mut v = Map::new();
        v.insert("status".into(), json!("queued"));
        assert_eq!(state_of(&v), "running");
        assert_eq!(state_of(&Map::new()), "draft");
    }

    #[test]
    fn warnings_name_links_missing_names_and_strangers() {
        let w = warnings("Hi, see https://x.io", 10, 6);
        assert_eq!(w, vec!["HAS_LINK", "NO_NAME", "MOSTLY_STRANGERS"]);
        assert!(warnings("Hi {{ first_name }}, thanks", 10, 5).is_empty());
        assert_eq!(warnings("Hello {{name}} www.a.com", 0, 0), vec!["HAS_LINK"]);
    }

    #[test]
    fn days_and_the_opt_out_alarm() {
        assert_eq!(days_needed(0, 60), 0);
        assert_eq!(days_needed(61, 60), 2);
        assert_eq!(days_needed(60, 60), 1);
        assert_eq!(days_needed(500, 0), 0);
        assert!(!too_many_opt_outs(19, 5));
        assert!(too_many_opt_outs(20, 1));
        assert!(!too_many_opt_outs(100, 4));
        assert!(too_many_opt_outs(100, 5));
    }

    #[test]
    fn the_default_plan_is_careful() {
        let p = default_policy();
        assert_eq!(
            (p.daily_cap, p.min_gap_seconds, p.max_gap_seconds),
            (60, 45, 120)
        );
    }
}
