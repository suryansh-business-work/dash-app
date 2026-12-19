//! Signing Legal's documents and contracts here. Legal sends the wording of each one to the person it asked
//! (`legal.papers-to-sign.snapshot`, kept in `_paper_texts` by the request's id); their answer goes back as
//! `employee.paper-signatures.created`. Legal decides: a signature it took closes the request, one it could not take
//! comes back with the reason. Everybody sees and answers only their own.

use crate::notices::{self, Notice};
use crate::policies::{self, Paper};
use crate::rules::{NOTE_MAX, Problems, text};
use crate::store::{self, Me, clash, refuse};
use futures::TryStreamExt;
use mongodb::bson::{self, DateTime, doc, oid::ObjectId};
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use portal_engine::values::stamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

const PAPER: &str = "legal.papers-to-sign.snapshot";
const REFUSED: &str = "legal.paper-signatures.refused";
pub const EVENTS: [&str; 2] = [PAPER, REFUSED];
const ANSWER: &str = "employee.paper-signatures";
/// Legal answers in moments. After this long the person may try again; Legal takes the same answer once.
const PATIENCE_MS: i64 = 15 * 60_000;
/// Legal's own limits.
const NAME_MAX: usize = 160;
const INITIALS_MAX: usize = 12;

/// Who signed it, or still has to.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Signature {
    name: String,
    #[serde(default)]
    designation: String,
    signed_at: Option<String>,
}

/// What the person answered, until the request is closed.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Given {
    id: String,
    /// sign or decline
    action: String,
    at: i64,
    /// Why Legal could not take it.
    refused: Option<String>,
}

impl Given {
    fn on_its_way(&self) -> bool {
        self.refused.is_none() && DateTime::now().timestamp_millis() - self.at < PATIENCE_MS
    }
}

/// The wording of one paper, for the one person who is asked.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wording {
    org_id: String,
    id: String,
    signer: String,
    signer_name: Option<String>,
    designation: Option<String>,
    number: Option<String>,
    facts: Vec<(String, String)>,
    content: String,
    fingerprint: String,
    signatures: Vec<Signature>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answer: Option<Given>,
}

impl Wording {
    /// Was it answered, and does the answer still travel?
    pub fn answered(&self) -> bool {
        self.answer.as_ref().is_some_and(Given::on_its_way)
    }
}

fn wordings(records: &Records) -> Collection<Wording> {
    records.db.collection("_paper_texts")
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let person = IndexModel::builder().keys(doc! { "orgId": 1, "signer": 1 });
    wordings(records)
        .create_index(person.build())
        .await
        .map(|_| ())
}

fn key(org: &str, id: &str) -> String {
    format!("{org}|{id}")
}

pub async fn on_event(records: &Records, ev: &Envelope, hops: u32) -> ApiResult<()> {
    // Nobody else writes contracts.
    if ev.source != "legal" {
        return Ok(());
    }
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    if ev.kind == REFUSED {
        return refused(records, ev, v, hops).await;
    }
    let paper = v.get("paper").and_then(Value::as_object).unwrap_or(&empty);
    let id = ev.data["id"].as_str().unwrap_or_default();
    let list = |k: &str| paper.get(k).cloned().unwrap_or_else(|| json!([]));
    let w = Wording {
        org_id: ev.org_id.clone(),
        id: id.to_owned(),
        signer: text(v, "signerEmail").unwrap_or_default().to_lowercase(),
        signer_name: text(v, "signerName"),
        designation: text(v, "designation"),
        number: text(paper, "number"),
        facts: serde_json::from_value(list("facts")).unwrap_or_default(),
        content: text(paper, "content").unwrap_or_default(),
        fingerprint: text(paper, "fingerprint").unwrap_or_default(),
        signatures: serde_json::from_value(list("signatures")).unwrap_or_default(),
        answer: None,
    };
    if w.signer.is_empty() || w.fingerprint.is_empty() {
        return Ok(());
    }
    let set = bson::to_document(&w).map_err(|e| ApiError::internal(&e))?;
    let one = doc! { "_id": key(&ev.org_id, id) };
    let all = wordings(records);
    all.update_one(one, doc! { "$set": set })
        .upsert(true)
        .await?;
    Ok(())
}

async fn refused(
    records: &Records,
    ev: &Envelope,
    v: &Map<String, Value>,
    hops: u32,
) -> ApiResult<()> {
    let source = ev.data["source"].as_str().unwrap_or_default();
    let Some(answer) = source.strip_prefix(&format!("{ANSWER}:")) else {
        return Ok(());
    };
    let request = text(v, "request").unwrap_or_default();
    let why = text(v, "reason").unwrap_or_else(|| "Legal could not take it".into());
    let Some(w) = wordings(records)
        .find_one_and_update(
            doc! { "_id": key(&ev.org_id, &request), "answer.id": answer },
            doc! { "$set": { "answer.refused": &why } },
        )
        .await?
    else {
        return Ok(());
    };
    let n = Notice {
        kind: "paper",
        subject: "Legal could not take your answer on a paper".into(),
        text: format!("{why}. Open the paper to answer again."),
        link: notices::link("employee", &ev.org_id, "policies"),
    };
    let told = format!("paper-refused:{answer}");
    notices::tell(records, &ev.org_id, &told, &[w.signer], &n, hops).await
}

/// The wording goes when nobody can sign it any more; what was signed stays readable.
pub async fn closed(records: &Records, org: &str, id: &str) -> ApiResult<()> {
    let one = doc! { "_id": key(org, id) };
    wordings(records).delete_one(one).await?;
    Ok(())
}

/// The wordings this person got, by the request's id.
pub async fn of(me: &Me<'_>) -> ApiResult<HashMap<String, Wording>> {
    let mine = doc! { "orgId": me.org, "signer": me.email.to_lowercase() };
    let all: Vec<Wording> = wordings(me.records).find(mine).await?.try_collect().await?;
    Ok(all.into_iter().map(|w| (w.id.clone(), w)).collect())
}

/// A paper as its signer sees it in the list.
pub fn row(p: &Paper, w: Option<&Wording>) -> Value {
    let answer = w
        .and_then(|w| w.answer.as_ref())
        .filter(|a| p.waits() && (a.refused.is_some() || a.on_its_way()));
    let answer = answer.map(|a| {
        json!({ "action": a.action, "at": stamp(DateTime::from_millis(a.at)), "refused": a.refused })
    });
    json!({ "id": p.id, "title": p.title, "kind": p.kind, "status": p.status, "message": p.message,
        "sentAt": p.sent_at, "answerBy": p.expires_at, "closedAt": p.closed_at,
        "here": w.is_some(), "answer": answer })
}

async fn mine(me: &Me<'_>, id: &str) -> ApiResult<(Paper, Wording)> {
    let p = policies::paper(me, id).await?;
    match of(me).await?.remove(id) {
        Some(w) => Ok((p, w)),
        None => Err(ApiError::not_found(
            "This paper opens with the link in Legal's email",
        )),
    }
}

/// One paper with its wording.
pub async fn read(me: &Me<'_>, id: &str) -> ApiResult<Value> {
    let (p, w) = mine(me, id).await?;
    let mut out = row(&p, Some(&w));
    let more = json!({
        "number": w.number, "facts": w.facts, "content": w.content, "fingerprint": w.fingerprint,
        "signatures": w.signatures, "signerName": w.signer_name, "designation": w.designation,
    });
    if let (Some(out), Value::Object(more)) = (out.as_object_mut(), more) {
        out.extend(more);
    }
    Ok(out)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SignInput {
    /// The wording the person read.
    pub fingerprint: Option<String>,
    /// Their name, typed as a signature.
    pub signed_name: Option<String>,
    pub designation: Option<String>,
    pub initials: Option<String>,
    /// "I have read this and agree to sign it electronically"
    pub agree: bool,
}

pub async fn sign(me: &Me<'_>, id: &str, i: &SignInput) -> ApiResult<Value> {
    let (paper, w) = open(me, id).await?;
    let mut p = Problems::default();
    let mut given = Map::new();
    for (field, value, max, missing) in [
        (
            "signedName",
            &i.signed_name,
            NAME_MAX,
            "Type your name to sign",
        ),
        (
            "designation",
            &i.designation,
            NAME_MAX,
            "Say what you are here, such as your job title",
        ),
        ("initials", &i.initials, INITIALS_MAX, "Type your initials"),
    ] {
        let value = p.longest(field, value.as_ref(), max);
        if value.is_none() {
            p.fail(field, missing);
        }
        given.insert(field.into(), json!(value));
    }
    if !i.agree {
        p.fail("agree", "Tick this to sign");
    }
    p.done()?;
    if i.fingerprint.as_deref() != Some(w.fingerprint.as_str()) {
        return Err(clash("The wording changed a moment ago. Read it again"));
    }
    given.insert("agree".into(), json!(true));
    answer(me, &paper, &w, "sign", given).await
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct DeclineInput {
    pub reason: Option<String>,
}

pub async fn decline(me: &Me<'_>, id: &str, i: &DeclineInput) -> ApiResult<Value> {
    let (paper, w) = open(me, id).await?;
    let mut p = Problems::default();
    let reason = p.longest("reason", i.reason.as_ref(), NOTE_MAX);
    if reason.is_none() {
        p.fail("reason", "Say why you do not sign it");
    }
    p.done()?;
    let given = store::set([("reason", json!(reason))]);
    answer(me, &paper, &w, "decline", given).await
}

/// A paper that this person can answer now.
async fn open(me: &Me<'_>, id: &str) -> ApiResult<(Paper, Wording)> {
    if me.profile().await?.is_some_and(|p| store::exited(&p)) {
        return Err(refuse(policies::LEFT));
    }
    let (paper, w) = mine(me, id).await?;
    if !paper.waits() {
        return Err(clash("This paper does not wait for you any more"));
    }
    Ok((paper, w))
}

async fn answer(
    me: &Me<'_>,
    paper: &Paper,
    w: &Wording,
    action: &str,
    mut values: Map<String, Value>,
) -> ApiResult<Value> {
    let now = DateTime::now().timestamp_millis();
    let id = ObjectId::new().to_hex();
    let given = doc! { "id": &id, "action": action, "at": now, "refused": null };
    // Two clicks, or two tabs: only one of them is sent.
    let free = doc! {
        "_id": key(me.org, &w.id),
        "$or": [{ "answer": { "$exists": false } }, { "answer.refused": { "$ne": null } },
            { "answer.at": { "$lte": now - PATIENCE_MS } }],
    };
    let set = doc! { "$set": { "answer": given } };
    let claimed = wordings(me.records).update_one(free, set).await?;
    if claimed.matched_count == 0 {
        return Err(clash("You answered this already. Legal confirms it soon"));
    }
    values.insert("request".into(), json!(w.id));
    values.insert("employee".into(), json!(me.email.to_lowercase()));
    values.insert("action".into(), json!(action));
    values.insert("fingerprint".into(), json!(w.fingerprint));
    let data =
        json!({ "id": id, "title": paper.title, "source": null, "changed": [], "values": values });
    store::announce(me, &format!("{ANSWER}.created"), data).await?;
    read(me, &w.id).await
}
