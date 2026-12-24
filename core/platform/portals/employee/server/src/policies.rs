//! Legal's policies to read and accept, and the papers Legal asked the person to sign. Legal keeps the wording, the
//! requests and the proof; here are copies of what its events say (`_policies`, `_papers_to_sign`, `_accepted`).
//! Accepting a policy sends `employee.policy-acceptances.created`. Documents and contracts are signed in `signing`.

use crate::notices::{self, Notice};
use crate::rules::{NAME_MAX, Problems, moment, text};
use crate::signing;
use crate::store::{self, Me, clash, refuse};
use futures::TryStreamExt;
use mongodb::bson::{doc, oid::ObjectId};
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const POLICIES: &str = "legal.policies.";
const REQUESTS: &str = "legal.signature-requests.";
const ACCEPTED: &str = "legal.acceptances.";
/// Legal tells what there was before (`.snapshot`) to a portal that starts: copied, and nobody is told of it.
const BEFORE: &str = ".snapshot";
pub const EVENTS: [&str; 10] = [
    "legal.policies.created",
    "legal.policies.updated",
    "legal.policies.deleted",
    "legal.policies.snapshot",
    "legal.signature-requests.created",
    "legal.signature-requests.updated",
    "legal.signature-requests.deleted",
    "legal.signature-requests.snapshot",
    "legal.acceptances.created",
    "legal.acceptances.snapshot",
];
/// Forms for customers and partners: shown here only to whom Legal or HR asked.
const CONSENT: &str = "consent";
/// Policies Legal keeps for HR: the same.
const HR_ONLY: &str = "hr";
const GONE: &str = "Policy not found";
pub const LEFT: &str = "Your employment has ended, so you cannot sign";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    #[serde(rename = "_id")]
    key: String,
    org_id: String,
    id: String,
    title: String,
    category: String,
    revision: Option<String>,
    effective_date: Option<String>,
    content: String,
    content_hash: String,
    /// Earlier wordings that only small corrections replaced, oldest first: accepting one of them still counts.
    #[serde(default)]
    still: Vec<String>,
    /// Legal says it must be accepted.
    must: bool,
    published: bool,
    order: f64,
    /// Who Legal says can see it; blank is everyone.
    #[serde(default)]
    audience: String,
}

impl Policy {
    fn only_if_asked(&self) -> bool {
        self.category == CONSENT || self.audience == HR_ONLY
    }

    fn accepted_by(&self, a: &Accepted) -> bool {
        a.content_hash == self.content_hash || self.still.contains(&a.content_hash)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Paper {
    #[serde(rename = "_id")]
    key: String,
    org_id: String,
    pub id: String,
    pub title: String,
    /// document, contract or policy
    pub kind: String,
    /// Legal's record of it.
    paper: String,
    signer: String,
    pub status: String,
    pub message: Option<String>,
    pub sent_at: Option<String>,
    pub expires_at: Option<String>,
    pub closed_at: Option<String>,
}

impl Paper {
    pub fn waits(&self) -> bool {
        matches!(self.status.as_str(), "sent" | "opened")
    }

    /// Given only to read: there is nothing to answer.
    fn to_read(&self) -> bool {
        self.status == "to-read"
    }
}

/// One person accepted one wording of a policy.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accepted {
    #[serde(rename = "_id")]
    key: String,
    org_id: String,
    email: String,
    policy: String,
    content_hash: String,
    signed_name: Option<String>,
    accepted_at: String,
}

fn policies(records: &Records) -> Collection<Policy> {
    records.db.collection("_policies")
}
fn papers(records: &Records) -> Collection<Paper> {
    records.db.collection("_papers_to_sign")
}
fn accepted(records: &Records) -> Collection<Accepted> {
    records.db.collection("_accepted")
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let index = |keys| IndexModel::builder().keys(keys).build();
    let person = doc! { "orgId": 1, "signer": 1 };
    policies(records)
        .create_index(index(doc! { "orgId": 1 }))
        .await?;
    papers(records).create_index(index(person)).await?;
    accepted(records)
        .create_index(index(doc! { "orgId": 1, "email": 1 }))
        .await
        .map(|_| ())
}

/// Waits a policy of this category for everyone here? HR chose the categories in its settings.
async fn for_everyone(records: &Records, org: &str) -> ApiResult<Vec<String>> {
    Ok(store::work_rules(records, org).await?.staff_policies)
}

pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if ev.source != "legal" {
        return Ok(());
    }
    let before = ev.kind.ends_with(BEFORE);
    let empty = Map::new();
    let v = ev.data["values"].as_object().unwrap_or(&empty);
    let id = ev.data["id"].as_str().unwrap_or_default();
    let title = ev.data["title"].as_str().unwrap_or_default().to_owned();
    let (org, key) = (ev.org_id.clone(), format!("{}|{id}", ev.org_id));
    if ev.kind.starts_with(ACCEPTED) {
        return accepted_there(records, &org, v, before).await;
    }
    let one = doc! { "_id": &key };
    let gone = ev.kind.ends_with(".deleted");
    if gone && ev.kind.starts_with(POLICIES) {
        policies(records).delete_one(one).await?;
    } else if gone {
        papers(records).delete_one(one).await?;
        signing::closed(records, &org, id).await?;
    } else if ev.kind.starts_with(REQUESTS) {
        let kind = text(v, "kind").unwrap_or_default();
        let p = Paper {
            key,
            id: id.to_owned(),
            title,
            paper: text(v, &kind).unwrap_or_default(),
            kind,
            signer: text(v, "signerEmail").unwrap_or_default().to_lowercase(),
            status: text(v, "status").unwrap_or_default(),
            message: text(v, "message"),
            sent_at: text(v, "sentAt"),
            expires_at: text(v, "expiresAt"),
            closed_at: text(v, "closedAt"),
            org_id: org,
        };
        papers(records).replace_one(one, &p).upsert(true).await?;
        if !p.waits() && !p.to_read() && p.status != "signed" {
            signing::closed(records, &p.org_id, id).await?;
        }
        if (p.waits() || p.to_read()) && !before {
            let to = [p.signer.clone()];
            let key = format!("paper:{}", p.id);
            let title = (p.title.as_str(), p.to_read());
            tell(records, &p.org_id, &key, &to, title, ev.hops + 1).await?;
        }
    } else {
        let p = Policy {
            key,
            id: id.to_owned(),
            title,
            category: text(v, "category").unwrap_or_default(),
            revision: text(v, "revision"),
            effective_date: text(v, "effectiveDate"),
            content: text(v, "content").unwrap_or_default(),
            content_hash: text(v, "contentHash").unwrap_or_default(),
            still: text(v, "stillAccepted")
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect(),
            must: v.get("requiresAcceptance") != Some(&Value::Bool(false)),
            published: text(v, "status").as_deref() == Some("published"),
            order: v.get("sortOrder").and_then(Value::as_f64).unwrap_or(0.0),
            audience: text(v, "audience").unwrap_or_default(),
            org_id: org,
        };
        policies(records).replace_one(one, &p).upsert(true).await?;
        let all = p.published && p.must && !p.only_if_asked() && !before;
        if all
            && for_everyone(records, &p.org_id)
                .await?
                .contains(&p.category)
        {
            let profiles = store::every(records, &p.org_id, "profiles").await?;
            let here = profiles.iter().filter(|r| !store::exited(r));
            let to: Vec<String> = here.filter_map(|r| text(&r.values, "email")).collect();
            // A small correction is no news to who was told of the wording before it.
            let wording = p.still.first().unwrap_or(&p.content_hash);
            let key = format!("policy:{}:{wording}", p.id);
            tell(
                records,
                &p.org_id,
                &key,
                &to,
                (&p.title, false),
                ev.hops + 1,
            )
            .await?;
        }
    }
    Ok(())
}

async fn tell(
    records: &Records,
    org: &str,
    key: &str,
    to: &[String],
    (title, to_read): (&str, bool),
    hops: u32,
) -> ApiResult<()> {
    let mut here = Vec::new();
    for email in to {
        // Legal asks others too: customers, vendors.
        if store::profile_of(records, org, email).await?.is_some() {
            here.push(email.clone());
        }
    }
    let (subject, text) = if to_read {
        (
            format!("To read: {title}"),
            format!("You got \"{title}\" to read. There is nothing to sign."),
        )
    } else {
        (
            format!("To read and sign: {title}"),
            format!("\"{title}\" waits for you to read and sign it."),
        )
    };
    let n = Notice {
        kind: "paper",
        subject,
        text,
        link: notices::link("employee", org, "policies"),
    };
    notices::tell(records, org, key, &here, &n, hops).await
}

/// Someone who works here accepted a policy in Legal, by the link of an email.
async fn accepted_there(
    records: &Records,
    org: &str,
    v: &Map<String, Value>,
    before: bool,
) -> ApiResult<()> {
    let email = text(v, "email").unwrap_or_default();
    // Legal tells of earlier ones for members only, perhaps before HR told who works here.
    if !before && store::profile_of(records, org, &email).await?.is_none() {
        return Ok(());
    }
    let hash = text(v, "contentHash").unwrap_or_default();
    let policy = text(v, "policy").unwrap_or_default();
    keep(
        records,
        org,
        &email,
        &policy,
        &hash,
        text(v, "signedName"),
        text(v, "acceptedAt"),
    )
    .await
    .map(|_| ())
}

/// Remembers an acceptance once; the first one stands.
async fn keep(
    records: &Records,
    org: &str,
    email: &str,
    policy: &str,
    hash: &str,
    name: Option<String>,
    at: Option<String>,
) -> ApiResult<(Accepted, bool)> {
    let email = email.to_lowercase();
    let row = Accepted {
        key: format!("{org}|{email}|{policy}|{hash}"),
        org_id: org.to_owned(),
        email,
        policy: policy.to_owned(),
        content_hash: hash.to_owned(),
        signed_name: name,
        accepted_at: at.unwrap_or_else(moment),
    };
    match accepted(records).insert_one(&row).await {
        Err(e) if store::duplicate(&e) => Ok((row, false)),
        Err(e) => Err(e.into()),
        Ok(_) => Ok((row, true)),
    }
}

/// A policy with how the person stands to it.
struct Mine {
    policy: Policy,
    request: Option<Paper>,
    signed: Option<Accepted>,
    /// They accepted an older wording.
    changed: bool,
    waits: bool,
}

impl Mine {
    fn view(&self) -> Value {
        let (p, asked) = (&self.policy, self.request.as_ref());
        json!({
            "id": p.id, "title": p.title, "category": p.category, "revision": p.revision,
            "effectiveDate": p.effective_date, "waits": self.waits, "changed": self.changed,
            "message": asked.and_then(|r| r.message.clone()), "answerBy": asked.and_then(|r| r.expires_at.clone()),
            "acceptedAt": self.signed.as_ref().map(|a| a.accepted_at.clone()),
            "signedName": self.signed.as_ref().and_then(|a| a.signed_name.clone()),
        })
    }
}

async fn papers_of(me: &Me<'_>) -> ApiResult<Vec<Paper>> {
    let find = doc! { "orgId": me.org, "signer": me.email.to_lowercase() };
    let all = papers(me.records);
    let sorted = all.find(find).sort(doc! { "sentAt": -1 }).await?;
    Ok(sorted.try_collect().await?)
}

async fn policies_of(me: &Me<'_>, asked: &[Paper]) -> ApiResult<Vec<Mine>> {
    let find = doc! { "orgId": me.org, "published": true };
    let out: Vec<Policy> = policies(me.records)
        .find(find)
        .sort(doc! { "order": 1, "title": 1 })
        .await?
        .try_collect()
        .await?;
    let find = doc! { "orgId": me.org, "email": me.email.to_lowercase() };
    let signed: Vec<Accepted> = accepted(me.records).find(find).await?.try_collect().await?;
    let everyone = for_everyone(me.records, me.org).await?;
    let mine = out.into_iter().filter_map(|policy| {
        let of = || signed.iter().filter(|a| a.policy == policy.id);
        let now = of().find(|a| policy.accepted_by(a)).cloned();
        let request = asked
            .iter()
            .find(|r| r.kind == "policy" && r.paper == policy.id && r.waits())
            .cloned();
        if policy.only_if_asked() && request.is_none() && of().next().is_none() {
            return None;
        }
        let must = policy.must && !policy.only_if_asked() && everyone.contains(&policy.category);
        Some(Mine {
            changed: now.is_none() && of().next().is_some(),
            waits: now.is_none() && (must || request.is_some()),
            signed: now,
            request,
            policy,
        })
    });
    Ok(mine.collect())
}

/// Is this request answered on the policy itself?
fn is_listed(r: &Paper, all: &[Mine]) -> bool {
    r.kind == "policy" && all.iter().any(|m| m.policy.id == r.paper)
}

/// The policies, the ones that wait first, and the papers to sign.
pub async fn page(me: &Me<'_>) -> ApiResult<Value> {
    let asked = papers_of(me).await?;
    let mut all = policies_of(me, &asked).await?;
    all.sort_by_key(|m| !m.waits);
    let rest = asked.iter();
    let rest = rest.filter(|r| r.status != "cancelled" && !is_listed(r, &all));
    let texts = signing::of(me).await?;
    let row = |r: &Paper| signing::row(r, texts.get(&r.id));
    Ok(json!({
        "policies": all.iter().map(Mine::view).collect::<Vec<_>>(),
        "papers": rest.map(row).collect::<Vec<_>>(),
    }))
}

/// One paper this person was asked to sign.
pub async fn paper(me: &Me<'_>, id: &str) -> ApiResult<Paper> {
    let all = papers_of(me).await?;
    let found = all.into_iter().find(|p| p.id == id);
    found.ok_or_else(|| ApiError::not_found("Paper not found"))
}

async fn one(me: &Me<'_>, id: &str) -> ApiResult<Mine> {
    let all = policies_of(me, &papers_of(me).await?).await?;
    let found = all.into_iter().find(|m| m.policy.id == id);
    found.ok_or_else(|| ApiError::not_found(GONE))
}

/// One policy with its wording.
pub async fn read(me: &Me<'_>, id: &str) -> ApiResult<Value> {
    let m = one(me, id).await?;
    let mut out = m.view();
    out["content"] = json!(m.policy.content);
    out["contentHash"] = json!(m.policy.content_hash);
    Ok(out)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcceptInput {
    /// The wording the person read.
    pub content_hash: Option<String>,
    /// Their name, typed as a signature.
    pub signed_name: Option<String>,
}

pub async fn accept(me: &Me<'_>, id: &str, i: &AcceptInput) -> ApiResult<Value> {
    if me.profile().await?.is_some_and(|p| store::exited(&p)) {
        return Err(refuse(LEFT));
    }
    let policy = one(me, id).await?.policy;
    let mut p = Problems::default();
    let name = p.longest("signedName", i.signed_name.as_ref(), NAME_MAX);
    if name.is_none() {
        p.fail("signedName", "Type your name to sign");
    }
    p.done()?;
    if i.content_hash.as_deref().unwrap_or_default() != policy.content_hash {
        return Err(clash("The wording changed a moment ago. Read it again"));
    }
    let hash = &policy.content_hash;
    let (row, fresh) = keep(me.records, me.org, me.email, id, hash, name, None).await?;
    if fresh {
        let data = json!({
            "id": ObjectId::new().to_hex(), "title": policy.title, "source": null, "changed": [],
            "values": { "employee": row.email, "policy": id, "revision": policy.revision, "contentHash": hash,
                "signedName": row.signed_name, "acceptedAt": row.accepted_at },
        });
        store::announce(me, "employee.policy-acceptances.created", data).await?;
    }
    read(me, id).await
}

/// What waits for the person, for the home page: kind, id, title and until when.
pub async fn to_do(me: &Me<'_>) -> ApiResult<Vec<(&'static str, String, String, Option<String>)>> {
    let day = |at: &Option<String>| at.as_ref().and_then(|a| a.get(..10)).map(str::to_owned);
    let asked = papers_of(me).await?;
    let all = policies_of(me, &asked).await?;
    let texts = signing::of(me).await?;
    let answered = |r: &Paper| texts.get(&r.id).is_some_and(signing::Wording::answered);
    let mut out = Vec::new();
    for m in all.iter().filter(|m| m.waits) {
        let until = m.request.as_ref().and_then(|r| day(&r.expires_at));
        out.push(("policy", m.policy.id.clone(), m.policy.title.clone(), until));
    }
    let open = |r: &&Paper| r.waits() && !is_listed(r, &all) && !answered(r);
    for r in asked.iter().filter(open) {
        out.push(("paper", r.id.clone(), r.title.clone(), day(&r.expires_at)));
    }
    Ok(out)
}
