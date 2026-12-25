//! What people do with Legal's papers in the Employee portal. There they accept policies
//! (`employee.policy-acceptances.created`) and sign the documents and contracts `snapshots::offer` sent there
//! (`employee.paper-signatures.created`). Both are kept here like an answer through a link, and end the request the
//! person was sent. A signature that cannot be taken is answered with [`REFUSED`].
//!
//! Employee hears of it by Legal's own events and sends nothing for them, so nothing goes round.
//!
//! A policy can also be what people agree to before the Tracker records their time
//! (`tracker.policy-acceptances.created`): it is kept the same way.

use crate::copies;
use crate::from_hr::said;
use crate::routes::{self, accepted, clash, field_error, find, having};
use crate::rules::{self, CleanAcceptance, SignatureInput, text};
use crate::settings;
use crate::signing::{
    self, ALREADY_ANSWERED, Evidence, REQUESTS, WORDING_CHANGED, allowed, answered, put_signature,
    waiting,
};
use crate::snapshots;
use mongodb::bson::DateTime;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::reactions::source_ref;
use portal_engine::records::{Actor, Records};
use serde_json::{Map, Value, json};

const ACCEPTED: &str = "employee.policy-acceptances.created";
const SIGNED: &str = "employee.paper-signatures.created";
const ACCEPTED_IN_TRACKER: &str = "tracker.policy-acceptances.created";
pub const EVENTS: [&str; 3] = [ACCEPTED, SIGNED, ACCEPTED_IN_TRACKER];
/// The answer to a signature that was not taken. Its id and source are Employee's own.
const REFUSED: &str = "legal.paper-signatures.refused";
/// Where it was done, on the proof.
const THERE: &str = "Employee portal";
const TRACKER: &str = "Time Tracker";

pub async fn take(records: &Records, ev: &Envelope) -> ApiResult<()> {
    // Nobody else may say that a person agreed to something.
    let place = match (ev.kind.as_str(), ev.source.as_str()) {
        (ACCEPTED_IN_TRACKER, "tracker") => TRACKER,
        (ACCEPTED | SIGNED, "employee") => THERE,
        _ => return Ok(()),
    };
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    if ev.kind != SIGNED {
        return accept(records, ev, v, place).await;
    }
    match sign(records, ev, v).await {
        Err(e) if e.status.is_client_error() => refuse(records, ev, v, &said(&e)).await,
        other => other,
    }
}

/// When it was done there; never later than now.
fn moment(v: &Map<String, Value>) -> String {
    let now = rules::now_rfc3339();
    let at = text(v, "acceptedAt").and_then(|t| DateTime::parse_rfc3339_str(t).ok());
    at.filter(|at| *at <= DateTime::now())
        .and_then(|at| at.try_to_rfc3339_string().ok())
        .unwrap_or(now)
}

async fn accept(
    records: &Records,
    ev: &Envelope,
    v: &Map<String, Value>,
    place: &str,
) -> ApiResult<()> {
    let get = |k: &str| text(v, k).unwrap_or_default();
    let org = ev.org_id.as_str();
    let (email, hash) = (get("employee").to_lowercase(), get("contentHash"));
    let policy = match find(records, org, "policies", &get("policy")).await {
        Ok(p) => p,
        // Deleted since, or never here.
        Err(e) if e.status.is_client_error() => return Ok(()),
        Err(e) => return Err(e),
    };
    // Accepted a moment after the policy changed: it counts for the wording they read. One that came back is in force.
    let all = routes::history(records, org, &policy).await?;
    // A wording nobody here wrote proves nothing.
    let Some(read) = all.into_iter().rev().find(|w| w.content_hash == hash) else {
        return Ok(());
    };
    if rules::is_grievance_email(&email)
        && accepted(records, org, &email, &policy.id, &hash)
            .await?
            .is_none()
    {
        let consent = text(&policy.values, "category").as_deref() == Some("consent");
        let who = CleanAcceptance {
            name: get("signedName"),
            signed_name: get("signedName"),
            method: if consent { "consent" } else { "account" }.into(),
            surface: "portal".into(),
            email: email.clone(),
            ..CleanAcceptance::default()
        };
        let at = moment(v);
        let mut values = routes::acceptance_of(&policy, &hash, &who, &at);
        if !read.is_current {
            values.insert("policyTitle".into(), json!(read.title));
            values.insert("policySlug".into(), json!(read.slug));
            values.insert("policyUpdatedAt".into(), Value::Null);
        }
        let by = Actor {
            email: email.clone(),
            hops: ev.hops + 1,
        };
        records
            .create(org, "acceptances", &values, None, &by)
            .await?;
        routes::receipt(records, org, &email, &who, &[&policy], &at).await?;
    }
    if !rules::good_hashes(&policy.values).contains(&hash) {
        return Ok(());
    }
    for r in having(records, org, REQUESTS, "policy", &policy.id).await? {
        let theirs = text(&r.values, "signerEmail").unwrap_or_default();
        if waiting(&r) && rules::same_email(&theirs, &email) {
            let mut set = Evidence::at(place, "accept", &get("signedName")).values();
            set.insert("wordingHash".into(), json!(hash));
            answered(records, org, &r, "signed", set).await?;
        }
    }
    Ok(())
}

async fn sign(records: &Records, ev: &Envelope, v: &Map<String, Value>) -> ApiResult<()> {
    let get = |k: &str| text(v, k).unwrap_or_default();
    let org = ev.org_id.as_str();
    let email = get("employee").to_lowercase();
    let request = find(records, org, REQUESTS, &get("request")).await?;
    let asked = |k: &str| text(&request.values, k).unwrap_or_default();
    if email.is_empty() || !rules::same_email(&asked("signerEmail"), &email) {
        return Err(ApiError::not_found("Signature request not found"));
    }
    let wants = if get("action") == "decline" {
        "declined"
    } else {
        "signed"
    };
    if !waiting(&request) {
        // The same answer again is done already.
        return if asked("status") == wants {
            Ok(())
        } else {
            Err(clash(ALREADY_ANSWERED))
        };
    }
    let (request, module, target) = signing::asked(records, org, &request.id).await?;
    if module == "policies" {
        return Err(ApiError::bad_request("A policy is accepted, not signed"));
    }
    if wants == "declined" {
        let proof = Evidence::at(THERE, "", "");
        signing::declined(records, org, &request, &get("reason"), proof).await?;
        return Ok(());
    }
    if copies::attached(&target).is_some() {
        return Err(ApiError::bad_request(
            "This paper is a file: sign it with the link in the email",
        ));
    }
    if get("fingerprint") != copies::fingerprint(module, &target) {
        return Err(clash(WORDING_CHANGED));
    }
    if v.get("agree") != Some(&Value::Bool(true)) {
        return Err(field_error("agree", "Tick the box to sign"));
    }
    let given = SignatureInput {
        full_name: text(v, "signedName"),
        designation: text(v, "designation"),
        initials: text(v, "initials"),
        method: Some("type".into()),
        signature: Some(json!("typed")),
    };
    let mut clean = rules::check_signature(&given).map_err(ApiError::invalid)?;
    allowed(&settings::read(records, org).await?, &clean.method)?;
    // The name they typed is the signature: there is no picture of it.
    clean.file_id.clear();
    let proof = Evidence::at(THERE, &clean.method, &clean.full_name);
    // Its event came again after the signature was put there, and before the request was closed.
    let there = rules::signatories_of(&target.values)
        .iter()
        .any(|s| s.signed_at.is_some() && rules::same_email(&s.email, &email));
    if !there {
        put_signature(records, org, module, &target.id, &email, &clean).await?;
    }
    answered(records, org, &request, "signed", proof.values()).await?;
    Ok(())
}

async fn refuse(
    records: &Records,
    ev: &Envelope,
    v: &Map<String, Value>,
    why: &str,
) -> ApiResult<()> {
    let data = json!({
        "id": ev.data["id"], "title": ev.data["title"], "changed": ["status"], "source": source_ref(ev),
        "values": { "request": v.get("request"), "employee": v.get("employee"), "status": "refused", "reason": why },
    });
    let mut answer = Envelope::new(REFUSED, "legal", &ev.org_id, &ev.actor, ev.hops + 1, data);
    // The same event twice is answered once.
    answer.id = format!("refused-{}", ev.id);
    snapshots::send(records, &answer).await
}
