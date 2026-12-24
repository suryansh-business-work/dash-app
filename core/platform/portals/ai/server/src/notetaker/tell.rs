//! Events the Note Taker sends that are not a record change: the reviewed notes of a meeting, the notes a rule sends to
//! somebody, and the answer to a request from another portal. They are written to the outbox like every event, so none is lost while the queue is down.

use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::Records;
use serde_json::Value;

pub const NOTES: &str = "ai.meeting-notes.created";
/// Notes a rule sends by email or WhatsApp. The event is the only place the text is in.
pub const DELIVERY: &str = "ai.meeting-deliveries.created";
pub const ANSWER: &str = "ai.meeting-requests.answered";

/// Queues one event of this portal; nothing happens when events are switched off (tests, one-off tools).
pub async fn send(
    records: &Records,
    kind: &str,
    org: &str,
    actor: &str,
    hops: u32,
    data: Value,
) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let ev = Envelope::new(kind, "ai", org, actor, hops, data);
    records
        .db
        .collection::<mongodb::bson::Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await?;
    records.outbox_ready.notify_one();
    Ok(())
}
