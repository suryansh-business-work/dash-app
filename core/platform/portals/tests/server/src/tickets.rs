//! A bug becomes a ticket on the Time Tracker's board. Tests asks for it (`tests.ticket-requests.created`), Time Tracker
//! makes it, and its ordinary events (`tracker.tasks.*`, whose `source` names the bug) bring back the ticket's key, its
//! address and whether it is done. One bug has one ticket. A deleted ticket leaves the bug free for another one.

use crate::bugs::SETTLED;
use crate::util::{Who, busy, change, live, text};
use mongodb::bson::{DateTime, Document};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Value, json};

const WANTED: &str = "tests.ticket-requests.created";
pub const HEARD: &str = "tracker.tasks.*";
const SOURCE: &str = "tests.bugs:";

/// Asks for a ticket of this bug and answers the bug; one that has a ticket stays as it is.
pub async fn want(records: &Records, org: &str, who: &Who, id: &str) -> ApiResult<RecordView> {
    let bug = live(records, org, "bugs", id).await?;
    if !text(&bug.values, "ticket").is_empty() {
        return Ok(bug);
    }
    if [SETTLED, "not-a-bug"].contains(&text(&bug.values, "status")) {
        return Err(ApiError::bad_request(
            "This bug is settled. Open it again before you make a ticket.",
        ));
    }
    if !records.events {
        return Err(busy(
            "Time Tracker is not reachable here: this portal runs without events.",
        ));
    }
    let project = records
        .get(org, "projects", text(&bug.values, "project"))
        .await?;
    let named = project.as_ref().map_or("", |p| text(&p.values, "name"));
    let s = |k: &str| text(&bug.values, k);
    let values = json!({
        "title": s("title"), "project": named, "severity": s("severity"), "assignee": s("assignee"),
        "description": s("description"), "link": format!("{}/o/{org}/bugs?bug={id}", portal_url("tests")),
    });
    let source = format!("{SOURCE}{id}");
    let data =
        json!({ "id": id, "title": s("title"), "values": values, "changed": [], "source": source });
    let asked = change(records, org, "bugs", id, &who.actor(), |v| {
        v.insert("ticketState".into(), json!("asked"));
    })
    .await?;
    let ev = Envelope::new(WANTED, "tests", org, &who.email, 0, data);
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    Ok(asked)
}

fn moment(at: &str) -> i64 {
    DateTime::parse_rfc3339_str(at).map_or(0, DateTime::timestamp_millis)
}

/// What Time Tracker tells about the ticket of a bug.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let source = ev.data["source"].as_str().unwrap_or_default();
    let Some(id) = source.strip_prefix(SOURCE) else {
        return Ok(());
    };
    if ev.source != "tracker" || !ev.kind.starts_with("tracker.tasks.") {
        return Ok(());
    }
    let org = ev.org_id.as_str();
    let found = records.get(org, "bugs", id).await?;
    if found.is_none_or(|b| b.deleted_at.is_some()) {
        return Ok(());
    }
    let ticket = &ev.data["values"];
    let key = ticket["key"].as_str().unwrap_or_default();
    let gone = ev.kind.ends_with(".deleted");
    let by = Actor {
        email: ev.actor.clone(),
        hops: ev.hops + 1,
    };
    change(records, org, "bugs", id, &by, |v| {
        if moment(text(v, "ticketAt")) > moment(&ev.occurred_at) {
            return; // an older word that came late
        }
        let state = if ticket["status"] == "done" {
            "done"
        } else {
            "open"
        };
        let link = format!("{}/o/{org}/board/{key}", portal_url("tracker"));
        let now = if gone || key.is_empty() {
            [Value::Null, Value::Null, Value::Null]
        } else {
            [json!(key), json!(link), json!(state)]
        };
        for (k, value) in ["ticket", "ticketLink", "ticketState"].into_iter().zip(now) {
            v.insert(k.into(), value);
        }
        v.insert("ticketAt".into(), json!(ev.occurred_at));
    })
    .await?;
    Ok(())
}
