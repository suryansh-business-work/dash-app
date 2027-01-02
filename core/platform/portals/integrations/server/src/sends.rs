//! Sending what a portal asked for, once. Each request is claimed (`_sends`) before its provider is called, and the
//! result is kept on the claim before the delivery is written, so neither a repeated event nor a restart sends twice.
//!
//! When the provider surely took nothing (it was not reached, it is busy, it asked to wait), the request is tried
//! again after a minute, then 5, 15, 60 and 180. When it may have taken the message (no answer, a broken answer) it
//! is not: the delivery fails and says so.

use crate::Integrations;
use crate::adapters::{self, Outbound, Sent};
use crate::dispatch::{self, MODULE, Plan, now_iso};
use crate::http::{Call, may_retry};
use crate::providers::Category;
use crate::store::{self, Conn};
use crate::{
    attachments, calls, codes, inbound, mailbox_own, push, receipts, templates, webhooks, whatsapp,
};
use futures::StreamExt;
use mongodb::bson::{self, Bson, DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use mongodb::{Database, IndexModel};
use portal_engine::catalog::catalog;
use portal_engine::records::{Actor, Outcome, Records};
use serde_json::{Map, Value, json};
use std::time::{Duration, Instant};

const CLAIMS: &str = "_sends";
const KEPT_DAYS: u64 = 4;
const LATER: [u64; 5] = [60, 300, 900, 3600, 10_800];
/// A sign-in code is of no use an hour later.
const CODES: [u64; 2] = [20, 60];
/// Longer than any provider call: a claim still "sending" then was left by a process that stopped.
const STALE_MS: i64 = 10 * 60_000;
/// A post uploads a video for up to an hour and then waits for the network to read it.
const LONG_STALE_MS: i64 = 2 * 60 * 60_000;
const AT_ONCE: usize = 8;

/// A request of another portal, as it is sent and kept for another try.
#[derive(Debug, Clone)]
pub struct Job {
    /// The event that asked: the same event is the same send.
    pub id: String,
    pub org: String,
    pub portal: String,
    pub module: String,
    /// The requesting record (`<portal>.<module>:<id>`).
    pub source: String,
    pub hops: u32,
    pub values: Map<String, Value>,
    /// 1 for the first try.
    pub attempt: u32,
}

pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    webhooks::expires(db, CLAIMS).await?;
    let claims = db.collection::<Document>(CLAIMS);
    for keys in [doc! { "state": 1, "nextAt": 1 }, doc! { "source": 1 }] {
        claims
            .create_index(IndexModel::builder().keys(keys).build())
            .await?;
    }
    Ok(())
}

fn claims(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(CLAIMS)
}

fn aad(id: &str) -> String {
    format!("send|{id}")
}

fn portal_name(id: &str) -> String {
    catalog()
        .apps
        .iter()
        .find(|a| a.id == id)
        .map_or(id.to_owned(), |a| a.name.clone())
}

/// What a send through one connection came to.
pub struct Went {
    pub result: Result<Sent, String>,
    /// What WhatsApp bills the message as; empty for other channels and for a template that is not known here.
    pub category: String,
    pub conn: Conn,
    pub calls: Vec<Call>,
}

/// Sends through one stored connection: completes the message (template, files, where to report), keeps refreshed
/// tokens and logs the calls. `Err` when it did not come to a send at all.
pub async fn send_with(
    ext: &Integrations,
    records: &Records,
    doc: &Document,
    out: &Outbound,
    key: &str,
) -> Result<Went, String> {
    let mut conn = store::open(&ext.vault, doc)?;
    key.clone_into(&mut conn.key);
    let mut out = out.clone();
    templates::resolve(records, &conn, &mut out).await?;
    let category = match &out {
        _ if conn.provider.category != Category::Whatsapp => String::new(),
        Outbound::Message {
            template: Some(_),
            options,
            ..
        } => options.category.clone(),
        // Without a template it can only be an answer within 24 hours.
        _ => "service".into(),
    };
    if let Outbound::Message { options, .. } = &mut out
        && !options.links.is_empty()
    {
        options.files = attachments::read(&ext.ctx, &options.links).await?;
    }
    if ext.origin.starts_with("https://") && receipts::told_per_message(&conn.provider.id) {
        let token = inbound::ensure_token(records, doc, false)
            .await
            .map_err(|e| e.message)?;
        conn.report_to = inbound::url(&ext.origin, &conn.id, &token);
    }
    let before = conn.secrets.clone();
    let shadow = conn.clone();
    let (result, calls) = calls::watched(
        records,
        &shadow,
        "send",
        adapters::send(&ext.ctx, &mut conn, &out),
    )
    .await;
    if conn.secrets != before
        && let Err(e) = store::save_secrets(&records.db, &ext.vault, &conn).await
    {
        // The message is out: a token that was not saved is fetched again next time.
        tracing::warn!(org = %conn.org, error = %e, "keeping a refreshed token failed");
    }
    Ok(Went {
        result,
        category,
        conn,
        calls,
    })
}

/// When to try again, or never.
fn next_try(channel: &str, code: bool, attempt: u32, calls: &[Call]) -> Option<Duration> {
    let steps: &[u64] = match channel {
        // Nobody wants a phone to ring an hour after they asked for the call.
        "call" => &[],
        "otp" => &CODES,
        _ if code => &CODES,
        _ => &LATER,
    };
    let step = *steps.get(usize::try_from(attempt).ok()?.checked_sub(1)?)?;
    let wait = may_retry(calls)?;
    // A provider that wants to be left alone longer than the longest step is not asked again.
    (wait <= *steps.last()?).then(|| Duration::from_secs(step.max(wait)))
}

fn is_code(out: &Outbound, values: &Map<String, Value>) -> bool {
    matches!(out, Outbound::Message { .. })
        && values.get("category").and_then(Value::as_str) == Some("authentication")
}

/// Claims the request of an event, with `more` on the claim; false when it was claimed before.
async fn claim(records: &Records, job: &Job, more: Document) -> Result<bool, String> {
    let mut d = doc! {
        "_id": &job.id, "org": &job.org, "portal": &job.portal, "module": &job.module, "source": &job.source,
        "hops": i64::from(job.hops), "attempt": i64::from(job.attempt), "state": "sending", "at": store::now(),
        "expireAt": webhooks::expiry(Duration::from_secs(KEPT_DAYS * 86_400)),
    };
    d.extend(more);
    let res = claims(records).insert_one(d).await;
    match res {
        Ok(_) => Ok(true),
        Err(e) if store::duplicate(&e) => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

/// Is this record's request being sent, or waiting for a try, under any event?
pub async fn on_its_way(records: &Records, org: &str, source: &str) -> Result<bool, String> {
    claims(records)
        .find_one(doc! { "source": source, "org": org, "state": { "$in": ["sending", "waiting"] } })
        .await
        .map(|d| d.is_some())
        .map_err(|e| e.to_string())
}

/// The first try of a request, from its event.
pub async fn first(ext: &Integrations, records: &Records, job: Job) -> Result<(), String> {
    if !claim(records, &job, doc! {}).await? {
        // The event came again: only a delivery that was not written is still to do.
        let left = claims(records)
            .find_one(doc! { "_id": &job.id, "state": "sent" })
            .await
            .map_err(|e| e.to_string())?;
        return match left {
            Some(d) => finish(ext, records, &d).await,
            None => Ok(()),
        };
    }
    run(ext, records, &job).await
}

/// A request that may take long and that nobody waits for (a push to many devices): kept first, then sent on the
/// side, so codes and messages are not held up. Should this process stop, the schedule takes it over.
pub async fn aside(ext: &Integrations, records: &Records, mut job: Job) -> Result<(), String> {
    job.attempt = 0;
    let sealed = ext.vault.seal(&job.values, &aad(&job.id))?;
    let soon = webhooks::expiry(Duration::from_secs(120));
    let waiting =
        doc! { "state": "waiting", "nextAt": soon, "values": store::binary(sealed), "aside": true };
    if !claim(records, &job, waiting).await? {
        return Ok(());
    }
    let (ext, records) = (ext.clone(), records.clone());
    tokio::spawn(async move {
        let _turn = ext.pushing.clone().acquire_owned().await;
        let mine = take(&records, doc! { "_id": &job.id }).await;
        if let Ok(Some(d)) = mine {
            resume(&ext, &records, &d).await;
        }
    });
    Ok(())
}

/// Goes on with a claim that was taken for its next try.
async fn resume(ext: &Integrations, records: &Records, d: &Document) {
    let mut job = job_of(d);
    let opened = store::sealed_bytes(d, "values")
        .ok_or_else(|| "the request is gone".to_owned())
        .and_then(|b| ext.vault.open(&b, &aad(&job.id)));
    let done = match opened {
        Ok(values) => {
            job.values = values;
            run(ext, records, &job).await
        }
        Err(e) => Err(e),
    };
    if let Err(e) = done {
        tracing::error!(org = %job.org, request = %job.id, error = %e, "another try failed");
    }
}

/// A customer's notification, on each of the customer's devices.
async fn run_push(ext: &Integrations, records: &Records, job: &Job) -> Result<(), String> {
    let requester = portal_name(&job.portal);
    let id = job.source.rsplit(':').next().unwrap_or_default();
    let note = push::note_of(id, &job.values);
    let told = push::tell(ext, records, &job.org, &requester, &note, &job.values).await?;
    let Some(told) = told else {
        return done(records, &job.id).await;
    };
    let mut job = job.clone();
    let again = if told.left.is_empty() {
        None
    } else {
        LATER
            .get(job.attempt.saturating_sub(1) as usize)
            .filter(|_| told.wait <= LATER[LATER.len() - 1])
            .map(|step| Duration::from_secs((*step).max(told.wait)))
    };
    job.values.insert("left".into(), json!(told.left));
    job.values.insert("took".into(), json!(told.took));
    let mut delivery = Map::new();
    for (k, v) in [
        ("summary", json!(note.title)),
        ("channel", json!("push")),
        (
            "recipient",
            job.values.get("person").cloned().unwrap_or_default(),
        ),
        ("requestedBy", json!(requester)),
        ("attempts", json!(job.attempt)),
        ("provider", json!(told.provider)),
        ("connection", json!(told.connection)),
        ("connectionId", json!(told.connection_id)),
        ("reference", json!(told.reference)),
    ] {
        delivery.insert(k.into(), v);
    }
    if told.took > 0 {
        // Some device has it: the notification arrived, whatever the others said.
        delivery.insert("status".into(), json!("sent"));
        delivery.insert("sentAt".into(), json!(now_iso()));
    }
    let reason = if told.took > 0 && again.is_none() {
        String::new()
    } else {
        told.reason
    };
    settle(ext, records, &job, delivery, again, &reason).await
}

async fn done(records: &Records, id: &str) -> Result<(), String> {
    claims(records)
        .update_one(
            doc! { "_id": id },
            doc! { "$set": { "state": "done" }, "$unset": { "delivery": "", "values": "", "nextAt": "" } },
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// One try: plan, send, keep the result, write the delivery.
async fn run(ext: &Integrations, records: &Records, job: &Job) -> Result<(), String> {
    if job.module == push::MODULE {
        return run_push(ext, records, job).await;
    }
    let requester = portal_name(&job.portal);
    let mut delivery = Map::new();
    let mut put = |k: &str, v: Value| {
        delivery.insert(k.to_owned(), v);
    };
    put("requestedBy", json!(requester));
    put("summary", json!("Request"));
    put("channel", json!(dispatch::channel_of(&job.module)));
    put("attempts", json!(job.attempt));
    let planned = dispatch::plan(&job.portal, &job.module, &job.values);
    if let Ok(p) = &planned {
        let summary = if p.summary.is_empty() {
            "(empty)"
        } else {
            &p.summary
        };
        put("summary", json!(summary));
        put("channel", json!(p.channel));
        put("recipient", json!(p.recipient));
    }
    let outcome: Result<(Plan, Went), String> = async {
        let p = planned?;
        if job.module == codes::MODULE {
            return codes::first(ext, records, job, p, &requester).await;
        }
        let named = job
            .values
            .get("connection")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let own = job.values.get("sendAs").and_then(Value::as_str);
        let own = own
            .map(str::trim)
            .filter(|o| !o.is_empty() && p.channel == "email");
        let doc = if let Some(person) = own {
            mailbox_own::pick(&records.db, &job.org, person).await?
        } else if named.is_empty() || !["messages", "calls"].contains(&job.module.as_str()) {
            dispatch::pick(records, &job.org, &job.portal, &requester, p.slot).await?
        } else {
            dispatch::pick_named(records, &job.org, &job.portal, &requester, p.slot, named).await?
        };
        let went = send_with(ext, records, &doc, &p.outbound, &job.id).await?;
        Ok((p, went))
    }
    .await;
    let mut again = None;
    let mut reason = String::new();
    match outcome {
        Ok((p, went)) => {
            put("provider", json!(went.conn.provider.name));
            put("connection", json!(went.conn.name));
            put("connectionId", json!(went.conn.id));
            if p.channel == "call" {
                let own = [went.conn.cfg("from"), went.conn.cfg("caller_id")];
                put("fromNumber", json!(own.into_iter().find(|n| !n.is_empty())));
            }
            if p.channel == "whatsapp" {
                // Of a template that is not known here, the portal that asked may know the kind.
                let told = job.values.get("category").and_then(Value::as_str);
                let category = whatsapp::kind(&went.category).or(told.and_then(whatsapp::kind));
                put("category", json!(category));
                if let Outbound::Message {
                    template: Some(name),
                    ..
                } = &p.outbound
                {
                    put("template", json!(name));
                }
            }
            match went.result {
                Ok(sent) => {
                    put("status", json!(sent.status));
                    put("reference", json!(sent.reference));
                    put("sentAt", json!(now_iso()));
                    put("link", json!(sent.link));
                    if p.channel == "post" {
                        // The post is out, its first comment is not.
                        put("error", json!(sent.detail.unwrap_or_default()));
                    }
                }
                Err(e) => {
                    again = next_try(
                        p.channel,
                        is_code(&p.outbound, &job.values),
                        job.attempt,
                        &went.calls,
                    );
                    reason = match went.calls.last() {
                        Some(c)
                            if again.is_none() && c.error.is_some() && !c.unreached && !c.safe =>
                        {
                            format!(
                                "{e}. It may have gone out all the same: check with the provider before sending it again."
                            )
                        }
                        _ => e,
                    };
                }
            }
        }
        Err(e) => reason = e,
    }
    settle(ext, records, job, delivery, again, &reason).await
}

/// Writes what a try came to: waiting for its next try, or over.
async fn settle(
    ext: &Integrations,
    records: &Records,
    job: &Job,
    mut delivery: Map<String, Value>,
    again: Option<Duration>,
    reason: &str,
) -> Result<(), String> {
    let mut put = |k: &str, v: Value| {
        delivery.insert(k.to_owned(), v);
    };
    if let Some(wait) = again {
        let at = webhooks::expiry(wait);
        put("status", json!("retrying"));
        put(
            "nextTryAt",
            json!(at.try_to_rfc3339_string().unwrap_or_default()),
        );
        wait_until(ext, records, job, at).await?;
    } else {
        if !reason.is_empty() {
            put("status", json!("failed"));
        }
        put("nextTryAt", Value::Null);
    }
    if !reason.is_empty() || !delivery.contains_key("error") {
        delivery.insert("error".into(), json!(crate::http::truncate(reason, 400)));
    }
    if !reason.is_empty() {
        tracing::warn!(org = %job.org, source = %job.source, attempt = job.attempt, retry = again.is_some(), error = %reason, "send failed");
    }
    let kept = bson::to_bson(&delivery).map_err(|e| e.to_string())?;
    if again.is_some() {
        return write(records, job, &delivery).await;
    }
    claims(records)
        .update_one(
            doc! { "_id": &job.id },
            doc! { "$set": { "state": "sent", "delivery": &kept, "attempt": i64::from(job.attempt), "at": store::now() },
                "$unset": { "values": "", "nextAt": "" } },
        )
        .await
        .map_err(|e| e.to_string())?;
    let d = claims(records)
        .find_one(doc! { "_id": &job.id })
        .await
        .map_err(|e| e.to_string())?
        .ok_or("the claim is gone")?;
    finish(ext, records, &d).await
}

/// Keeps the request, sealed, for its next try.
async fn wait_until(
    ext: &Integrations,
    records: &Records,
    job: &Job,
    at: DateTime,
) -> Result<(), String> {
    let sealed = ext.vault.seal(&job.values, &aad(&job.id))?;
    claims(records)
        .update_one(
            doc! { "_id": &job.id },
            doc! { "$set": { "state": "waiting", "nextAt": at, "attempt": i64::from(job.attempt),
            "values": store::binary(sealed) } },
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn job_of(d: &Document) -> Job {
    let s = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
    let n = |k: &str| {
        d.get_i64(k)
            .ok()
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0)
    };
    Job {
        id: s("_id"),
        org: s("org"),
        portal: s("portal"),
        module: s("module"),
        source: s("source"),
        hops: n("hops"),
        values: Map::new(),
        attempt: n("attempt"),
    }
}

/// Writes the delivery of a claim whose send is over, then the reports that came before it.
async fn finish(ext: &Integrations, records: &Records, claim: &Document) -> Result<(), String> {
    let job = job_of(claim);
    let delivery: Map<String, Value> = claim
        .get_document("delivery")
        .ok()
        .and_then(|d| bson::from_document(d.clone()).ok())
        .unwrap_or_default();
    write(records, &job, &delivery).await?;
    done(records, &job.id).await?;
    let s = |k: &str| {
        delivery
            .get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    if !s("reference").is_empty()
        && let Ok(Some(d)) = store::coll(&records.db)
            .find_one(doc! { "_id": s("connectionId"), "org": &job.org })
            .await
        && let Ok(conn) = store::open(&ext.vault, &d)
    {
        receipts::settle_for(records, &conn, &s("reference")).await;
    }
    Ok(())
}

/// Creates or updates the delivery of a request; the requesting portal's reaction copies the result back.
async fn write(records: &Records, job: &Job, delivery: &Map<String, Value>) -> Result<(), String> {
    let actor = Actor {
        email: "integrations@events".into(),
        hops: job.hops + 1,
    };
    for _ in 0..5 {
        let existing = records
            .find_by_source(&job.org, MODULE, &job.source)
            .await
            .map_err(|e| e.message)?;
        let Some(d) = existing else {
            records
                .create(&job.org, MODULE, delivery, Some(job.source.clone()), &actor)
                .await
                .map_err(|e| format!("{}: {:?}", e.message, e.extra))?;
            return Ok(());
        };
        let mut values = d.values.clone();
        // What an earlier send of the same request came to.
        for k in ["deliveredAt", "readAt", "reference", "sentAt", "link"] {
            values.remove(k);
        }
        values.extend(delivery.clone());
        match records
            .update(&job.org, MODULE, &d.id, &values, d.version, &actor)
            .await
            .map_err(|e| e.message)?
        {
            Outcome::Conflict(_) => {}
            _ => return Ok(()),
        }
    }
    Err("the delivery kept changing".into())
}

/// The request was changed or removed while it waited for its next try: it is not sent any more. The delivery says
/// "cancelled", which no portal copies, so what the person set on the request stays.
pub async fn cancel(records: &Records, org: &str, source: &str) -> Result<(), String> {
    while let Some(d) = claims(records)
        .find_one_and_update(
            doc! { "source": source, "org": org, "state": "waiting" },
            doc! { "$set": { "state": "done" }, "$unset": { "values": "", "nextAt": "" } },
        )
        .await
        .map_err(|e| e.to_string())?
    {
        let mut delivery = Map::new();
        for (k, v) in [
            ("status", json!("cancelled")),
            ("nextTryAt", Value::Null),
            (
                "error",
                json!("The request was changed or removed before the next try."),
            ),
        ] {
            delivery.insert(k.into(), v);
        }
        write(records, &job_of(&d), &delivery).await?;
    }
    Ok(())
}

/// Takes a waiting try, so nobody else sends it.
async fn take(records: &Records, mut which: Document) -> Result<Option<Document>, String> {
    which.insert("state", "waiting");
    claims(records)
        .find_one_and_update(
            which,
            doc! { "$set": { "state": "sending", "at": store::now() }, "$inc": { "attempt": 1_i64 } },
        )
        .sort(doc! { "nextAt": 1 })
        .return_document(ReturnDocument::After)
        .await
        .map_err(|e| e.to_string())
}

/// The schedule: tries that are due, sends left by a process that stopped, deliveries not written.
pub async fn sweep(ext: &Integrations, records: &Records) -> Result<(), String> {
    let started = Instant::now();
    let now = DateTime::now();
    let mut due = Vec::new();
    while due.len() < 200
        && let Some(d) = take(records, doc! { "nextAt": { "$lte": now } }).await?
    {
        due.push(d);
    }
    futures::stream::iter(due)
        .for_each_concurrent(AT_ONCE, |d| async move {
            if started.elapsed() > Duration::from_secs(200) {
                // No time left in this run: the next one takes it, as the same try.
                let _ = claims(records)
                    .update_one(
                        doc! { "_id": d.get_str("_id").unwrap_or_default() },
                        doc! { "$set": { "state": "waiting" }, "$inc": { "attempt": -1_i64 } },
                    )
                    .await;
                return;
            }
            resume(ext, records, &d).await;
        })
        .await;
    let old = DateTime::from_millis(now.timestamp_millis() - STALE_MS);
    let long_ago = DateTime::from_millis(now.timestamp_millis() - LONG_STALE_MS);
    let stale = doc! { "state": "sending", "$or": [
        { "module": { "$ne": "posts" }, "at": { "$lte": old } },
        { "at": { "$lte": long_ago } },
    ] };
    while let Some(d) = claims(records)
        .find_one_and_update(
            stale.clone(),
            doc! { "$set": { "state": "done" }, "$unset": { "values": "" } },
        )
        .await
        .map_err(|e| e.to_string())?
    {
        let job = job_of(&d);
        let mut delivery = Map::new();
        for (k, v) in [
            ("summary", json!("Request")),
            ("channel", json!(dispatch::channel_of(&job.module))),
            ("requestedBy", json!(portal_name(&job.portal))),
            ("status", json!("failed")),
            ("nextTryAt", Value::Null),
            (
                "error",
                json!(
                    "The server stopped while it was sending. It may have gone out: check with the provider before sending it again."
                ),
            ),
        ] {
            delivery.insert(k.into(), v);
        }
        let existing = records
            .find_by_source(&job.org, MODULE, &job.source)
            .await
            .map_err(|e| e.message)?;
        if let Some(e) = existing {
            for k in ["summary", "channel"] {
                if let Some(v) = e.values.get(k) {
                    delivery.insert(k.into(), v.clone());
                }
            }
        }
        write(records, &job, &delivery).await?;
    }
    let minute = DateTime::from_millis(now.timestamp_millis() - 60_000);
    let left: Vec<Document> = futures::TryStreamExt::try_collect(
        claims(records)
            .find(doc! { "state": "sent", "at": { "$lte": minute } })
            .limit(200)
            .await
            .map_err(|e| e.to_string())?,
    )
    .await
    .map_err(|e| e.to_string())?;
    for d in &left {
        finish(ext, records, d).await?;
    }
    Ok(())
}

/// How many requests wait for another try through any connection of the organization.
pub async fn waiting(records: &Records, org: &str, connection: &str) -> Result<u64, String> {
    records
        .coll(MODULE)
        .count_documents(
            doc! { "orgId": org, "deletedAt": Bson::Null, "values.status": "retrying",
            "values.connectionId": connection },
        )
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_longer_each_time_and_gives_up() {
        let busy = |wait| {
            vec![Call {
                status: Some(429),
                wait,
                ..Call::default()
            }]
        };
        let secs = |channel, attempt, calls: &[Call]| {
            next_try(channel, false, attempt, calls).map(|d| d.as_secs())
        };
        assert_eq!(secs("sms", 1, &busy(None)), Some(60));
        assert_eq!(secs("sms", 1, &busy(Some(90))), Some(90));
        assert_eq!(secs("sms", 5, &busy(None)), Some(10_800));
        assert_eq!(secs("sms", 6, &busy(None)), None);
        assert_eq!(secs("sms", 1, &busy(Some(86_400))), None);
        assert_eq!(secs("otp", 2, &busy(None)), Some(60));
        assert_eq!(secs("otp", 3, &busy(None)), None);
        assert_eq!(secs("call", 1, &busy(None)), None);
        assert_eq!(secs("sms", 1, &[]), None);
        assert_eq!(
            next_try("email", true, 1, &busy(None)).map(|d| d.as_secs()),
            Some(20)
        );
    }
}
