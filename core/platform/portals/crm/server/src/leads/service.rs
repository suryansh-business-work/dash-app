//! Writing and reading leads: what the lead routes and the MCP lead tools share. Every write checks the lead form's
//! rules (`model`), the dynamic fields, the assignee (a colleague in the staff directory), the forward-only status
//! and duplicates across every lead, keeps the primary contact copied, resets the map point when the location
//! changes, records stage moves in the history and refreshes the quality score.

use crate::data::options;
use crate::leads::model::{self, Choices, Errors, LeadInput};
use crate::leads::table::{self, Query, Row};
use crate::leads::{form, people, places, settings};
use crate::rules::{self, text};
use crate::stages::{self, Pipelines, Stage};
use crate::store;
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::geo::GeoPoint;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const MODULE: &str = "leads";

/// 422 with the field errors; the message is the first one.
pub fn invalid(errors: Errors) -> ApiError {
    let first = errors
        .values()
        .next()
        .cloned()
        .unwrap_or_else(|| "Check the highlighted fields.".into());
    ApiError {
        status: StatusCode::UNPROCESSABLE_ENTITY,
        message: first,
        extra: Some(("fields", json!(errors))),
    }
}

fn options_of(records: &Records, org: &str, field: &str) -> Vec<String> {
    labelled(records, org, field)
        .into_iter()
        .map(|(v, _)| v)
        .collect()
}

/// `(value, label)` of a leads select field, as the organization has it (hidden choices included).
pub fn labelled(records: &Records, org: &str, field: &str) -> Vec<(String, String)> {
    records.choices(org, MODULE, field)
}

pub fn choices(records: &Records, org: &str, stage_list: &[Stage]) -> Choices {
    Choices {
        lead_types: options_of(records, org, "leadType"),
        priorities: options_of(records, org, "priority"),
        sources: options_of(records, org, "leadSource"),
        platforms: options_of(records, org, "platform"),
        lost_reasons: options_of(records, org, "lostReason"),
        stages: stage_list.iter().map(|s| s.key.clone()).collect(),
    }
}

/// A live lead of the organization, or 404.
/// The organization's leads, newest first, up to `limit` (`records.all` stops at 5000; the reports and the audience
/// read up to 50,000 and say when there were more).
pub async fn every_lead(records: &Records, org: &str, limit: usize) -> ApiResult<Vec<RecordView>> {
    let docs: Vec<Document> = records
        .coll(MODULE)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null })
        .sort(doc! { "createdAt": -1, "_id": 1 })
        .limit(i64::try_from(limit).unwrap_or(i64::MAX))
        .await?
        .try_collect()
        .await?;
    Ok(docs.iter().map(RecordView::from_doc).collect())
}

pub async fn lead(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, MODULE, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("Lead not found."))
}

fn parse_input(raw: &Map<String, Value>) -> ApiResult<LeadInput> {
    serde_json::from_value(Value::Object(raw.clone()))
        .map_err(|e| ApiError::bad_request(format!("Check the lead's values: {e}")))
}

/// Checks a whole lead and answers the values to store. `current` is the lead being changed (None on create).
async fn prepare(
    records: &Records,
    org: &str,
    input: &LeadInput,
    current: Option<&RecordView>,
    stage_list: &[Stage],
) -> ApiResult<(LeadInput, Map<String, Value>)> {
    let mut errors = Errors::new();
    let checked = model::check(input, &choices(records, org, stage_list));
    let (fields, _) = settings::fields(records, org).await?;
    let custom = match rules::check_custom(
        &fields,
        Some(input.lead_type.trim()).filter(|t| !t.is_empty()),
        &input.custom_values,
        &current.map_or_else(Map::new, |c| rules::custom_values(&c.values)),
    ) {
        Ok(c) => c,
        Err(e) => {
            errors.extend(e.into_iter().map(|(k, v)| (format!("custom.{k}"), v)));
            Map::new()
        }
    };
    let mut checked = match checked {
        Ok(c) => c,
        Err(e) => {
            errors.extend(e);
            input.clone()
        }
    };
    let had_assignee = current.and_then(|c| text(&c.values, "assignee"));
    if !checked.assignee.is_empty() && !errors.contains_key("assignee") {
        match records.staff().get(org, &checked.assignee).await? {
            Some(s) => checked.owner = s.name,
            None => {
                errors.insert("assignee".into(), "Pick a member of the CRM team".into());
            }
        }
    } else if checked.assignee.is_empty() && had_assignee.is_some() {
        checked.owner = String::new();
    }
    if let Some(cur) = current {
        let from = text(&cur.values, "pipelineStage").unwrap_or_default();
        if let Err(issue) = stages::check_forward(stage_list, &from, &checked.pipeline_stage) {
            errors.insert("pipelineStage".into(), issue.message);
        }
    }
    if !errors.is_empty() {
        return Err(invalid(errors));
    }
    let status = stages::status_for(stage_list, &checked.pipeline_stage);
    let mut values = current.map(|c| c.values.clone()).unwrap_or_default();
    values.extend(model::to_values(&checked, &custom, status));
    Ok((checked, values))
}

/// Field errors for the duplicates of `values` among the other leads (only those whose key is in `only`, when given).
async fn refuse_duplicates(
    records: &Records,
    org: &str,
    checked: &LeadInput,
    values: &Map<String, Value>,
    exclude: Option<&str>,
    only: Option<&HashSet<(String, String)>>,
) -> ApiResult<()> {
    let all = records.all(org, MODULE, &Map::new()).await?;
    let dups: Vec<rules::Duplicate> = rules::duplicates(
        values,
        all.iter().map(|r| (r.id.as_str(), &r.values)),
        exclude,
    )
    .into_iter()
    .filter(|d| only.is_none_or(|o| o.contains(&(d.matched.clone(), d.value.clone()))))
    .collect();
    if dups.is_empty() {
        return Ok(());
    }
    let mut errors = Errors::new();
    for d in &dups {
        errors
            .entry(model::duplicate_field(
                &checked.contacts,
                &d.matched,
                &d.value,
            ))
            .or_insert_with(|| rules::duplicate_message(d));
    }
    Err(invalid(errors))
}

/// Puts the lead on the map from its map link, else its city; removes the point when neither is known.
pub async fn place(records: &Records, org: &str, l: &RecordView) -> ApiResult<()> {
    let (list, revision) = store::locations_of(records, org).await?;
    place_with(records, org, l, &list, revision).await?;
    Ok(())
}

/// What places a lead now: its map link, city and area, and the location list's revision.
fn place_mark(l: &RecordView, revision: i64) -> String {
    let t = |k: &str| text(&l.values, k).unwrap_or_default();
    format!(
        "{}#{revision}",
        places::place_key(&t("mapLink"), &t("city"), &t("area"))
    )
}

/// Places one lead from the location list (pin, else area, else city; removed when none is known), and marks it
/// placed. Answers the precision, None when it cannot be placed.
pub async fn place_with(
    records: &Records,
    org: &str,
    l: &RecordView,
    list: &[places::Location],
    revision: i64,
) -> ApiResult<Option<String>> {
    let t = |k: &str| text(&l.values, k).unwrap_or_default();
    let point = places::place_of(list, &t("mapLink"), &t("city"), &t("area"));
    records.geo().set(org, MODULE, &l.id, point).await?;
    let precision = point.and_then(|p| {
        serde_json::to_value(p.precision)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
    });
    store::coll(&records.db, store::GEO_CHECKED)
        .update_one(
            doc! { "_id": format!("{org}:{}", l.id) },
            doc! { "$set": { "org": org, "lead": &l.id, "key": place_mark(l, revision), "precision": precision.clone().map_or(Bson::Null, Bson::String), "at": store::now_ms() } },
        )
        .upsert(true)
        .await?;
    Ok(precision)
}

/// Places up to `limit` leads never placed, or whose map link, city or area (or the
/// location list) changed since. A lead that cannot be placed is still marked, so it is not retried on every
/// search. Answers how many leads were looked at.
pub async fn place_unplaced(records: &Records, org: &str, limit: usize) -> ApiResult<usize> {
    let (list, revision) = store::locations_of(records, org).await?;
    let marks: HashMap<String, String> = store::coll(&records.db, store::GEO_CHECKED)
        .find(doc! { "org": org })
        .await?
        .try_collect::<Vec<Document>>()
        .await?
        .iter()
        .filter_map(|d| {
            Some((
                d.get_str("lead").ok()?.to_owned(),
                d.get_str("key").ok()?.to_owned(),
            ))
        })
        .collect();
    let mut looked = 0;
    for l in every_lead(records, org, 50_000).await? {
        if looked >= limit {
            break;
        }
        if marks.get(&l.id) == Some(&place_mark(&l, revision)) {
            continue;
        }
        place_with(records, org, &l, &list, revision).await?;
        looked += 1;
    }
    Ok(looked)
}

async fn rescore(
    records: &Records,
    org: &str,
    l: &RecordView,
    actor: &str,
) -> ApiResult<RecordView> {
    let (_, saved) = crate::routes::auto_check(None, records, org, l, actor).await?;
    Ok(saved)
}

/// Creates a lead: status from the pipeline's first stage when none is given, priority Medium and type Business by
/// default, duplicates across every lead refused, then placed, recorded in the history and scored.
pub async fn create(
    records: &Records,
    org: &str,
    raw: &Map<String, Value>,
    actor: &str,
) -> ApiResult<RecordView> {
    let mut input = parse_input(raw)?;
    if input.priority.trim().is_empty() {
        input.priority = "medium".into();
    }
    if input.lead_type.trim().is_empty() {
        input.lead_type = crate::data::default_lead_type(records, org);
    }
    let pipelines = store::pipelines_of(&records.db, org).await?;
    let stage_list = pipelines.of(input.lead_type.trim());
    if input.pipeline_stage.trim().is_empty()
        && let Some(first) = stage_list.first()
    {
        input.pipeline_stage = first.key.clone();
    }
    if input.contacts.is_empty() && !raw.contains_key("contacts") {
        input.contacts.push(model::Contact::default());
    }
    let (checked, values) = prepare(records, org, &input, None, stage_list).await?;
    refuse_duplicates(records, org, &checked, &values, None, None).await?;
    let saved = records
        .create(org, MODULE, &values, None, &Actor::person(actor))
        .await?;
    store::add_history(
        &records.db,
        org,
        &saved.id,
        "",
        &checked.pipeline_stage,
        actor,
    )
    .await?;
    place(records, org, &saved).await?;
    rescore(records, org, &saved, actor).await
}

fn conflict(current: &RecordView) -> ApiError {
    ApiError::conflict(current.json())
}

/// Changes a lead: `patch` holds the form values to change (the rest stay). Version-checked when `version` is
/// given; forward-only status; only values the lead did not have before are checked for duplicates.
pub async fn update(
    records: &Records,
    org: &str,
    id: &str,
    patch: &Map<String, Value>,
    version: Option<i64>,
    actor: &str,
) -> ApiResult<RecordView> {
    let current = lead(records, org, id).await?;
    if version.is_some_and(|v| v != current.version) {
        return Err(conflict(&current));
    }
    let mut input =
        model::merge(&model::input_of(&current.values), patch).map_err(ApiError::bad_request)?;
    let pipelines = store::pipelines_of(&records.db, org).await?;
    let stage_list = pipelines.of(input.lead_type.trim());
    let was = text(&current.values, "leadType").unwrap_or_default();
    if was != input.lead_type.trim() && !patch.contains_key("pipelineStage") {
        input.pipeline_stage =
            stages::carry_over(pipelines.of(&was), stage_list, &input.pipeline_stage);
    }
    let (checked, values) = prepare(records, org, &input, Some(&current), stage_list).await?;
    let before: HashSet<(String, String)> =
        rules::identity_keys(&current.values).into_iter().collect();
    let added: HashSet<(String, String)> = rules::identity_keys(&values)
        .into_iter()
        .filter(|k| !before.contains(k))
        .collect();
    if !added.is_empty() {
        refuse_duplicates(records, org, &checked, &values, Some(id), Some(&added)).await?;
    }
    let saved = match records
        .update(
            org,
            MODULE,
            id,
            &values,
            current.version,
            &Actor::person(actor),
        )
        .await?
    {
        Outcome::Done(r) => r,
        Outcome::NotFound => return Err(ApiError::not_found("Lead not found.")),
        Outcome::Conflict(r) => return Err(conflict(&r)),
    };
    let from = text(&current.values, "pipelineStage").unwrap_or_default();
    if from != checked.pipeline_stage {
        store::add_history(&records.db, org, id, &from, &checked.pipeline_stage, actor).await?;
    }
    let moved = ["city", "area", "mapLink"]
        .iter()
        .any(|k| current.values.get(*k) != saved.values.get(*k));
    if moved {
        place(records, org, &saved).await?;
    }
    rescore(records, org, &saved, actor).await
}

/// Deletes a lead (soft, so it can be restored) and its quality data.
pub async fn delete(
    records: &Records,
    org: &str,
    id: &str,
    version: Option<i64>,
    actor: &str,
) -> ApiResult<()> {
    match records
        .set_deleted(org, MODULE, id, true, version, &Actor::person(actor))
        .await?
    {
        Outcome::Done(_) => {}
        Outcome::NotFound => return Err(ApiError::not_found("Lead not found.")),
        Outcome::Conflict(r) => return Err(conflict(&r)),
    }
    store::coll(&records.db, store::EVIDENCE)
        .delete_one(doc! { "_id": format!("{org}:{id}") })
        .await?;
    // The lead's images, website pages, Ask AI conversations, email drafts, survey entries, AI tags and list places go with it.
    crate::leads::media::forget(records, org, id).await?;
    crate::leads::website::forget(records, org, id).await?;
    crate::leads::ai::forget(records, org, id).await?;
    crate::leads::cold::forget(records, org, id).await?;
    crate::leads::chats::forget(records, org, id).await?;
    crate::leads::surveys::forget(records, org, id).await?;
    crate::leads::audience::forget(records, org, id).await?;
    crate::leads::meetings::forget(records, org, id).await?;
    crate::leads::people::forget(records, org, id).await?;
    Ok(())
}

/// A lead's status and the stages it may move to (forward only).
pub async fn status(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let l = lead(records, org, id).await?;
    let pipelines = store::pipelines_of(&records.db, org).await?;
    let from = text(&l.values, "pipelineStage").unwrap_or_default();
    Ok(status_view(&l, &from, stages_for(&pipelines, &l)))
}

/// The stages of the lead's own type.
pub fn stages_for<'a>(pipelines: &'a Pipelines, l: &RecordView) -> &'a [Stage] {
    pipelines.of(&text(&l.values, "leadType").unwrap_or_default())
}

fn status_view(l: &RecordView, from: &str, stage_list: &[Stage]) -> Value {
    let allowed = stages::allowed(stage_list, from);
    json!({
        "id": l.id,
        "version": l.version,
        "pipelineStage": from,
        "stages": stage_list.iter().zip(allowed).map(|(s, ok)| json!({
            "key": s.key, "name": s.name, "outcome": s.outcome, "tone": s.tone, "allowed": ok,
        })).collect::<Vec<_>>(),
    })
}

/// Moves one lead to a later stage. The lost reason is kept when the stage is a lost one.
pub async fn set_status(
    records: &Records,
    org: &str,
    id: &str,
    stage: &str,
    version: Option<i64>,
    lost_reason: Option<&str>,
    actor: &str,
) -> ApiResult<(RecordView, Value)> {
    let stage = stage.trim();
    if stage.is_empty() {
        return Err(invalid(Errors::from([(
            "pipelineStage".to_owned(),
            "Pick the stage to move the lead to.".to_owned(),
        )])));
    }
    let pipelines = store::pipelines_of(&records.db, org).await?;
    let current = lead(records, org, id).await?;
    let stage_list = stages_for(&pipelines, &current);
    let Some(target) = stage_list.iter().find(|s| s.key == stage) else {
        return Err(invalid(Errors::from([(
            "pipelineStage".to_owned(),
            "Pick one of the pipeline's stages.".to_owned(),
        )])));
    };
    let mut patch = Map::new();
    patch.insert("pipelineStage".into(), json!(target.key));
    if target.outcome == "lost"
        && let Some(r) = lost_reason.filter(|r| !r.trim().is_empty())
    {
        patch.insert("lostReason".into(), json!(r));
    }
    let saved = update(records, org, id, &patch, version, actor).await?;
    let view = status_view(&saved, &target.key, stage_list);
    Ok((saved, view))
}

/// Every located lead's point: id → (lat, lng, precision).
pub(crate) async fn points(
    records: &Records,
    org: &str,
) -> ApiResult<HashMap<String, (f64, f64, String)>> {
    let docs: Vec<Document> = records
        .coll(MODULE)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "geo": { "$exists": true } })
        .projection(doc! { "geo": 1, "geoPrecision": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(docs
        .iter()
        .filter_map(|d| {
            let c = d.get_document("geo").ok()?.get_array("coordinates").ok()?;
            let lng = match c.first()? {
                Bson::Double(n) => *n,
                _ => return None,
            };
            let lat = match c.get(1)? {
                Bson::Double(n) => *n,
                _ => return None,
            };
            Some((
                d.get_str("_id").ok()?.to_owned(),
                (
                    lat,
                    lng,
                    d.get_str("geoPrecision").unwrap_or("pin").to_owned(),
                ),
            ))
        })
        .collect())
}

/// Names of the assignees, from the staff directory (people no longer on the team keep their email).
async fn names_of(
    records: &Records,
    org: &str,
    emails: &[String],
) -> ApiResult<HashMap<String, String>> {
    let mut out = HashMap::new();
    for chunk in emails.chunks(100) {
        for s in records.staff().search(org, None, chunk, 100).await? {
            out.insert(s.email, s.name);
        }
    }
    Ok(out)
}

/// A nearby search: the centre and radius in km.
#[derive(Debug, Clone, Copy)]
pub struct Near {
    pub lat: f64,
    pub lng: f64,
    pub radius_km: f64,
}

/// The leads list for one query (and a nearby search).
pub async fn table(
    records: &Records,
    org: &str,
    q: &Query,
    near: Option<Near>,
) -> ApiResult<Value> {
    if let Some(n) = near {
        GeoPoint::new(n.lat, n.lng, portal_engine::geo::Precision::Pin)?;
        if !(portal_engine::geo::MIN_RADIUS_KM..=portal_engine::geo::MAX_RADIUS_KM)
            .contains(&n.radius_km)
        {
            return Err(ApiError::bad_request("Pick a radius between 0.5 and 50 km"));
        }
    }
    if near.is_some() {
        // A nearby search places the leads never placed yet first (1000 at a time).
        place_unplaced(records, org, places::PLACE_BATCH).await?;
    }
    let all = records.all(org, MODULE, &Map::new()).await?;
    let mut key_count: HashMap<(String, String), usize> = HashMap::new();
    let keys: Vec<Vec<(String, String)>> = all
        .iter()
        .map(|l| rules::identity_keys(&l.values))
        .collect();
    for ks in &keys {
        for k in ks {
            *key_count.entry(k.clone()).or_default() += 1;
        }
    }
    let flat: Vec<(String, String)> = keys.iter().flatten().cloned().collect();
    let known = people::Index::load(records, org, &flat).await?;
    let assignees: Vec<String> = all
        .iter()
        .filter_map(|l| text(&l.values, "assignee"))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let names = names_of(records, org, &assignees).await?;
    let quality: HashMap<String, Value> = store::evidence_all(&records.db, org)
        .await?
        .into_iter()
        .filter_map(|(lead, _, result)| Some((lead, table::quality_summary(&result)?)))
        .collect();
    let located = if near.is_some() {
        points(records, org).await?
    } else {
        HashMap::new()
    };
    let mut unlocated = 0usize;
    let mut rows = Vec::with_capacity(all.len());
    for (l, ks) in all.into_iter().zip(keys) {
        let mut row = Row {
            is_duplicate: ks
                .iter()
                .any(|k| key_count.get(k).copied().unwrap_or(0) > 1),
            known_person: people::summary(&known.of(&l.id, &ks).found),
            assignee_name: text(&l.values, "assignee").and_then(|e| names.get(&e).cloned()),
            quality: quality.get(&l.id).cloned(),
            id: l.id,
            version: l.version,
            created_at: l.created_at,
            updated_at: l.updated_at,
            followers: model::profile_of(&l.values).followers,
            members: model::profile_of(&l.values).members,
            values: l.values,
            distance_km: None,
            geo_precision: None,
        };
        if let Some(n) = near {
            let Some((lat, lng, precision)) = located.get(&row.id) else {
                if table::matches_search(&row, &q.q)
                    && q.filters.iter().all(|f| table::passes(&row, f))
                {
                    unlocated += 1;
                }
                continue;
            };
            let km = portal_engine::geo::distance_km((n.lat, n.lng), (*lat, *lng));
            if km > n.radius_km {
                continue;
            }
            row.distance_km = Some((km * 100.0).round() / 100.0);
            row.geo_precision = Some(precision.clone());
        }
        rows.push(row);
    }
    let (page_rows, total) = table::run(rows, q, near.is_some());
    Ok(json!({
        "items": page_rows,
        "total": total,
        "page": q.page.max(1),
        "pageSize": if table::PAGE_SIZES.contains(&q.page_size) { q.page_size } else { 25 },
        "unlocated": if near.is_some() { json!(unlocated) } else { Value::Null },
        "lowQuality": table::LOW_QUALITY,
    }))
}

/// Leads (of any type) that already hold one of these phones, emails or the website, for the form's live check.
pub async fn duplicates_check(
    records: &Records,
    org: &str,
    contacts: &[model::Contact],
    website: &str,
    exclude: Option<&str>,
) -> ApiResult<Vec<Value>> {
    let values = model::identity_values(contacts, website);
    if rules::identity_keys(&values).is_empty() {
        return Ok(Vec::new());
    }
    let all = records.all(org, MODULE, &Map::new()).await?;
    let types: BTreeMap<String, String> = labelled(records, org, "leadType").into_iter().collect();
    let by_id: HashMap<&str, &RecordView> = all.iter().map(|r| (r.id.as_str(), r)).collect();
    // One row per matching lead and value.
    let mut out = Vec::new();
    for r in &all {
        if Some(r.id.as_str()) == exclude {
            continue;
        }
        let theirs = rules::identity_keys(&r.values);
        for (kind, key) in rules::identity_keys(&values) {
            if theirs.contains(&(kind.clone(), key.clone())) {
                let kind_value = text(&by_id[r.id.as_str()].values, "leadType").unwrap_or_default();
                out.push(json!({
                    "id": r.id,
                    "name": text(&r.values, "name").unwrap_or_default(),
                    "leadType": kind_value,
                    "typeLabel": types.get(&kind_value).cloned().unwrap_or(kind_value.clone()),
                    "matched": kind,
                    "value": key,
                    "field": model::duplicate_field(contacts, &kind, &key),
                }));
            }
        }
    }
    Ok(out)
}

/// The UI's email statuses: verified, risky, invalid, unknown (the latest check of each address), not-checked.
pub fn ui_status(stored: &str) -> &'static str {
    match stored {
        "valid" => "verified",
        "risky" => "risky",
        "invalid" => "invalid",
        _ => "unknown",
    }
}

/// The latest email check of each address (at most 200): `{ email: { status, checkedAt, suggestion } }`.
pub async fn email_statuses(
    records: &Records,
    org: &str,
    emails: &[String],
) -> ApiResult<Map<String, Value>> {
    if emails.len() > 200 {
        return Err(ApiError::bad_request(
            "Ask about at most 200 emails at a time.",
        ));
    }
    let wanted: Vec<String> = emails
        .iter()
        .filter_map(|e| rules::email_key(e))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut out = Map::new();
    for e in &wanted {
        out.insert(
            e.clone(),
            json!({ "status": "not-checked", "checkedAt": null, "suggestion": null }),
        );
    }
    if wanted.is_empty() {
        return Ok(out);
    }
    let docs: Vec<Document> = records
        .coll("email-checks")
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.email": { "$in": &wanted } })
        .sort(doc! { "createdAt": 1 })
        .await?
        .try_collect()
        .await?;
    for d in &docs {
        let r = RecordView::from_doc(d);
        if let Some(e) = text(&r.values, "email") {
            out.insert(
                e,
                json!({
                    "status": ui_status(&text(&r.values, "status").unwrap_or_default()),
                    "checkedAt": r.created_at,
                    "suggestion": r.values.get("suggestion").cloned().unwrap_or(Value::Null),
                }),
            );
        }
    }
    Ok(out)
}

/// The form's options: stages (with `allowed` for a lead), dynamic fields of every type, where the built-in details
/// show, select options, cities.
pub async fn form_meta(records: &Records, org: &str, id: Option<&str>) -> ApiResult<Value> {
    let pipelines = store::pipelines_of(&records.db, org).await?;
    let (fields, _) = settings::fields(records, org).await?;
    let (groups, _) = form::groups(records, org).await?;
    let (lead_view, from) = match id {
        Some(id) => {
            let l = lead(records, org, id).await?;
            let from = text(&l.values, "pipelineStage").unwrap_or_default();
            (Some(l.json()), from)
        }
        None => (None, String::new()),
    };
    // Each stage with whether the lead may be put in it (forward only).
    let choices = |list: &[Stage]| -> Vec<Value> {
        list.iter()
            .zip(stages::allowed(list, &from))
            .map(|(s, ok)| {
                let mut v = serde_json::to_value(s).unwrap_or(Value::Null);
                v["allowed"] = json!(ok);
                v
            })
            .collect()
    };
    let stages_by_type: BTreeMap<&String, Vec<Value>> = pipelines
        .own
        .iter()
        .map(|(t, p)| (t, choices(&p.stages)))
        .collect();
    let (locations, _) = store::locations_of(records, org).await?;
    let categories = options::names(records, org, options::CATEGORIES).await?;
    let listed = |names: Vec<String>| {
        names
            .iter()
            .map(|n| json!({ "value": n, "label": n }))
            .collect::<Vec<_>>()
    };
    let collaborations = listed(options::names(records, org, options::COLLABORATIONS).await?);
    let community_types = listed(options::names(records, org, options::COMMUNITY_TYPES).await?);
    let frequencies = listed(options::names(records, org, options::FREQUENCIES).await?);
    let opts = |f: &str| {
        // The ones it offers, and what the lead already has.
        let has = lead_view
            .as_ref()
            .and_then(|l| l["values"][f].as_str())
            .unwrap_or_default();
        let offered = records.offered(org, MODULE, f);
        labelled(records, org, f)
            .into_iter()
            .filter(|(v, _)| v == has || offered.iter().any(|(o, _)| o == v))
            .map(|(value, label)| json!({ "value": value, "label": label }))
            .collect::<Vec<_>>()
    };
    Ok(json!({
        "lead": lead_view,
        "stages": choices(&pipelines.shared.stages),
        // Lead types with stages of their own; every other type uses `stages`.
        "stagesByType": stages_by_type,
        "fields": fields.into_iter().filter(|f| f.active).collect::<Vec<_>>(),
        "groups": groups,
        "options": {
            "leadTypes": opts("leadType"),
            "priorities": opts("priority"),
            "sources": opts("leadSource"),
            "platforms": opts("platform"),
            "lostReasons": opts("lostReason"),
            "collaborationTypes": collaborations,
            "communityTypes": community_types,
            "meetupFrequencies": frequencies,
        },
        "cities": locations.iter().map(|c| c.name.clone()).collect::<Vec<_>>(),
        "areas": locations.iter().map(|c| (c.name.clone(), c.areas.iter().map(|a| a.name.clone()).collect::<Vec<_>>())).collect::<BTreeMap<_, _>>(),
        "categories": categories,
    }))
}
