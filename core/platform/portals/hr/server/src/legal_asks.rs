//! Papers of the Legal portal for the employees: which documents, contracts and policies there are to sign, who was
//! asked and what became of it. The wording, the signature and its proof stay with Legal. HR knows the papers from
//! Legal's events (`_legal_papers`), asks for a signature with `hr.legal-assignments.created`, takes that back with
//! `.updated` (status cancelled), and follows the answer (`_legal_asks`).

use crate::routes::desk_user;
use crate::rules::input::Check;
use crate::rules::now;
use crate::store::{self, conflict, opt, s};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures::TryStreamExt;
use mongodb::bson::{Bson, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::seal::token;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const PAPERS: &str = "_legal_papers";
const ASKS: &str = "_legal_asks";
const GROUPS: &str = "_legal_groups";
/// Papers that Legal hands out together.
const GROUP_EVENTS: &str = "legal.paper-groups.";
const SIGNING: &str = "legal.signature-requests.";
/// Someone accepted a policy on the Employee portal.
const ACCEPTED: &str = "employee.policy-acceptances.created";
/// The modules of Legal that people sign, and the kind a signature request gives them.
const SIGNED: [(&str, &str); 3] = [
    ("legal.documents.", "document"),
    ("legal.contracts.", "contract"),
    ("legal.policies.", "policy"),
];
/// Legal's word for a paper that somebody has only to read.
const TO_READ: &str = "to-read";
/// Asked and not answered yet.
const WAITING: [&str; 3] = ["asked", "sent", "opened"];
const AT_ONCE: usize = 200;
/// Who asked when Legal did it itself.
const LEGAL: &str = "Legal";

pub fn bindings() -> Vec<String> {
    let prefixes = SIGNED
        .iter()
        .map(|(p, _)| *p)
        .chain([SIGNING, GROUP_EVENTS]);
    let legal = prefixes.map(|p| format!("{p}*"));
    legal.chain([ACCEPTED.to_owned()]).collect()
}

pub fn is_ours(kind: &str) -> bool {
    kind == ACCEPTED
        || kind.starts_with(SIGNING)
        || kind.starts_with(GROUP_EVENTS)
        || SIGNED.iter().any(|(p, _)| kind.starts_with(p))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Paper {
    /// `<org>.<record id>`
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    record: String,
    /// document, contract or policy
    kind: String,
    title: String,
    /// It can be signed: not retired, ended or deleted.
    open: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Group {
    /// `<org>.<record id>`
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    record: String,
    name: String,
    /// The papers, by their id in Legal.
    papers: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Ask {
    /// Our own id, or Legal's for a request that was made there.
    #[serde(rename = "_id")]
    id: String,
    org_id: String,
    email: String,
    paper: String,
    kind: String,
    title: String,
    /// asked, then what Legal says: sent, opened, signed, declined, cancelled or expired.
    status: String,
    by: String,
    at: String,
    closed_at: String,
    reason: String,
    /// Only to read: nobody signs it.
    read_only: bool,
}

fn papers(records: &Records) -> Collection<Paper> {
    records.db.collection(PAPERS)
}
fn groups(records: &Records) -> Collection<Group> {
    records.db.collection(GROUPS)
}
fn asks(records: &Records) -> Collection<Ask> {
    records.db.collection(ASKS)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), mongodb::error::Error> {
    let of_org = IndexModel::builder().keys(doc! { "orgId": 1 }).build();
    papers(records).create_index(of_org.clone()).await?;
    groups(records).create_index(of_org).await?;
    let of_person = IndexModel::builder()
        .keys(doc! { "orgId": 1, "email": 1 })
        .build();
    asks(records).create_index(of_person).await.map(|_| ())
}

pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let id = ev.data["id"].as_str().unwrap_or_default();
    let v = ev.data["values"].as_object().cloned().unwrap_or_default();
    if ev.kind == ACCEPTED && ev.source == "employee" {
        let (email, paper) = (s(&v, "employee").to_lowercase(), s(&v, "policy"));
        let open = doc! { "orgId": &ev.org_id, "email": email, "paper": paper, "status": { "$in": WAITING.to_vec() } };
        let set = doc! { "$set": { "status": "signed", "closedAt": s(&v, "acceptedAt") } };
        asks(records).update_many(open, set).await?;
        return Ok(());
    }
    if id.is_empty() || ev.source != "legal" {
        return Ok(());
    }
    let title = ev.data["title"].as_str().unwrap_or_default();
    if ev.kind.starts_with(SIGNING) {
        return signed(records, ev, id, title, &v).await;
    }
    if ev.kind.starts_with(GROUP_EVENTS) {
        return grouped(records, ev, id, title, &v).await;
    }
    let Some((_, kind)) = SIGNED.iter().find(|(p, _)| ev.kind.starts_with(p)) else {
        return Ok(());
    };
    let status = s(&v, "status");
    let ended = matches!(status, "retired" | "archived" | "terminated" | "expired");
    let off = v.get("active") == Some(&Value::Bool(false));
    let paper = Paper {
        id: format!("{}.{id}", ev.org_id),
        org_id: ev.org_id.clone(),
        record: id.to_owned(),
        kind: (*kind).to_owned(),
        title: title.to_owned(),
        open: !ended && !off && !ev.kind.ends_with(".deleted"),
    };
    papers(records)
        .replace_one(doc! { "_id": &paper.id }, &paper)
        .upsert(true)
        .await?;
    Ok(())
}

/// A group of papers was saved or deleted in Legal.
async fn grouped(
    records: &Records,
    ev: &Envelope,
    id: &str,
    name: &str,
    v: &Map<String, Value>,
) -> ApiResult<()> {
    let key = format!("{}.{id}", ev.org_id);
    let one = doc! { "_id": &key };
    if ev.kind.ends_with(".deleted") {
        groups(records).delete_one(one).await?;
        return Ok(());
    }
    let all = v.get("papers").and_then(Value::as_array);
    let each = all.into_iter().flatten().filter_map(Value::as_str);
    let group = Group {
        id: key,
        org_id: ev.org_id.clone(),
        record: id.to_owned(),
        name: name.to_owned(),
        papers: each.map(str::to_owned).collect(),
    };
    groups(records)
        .replace_one(one, &group)
        .upsert(true)
        .await?;
    Ok(())
}

/// A signature request changed: it answers one of ours, or Legal made it itself.
async fn signed(
    records: &Records,
    ev: &Envelope,
    id: &str,
    title: &str,
    v: &Map<String, Value>,
) -> ApiResult<()> {
    let (email, kind, org) = (s(v, "signerEmail").to_lowercase(), s(v, "kind"), &ev.org_id);
    let paper = s(v, kind);
    if email.is_empty() || paper.is_empty() {
        return Ok(());
    }
    let status = if ev.kind.ends_with(".deleted") {
        "cancelled"
    } else {
        s(v, "status")
    };
    let set = doc! { "$set": { "legalId": id, "status": status, "closedAt": s(v, "closedAt"),
    "reason": s(v, "declineReason") } };
    // Our question when Legal names it, or Legal's own id once we know it, else what we asked about this paper.
    let source = ev.data["source"].as_str().unwrap_or_default();
    let ours = source.strip_prefix("hr.legal-assignments:").unwrap_or(id);
    let by_id = doc! { "orgId": org, "$or": [{ "_id": id }, { "_id": ours }, { "legalId": id }] };
    // Accepted on the Employee portal before Legal sent it or heard of that.
    let mut done = by_id.clone();
    done.insert("status", "signed");
    if WAITING.contains(&status) && asks(records).find_one(done).await?.is_some() {
        return Ok(());
    }
    let by_paper = doc! { "orgId": org, "email": &email, "paper": paper, "status": "asked" };
    for find in [by_id, by_paper] {
        let known = asks(records).update_one(find, set.clone()).await?;
        if known.matched_count > 0 {
            return Ok(());
        }
    }
    let made = Ask {
        id: id.to_owned(),
        org_id: org.clone(),
        email,
        paper: paper.to_owned(),
        kind: kind.to_owned(),
        title: title.to_owned(),
        status: status.to_owned(),
        by: LEGAL.into(),
        at: opt(v, "sentAt").map_or_else(now, str::to_owned),
        closed_at: s(v, "closedAt").to_owned(),
        reason: s(v, "declineReason").to_owned(),
        read_only: status == TO_READ,
    };
    asks(records)
        .replace_one(doc! { "_id": id, "orgId": org }, &made)
        .upsert(true)
        .await?;
    Ok(())
}

/// The papers people can sign, and with `email` what one person was asked.
pub async fn read_all(records: &Records, org: &str, email: Option<&str>) -> ApiResult<Value> {
    let all: Vec<Paper> = papers(records)
        .find(doc! { "orgId": org, "open": true })
        .sort(doc! { "title": 1 })
        .await?
        .try_collect()
        .await?;
    let row = |p: &Paper| json!({ "id": p.record, "kind": p.kind, "title": p.title });
    let kept: Vec<Group> = groups(records)
        .find(doc! { "orgId": org })
        .sort(doc! { "name": 1 })
        .await?
        .try_collect()
        .await?;
    // Only what can still be signed; a group without any is not offered.
    let here = |g: &Group| -> Vec<String> {
        let open = |id: &&String| all.iter().any(|p| p.record == **id);
        g.papers.iter().filter(open).cloned().collect()
    };
    let offered: Vec<Value> = kept
        .iter()
        .filter(|g| !here(g).is_empty())
        .map(|g| json!({ "id": g.record, "name": g.name, "papers": here(g) }))
        .collect();
    let mut out = json!({ "papers": all.iter().map(row).collect::<Vec<_>>(), "groups": offered });
    if let Some(email) = email {
        let asked: Vec<Ask> = asks(records)
            .find(doc! { "orgId": org, "email": email.to_lowercase() })
            .sort(doc! { "at": -1 })
            .limit(100)
            .await?
            .try_collect()
            .await?;
        let row = |a: &Ask| {
            json!({ "id": a.id, "paper": a.paper, "kind": a.kind, "title": a.title, "status": a.status,
                "ours": a.by != LEGAL, "by": a.by, "at": a.at, "closedAt": a.closed_at, "reason": a.reason, "readOnly": a.read_only })
        };
        out["asked"] = asked.iter().map(row).collect();
    }
    Ok(out)
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct AssignInput {
    /// Employee record ids.
    pub employees: Vec<String>,
    /// Papers of Legal, by their id there.
    pub papers: Vec<String>,
    pub message: String,
    /// They get documents and contracts only to read; nobody signs, and HR can take it back later.
    pub read_only: bool,
}

/// The ones that are still open: to read ones stay so until they are taken back.
fn open_ones() -> Vec<&'static str> {
    WAITING.into_iter().chain([TO_READ]).collect()
}

/// Asks Legal to have these people sign these papers, or only read them. Who was asked and has not answered is not asked again.
pub async fn assign(
    records: &Records,
    org: &str,
    actor: &Actor,
    i: &AssignInput,
) -> ApiResult<Value> {
    let mut c = Check::default();
    if i.employees.is_empty() {
        c.fail("employees", "Choose at least one person");
    }
    if i.papers.is_empty() {
        c.fail("papers", "Choose at least one paper");
    }
    if i.employees.len() * i.papers.len() > AT_ONCE {
        c.fail("employees", "At most 200 requests at once");
    }
    c.max("message", &i.message, 1000);
    c.done()?;
    let find = doc! { "orgId": org, "open": true, "record": { "$in": &i.papers } };
    let chosen: Vec<Paper> = papers(records).find(find).await?.try_collect().await?;
    let mut people: Vec<RecordView> = records.all(org, "employees", &Map::new()).await?;
    people.retain(|p| i.employees.contains(&p.id) && s(&p.values, "status") != "exited");
    if chosen.len() != i.papers.len() || people.len() != i.employees.len() {
        return Err(conflict(
            "Something you chose is no longer there. Reload and try again.",
        ));
    }
    if i.read_only && chosen.iter().any(|p| p.kind == "policy") {
        let mut c = Check::default();
        c.fail(
            "papers",
            "A policy is accepted, not only read. Leave it out",
        );
        c.done()?;
    }
    let (mut asked, mut waiting) = (0, 0);
    for p in &people {
        for paper in &chosen {
            let email = s(&p.values, "email").to_lowercase();
            let open = doc! { "orgId": org, "email": &email, "paper": &paper.record,
            "status": { "$in": open_ones() }, "readOnly": if i.read_only { Bson::from(true) } else { doc! { "$ne": true }.into() } };
            if asks(records).count_documents(open).await? > 0 {
                waiting += 1;
                continue;
            }
            let a = Ask {
                id: token(12),
                org_id: org.to_owned(),
                email,
                paper: paper.record.clone(),
                kind: paper.kind.clone(),
                title: paper.title.clone(),
                status: "asked".into(),
                by: actor.email.clone(),
                at: now(),
                read_only: i.read_only,
                ..Ask::default()
            };
            asks(records).insert_one(&a).await?;
            let data = json!({
                "id": a.id, "title": a.title, "source": null, "changed": [],
                "values": { "kind": a.kind, "paper": a.paper, "signerName": s(&p.values, "name"),
                    "signerEmail": a.email, "designation": opt(&p.values, "jobTitle"), "message": i.message.trim(),
                    "readOnly": a.read_only },
            });
            store::tell(records, org, "hr.legal-assignments.created", data, actor).await?;
            asked += 1;
        }
    }
    Ok(json!({ "asked": asked, "waiting": waiting }))
}

/// Takes back one of our own requests that is not answered yet. Legal tells the person.
pub async fn take_back(records: &Records, org: &str, actor: &Actor, id: &str) -> ApiResult<()> {
    let one = doc! { "orgId": org, "_id": id };
    let found = asks(records).find_one(one.clone()).await?;
    let a = found.ok_or_else(|| ApiError::not_found("Request not found"))?;
    if a.by == LEGAL {
        return Err(conflict("Legal asked for this. Only Legal takes it back"));
    }
    let mut open = one;
    open.insert("status", doc! { "$in": open_ones() });
    let set = doc! { "$set": { "status": "cancelled", "closedAt": now() } };
    if asks(records).update_one(open, set).await?.matched_count == 0 {
        return Err(conflict("It is answered or closed already"));
    }
    let data = json!({
        "id": a.id, "title": a.title, "source": null, "changed": ["status"],
        "values": { "kind": a.kind, "paper": a.paper, "signerEmail": a.email, "status": "cancelled" },
    });
    store::tell(records, org, "hr.legal-assignments.updated", data, actor).await
}

// ---- routes ----

pub async fn list(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    read_all(&st.records, &org, None).await.map(Json)
}

pub async fn of_person(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    desk_user(&st, &headers, &org).await?;
    let emp = store::employee(&st.records, &org, &id).await?;
    let email = s(&emp.values, "email");
    read_all(&st.records, &org, Some(email)).await.map(Json)
}

pub async fn send(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(i): Json<AssignInput>,
) -> ApiResult<Response> {
    let actor = desk_user(&st, &headers, &org).await?;
    let out = assign(&st.records, &org, &actor, &i).await?;
    Ok((StatusCode::CREATED, Json(out)).into_response())
}

pub async fn withdraw(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    take_back(&st.records, &org, &actor, &id).await?;
    Ok(Json(json!({ "withdrawn": true })))
}
