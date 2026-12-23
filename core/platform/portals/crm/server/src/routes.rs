//! The CRM API under `/api/o/{org}/crm/…` (behind the engine's write guard). Members of the organization use the
//! leads routes; settings and scoring models need an owner or admin.

use crate::Crm;
use crate::checks;
use crate::data::{lead_types, type_label};
use crate::quality;
use crate::rules::{self, CustomField, text};
use crate::stages;
use crate::store;
use crate::who::{Who, who};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

type Ext = Extension<Arc<Crm>>;
type Res = ApiResult<Json<Value>>;

pub fn router(ext: Arc<Crm>) -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/crm/settings/stages",
            get(get_stages).put(put_stages),
        )
        .route("/o/{org}/crm/settings/stages/all", get(get_all_stages))
        .route("/o/{org}/crm/settings/stages/share", post(post_share))
        .route(
            "/o/{org}/crm/settings/fields",
            get(get_fields).put(put_fields),
        )
        .route("/o/{org}/crm/settings/email", get(get_email).put(put_email))
        .route("/o/{org}/crm/pipeline", get(pipeline))
        .route("/o/{org}/crm/tools/verify", post(verify))
        .route("/o/{org}/crm/templates/render", post(render_template))
        .layer(Extension(ext))
}

// ---- Common ----

async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Who> {
    crate::who::manager(
        state,
        headers,
        org,
        "Only the organization's owners and admins can change CRM settings.",
    )
    .await
}

fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

fn invalid(fields: BTreeMap<String, String>) -> ApiError {
    let first = fields
        .values()
        .next()
        .cloned()
        .unwrap_or_else(|| "Check the highlighted fields.".into());
    ApiError {
        status: StatusCode::UNPROCESSABLE_ENTITY,
        message: first,
        extra: Some(("fields", json!(fields))),
    }
}

fn view(r: &RecordView) -> Value {
    r.json()
}

async fn leads_of(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    records.all(org, "leads", &Map::new()).await
}

async fn lead(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, "leads", id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("No such lead."))
}

fn obj(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

// ---- Settings: stages ----

async fn get_stages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Filters>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let kind = q.kind.unwrap_or_default();
    let mut answer = crate::leads::settings::list_stages(&state.records, &org, &kind).await?;
    answer["canManage"] = json!(w.manager);
    Ok(Json(answer))
}

/// Every stage of every pipeline, for filters over all lead types.
async fn get_all_stages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    who(&state, &headers, &org).await?;
    Ok(Json(
        crate::leads::settings::all_stages(&state.records, &org).await?,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StagesBody {
    /// The lead type whose own pipeline this is; empty for the shared one.
    #[serde(default)]
    lead_type: String,
    #[serde(default)]
    stages: Value,
    #[serde(default)]
    revision: i64,
    /// Removed stage key → the stage its leads move to.
    #[serde(default)]
    reassign: BTreeMap<String, String>,
}

impl StagesBody {
    fn save(&self) -> crate::leads::settings::StageSave<'_> {
        crate::leads::settings::StageSave {
            lead_type: &self.lead_type,
            revision: self.revision,
            reassign: &self.reassign,
        }
    }
}

async fn put_stages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<StagesBody>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let sent = stages::from_value(&body.stages)
        .ok_or_else(|| ApiError::bad_request("Send the stages as a list."))?;
    Ok(Json(
        crate::leads::settings::save_stages(&state.records, &org, &sent, &body.save(), &w.email)
            .await?,
    ))
}

/// A lead type with stages of its own goes back to the shared pipeline.
async fn post_share(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<StagesBody>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    Ok(Json(
        crate::leads::settings::share_stages(&state.records, &org, &body.save(), &w.email).await?,
    ))
}

// ---- Settings: custom fields ----

async fn get_fields(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let (fields, revision) = crate::leads::settings::fields(&state.records, &org).await?;
    let types: Vec<Value> = lead_types(&state.records, &org)
        .into_iter()
        .map(|(v, l)| json!({ "value": v, "label": l }))
        .collect();
    Ok(Json(
        json!({ "fields": fields, "revision": revision, "leadTypes": types, "canManage": w.manager }),
    ))
}

#[derive(Deserialize)]
struct FieldsBody {
    fields: Vec<CustomField>,
    #[serde(default)]
    revision: i64,
}

async fn put_fields(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<FieldsBody>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let (fields, revision) = crate::leads::settings::save_fields(
        &state.records,
        &org,
        body.fields,
        body.revision,
        &w.email,
    )
    .await?;
    Ok(Json(json!({ "fields": fields, "revision": revision })))
}

// ---- Settings: email ----

async fn get_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let (data, revision) = store::setting(&state.records.db, &org, "email").await?;
    let settings = data
        .unwrap_or_else(|| json!({ "fromName": "", "replyTo": "", "signature": "", "footer": "" }));
    Ok(Json(
        json!({ "settings": settings, "revision": revision, "variables": rules::LEAD_VARIABLES, "canManage": w.manager }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EmailSettings {
    #[serde(default)]
    from_name: String,
    #[serde(default)]
    reply_to: String,
    #[serde(default)]
    signature: String,
    #[serde(default)]
    footer: String,
    #[serde(default)]
    revision: i64,
}

async fn put_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<EmailSettings>,
) -> Res {
    let w = manager(&state, &headers, &org).await?;
    let mut errors = BTreeMap::new();
    if b.from_name.trim().chars().count() > 80 {
        errors.insert(
            "fromName".into(),
            "Keep the sender name under 80 characters".into(),
        );
    }
    if !b.reply_to.trim().is_empty() && !portal_engine::values::is_email(b.reply_to.trim()) {
        errors.insert("replyTo".into(), "Enter a valid email".into());
    }
    if b.signature.chars().count() > 2000 {
        errors.insert(
            "signature".into(),
            "Keep the signature under 2000 characters".into(),
        );
    }
    if b.footer.chars().count() > 1000 {
        errors.insert(
            "footer".into(),
            "Keep the footer under 1000 characters".into(),
        );
    }
    if !errors.is_empty() {
        return Err(invalid(errors));
    }
    let data = json!({ "fromName": b.from_name.trim(), "replyTo": b.reply_to.trim().to_lowercase(), "signature": b.signature.trim(), "footer": b.footer.trim() });
    let revision = store::save_setting(
        &state.records.db,
        &org,
        "email",
        &data,
        b.revision,
        &w.email,
    )
    .await?;
    Ok(Json(json!({ "settings": data, "revision": revision })))
}

// ---- Scoring a lead ----

/// Runs the automatic checks and records what they found as evidence (`auto: true`, never over a person's
/// decision), then scores the lead. With `crm` the checks that call out run too.
pub(crate) async fn auto_check(
    crm: Option<&Crm>,
    records: &Records,
    org: &str,
    lead: &RecordView,
    actor: &str,
) -> ApiResult<(quality::Score, RecordView)> {
    let trigger = if crm.is_some() {
        quality::events::Trigger::Recalculate
    } else {
        quality::events::Trigger::Update
    };
    let s = quality::engine::auto(crm, records, org, lead, actor, trigger).await?;
    Ok((s.score, s.lead))
}

// ---- Pipeline ----

#[derive(Deserialize, Default)]
struct Filters {
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    owner: Option<String>,
}

fn matches(l: &RecordView, f: &Filters) -> bool {
    let kind_ok = f
        .kind
        .as_deref()
        .is_none_or(|k| k.is_empty() || text(&l.values, "leadType").as_deref() == Some(k));
    let owner_ok = f.owner.as_deref().is_none_or(|o| {
        o.is_empty() || text(&l.values, "owner").is_some_and(|x| x.eq_ignore_ascii_case(o))
    });
    let q_ok = f.q.as_deref().map(str::trim).is_none_or(|q| {
        q.is_empty() || {
            let q = q.to_lowercase();
            ["name", "company", "email", "phone", "city"]
                .iter()
                .any(|k| text(&l.values, k).is_some_and(|v| v.to_lowercase().contains(&q)))
        }
    });
    kind_ok && owner_ok && q_ok
}

fn card(l: &RecordView) -> Value {
    let mut v = Map::new();
    for k in [
        "name",
        "company",
        "city",
        "owner",
        "leadType",
        "priority",
        "score",
        "classification",
        "qualification",
        "nextFollowUp",
        "pipelineStage",
    ] {
        v.insert(k.into(), l.values.get(k).cloned().unwrap_or(Value::Null));
    }
    json!({ "id": l.id, "version": l.version, "updatedAt": l.updated_at, "values": v })
}

async fn pipeline(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(f): Query<Filters>,
) -> Res {
    who(&state, &headers, &org).await?;
    let pipelines = store::pipelines_of(&state.records.db, &org).await?;
    let list = match f.kind.as_deref().unwrap_or_default() {
        "" => pipelines.merged(),
        t => pipelines.of(t).to_vec(),
    };
    let mut leads: Vec<RecordView> = leads_of(&state.records, &org)
        .await?
        .into_iter()
        .filter(|l| matches(l, &f))
        .collect();
    leads.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    let column = |pick: &dyn Fn(&str) -> bool| -> (usize, Vec<Value>) {
        let mine: Vec<&RecordView> = leads
            .iter()
            .filter(|l| pick(&text(&l.values, "pipelineStage").unwrap_or_default()))
            .collect();
        (mine.len(), mine.iter().take(100).map(|l| card(l)).collect())
    };
    let mut columns: Vec<Value> = list
        .iter()
        .map(|s| {
            let (total, items) = column(&|k| k == s.key);
            json!({ "key": s.key, "name": s.name, "tone": s.tone, "outcome": s.outcome, "targetDays": s.target_days, "total": total, "items": items })
        })
        .collect();
    let known: HashSet<String> = list.iter().map(|s| s.key.clone()).collect();
    let (total, items) = column(&|k| !known.contains(k));
    if total > 0 {
        columns.push(json!({ "key": "", "name": "Not in a stage", "tone": "neutral", "outcome": "open", "targetDays": null, "total": total, "items": items }));
    }
    // The stages a card may move to are those of its own type.
    let own: BTreeMap<&String, &Vec<stages::Stage>> =
        pipelines.own.iter().map(|(t, p)| (t, &p.stages)).collect();
    Ok(Json(
        json!({ "columns": columns, "stages": pipelines.shared.stages, "stagesByType": own, "leadTypes": lead_types(&state.records, &org).into_iter().map(|(v, l)| json!({ "value": v, "label": l })).collect::<Vec<_>>() }),
    ))
}

// ---- Tools ----

#[derive(Deserialize)]
struct VerifyBody {
    emails: Vec<String>,
    #[serde(default)]
    origin: Option<String>,
}

pub const MAX_VERIFY: usize = 200;

async fn verify(
    State(state): State<AppState>,
    Extension(crm): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<VerifyBody>,
) -> Res {
    let w = who(&state, &headers, &org).await?;
    let mut emails: Vec<String> = Vec::new();
    for e in &b.emails {
        let e = e.trim().to_lowercase();
        if !e.is_empty() && !emails.contains(&e) {
            emails.push(e);
        }
    }
    if emails.is_empty() {
        return Err(invalid(BTreeMap::from([(
            "email".into(),
            "Enter an email address".into(),
        )])));
    }
    if emails.len() > MAX_VERIFY {
        return Err(refuse(format!(
            "Check at most {MAX_VERIFY} emails at once."
        )));
    }
    let origin = if b.origin.as_deref() == Some("bulk") {
        "bulk"
    } else {
        "single"
    };
    let leads = leads_of(&state.records, &org).await?;
    let mut domains: HashMap<String, Option<bool>> = HashMap::new();
    let mut results = Vec::new();
    for e in emails {
        let facts = rules::email_facts(&e);
        let mx = if facts.valid_format {
            match domains.get(&facts.domain) {
                Some(v) => *v,
                None => {
                    let v = checks::has_mail_server(&crm, &facts.domain).await;
                    domains.insert(facts.domain.clone(), v);
                    v
                }
            }
        } else {
            Some(false)
        };
        let status = rules::email_status(&facts, mx);
        let lead = leads
            .iter()
            .find(|l| text(&l.values, "email").is_some_and(|x| x.eq_ignore_ascii_case(&e)))
            .map(|l| l.id.clone());
        let values = obj(json!({
            "email": facts.email, "status": status, "validFormat": facts.valid_format, "hasMailServer": mx,
            "disposable": facts.disposable, "roleAccount": facts.role_account, "suggestion": facts.suggestion, "origin": origin, "lead": lead,
        }));
        let saved = state
            .records
            .create(
                &org,
                "email-checks",
                &values,
                None,
                &Actor::person(&w.email),
            )
            .await?;
        results.push(view(&saved));
    }
    Ok(Json(json!({ "results": results })))
}

// ---- Templates ----

async fn sender(records: &Records, org: &str) -> ApiResult<(String, String, String)> {
    let (data, _) = store::setting(&records.db, org, "email").await?;
    let d = data
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    Ok((
        text(&d, "fromName").unwrap_or_default(),
        text(&d, "signature").unwrap_or_default(),
        text(&d, "footer").unwrap_or_default(),
    ))
}

async fn vars_for(
    records: &Records,
    org: &str,
    lead: &RecordView,
    from_name: &str,
) -> ApiResult<BTreeMap<String, String>> {
    let kind = text(&lead.values, "leadType").unwrap_or_default();
    let stage_name = store::pipelines_of(&records.db, org).await?.name(
        &kind,
        &text(&lead.values, "pipelineStage").unwrap_or_default(),
    );
    Ok(rules::lead_variables(
        &lead.values,
        &stage_name,
        &type_label(records, org, &kind),
        from_name,
    ))
}

fn with_signature(body: &str, signature: &str, footer: &str) -> String {
    let mut out = body.to_owned();
    for part in [signature, footer] {
        if !part.is_empty() && !out.contains(part) {
            out.push_str("\n\n");
            out.push_str(part);
        }
    }
    out
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenderBody {
    #[serde(default)]
    subject: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    lead_id: Option<String>,
    /// Values typed in for the preview; they win over the lead's.
    #[serde(default)]
    values: BTreeMap<String, String>,
}

async fn render_template(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<RenderBody>,
) -> Res {
    who(&state, &headers, &org).await?;
    let records = &state.records;
    let (from_name, signature, footer) = sender(records, &org).await?;
    let mut vars = BTreeMap::new();
    if let Some(id) = b.lead_id.as_deref().filter(|i| !i.is_empty()) {
        let l = lead(records, &org, id).await?;
        vars = vars_for(records, &org, &l, &from_name).await?;
    }
    vars.extend(b.values);
    let mut found = rules::placeholders(&b.subject);
    for p in rules::placeholders(&b.body) {
        if !found.contains(&p) {
            found.push(p);
        }
    }
    let unknown: Vec<&String> = found
        .iter()
        .filter(|p| !rules::LEAD_VARIABLES.contains(&p.as_str()) && !p.starts_with("custom."))
        .collect();
    Ok(Json(json!({
        "subject": rules::render(&b.subject, &vars),
        "body": with_signature(&rules::render(&b.body, &vars), &signature, &footer),
        "placeholders": found,
        "unknown": unknown,
        "variables": vars,
    })))
}
