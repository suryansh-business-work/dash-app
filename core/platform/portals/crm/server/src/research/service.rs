//! Lead research's candidates: saving them (cleaned,
//! matched against the queue and the CRM, scored with the published model and its checks), the review queue's rows,
//! one candidate's details, its evidence, approving (claim, create the lead, carry the evidence over, score it with
//! the RESEARCH trigger) and rejecting. Candidates are `lead-research` records; their scoring (items, result,
//! sources, duplicates, keys, skipped checks) is kept beside them in `crm_candidates`.

use super::candidate::{self, Clean, Input, MAX_NOTE, MAX_PER_CALL};
use crate::Crm;
use crate::leads;
use crate::quality::engine::{self, Decision, Facts};
use crate::quality::events::{self, NewEvent, Trigger, Via};
use crate::quality::providers::Outside;
use crate::quality::{self, Score, model};
use crate::rules::{Duplicate, text};
use crate::store;
use axum::http::StatusCode;
use mongodb::bson::{self, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

pub const MODULE: &str = "lead-research";
pub const STORE: &str = "crm_candidates";

fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

fn id_of(org: &str, id: &str) -> String {
    format!("{org}:{id}")
}

fn obj(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

pub use crate::data::{lead_types, type_label};

pub(super) async fn live_leads(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    Ok(records
        .all(org, "leads", &Map::new())
        .await?
        .into_iter()
        .filter(|r| r.deleted_at.is_none())
        .collect())
}

pub async fn candidates(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    Ok(records
        .all(org, MODULE, &Map::new())
        .await?
        .into_iter()
        .filter(|r| r.deleted_at.is_none())
        .collect())
}

/// The scoring kept beside each candidate, by candidate id.
async fn sides(records: &Records, org: &str) -> ApiResult<HashMap<String, Value>> {
    use futures::TryStreamExt;
    let docs: Vec<bson::Document> = store::coll(&records.db, STORE)
        .find(doc! { "org": org })
        .await?
        .try_collect()
        .await?;
    Ok(docs
        .iter()
        .filter_map(|d| {
            Some((
                d.get_str("candidate").ok()?.to_owned(),
                store::to_json(Some(&bson::Bson::Document(d.clone()))),
            ))
        })
        .collect())
}

async fn side(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let d = store::coll(&records.db, STORE)
        .find_one(doc! { "_id": id_of(org, id) })
        .await?;
    Ok(d.map_or(Value::Null, |d| {
        store::to_json(Some(&bson::Bson::Document(d)))
    }))
}

async fn put_side(records: &Records, org: &str, id: &str, data: &Value) -> ApiResult<()> {
    let mut set = match store::to_bson(data)? {
        bson::Bson::Document(d) => d,
        _ => bson::Document::new(),
    };
    for k in ["_id", "revision", "updatedAt"] {
        set.remove(k);
    }
    set.insert("org", org);
    set.insert("candidate", id);
    set.insert("updatedAt", bson::DateTime::now());
    store::coll(&records.db, STORE)
        .update_one(
            doc! { "_id": id_of(org, id) },
            doc! { "$set": set, "$inc": { "revision": 1_i64 } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// A candidate's cleaned contents as kept (older candidates, saved before scoring was kept, are rebuilt from their
/// record).
fn clean_of(c: &RecordView, side: &Value) -> Clean {
    if let Ok(cl) = serde_json::from_value::<CleanStored>(side["clean"].clone()) {
        return cl.into();
    }
    let s = |k: &str| text(&c.values, k).unwrap_or_default();
    let mut sources = Vec::new();
    if let Some(u) = text(&c.values, "sourceUrl") {
        sources.push(candidate::Source {
            kind: "web".into(),
            url: u,
            title: String::new(),
            text: s("findings"),
        });
    }
    Clean {
        name: s("name"),
        lead_type: s("leadType"),
        company: s("company"),
        city: s("city"),
        area: s("area"),
        address: s("address"),
        category: s("category"),
        description: text(&c.values, "description").unwrap_or_else(|| s("findings")),
        phones: text(&c.values, "phone").into_iter().collect(),
        emails: text(&c.values, "email").into_iter().collect(),
        website: s("website"),
        social_profile: s("socialProfile"),
        sources,
    }
}

#[derive(serde::Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct CleanStored {
    name: String,
    lead_type: String,
    company: String,
    city: String,
    area: String,
    address: String,
    category: String,
    description: String,
    phones: Vec<String>,
    emails: Vec<String>,
    website: String,
    social_profile: String,
    sources: Vec<candidate::Source>,
}

impl From<CleanStored> for Clean {
    fn from(c: CleanStored) -> Self {
        Self {
            name: c.name,
            lead_type: c.lead_type,
            company: c.company,
            city: c.city,
            area: c.area,
            address: c.address,
            category: c.category,
            description: c.description,
            phones: c.phones,
            emails: c.emails,
            website: c.website,
            social_profile: c.social_profile,
            sources: c.sources,
        }
    }
}

/// What one scoring of a candidate found.
pub struct Evaluated {
    pub score: Score,
    pub items: Map<String, Value>,
    pub duplicates: Vec<Duplicate>,
    pub skipped: Vec<Value>,
    pub version: i64,
}

/// Scores a candidate as the lead it would be: its duplicates and email status, the checks (outside ones too with
/// `outside`), the decisions applied over the items it has.
#[allow(clippy::too_many_arguments)]
pub async fn evaluate(
    records: &Records,
    org: &str,
    c: &Clean,
    mut items: Map<String, Value>,
    decisions: &[engine::Clean],
    via: Via,
    by: &str,
    outside: Option<&Outside<'_>>,
    leads: &[RecordView],
    emails: &HashMap<String, String>,
) -> ApiResult<Evaluated> {
    let model::Model {
        config: cfg,
        version,
        ..
    } = model::current(&records.db, org, &c.lead_type).await?;
    let values = candidate::lead_values(c);
    let duplicates = candidate::duplicates(c, leads.iter().map(|l| (l.id.as_str(), &l.values)));
    let facts = Facts {
        duplicates: duplicates.clone(),
        email_status: c
            .emails
            .first()
            .and_then(|e| crate::rules::email_key(e))
            .and_then(|e| emails.get(&e).cloned()),
    };
    let checked = engine::run_checks(&cfg, &values, &facts, outside, false).await;
    engine::apply(&mut items, decisions, by, via, version);
    engine::merge(&mut items, &checked.found, version);
    let score = quality::score_lead(&cfg, &engine::statuses_of(&items)).map_err(refuse)?;
    let mut skipped: Vec<Value> = checked
        .diagnostics
        .iter()
        .map(|d| json!({ "check": d.check, "item": d.item, "reason": d.message, "code": d.code }))
        .collect();
    if outside.is_none() {
        skipped.push(json!({ "check": "external", "item": "", "reason": "The outside checks (website, maps, social) were not run.", "code": "NOT_RUN" }));
    }
    Ok(Evaluated {
        score,
        items,
        duplicates,
        skipped,
        version,
    })
}

fn record_values(
    c: &Clean,
    e: &Evaluated,
    status: &str,
    origin: &str,
    job: Option<&str>,
) -> Map<String, Value> {
    obj(json!({
        "name": c.name, "company": c.company, "leadType": c.lead_type, "city": c.city, "area": c.area,
        "address": c.address, "category": c.category, "description": c.description,
        "email": c.emails.first(), "phone": c.phones.first(), "website": c.website, "socialProfile": c.social_profile,
        "sourceUrl": c.sources.first().map(|s| s.url.clone()), "findings": c.description,
        "status": status, "origin": origin, "job": job, "score": e.score.score,
        "qualification": e.score.qualification, "classification": e.score.classification_label,
        "duplicates": e.duplicates.len(), "missingEvidence": e.score.pending_items,
    }))
    .into_iter()
    .filter(|(_, v)| !v.is_null() && v != "")
    .collect()
}

fn side_data(c: &Clean, e: &Evaluated, keys: &[String]) -> Value {
    json!({
        "clean": c, "items": e.items, "result": e.score, "sources": c.sources, "duplicates": e.duplicates,
        "keys": keys, "skipped": e.skipped, "configVersion": e.version, "tone": e.score.tone,
    })
}

/// How a save is made.
pub struct SaveOpts<'a> {
    pub origin: &'a str,
    pub job: Option<&'a str>,
    pub via: Via,
    pub outside: Option<&'a Outside<'a>>,
}

/// Saves up to 50 candidates. A candidate already queued (sharing a key with a new one) is reported and not saved;
/// one that breaks the rules or its evidence rules is refused; the rest are scored and saved as NEW, or DUPLICATE
/// when they are already in the CRM.
pub async fn save(
    records: &Records,
    org: &str,
    by: &str,
    inputs: &[Input],
    opts: &SaveOpts<'_>,
) -> ApiResult<Value> {
    if inputs.is_empty() {
        return Err(refuse("Send at least one candidate."));
    }
    if inputs.len() > MAX_PER_CALL {
        return Err(refuse(format!(
            "Send at most {MAX_PER_CALL} candidates at a time."
        )));
    }
    let types = lead_types(records, org);
    let agent = opts.origin != "manual";
    let models = model::Models::load(&records.db, org).await?;
    let leads = live_leads(records, org).await?;
    let emails = engine::email_statuses(records, org).await?;
    let queued = candidates(records, org).await?;
    let all_sides = sides(records, org).await?;
    let mut queued_keys: Vec<(String, String, Vec<String>)> = queued
        .iter()
        .filter(|q| text(&q.values, "status").as_deref() == Some("new"))
        .map(|q| {
            let s = all_sides.get(&q.id).cloned().unwrap_or(Value::Null);
            let keys = candidate::keys(&clean_of(q, &s));
            (
                q.id.clone(),
                text(&q.values, "name").unwrap_or_default(),
                keys,
            )
        })
        .collect();
    let (mut saved, mut duplicates, mut already, mut refused) = (vec![], vec![], vec![], vec![]);
    for (i, input) in inputs.iter().enumerate() {
        let c = match candidate::clean(input, i, &types, agent) {
            Ok(c) => c,
            Err(problems) => {
                refused.push(json!({ "name": input.name.trim(), "problems": problems }));
                continue;
            }
        };
        let decisions = if input.evidence.is_empty() {
            Vec::new()
        } else {
            match engine::check_decisions(
                &quality::enabled_items(&models.of(&c.lead_type).config),
                &input.evidence,
                opts.via,
            ) {
                Ok(d) => d,
                Err(problems) => {
                    refused.push(json!({ "name": c.name, "problems": problems }));
                    continue;
                }
            }
        };
        let keys = candidate::keys(&c);
        if let Some((id, name, _)) = queued_keys
            .iter()
            .find(|(_, _, k)| k.iter().any(|x| keys.contains(x)))
        {
            already.push(json!({ "name": c.name, "candidate": id, "queuedAs": name }));
            continue;
        }
        let e = evaluate(
            records,
            org,
            &c,
            Map::new(),
            &decisions,
            opts.via,
            by,
            opts.outside,
            &leads,
            &emails,
        )
        .await?;
        let status = if e.duplicates.is_empty() {
            "new"
        } else {
            "duplicate"
        };
        let values = record_values(&c, &e, status, opts.origin, opts.job);
        let rec = records
            .create(org, MODULE, &values, None, &Actor::person(by))
            .await?;
        put_side(records, org, &rec.id, &side_data(&c, &e, &keys)).await?;
        let row = json!({
            "id": rec.id, "name": c.name, "status": status, "score": e.score.score,
            "qualification": e.score.qualification, "classification": e.score.classification_label,
            "duplicates": e.duplicates.iter().map(candidate::duplicate_line).collect::<Vec<_>>(),
        });
        if status == "duplicate" {
            duplicates.push(row.clone());
        } else {
            queued_keys.push((rec.id.clone(), c.name.clone(), keys));
        }
        saved.push(row);
    }
    Ok(json!({
        "saved": saved, "duplicates": duplicates, "alreadyQueued": already, "refused": refused,
        "counts": { "saved": saved.len(), "duplicates": duplicates.len(), "alreadyQueued": already.len(), "refused": refused.len() },
    }))
}

/// One row of the review queue.
fn row(c: &RecordView, side: &Value) -> Value {
    let cl = clean_of(c, side);
    let num = |k: &str| c.values.get(k).and_then(Value::as_f64);
    json!({
        "id": c.id, "name": cl.name, "leadType": cl.lead_type, "socialProfile": cl.social_profile,
        "website": cl.website, "category": cl.category, "city": cl.city, "area": cl.area,
        "phones": cl.phones, "emails": cl.emails,
        "score": num("score"), "classification": text(&c.values, "classification").unwrap_or_default(),
        "tone": side["tone"].as_str().unwrap_or("neutral"),
        "qualification": text(&c.values, "qualification").unwrap_or_else(|| "pending-verification".into()),
        "duplicates": num("duplicates").unwrap_or(0.0), "missingEvidence": num("missingEvidence").unwrap_or(0.0),
        "origin": text(&c.values, "origin").unwrap_or_else(|| "manual".into()),
        "status": text(&c.values, "status").unwrap_or_else(|| "new".into()),
        "job": text(&c.values, "job").unwrap_or_default(), "lead": text(&c.values, "lead"),
        "createdAt": c.created_at, "createdBy": c.created_by,
    })
}

pub const ALLOW: crate::data::table::Allow = crate::data::table::Allow {
    search: &[
        "name",
        "city",
        "area",
        "socialProfile",
        "website",
        "category",
    ],
    sort: &[
        "score",
        "createdAt",
        "name",
        "city",
        "status",
        "qualification",
        "leadType",
    ],
    filter: &[
        "leadType",
        "status",
        "qualification",
        "origin",
        "job",
        "city",
        "score",
        "createdAt",
    ],
    default_sort: &[("createdAt", true)],
};

/// The review queue: search, filters, sort and paging (`{ rows, total, page, pageSize }`).
pub async fn table(
    records: &Records,
    org: &str,
    q: &crate::data::table::TableQuery,
) -> ApiResult<Value> {
    let all = sides(records, org).await?;
    let rows: Vec<Value> = candidates(records, org)
        .await?
        .iter()
        .map(|c| row(c, all.get(&c.id).unwrap_or(&Value::Null)))
        .collect();
    Ok(crate::data::table::run(rows, q, &ALLOW))
}

pub async fn get(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, MODULE, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("Candidate not found."))
}

/// Everything the candidate drawer shows.
pub async fn detail(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let c = get(records, org, id).await?;
    let s = side(records, org, id).await?;
    let cl = clean_of(&c, &s);
    let result = s["result"].clone();
    let items = s["items"].clone();
    let missing: Vec<Value> = result["criteria"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|cr| cr["items"].as_array().cloned().unwrap_or_default())
        .filter(|i| i["status"] == "pending")
        .map(|i| json!({ "key": i["key"], "name": i["name"] }))
        .collect();
    let outcome = serde_json::from_value::<ScoreView>(result.clone())
        .ok()
        .map(|v| v.line())
        .unwrap_or_else(|| "Not scored yet.".into());
    let by_name = |email: &str| email.to_owned();
    Ok(json!({
        "candidate": row(&c, &s), "facts": {
            "city": cl.city, "area": cl.area, "address": cl.address, "category": cl.category, "phones": cl.phones,
            "emails": cl.emails, "website": cl.website, "socialProfile": cl.social_profile, "description": cl.description,
            "company": cl.company,
        },
        "sources": cl.sources, "duplicates": s["duplicates"].as_array().cloned().unwrap_or_default(),
        "result": result, "evidence": items, "missing": missing, "skipped": s["skipped"].as_array().cloned().unwrap_or_default(),
        "outcome": outcome, "keys": s["keys"],
        "decision": {
            "by": text(&c.values, "decidedBy").map(|e| by_name(&e)), "at": text(&c.values, "decidedAt"),
            "note": text(&c.values, "decisionNote"), "lead": text(&c.values, "lead"),
        },
        "version": c.version,
    }))
}

/// The parts of a stored result the outcome line needs.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScoreView {
    score: f64,
    #[serde(default)]
    classification_label: String,
    qualification: String,
    #[serde(default)]
    gates: Vec<GateView>,
    #[serde(default)]
    min_qualification_score: Option<f64>,
}

#[derive(serde::Deserialize)]
struct GateView {
    name: String,
    state: String,
}

impl ScoreView {
    fn line(&self) -> String {
        let mut msg = format!(
            "Scored {}/100 ({}).",
            quality::show(self.score),
            if self.classification_label.is_empty() {
                "unrated"
            } else {
                &self.classification_label
            }
        );
        if self.qualification == "qualified" {
            msg.push_str(" Qualified: every gate passed and the score is high enough.");
            return msg;
        }
        let names = |st: &str| {
            self.gates
                .iter()
                .filter(|g| g.state == st)
                .map(|g| g.name.as_str())
                .collect::<Vec<_>>()
        };
        if !names("failed").is_empty() {
            msg.push_str(&format!(" Failed gates: {}.", names("failed").join(", ")));
        }
        if !names("pending").is_empty() {
            msg.push_str(&format!(
                " Gates still to verify: {}.",
                names("pending").join(", ")
            ));
        }
        if let Some(min) = self.min_qualification_score {
            msg.push_str(&format!(" Needs at least {}.", quality::show(min)));
        }
        msg
    }
}

/// Changes some of a candidate's values when its version is still `version` (None: the current one).
async fn patch(
    records: &Records,
    org: &str,
    c: &RecordView,
    changes: Map<String, Value>,
    by: &str,
) -> ApiResult<Option<RecordView>> {
    let mut values = c.values.clone();
    values.extend(changes);
    Ok(
        match records
            .update(org, MODULE, &c.id, &values, c.version, &Actor::person(by))
            .await?
        {
            Outcome::Done(r) => Some(r),
            Outcome::NotFound | Outcome::Conflict(_) => None,
        },
    )
}

/// What was found about a candidate.
pub(super) async fn found(records: &Records, org: &str, id: &str) -> ApiResult<Clean> {
    let c = get(records, org, id).await?;
    Ok(clean_of(&c, &side(records, org, id).await?))
}

/// A candidate whose details went into a lead: it needs no decision any more.
pub(super) async fn merged(
    records: &Records,
    org: &str,
    id: &str,
    lead: &str,
    filled: &[&str],
    by: &str,
) -> ApiResult<()> {
    let c = get(records, org, id).await?;
    let note = if filled.is_empty() {
        "The lead had every detail already.".to_owned()
    } else {
        format!("Added to the lead: {}.", filled.join(", "))
    };
    let now = store::now_iso();
    let changes = obj(
        json!({ "status": "duplicate", "lead": lead, "decidedBy": by, "decidedAt": now, "decisionNote": note }),
    );
    patch(records, org, &c, changes, by).await?;
    Ok(())
}

/// Records evidence on a candidate (the lead evidence rules) and rescores it.
pub async fn verify(
    records: &Records,
    org: &str,
    id: &str,
    decisions: &[Decision],
    via: Via,
    by: &str,
    outside: Option<&Outside<'_>>,
) -> ApiResult<Value> {
    let c = get(records, org, id).await?;
    let status = text(&c.values, "status").unwrap_or_else(|| "new".into());
    if matches!(status.as_str(), "added" | "rejected") {
        return Err(refuse(format!("Already {status}.")));
    }
    let s = side(records, org, id).await?;
    let cl = clean_of(&c, &s);
    let m = model::current(&records.db, org, &cl.lead_type).await?;
    let clean = engine::check_decisions(&quality::enabled_items(&m.config), decisions, via)
        .map_err(engine::refuse_problems)?;
    let items = s["items"].as_object().cloned().unwrap_or_default();
    let leads = live_leads(records, org).await?;
    let emails = engine::email_statuses(records, org).await?;
    let e = evaluate(
        records, org, &cl, items, &clean, via, by, outside, &leads, &emails,
    )
    .await?;
    let status = if status == "new" || status == "duplicate" {
        if e.duplicates.is_empty() {
            "new"
        } else {
            "duplicate"
        }
    } else {
        &status
    };
    let origin = text(&c.values, "origin").unwrap_or_else(|| "manual".into());
    let job = text(&c.values, "job");
    let values = record_values(&cl, &e, status, &origin, job.as_deref());
    patch(records, org, &c, values, by).await?.ok_or_else(|| {
        ApiError::new(
            StatusCode::CONFLICT,
            "Someone else changed this candidate at the same moment. Try again.",
        )
    })?;
    put_side(records, org, id, &side_data(&cl, &e, &candidate::keys(&cl))).await?;
    detail(records, org, id).await
}

/// One approval's outcome.
fn outcome(
    id: &str,
    name: &str,
    outcome: &str,
    message: impl Into<String>,
    lead: Option<&str>,
) -> Value {
    json!({ "id": id, "name": name, "outcome": outcome, "message": message.into(), "lead": lead })
}

/// Copies the candidate's own evidence (not the automatic checks') onto the new lead and notes it.
async fn carry_evidence(
    records: &Records,
    org: &str,
    lead: &str,
    candidate_id: &str,
    items: &Map<String, Value>,
    by: &str,
) -> ApiResult<Vec<String>> {
    let carried: Map<String, Value> = items
        .iter()
        .filter(|(_, v)| v.get("via").and_then(Value::as_str) != Some("system"))
        .map(|(k, v)| {
            let mut v = v.clone();
            if let Some(o) = v.as_object_mut() {
                o.insert("origin".into(), json!("research"));
                o.insert("candidate".into(), json!(candidate_id));
            }
            (k.clone(), v)
        })
        .collect();
    if carried.is_empty() {
        return Ok(Vec::new());
    }
    let coll = store::coll(&records.db, store::EVIDENCE);
    for _ in 0..3 {
        let rec = engine::load(&records.db, org, lead).await?;
        let mut all = rec.items.clone();
        all.extend(carried.clone());
        let id = format!("{org}:{lead}");
        let filter = if rec.exists {
            if rec.revision == 0 {
                doc! { "_id": &id, "$or": [{ "revision": 0_i64 }, { "revision": { "$exists": false } }] }
            } else {
                doc! { "_id": &id, "revision": rec.revision }
            }
        } else {
            doc! { "_id": &id }
        };
        let set = doc! {
            "org": org, "lead": lead, "items": store::to_bson(&Value::Object(all))?, "revision": rec.revision + 1,
            "origin": "research", "candidate": candidate_id, "updatedAt": bson::DateTime::now(),
        };
        let done = coll
            .update_one(filter, doc! { "$set": set })
            .upsert(!rec.exists)
            .await?;
        if done.matched_count == 1 || done.upserted_id.is_some() {
            let keys: Vec<String> = carried.keys().cloned().collect();
            events::append(
                &records.db,
                org,
                NewEvent {
                    kind: events::EVIDENCE,
                    lead: Some(lead.to_owned()),
                    trigger: Some(Trigger::Research.as_str()),
                    via: Via::Manual.as_str(),
                    by: by.to_owned(),
                    note: "Carried over from lead research".into(),
                    items: keys.clone(),
                    detail: json!({ "candidate": candidate_id }),
                    ..NewEvent::default()
                },
            )
            .await?;
            return Ok(keys);
        }
    }
    Err(ApiError::new(
        StatusCode::CONFLICT,
        "The new lead's evidence kept changing. Try again.",
    ))
}

/// Approves one candidate (see the module's notes); answers its outcome.
#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
pub async fn approve_one(
    crm: &Crm,
    records: &Records,
    org: &str,
    id: &str,
    allow_unqualified: bool,
    note: &str,
    by: &str,
    via: Via,
) -> ApiResult<Value> {
    let Some(c) = records
        .get(org, MODULE, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
    else {
        return Ok(outcome(id, "", "skipped", "Candidate not found.", None));
    };
    let name = text(&c.values, "name").unwrap_or_default();
    let status = text(&c.values, "status").unwrap_or_else(|| "new".into());
    if status != "new" {
        return Ok(outcome(
            id,
            &name,
            "skipped",
            format!("Already {}.", status.to_uppercase()),
            text(&c.values, "lead").as_deref(),
        ));
    }
    let s = side(records, org, id).await?;
    let cl = clean_of(&c, &s);
    let leads = live_leads(records, org).await?;
    let dups = candidate::duplicates(&cl, leads.iter().map(|l| (l.id.as_str(), &l.values)));
    if let Some(d) = dups.first() {
        let line = candidate::duplicate_line(d);
        patch(
            records,
            org,
            &c,
            obj(json!({ "status": "duplicate", "duplicates": dups.len(), "decisionNote": line })),
            by,
        )
        .await?;
        let mut data = s.clone();
        data["duplicates"] = json!(dups);
        if data.is_object() {
            put_side(records, org, id, &data).await?;
        }
        return Ok(outcome(id, &name, "duplicate", line, Some(&d.id)));
    }
    let result = if s["result"].is_object() {
        s["result"].clone()
    } else {
        // An older candidate: score it now.
        let emails = engine::email_statuses(records, org).await?;
        let e = evaluate(
            records,
            org,
            &cl,
            Map::new(),
            &[],
            via,
            by,
            None,
            &leads,
            &emails,
        )
        .await?;
        put_side(records, org, id, &side_data(&cl, &e, &candidate::keys(&cl))).await?;
        serde_json::to_value(&e.score).unwrap_or(Value::Null)
    };
    let Ok(view) = serde_json::from_value::<ScoreView>(result) else {
        return Ok(outcome(id, &name, "failed", "Not scored yet.", None));
    };
    if view.qualification != "qualified" && !allow_unqualified {
        return Ok(outcome(id, &name, "not-qualified", view.line(), None));
    }
    // Claim it: whoever changes it first wins.
    let now = store::now_iso();
    let Some(claimed) = patch(
        records,
        org,
        &c,
        obj(json!({ "status": "added", "decidedBy": by, "decidedAt": now, "decisionNote": note.trim() })),
        by,
    )
    .await?
    else {
        return Ok(outcome(id, &name, "skipped", "Someone else acted on it at the same moment.", None));
    };
    let mut lead_values = Map::new();
    for (k, v) in [
        ("name", json!(cl.name)),
        ("company", json!(cl.company)),
        ("leadType", json!(cl.lead_type)),
        ("category", json!(cl.category)),
        ("city", json!(cl.city)),
        ("area", json!(cl.area)),
        ("website", json!(cl.website)),
        ("socialProfile", json!(cl.social_profile)),
    ] {
        if v != "" {
            lead_values.insert(k.into(), v);
        }
    }
    lead_values.insert("contacts".into(), json!(candidate::contacts(&cl)));
    let mut notes = format!("Added from lead research on {}.", &now[..10]);
    if !cl.description.is_empty() {
        notes.push_str(&format!("\n{}", cl.description));
    }
    if !cl.address.is_empty() {
        notes.push_str(&format!("\nAddress: {}", cl.address));
    }
    for src in &cl.sources {
        notes.push_str(&format!("\nFound on: {}", src.url));
    }
    if !note.trim().is_empty() {
        notes.push_str(&format!("\nNote: {}", note.trim()));
    }
    lead_values.insert("notes".into(), json!(notes));
    let created = match leads::service::create(records, org, &lead_values, by).await {
        Ok(l) => l,
        Err(e) => {
            let dup = e.message.contains("already belongs")
                || e.message.contains("already in the CRM")
                || e.message.to_lowercase().contains("duplicate");
            let back = if dup { "duplicate" } else { "new" };
            patch(
                records,
                org,
                &claimed,
                obj(json!({ "status": back, "decidedBy": null, "decidedAt": null, "decisionNote": if dup { e.message.clone() } else { String::new() } })),
                by,
            )
            .await?;
            let kind = if dup { "duplicate" } else { "failed" };
            return Ok(outcome(id, &name, kind, e.message, None));
        }
    };
    let items = s["items"].as_object().cloned().unwrap_or_default();
    carry_evidence(records, org, &created.id, id, &items, by).await?;
    let outside = Outside::of(crm, records, org).await;
    let mut run = engine::Run::new(Trigger::Research, via, by);
    run.outside = Some(&outside);
    run.origin = Some("research");
    run.candidate = Some(id);
    let scored = engine::score(records, org, &created, run).await?;
    patch(
        records,
        org,
        &claimed,
        obj(json!({ "lead": created.id })),
        by,
    )
    .await?;
    Ok(json!({
        "id": id, "name": name, "outcome": "added", "message": "Added to the CRM.", "lead": created.id,
        "score": scored.score.score, "qualification": scored.score.qualification,
    }))
}

/// Approves up to 50 candidates, one by one: `{ added, total, outcomes }`.
#[allow(clippy::too_many_arguments)]
pub async fn approve(
    crm: &Crm,
    records: &Records,
    org: &str,
    ids: &[String],
    allow_unqualified: bool,
    note: &str,
    by: &str,
    via: Via,
) -> ApiResult<Value> {
    let ids = check_ids(ids, note)?;
    let mut outcomes = Vec::new();
    for id in &ids {
        outcomes.push(approve_one(crm, records, org, id, allow_unqualified, note, by, via).await?);
    }
    let added = outcomes.iter().filter(|o| o["outcome"] == "added").count();
    Ok(json!({ "added": added, "total": ids.len(), "outcomes": outcomes }))
}

fn check_ids(ids: &[String], note: &str) -> ApiResult<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for id in ids.iter().map(|i| i.trim()).filter(|i| !i.is_empty()) {
        if !out.iter().any(|x| x == id) {
            out.push(id.to_owned());
        }
    }
    if out.is_empty() {
        return Err(refuse("Pick at least one candidate."));
    }
    if out.len() > MAX_PER_CALL {
        return Err(refuse(format!(
            "Act on at most {MAX_PER_CALL} candidates at a time."
        )));
    }
    if note.trim().chars().count() > MAX_NOTE {
        return Err(refuse(format!(
            "Keep the note under {MAX_NOTE} characters."
        )));
    }
    Ok(out)
}

/// Rejects up to 50 NEW candidates: `{ rejected, outcomes }`.
pub async fn reject(
    records: &Records,
    org: &str,
    ids: &[String],
    note: &str,
    by: &str,
) -> ApiResult<Value> {
    let ids = check_ids(ids, note)?;
    let mut outcomes = Vec::new();
    for id in &ids {
        let Some(c) = records
            .get(org, MODULE, id)
            .await?
            .filter(|r| r.deleted_at.is_none())
        else {
            outcomes.push(outcome(id, "", "skipped", "Candidate not found.", None));
            continue;
        };
        let name = text(&c.values, "name").unwrap_or_default();
        let status = text(&c.values, "status").unwrap_or_else(|| "new".into());
        if status != "new" {
            outcomes.push(outcome(
                id,
                &name,
                "skipped",
                format!("Already {}.", status.to_uppercase()),
                None,
            ));
            continue;
        }
        let changes = obj(
            json!({ "status": "rejected", "decidedBy": by, "decidedAt": store::now_iso(), "decisionNote": note.trim() }),
        );
        match patch(records, org, &c, changes, by).await? {
            Some(_) => outcomes.push(outcome(id, &name, "rejected", "Rejected.", None)),
            None => outcomes.push(outcome(
                id,
                &name,
                "skipped",
                "Someone else acted on it at the same moment.",
                None,
            )),
        }
    }
    let rejected = outcomes
        .iter()
        .filter(|o| o["outcome"] == "rejected")
        .count();
    Ok(json!({ "rejected": rejected, "total": ids.len(), "outcomes": outcomes }))
}

/// The CRM leads (every lead type) and queued candidates sharing a phone, email, website or social profile.
pub async fn check_duplicates(records: &Records, org: &str, input: &Input) -> ApiResult<Value> {
    let c = Clean {
        name: input.name.trim().to_owned(),
        phones: input.phones.clone(),
        emails: input
            .emails
            .iter()
            .map(|e| e.trim().to_lowercase())
            .collect(),
        website: input.website.trim().to_owned(),
        social_profile: candidate::social_link(&input.social_profile).unwrap_or_default(),
        ..Clean::default()
    };
    let keys = candidate::keys(&c);
    if keys.is_empty() {
        return Err(refuse(
            "Give a phone, email, website or social profile to check.",
        ));
    }
    let leads = live_leads(records, org).await?;
    let found = candidate::duplicates(&c, leads.iter().map(|l| (l.id.as_str(), &l.values)));
    let all_sides = sides(records, org).await?;
    let queued: Vec<Value> = candidates(records, org)
        .await?
        .iter()
        .filter(|q| text(&q.values, "status").as_deref() == Some("new"))
        .filter(|q| {
            let k = candidate::keys(&clean_of(q, all_sides.get(&q.id).unwrap_or(&Value::Null)));
            k.iter().any(|x| keys.contains(x))
        })
        .map(|q| json!({ "id": q.id, "name": text(&q.values, "name") }))
        .collect();
    Ok(
        json!({ "keys": keys, "duplicates": found, "queued": queued, "isDuplicate": !found.is_empty() }),
    )
}
