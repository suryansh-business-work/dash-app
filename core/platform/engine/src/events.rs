//! RabbitMQ events (README "Events"): the envelope, the outbox publisher, and the consumer that applies
//! super-admin changes, runs reactions and feeds the audit (logs) or stats (analytics) store.

use crate::def::Store;
use crate::records::Records;
use crate::values::stamp;
use crate::{reactions, tenancy};
use futures::{StreamExt, TryStreamExt};
use lapin::options::{
    BasicAckOptions, BasicConsumeOptions, BasicNackOptions, BasicPublishOptions, BasicQosOptions,
    ConfirmSelectOptions, ExchangeDeclareOptions, QueueBindOptions, QueueDeclareOptions,
};
use lapin::types::{AMQPValue, FieldTable, LongString};
use lapin::{BasicProperties, Channel, Connection, ConnectionProperties, ExchangeKind};
use mongodb::bson::{self, Bson, DateTime, Document, doc};
use mongodb::{Database, IndexModel, options::IndexOptions};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

pub const EXCHANGE: &str = "dashapp.events";
pub const DLX: &str = "dashapp.dlx";
pub const OUTBOX: &str = "_outbox";
pub const INBOX: &str = "_inbox";
pub const AUDIT: &str = "_events";
pub const STATS: &str = "_stats";
/// A source record, its Communications message, the Integrations delivery and the result back: four steps.
pub const MAX_HOPS: u32 = 4;
const PREFETCH: u16 = 20;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub source: String,
    pub org_id: String,
    pub occurred_at: String,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub hops: u32,
    #[serde(default)]
    pub data: Value,
}

impl Envelope {
    pub fn new(kind: &str, source: &str, org: &str, actor: &str, hops: u32, data: Value) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            kind: kind.into(),
            source: source.into(),
            org_id: org.into(),
            occurred_at: stamp(DateTime::now()),
            actor: actor.into(),
            hops,
            data,
        }
    }

    pub fn outbox_doc(&self) -> Document {
        doc! { "_id": &self.id, "body": serde_json::to_string(self).unwrap_or_default(), "routingKey": &self.kind, "createdAt": DateTime::now() }
    }
}

/// Health of the event connection: off (no AMQP_URL), ok, or down (reconnecting).
#[derive(Default)]
pub struct EventStatus(AtomicU8);

impl EventStatus {
    pub fn set(&self, s: &str) {
        self.0.store(
            match s {
                "ok" => 1,
                "down" => 2,
                _ => 0,
            },
            Ordering::Relaxed,
        );
    }
    pub fn get(&self) -> &'static str {
        match self.0.load(Ordering::Relaxed) {
            1 => "ok",
            2 => "down",
            _ => "off",
        }
    }
}

/// Routing keys this portal binds: super-admin changes, its reactions' events and its extra subscriptions.
pub fn bindings(records: &Records) -> Vec<String> {
    let mut keys = vec!["superadmin.#".to_owned()];
    for r in &records.def.reactions {
        keys.push(r.on.clone());
    }
    keys.extend(records.def.subscribe.iter().cloned());
    if let Some(ext) = &records.ext {
        keys.extend(ext.bindings());
        if ext.customers() {
            keys.extend(crate::customer::HEARD.map(str::to_owned));
        }
    }
    keys.extend(crate::ai::bindings(records));
    keys.extend(crate::lookups::bindings(records));
    keys.extend(crate::record_actions::bindings(records));
    keys.extend(crate::file_events::bindings(records));
    keys.extend(crate::file_checks::bindings(records));
    keys.extend(crate::mcp_access::bindings(records));
    keys.extend(crate::i18n::bindings(records));
    keys.push(crate::tours::SEEN.to_owned());
    keys.extend(crate::definitions::bindings(records));
    keys.push(crate::limits::RULES.to_owned());
    keys.extend(crate::modes::bindings(records));
    if records.def.id != "tech" {
        keys.push(crate::schedule::RUN.to_owned());
    }
    keys.push(crate::brand::EVENT.to_owned());
    keys.push(crate::access::BY_ROLE.to_owned());
    // What an organization made its own (`setup`): its currency, and the lists this portal shares with others.
    keys.push("admin.app-settings.*".to_owned());
    if !records.def.option_lists.is_empty() {
        keys.push("*.option-lists.updated".to_owned());
    }
    keys.sort();
    keys.dedup();
    keys
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    let ttl = |days: u64| {
        IndexOptions::builder()
            .expire_after(Duration::from_secs(days * 86_400))
            .build()
    };
    db.collection::<Document>(INBOX)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "at": 1 })
                .options(ttl(14))
                .build(),
        )
        .await?;
    db.collection::<Document>(OUTBOX)
        .create_index(IndexModel::builder().keys(doc! { "createdAt": 1 }).build())
        .await?;
    db.collection::<Document>(AUDIT)
        .create_indexes([
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "occurredAt": -1 })
                .build(),
            IndexModel::builder()
                .keys(doc! { "at": 1 })
                .options(ttl(365))
                .build(),
        ])
        .await?;
    db.collection::<Document>(STATS)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "day": 1 })
                .build(),
        )
        .await?;
    Ok(())
}

pub(crate) async fn declare(channel: &Channel, queue: &str, keys: &[String]) -> lapin::Result<()> {
    let durable = ExchangeDeclareOptions {
        durable: true,
        ..Default::default()
    };
    channel
        .exchange_declare(
            EXCHANGE.into(),
            ExchangeKind::Topic,
            durable,
            FieldTable::default(),
        )
        .await?;
    channel
        .exchange_declare(
            DLX.into(),
            ExchangeKind::Direct,
            durable,
            FieldTable::default(),
        )
        .await?;
    let qopts = QueueDeclareOptions {
        durable: true,
        ..Default::default()
    };
    let dead = format!("{queue}.dead");
    channel
        .queue_declare(dead.as_str().into(), qopts, FieldTable::default())
        .await?;
    channel
        .queue_bind(
            dead.as_str().into(),
            DLX.into(),
            queue.into(),
            QueueBindOptions::default(),
            FieldTable::default(),
        )
        .await?;
    let mut args = FieldTable::default();
    args.insert(
        "x-dead-letter-exchange".into(),
        AMQPValue::LongString(LongString::from(DLX)),
    );
    args.insert(
        "x-dead-letter-routing-key".into(),
        AMQPValue::LongString(LongString::from(queue)),
    );
    channel.queue_declare(queue.into(), qopts, args).await?;
    for key in keys {
        channel
            .queue_bind(
                queue.into(),
                EXCHANGE.into(),
                key.as_str().into(),
                QueueBindOptions::default(),
                FieldTable::default(),
            )
            .await?;
    }
    Ok(())
}

fn properties(id: &str) -> BasicProperties {
    BasicProperties::default()
        .with_content_type("application/json".into())
        .with_delivery_mode(2)
        .with_message_id(id.into())
}

pub(crate) async fn publish(
    channel: &Channel,
    routing_key: &str,
    id: &str,
    body: &[u8],
) -> Result<(), String> {
    let confirm = channel
        .basic_publish(
            EXCHANGE.into(),
            routing_key.into(),
            BasicPublishOptions::default(),
            body,
            properties(id),
        )
        .await
        .map_err(|e| e.to_string())?
        .await
        .map_err(|e| e.to_string())?;
    if confirm.is_nack() {
        Err("RabbitMQ refused the event".into())
    } else {
        Ok(())
    }
}

/// Sends queued events in order until the outbox is empty.
async fn drain(records: &Records, channel: &Channel) -> Result<(), String> {
    let outbox = records.db.collection::<Document>(OUTBOX);
    loop {
        let batch: Vec<Document> = outbox
            .find(doc! {})
            .sort(doc! { "createdAt": 1, "_id": 1 })
            .limit(100)
            .await
            .map_err(|e| e.to_string())?
            .try_collect()
            .await
            .map_err(|e| e.to_string())?;
        if batch.is_empty() {
            return Ok(());
        }
        for d in batch {
            let id = d.get_str("_id").unwrap_or_default();
            publish(
                channel,
                d.get_str("routingKey").unwrap_or_default(),
                id,
                d.get_str("body").unwrap_or_default().as_bytes(),
            )
            .await?;
            outbox
                .delete_one(doc! { "_id": id })
                .await
                .map_err(|e| e.to_string())?;
        }
    }
}

/// Connects, declares the topology, asks the super-admin for a snapshot, then publishes and consumes until the
/// connection drops; reconnects with backoff forever.
pub async fn run(records: Records, url: String, status: Arc<EventStatus>) {
    let mut backoff = Duration::from_secs(1);
    loop {
        match session(&records, &url, &status).await {
            Ok(()) => backoff = Duration::from_secs(1),
            Err(e) => tracing::warn!(error = %e, "event connection lost; reconnecting"),
        }
        status.set("down");
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(30));
    }
}

async fn session(records: &Records, url: &str, status: &EventStatus) -> Result<(), String> {
    let props = ConnectionProperties::default()
        .with_connection_name(format!("portal-{}", records.def.id).into());
    let conn = Connection::connect(url, props)
        .await
        .map_err(|e| e.to_string())?;
    let publisher = conn.create_channel().await.map_err(|e| e.to_string())?;
    publisher
        .confirm_select(ConfirmSelectOptions::default())
        .await
        .map_err(|e| e.to_string())?;
    let consumer_ch = conn.create_channel().await.map_err(|e| e.to_string())?;
    let queue = records.def.id.clone();
    declare(&consumer_ch, &queue, &bindings(records))
        .await
        .map_err(|e| e.to_string())?;
    consumer_ch
        .basic_qos(PREFETCH, BasicQosOptions::default())
        .await
        .map_err(|e| e.to_string())?;
    let snapshot = Envelope::new(
        crate::setup::SNAPSHOT_REQUEST,
        &records.def.id,
        "",
        "",
        0,
        json!({ "portal": records.def.id }),
    );
    publish(
        &publisher,
        &snapshot.kind,
        &snapshot.id,
        serde_json::to_string(&snapshot)
            .unwrap_or_default()
            .as_bytes(),
    )
    .await?;
    let mut consumer = consumer_ch
        .basic_consume(
            queue.as_str().into(),
            format!("portal-{queue}").into(),
            BasicConsumeOptions::default(),
            FieldTable::default(),
        )
        .await
        .map_err(|e| e.to_string())?;
    status.set("ok");
    tracing::info!(queue = %queue, "events connected");
    let mut tick = tokio::time::interval(Duration::from_secs(5));
    loop {
        tokio::select! {
            () = records.outbox_ready.notified() => drain(records, &publisher).await?,
            _ = tick.tick() => drain(records, &publisher).await?,
            delivery = consumer.next() => {
                let Some(delivery) = delivery else { return Err("consumer closed".into()) };
                let delivery = delivery.map_err(|e| e.to_string())?;
                match handle_bytes(records, delivery.routing_key.as_str(), &delivery.data).await {
                    Ok(()) => delivery.acker.ack(BasicAckOptions::default()).await.map_err(|e| e.to_string())?,
                    Err(e) => {
                        tracing::error!(error = %e, key = %delivery.routing_key, "event failed; sent to the dead-letter queue");
                        crate::screen_errors::event(records, delivery.routing_key.as_str(), &e).await;
                        delivery.acker.nack(BasicNackOptions { requeue: false, ..Default::default() }).await.map_err(|e| e.to_string())?
                    }
                };
            }
        }
    }
}

/// Applies one delivered event once (ids already handled are skipped).
pub async fn handle_bytes(records: &Records, routing_key: &str, body: &[u8]) -> Result<(), String> {
    let ev: Envelope = serde_json::from_slice(body).map_err(|e| format!("bad event: {e}"))?;
    check_sender(&ev, routing_key)?;
    let inbox = records.db.collection::<Document>(INBOX);
    if inbox
        .find_one(doc! { "_id": &ev.id })
        .await
        .map_err(|e| e.to_string())?
        .is_some()
    {
        return Ok(());
    }
    handle(records, &ev).await?;
    inbox
        .insert_one(doc! { "_id": &ev.id, "at": DateTime::now() })
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// An event must travel under its own name, and its name must start with its sender's id. RabbitMQ topic
/// permissions stop a service from publishing under another's prefix, so `source` can be trusted.
pub fn check_sender(ev: &Envelope, routing_key: &str) -> Result<(), String> {
    if ev.kind != routing_key {
        return Err(format!(
            "routing key {routing_key} does not match event {}",
            ev.kind
        ));
    }
    let platform = ev.kind.starts_with("platform.");
    if !platform && !ev.kind.starts_with(&format!("{}.", ev.source)) {
        return Err(format!("{} may not send {}", ev.source, ev.kind));
    }
    Ok(())
}

/// The portals a message with a code passes through: the one that writes it and the one that sends it.
const CARRIERS: [&str; 2] = ["communications", "integrations"];
/// What every other portal may know of such a message: to whom it went, what kind it is and what became of it.
const TOLD: [&str; 13] = [
    "secret",
    "status",
    "channel",
    "category",
    "kind",
    "purpose",
    "email",
    "recipient",
    "phone",
    "sendAt",
    "sentAt",
    "error",
    "origin",
];

/// The event without the text of a message that its sender marked `secret: true` (a sign-in code, a gift card code),
/// for everyone who does not carry it: no log, audit or automation gets to read a code.
fn without_secrets(ev: &Envelope) -> Option<Envelope> {
    let values = ev.data.get("values")?.as_object()?;
    if values.get("secret") != Some(&json!(true)) {
        return None;
    }
    let mut ev = ev.clone();
    for (key, v) in ev.data.get_mut("values")?.as_object_mut()? {
        if v.is_string() && !TOLD.contains(&key.as_str()) || v.is_object() || v.is_array() {
            *v = json!("(hidden)");
        }
    }
    if ev.data.get("title").is_some_and(Value::is_string) {
        ev.data["title"] = json!("(hidden)");
    }
    Some(ev)
}

/// Is the event the answer to a question of this portal (its `source` is `<portal>.<module>:<id>`)? The one who asked
/// is told what was answered, even when the answer is marked secret.
fn asked_by(me: &str, ev: &Envelope) -> bool {
    ev.data["source"]
        .as_str()
        .and_then(|s| s.strip_prefix(me))
        .is_some_and(|rest| rest.starts_with('.'))
}

pub async fn handle(records: &Records, ev: &Envelope) -> Result<(), String> {
    let me = records.def.id.as_str();
    let hidden = (ev.source != me && !CARRIERS.contains(&me) && !asked_by(me, ev))
        .then(|| without_secrets(ev))
        .flatten();
    let mut ev = hidden.unwrap_or_else(|| ev.clone());
    // Portals compare these texts to know which event is newer, whoever wrote them.
    if let Ok(at) = DateTime::parse_rfc3339_str(&ev.occurred_at) {
        ev.occurred_at = stamp(at);
    }
    let ev = &ev;
    let db = &records.db;
    let told = DateTime::parse_rfc3339_str(&ev.occurred_at).unwrap_or_else(|_| DateTime::now());
    match ev.kind.as_str() {
        crate::revoked::EVENT => crate::revoked::apply(records, &ev.data).await?,
        "superadmin.org.upserted" => {
            tenancy::apply_org(db, &ev.data).await?;
            records.live.look_again(&ev.org_id, "").await;
        }
        "superadmin.org.deleted" => {
            let slug = ev
                .data
                .get("slug")
                .and_then(Value::as_str)
                .ok_or("slug is missing")?;
            tenancy::delete_org(db, slug)
                .await
                .map_err(|e| e.to_string())?;
            records.live.look_again(slug, "").await;
        }
        "superadmin.member.upserted" => {
            if !crate::revoked::left_since(records, ev, told).await? {
                tenancy::apply_member_told(db, &ev.data, told).await?;
                let email = ev.data["email"].as_str().unwrap_or_default();
                records.live.look_again("", &email.to_lowercase()).await;
            }
        }
        "superadmin.member.removed" => {
            let org = ev
                .data
                .get("org")
                .and_then(Value::as_str)
                .ok_or("org is missing")?;
            let email = ev
                .data
                .get("email")
                .and_then(Value::as_str)
                .ok_or("email is missing")?;
            crate::revoked::member_left(db, org, email, told)
                .await
                .map_err(|e| e.to_string())?;
            tenancy::remove_member_told(db, org, email, told)
                .await
                .map_err(|e| e.to_string())?;
            records.live.look_again("", &email.to_lowercase()).await;
        }
        k if k.starts_with("admin.app-settings.") => {
            crate::setup::apply_settings(records, ev).await?
        }
        k if k.ends_with(".option-lists.updated") && ev.source != records.def.id => {
            crate::setup::apply_list(records, ev).await?;
        }
        _ => {}
    }
    if ev.source != records.def.id {
        reactions::react(records, ev).await?;
    }
    crate::ai::on_event(records, ev).await?;
    crate::lookups::on_event(records, ev).await?;
    crate::record_actions::on_event(records, ev).await?;
    crate::file_events::on_event(records, ev).await?;
    crate::file_checks::on_event(records, ev).await?;
    crate::mcp_access::on_event(records, ev).await?;
    crate::i18n::on_event(records, ev).await?;
    crate::tours::on_event(records, ev).await?;
    crate::definitions::on_event(records, ev).await?;
    crate::limits::on_event(records, ev).await?;
    crate::modes::on_event(records, ev).await?;
    crate::schedule::on_event(records, ev).await?;
    crate::brand::on_event(records, ev).await?;
    crate::access::on_event(records, ev).await?;
    if records.ext.as_ref().is_some_and(|e| e.customers()) {
        crate::customer::heard(records, ev).await?;
    }
    if let Some(ext) = &records.ext {
        let dressed = crate::brand::dressed(records, ev).await;
        ext.on_event(records, dressed.as_ref().unwrap_or(ev))
            .await?;
    }
    // An answer to a portal that just started: nothing happened in the organization. AI apps' calls (reads too) have
    // their own log in the MCP portal.
    if ev.kind.ends_with(".snapshot") || ev.kind.ends_with(".mcp-calls.created") {
        return Ok(());
    }
    match records.def.store {
        Some(Store::Audit) => store_audit(db, ev).await.map_err(|e| e.to_string())?,
        Some(Store::Stats) => store_stats(db, ev).await.map_err(|e| e.to_string())?,
        None => {}
    }
    Ok(())
}

/// A one-line description for the audit list.
pub fn title(ev: &Envelope) -> String {
    let d = &ev.data;
    let name = ["title", "name", "slug", "email"]
        .iter()
        .find_map(|k| d.get(*k).and_then(Value::as_str))
        .unwrap_or("");
    let what = ev.kind.rsplit('.').next().unwrap_or("");
    let thing = ev.kind.split('.').nth(1).unwrap_or("");
    if name.is_empty() {
        format!("{thing} {what}")
    } else {
        format!("{thing} {what}: {name}")
    }
}

/// Fields that hold a bank account number: the audit log keeps only their last four digits, whatever was sent.
const ACCOUNT_FIELDS: [&str; 2] = ["accountNumber", "bankAccountNumber"];

/// Masks full account numbers in an event's values; true when something changed.
fn mask_accounts(data: &mut Value) -> bool {
    let mut changed = false;
    for key in ACCOUNT_FIELDS {
        if let Some(v) = data.pointer_mut(&format!("/values/{key}"))
            && let Some(plain) = v.as_str().filter(|n| crate::seal::is_plain_number(n))
        {
            *v = json!(crate::seal::mask(plain));
            changed = true;
        }
    }
    changed
}

/// The pictures of a question to the AI (`ai.rs`) are not for a log: it keeps that there were some.
fn leave_out_pictures(data: &mut Value) {
    let images = data
        .pointer_mut("/values/ask/images")
        .and_then(Value::as_array_mut);
    for image in images.into_iter().flatten() {
        image["data"] = json!("(image)");
    }
}

/// Masks account numbers that the audit log kept in full before portals sealed them. Answers how many it changed.
pub async fn mask_audit(db: &Database) -> Result<usize, mongodb::error::Error> {
    let digits = doc! { "$regex": "^[0-9]+$" };
    let coll = db.collection::<Document>(AUDIT);
    let mut masked = 0;
    for key in ACCOUNT_FIELDS {
        let field = format!("data.values.{key}");
        let rows: Vec<Document> = coll
            .find(doc! { &field: digits.clone() })
            .projection(doc! { &field: 1 })
            .await?
            .try_collect()
            .await?;
        for row in &rows {
            let plain = row
                .get_document("data")
                .and_then(|d| d.get_document("values"))
                .and_then(|v| v.get_str(key))
                .unwrap_or_default();
            let Some(id) = row.get("_id") else { continue };
            coll.update_one(
                doc! { "_id": id },
                doc! { "$set": { &field: crate::seal::mask(plain) } },
            )
            .await?;
            masked += 1;
        }
    }
    Ok(masked)
}

async fn store_audit(db: &Database, ev: &Envelope) -> Result<(), mongodb::error::Error> {
    if ev.org_id.is_empty() {
        return Ok(());
    }
    let mut data = ev.data.clone();
    if let Some(logo) = data.get_mut("logo").filter(|l| !l.is_null()) {
        *logo = json!({ "mime": logo.get("mime"), "data": "(image)" });
    }
    mask_accounts(&mut data);
    leave_out_pictures(&mut data);
    crate::links::hide_links(&mut data);
    let at = DateTime::parse_rfc3339_str(&ev.occurred_at).unwrap_or_else(|_| DateTime::now());
    let row = doc! {
        "_id": &ev.id, "orgId": &ev.org_id, "type": &ev.kind, "source": &ev.source, "actor": &ev.actor,
        "occurredAt": at, "at": DateTime::now(), "title": title(ev), "data": bson::to_bson(&data).unwrap_or(Bson::Null),
    };
    match db.collection::<Document>(AUDIT).insert_one(row).await {
        Err(e) if e.to_string().contains("E11000") => Ok(()),
        other => other.map(|_| ()),
    }
}

async fn store_stats(db: &Database, ev: &Envelope) -> Result<(), mongodb::error::Error> {
    if ev.org_id.is_empty() {
        return Ok(());
    }
    let day: String = ev.occurred_at.chars().take(10).collect();
    db.collection::<Document>(STATS)
        .update_one(
            doc! { "_id": format!("{}|{day}|{}", ev.org_id, ev.source) },
            doc! { "$inc": { "count": 1_i64 }, "$setOnInsert": { "orgId": &ev.org_id, "day": &day, "source": &ev.source } },
        )
        .upsert(true)
        .await
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_audit_log_keeps_only_the_tail_of_an_account_number() {
        let mut data = json!({ "id": "w1", "values": { "accountNumber": "123456789012", "bankAccountNumber": "•••• 5544", "payee": "Asha" } });
        assert!(mask_accounts(&mut data));
        assert_eq!(data["values"]["accountNumber"], "•••• 9012");
        assert_eq!(data["values"]["bankAccountNumber"], "•••• 5544");
        assert_eq!(data["values"]["payee"], "Asha");
        assert!(!mask_accounts(&mut data));
        assert!(!mask_accounts(&mut json!({ "name": "Acme" })));
    }

    #[test]
    fn an_answer_is_told_to_the_one_who_asked() {
        let answer = |source: &str| {
            Envelope::new(
                "integrations.connection-answers.created",
                "integrations",
                "acme",
                "i",
                1,
                json!({ "source": source, "values": { "secret": true } }),
            )
        };
        assert!(asked_by("tech", &answer("tech.connection-requests:r1")));
        assert!(!asked_by(
            "tech",
            &answer("technical.connection-requests:r1")
        ));
        assert!(!asked_by("tech", &answer("ecomm.connection-requests:r1")));
        assert!(!asked_by("tech", &answer("tech")));
        assert!(!asked_by(
            "tech",
            &Envelope::new("x.y.created", "x", "acme", "a", 0, json!({}))
        ));
    }

    #[test]
    fn a_code_is_for_those_who_carry_it() {
        let data = json!({ "id": "n1", "title": "Your code is 4812", "values": { "secret": true, "email": "a@b.co", "kind": "code",
            "subject": "Your code is 4812", "body": "<p>4812</p>", "variables": { "code": "4812" }, "status": "queued", "tries": 1 } });
        let ev = Envelope::new("ecomm.notices.created", "ecomm", "acme", "shop", 0, data);
        let told = without_secrets(&ev).unwrap();
        assert!(!told.data.to_string().contains("4812"));
        assert_eq!(
            told.data["values"],
            json!({ "secret": true, "email": "a@b.co", "kind": "code", "subject": "(hidden)", "body": "(hidden)",
                "variables": "(hidden)", "status": "queued", "tries": 1 })
        );
        for open in [
            json!({ "values": { "secret": false, "body": "Hi" } }),
            json!({ "values": { "body": "Hi" } }),
            json!({}),
        ] {
            let ev = Envelope::new("x.y.created", "x", "acme", "a", 0, open);
            assert!(without_secrets(&ev).is_none());
        }
    }

    #[test]
    fn the_audit_log_leaves_out_the_pictures_of_a_question() {
        let mut data = json!({ "values": { "ask": { "images": [{ "mime": "image/png", "data": "iVBORw0KGgo=" }] } } });
        leave_out_pictures(&mut data);
        assert_eq!(
            data["values"]["ask"]["images"],
            json!([{ "mime": "image/png", "data": "(image)" }])
        );
        let mut other = json!({ "name": "Acme" });
        leave_out_pictures(&mut other);
        assert_eq!(other, json!({ "name": "Acme" }));
    }

    #[test]
    fn envelopes_round_trip() {
        let e = Envelope::new(
            "crm.deals.created",
            "crm",
            "acme",
            "a@b.co",
            1,
            json!({ "title": "Big deal" }),
        );
        let back: Envelope = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(back, e);
        assert_eq!(title(&e), "deals created: Big deal");
        let o = Envelope::new(
            "superadmin.org.deleted",
            "superadmin",
            "acme",
            "",
            0,
            json!({}),
        );
        assert_eq!(title(&o), "org deleted");
        assert_eq!(
            e.outbox_doc().get_str("routingKey").unwrap(),
            "crm.deals.created"
        );
    }

    #[test]
    fn checks_the_sender() {
        let e = Envelope::new("crm.deals.created", "crm", "acme", "", 0, json!({}));
        assert!(check_sender(&e, "crm.deals.created").is_ok());
        assert!(check_sender(&e, "hr.leave.created").is_err());
        let forged = Envelope::new("superadmin.org.upserted", "crm", "acme", "", 0, json!({}));
        assert!(check_sender(&forged, "superadmin.org.upserted").is_err());
        let snap = Envelope::new("platform.snapshot.requested", "hr", "", "", 0, json!({}));
        assert!(check_sender(&snap, "platform.snapshot.requested").is_ok());
    }

    #[test]
    fn tracks_status() {
        let s = EventStatus::default();
        assert_eq!(s.get(), "off");
        s.set("ok");
        assert_eq!(s.get(), "ok");
        s.set("down");
        assert_eq!(s.get(), "down");
    }
}
