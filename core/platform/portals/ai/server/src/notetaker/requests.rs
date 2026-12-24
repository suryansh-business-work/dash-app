//! Other portals asking for a note taker. A portal that wants its meeting recorded (a candidate interview, a client
//! call) says so with `<portal>.meeting-requests.created`; this portal books the meeting for the person who asked, with
//! the record it is about kept as `linked`, and answers with `ai.meeting-requests.answered`. It never calls the other
//! portal and the other portal never reads this one: the README ("For other portals") has the exact words of both events.
//!
//! A request is refused, politely and with the reason in the answer, when the person is not a member who may use the Note
//! Taker, when the organization switched it off, when nobody said everyone was told about the recording, or when the
//! meeting cannot be booked (not a Google Meet link, a time too far away, the same link booked already). The same request
//! sent twice books one meeting and gets the same answer.

use super::access::use_refusal;
use super::actions::{Linked, ScheduleInput};
use super::platform::Rules;
use super::{settings, tell};
use crate::calls::{expiring, in_days};
use crate::desk::{Desk, obj};
use crate::util::{flag, text, text_or};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use portal_engine::tenancy;
use serde_json::{Map, Value, json};

/// Every portal may ask: the routing key has the asking portal's id in front.
pub const BINDING: &str = "*.meeting-requests.created";
const SUFFIX: &str = ".meeting-requests.created";
const ASKED: &str = "_notetaker_requests";
const KEPT_DAYS: i64 = 400;

fn coll(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(ASKED)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    coll(records).create_indexes([expiring()]).await?;
    Ok(())
}

/// Whether the event is a portal's request for a note taker (not our own).
pub fn is_request(ev: &Envelope) -> bool {
    ev.source != "ai" && ev.kind.strip_suffix(SUFFIX) == Some(ev.source.as_str())
}

/// What went wrong, as a person reads it: the fields of a refused form, else the message.
fn why(e: &ApiError) -> String {
    match &e.extra {
        Some(("fields", Value::Object(f))) if !f.is_empty() => f
            .values()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" "),
        _ => e.message.clone(),
    }
}

/// The record the meeting is about, as the asking portal says it; it must be a record of that portal itself.
fn link_of(v: &Map<String, Value>, from: &str) -> Result<Linked, String> {
    let link = obj(v.get("link").cloned().unwrap_or_default());
    let part = |k: &str| text_or(&link, k);
    if part("id").is_empty() {
        return Err(
            "Say which record the meeting is about: link needs its portal, module, id and label."
                .into(),
        );
    }
    if part("portal") != from {
        return Err(format!(
            "The link must name the portal that asks ({from}), not \"{}\".",
            part("portal")
        ));
    }
    Ok(Linked {
        portal: part("portal"),
        module: part("module"),
        id: part("id"),
        label: part("label"),
    })
}

/// Books the meeting for the person, or says why not.
async fn decide(
    records: &Records,
    ev: &Envelope,
    v: &Map<String, Value>,
) -> ApiResult<Result<String, String>> {
    let org = &ev.org_id;
    let who = text(v, "requestedBy").or_else(|| Some(ev.actor.clone()).filter(|a| a.contains('@')));
    let Some(who) = who.map(|w| w.trim().to_lowercase()) else {
        return Ok(Err("Say who asks: requestedBy is missing.".into()));
    };
    let member = match use_refusal(records, org, &who).await? {
        Ok(m) => m,
        Err(why) => return Ok(Err(why)),
    };
    if !settings::load(records, org).await?.enabled {
        return Ok(Err(
            "The note taker is switched off for this organization.".into()
        ));
    }
    if Rules::load(records).await?.off_for(&ev.source) {
        return Ok(Err(
            "The note taker is switched off for meetings of this portal.".into(),
        ));
    }
    if !flag(v, "consent", false) {
        return Ok(Err(
            "Confirm that everyone in the meeting has been told it is recorded.".into(),
        ));
    }
    let linked = match link_of(v, &ev.source) {
        Ok(l) => l,
        Err(why) => return Ok(Err(why)),
    };
    let input = ScheduleInput {
        title: text_or(v, "title"),
        meet_url: text(v, "meetUrl"),
        scheduled_at: text(v, "scheduledAt"),
        language: text(v, "language"),
        r#use: text(v, "use"),
        linked: Some(linked),
        consent: true,
        transcript: None,
    };
    let desk = Desk {
        records: records.clone(),
        org: org.clone(),
        email: who.clone(),
        platform: false,
        manages: member.role == "owner" || member.role == "admin",
        id: String::new(),
        org_name: tenancy::org_name(&records.db, org).await?,
        portals: member.portals,
    };
    match desk.schedule_meeting(&input).await {
        Ok(meeting) => Ok(Ok(text_or(&obj(meeting), "id"))),
        Err(e) if e.status.is_server_error() => Err(e),
        Err(e) => Ok(Err(why(&e))),
    }
}

/// `ai.meeting-requests.answered`: what became of the request. `source` names the asking portal's own record, so a
/// reaction there can update it.
async fn answer(
    records: &Records,
    ev: &Envelope,
    id: &str,
    done: &Result<String, String>,
) -> ApiResult<()> {
    let values = json!({
        "requestId": id, "ok": done.is_ok(),
        "meetingId": done.as_ref().ok(), "error": done.as_ref().err(),
        "link": ev.data["values"].get("link").cloned().unwrap_or(Value::Null),
    });
    let data = json!({ "id": id, "title": ev.data["title"], "values": values, "changed": [],
        "source": format!("{}.meeting-requests:{id}", ev.source) });
    tell::send(
        records,
        tell::ANSWER,
        &ev.org_id,
        &ev.actor,
        ev.hops + 1,
        data,
    )
    .await
}

/// Reads one request and answers it. A request that was answered before is answered again the same way.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some(id) = ev.data["id"].as_str().filter(|i| !i.is_empty()) else {
        return Ok(());
    };
    let key = format!("{}|{}.meeting-requests:{id}", ev.org_id, ev.source);
    if let Some(old) = coll(records).find_one(doc! { "_id": &key }).await?
        && let Ok(done) = old.get_document("done")
    {
        let said = match done.get_str("meetingId") {
            Ok(m) => Ok(m.to_owned()),
            Err(_) => Err(done.get_str("error").unwrap_or_default().to_owned()),
        };
        return answer(records, ev, id, &said).await;
    }
    let values = obj(ev.data["values"].clone());
    let done = decide(records, ev, &values).await?;
    let said = match &done {
        Ok(meeting) => doc! { "meetingId": meeting },
        Err(why) => doc! { "error": why },
    };
    coll(records)
        .update_one(
            doc! { "_id": &key },
            doc! { "$set": { "orgId": &ev.org_id, "done": said, "expireAt": in_days(KEPT_DAYS) } },
        )
        .upsert(true)
        .await?;
    answer(records, ev, id, &done).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: &str, source: &str) -> Envelope {
        Envelope::new(kind, source, "acme", "asha@acme.com", 0, json!({}))
    }

    #[test]
    fn answers_requests_of_any_portal_but_its_own() {
        assert!(is_request(&event("crm.meeting-requests.created", "crm")));
        assert!(is_request(&event("hr.meeting-requests.created", "hr")));
        assert!(!is_request(&event("ai.meeting-requests.created", "ai")));
        assert!(!is_request(&event("crm.meeting-requests.updated", "crm")));
        assert!(!is_request(&event("crm.meeting-requests.created", "hr")));
    }

    #[test]
    fn the_link_must_be_a_record_of_the_portal_that_asks() {
        let v = obj(
            json!({ "link": { "portal": "crm", "module": "leads", "id": "l1", "label": "Ravi" } }),
        );
        assert_eq!(link_of(&v, "crm").unwrap().id, "l1");
        assert!(link_of(&v, "hr").unwrap_err().contains("hr"));
        assert!(
            link_of(&obj(json!({})), "crm")
                .unwrap_err()
                .contains("Say which record")
        );
    }

    #[test]
    fn reads_the_fields_of_a_refused_form() {
        let fields = ApiError::invalid(
            [("meetUrl".to_owned(), "Use a Google Meet link.".to_owned())].into(),
        );
        assert_eq!(why(&fields), "Use a Google Meet link.");
        assert_eq!(why(&ApiError::forbidden("No.")), "No.");
    }
}
