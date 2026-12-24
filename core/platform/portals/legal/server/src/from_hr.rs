//! Papers the HR portal wants its people to sign. Each `hr.legal-assignments.created` asks one person about one
//! document, contract or policy, like somebody here would, and HR follows the request's own events. What cannot be
//! asked (the paper is gone, archived or already signed, the person was asked before) is answered with
//! [`REFUSED`], so nobody in HR waits for nothing. Taken back there, it ends here.

use crate::routes::find;
use crate::rules::{self, text};
use crate::signing::{self, AskInput, Person, REQUESTS};
use crate::snapshots;
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::reactions::source_ref;
use portal_engine::records::Records;
use serde_json::{Map, Value, json};

pub const EVENTS: [&str; 2] = [
    "hr.legal-assignments.created",
    "hr.legal-assignments.updated",
];
/// The answer to what could not be asked. No record stands behind it: its id is HR's own.
const REFUSED: &str = "legal.signature-requests.refused";
/// How often it is tried when somebody saves the paper at the same moment.
const TRIES: usize = 5;

pub async fn take(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let Some(source) = source_ref(ev) else {
        return Ok(());
    };
    if ev.kind == EVENTS[0] {
        return ask(records, ev, v, &source).await;
    }
    let status = text(v, "status").unwrap_or_default();
    let back = matches!(status.as_str(), "cancelled" | "withdrawn");
    if back {
        take_back(records, ev, &source).await?;
    }
    Ok(())
}

async fn ask(
    records: &Records,
    ev: &Envelope,
    v: &Map<String, Value>,
    source: &str,
) -> ApiResult<()> {
    // One that was deleted here since counts too.
    let made = records
        .coll(REQUESTS)
        .count_documents(doc! { "orgId": &ev.org_id, "source": source })
        .await?;
    if made > 0 {
        return Ok(());
    }
    let mut tries = 0;
    loop {
        match try_ask(records, ev, v, source).await {
            Err(e) if e.extra.as_ref().is_some_and(|x| x.0 == "current") && tries < TRIES => {
                tries += 1;
            }
            Err(e) if e.status.is_client_error() => {
                return refuse(records, ev, v, &said(&e)).await;
            }
            other => return other,
        }
    }
}

async fn try_ask(
    records: &Records,
    ev: &Envelope,
    v: &Map<String, Value>,
    source: &str,
) -> ApiResult<()> {
    let get = |k: &str| text(v, k).unwrap_or_default();
    let module = match get("kind").as_str() {
        "document" => "documents",
        "contract" => "contracts",
        "policy" => "policies",
        _ => return Err(ApiError::bad_request("This cannot be signed")),
    };
    let paper = find(records, &ev.org_id, module, &get("paper")).await?;
    if paper.values.get("active") == Some(&json!(false)) {
        return Err(ApiError::bad_request("This paper is no longer in use"));
    }
    let input = AskInput {
        people: vec![Person {
            name: get("signerName"),
            email: get("signerEmail"),
            designation: get("designation"),
        }],
        message: get("message"),
        read_only: v.get("readOnly") == Some(&json!(true)),
        source: Some(source.to_owned()),
        ..AskInput::default()
    };
    let done = signing::ask(records, &ev.org_id, &ev.actor, module, &paper.id, &input).await?;
    if done["asked"] == 0 {
        return Err(ApiError::bad_request(if input.read_only {
            "This person has it to read already"
        } else {
            "This person has already accepted it or is being asked"
        }));
    }
    Ok(())
}

/// What an error says to a person: the first of its fields, else itself.
pub fn said(e: &ApiError) -> String {
    let field = e.extra.as_ref().and_then(|(_, fields)| {
        let first = fields.as_object()?.values().next()?;
        first.as_str()
    });
    field.unwrap_or(&e.message).to_owned()
}

async fn refuse(
    records: &Records,
    ev: &Envelope,
    v: &Map<String, Value>,
    why: &str,
) -> ApiResult<()> {
    let kind = text(v, "kind").unwrap_or_default();
    let mut values = json!({
        "title": ev.data["title"], "kind": kind, "signerName": v.get("signerName"), "signerEmail": v.get("signerEmail"),
        "status": "cancelled", "closedAt": rules::now_rfc3339(), "declineReason": why,
    });
    values[kind.as_str()] = json!(v.get("paper"));
    let data = json!({
        "id": ev.data["id"], "title": ev.data["title"], "values": values, "changed": ["status"], "source": source_ref(ev),
    });
    let mut answer = Envelope::new(REFUSED, "legal", &ev.org_id, &ev.actor, ev.hops + 1, data);
    // The same event twice is answered once.
    answer.id = format!("refused-{}", ev.id);
    snapshots::send(records, &answer).await
}

/// HR took it back: who has not answered yet can no longer sign. A signature that was given stays.
async fn take_back(records: &Records, ev: &Envelope, source: &str) -> ApiResult<()> {
    let org = &ev.org_id;
    if let Some(r) = records.find_by_source(org, REQUESTS, source).await?
        && (signing::unanswered(&r) || signing::to_read(&r))
    {
        signing::cancel(records, org, &ev.actor, &r.id).await?;
    }
    Ok(())
}
