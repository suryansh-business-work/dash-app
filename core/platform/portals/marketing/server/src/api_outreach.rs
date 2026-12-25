//! Outreach: checking and switching sequences, enrolling contacts, pausing and resuming, finishing DM tasks, and the
//! runner that sends each due step within the daily limit and outside quiet hours.

use crate::api_audiences::{clock, members_of};
use crate::common::{RunStep, every, live, log_run, manager, refuse, save, viewer};
use crate::sequences::{self, Step};
use crate::util::{
    DAY_MS, MINUTE_MS, day_key, day_start, flag, instant, int, list, now_ms, parse_instant, text,
};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::{Json, Router, routing::get, routing::post};
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

/// One claim per enrollment and step, so two runners never send the same step twice.
pub const SENDS: &str = "_sequence_sends";
const SYSTEM: &str = "outreach@dashapp.cloud";
const MAX_HISTORY: usize = 50;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/sequences/check", post(check))
        .route("/o/{org}/sequences/overview", get(overview))
        .route("/o/{org}/sequences/run", post(run_now))
        .route("/o/{org}/sequences/{id}/switch", post(switch))
        .route("/o/{org}/sequences/{id}/enroll", post(enroll))
        .route(
            "/o/{org}/enrollments/{id}/{action}",
            post(enrollment_action),
        )
        .route("/o/{org}/tasks/{id}/complete", post(complete_task))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckInput {
    steps: Vec<Step>,
    daily_limit: Option<i64>,
    quiet_start: Option<i64>,
    quiet_end: Option<i64>,
}

async fn check(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<CheckInput>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    sequences::check_steps(&input.steps).map_err(refuse)?;
    sequences::check_settings(input.daily_limit, input.quiet_start, input.quiet_end)
        .map_err(refuse)?;
    Ok(Json(json!({ "ok": true })))
}

/// The steps and settings of a saved sequence, checked.
pub fn checked(seq: &RecordView) -> Result<Vec<Step>, String> {
    let steps = sequences::parse_steps(&text(&seq.values, "steps").unwrap_or_default())?;
    sequences::check_settings(
        int(&seq.values, "dailyLimit"),
        int(&seq.values, "quietStart"),
        int(&seq.values, "quietEnd"),
    )?;
    Ok(steps)
}

#[derive(Deserialize)]
struct SwitchInput {
    active: bool,
}

async fn switch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<SwitchInput>,
) -> ApiResult<Json<Value>> {
    let who = manager(&state, &headers, &org).await?;
    let seq = live(&state.records, &org, "sequences", &id).await?;
    if input.active {
        let steps = checked(&seq).map_err(refuse)?;
        for (i, s) in steps
            .iter()
            .enumerate()
            .filter(|(_, s)| s.kind == "whatsapp")
        {
            let known = crate::whatsapp::problem(&state.records, &org, &s.template, s.params.len());
            if let Some(why) = known.await? {
                return Err(refuse(format!("Step {}: {why}.", i + 1)));
            }
            let media = crate::whatsapp::media(&state.records, &org, &s.template, None);
            if let Err(why) = media.await? {
                return Err(refuse(format!("Step {}: {why}.", i + 1)));
            }
        }
    }
    let mut set = Map::new();
    set.insert("active".into(), json!(input.active));
    let seq = save(&state.records, &org, "sequences", &seq, set, &who.email).await?;
    Ok(Json(json!({ "sequence": seq.json() })))
}

fn history_add(current: Option<String>, at: i64, kind: &str, step: usize, text: &str) -> String {
    let mut h: Vec<Value> = current
        .and_then(|c| serde_json::from_str(&c).ok())
        .unwrap_or_default();
    h.push(json!({ "at": instant(at), "kind": kind, "step": step, "text": text.chars().take(300).collect::<String>() }));
    let skip = h.len().saturating_sub(MAX_HISTORY);
    serde_json::to_string(&h[skip..]).unwrap_or_default()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EnrollInput {
    #[serde(default)]
    pub contacts: Vec<String>,
    pub audience: Option<String>,
    pub stage: Option<String>,
    pub city: Option<String>,
    #[serde(default)]
    pub dry_run: bool,
    pub tz: Option<i64>,
}

async fn enroll(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<EnrollInput>,
) -> ApiResult<Json<Value>> {
    let who = manager(&state, &headers, &org).await?;
    Ok(Json(
        enroll_into(&state.records, &org, &id, &input, &who.email).await?,
    ))
}

/// Puts contacts in a sequence: the picked ones, or those of an audience (the sequence's own when none is named),
/// stage or city. Somebody who is in it already, or whose stage is final, is not added.
pub async fn enroll_into(
    records: &Records,
    org: &str,
    id: &str,
    input: &EnrollInput,
    by: &str,
) -> ApiResult<Value> {
    let seq = live(records, org, "sequences", id).await?;
    let steps = checked(&seq).map_err(refuse)?;
    let picked = !input.contacts.is_empty();
    let audience = input
        .audience
        .clone()
        .or_else(|| text(&seq.values, "audience"));
    if !picked && audience.is_none() && input.stage.is_none() && input.city.is_none() {
        return Err(refuse("Pick the contacts to enroll, or a filter."));
    }
    if input.contacts.len() > sequences::MAX_ENROLL {
        return Err(refuse("Enroll at most 1000 contacts at a time."));
    }
    let contacts = every(records, org, "contacts").await?;
    let in_audience: Option<HashSet<String>> = match &audience {
        Some(a) if !picked => {
            let list = live(records, org, "audiences", a).await?;
            Some(
                members_of(records, org, &list, clock(input.tz))
                    .await?
                    .into_iter()
                    .map(|c| c.id)
                    .collect(),
            )
        }
        _ => None,
    };
    let city = input
        .city
        .as_deref()
        .map(|c| c.trim().to_lowercase())
        .filter(|c| !c.is_empty());
    let chosen: Vec<&RecordView> = contacts
        .iter()
        .filter(|c| {
            if picked {
                input.contacts.contains(&c.id)
            } else {
                true
            }
        })
        .filter(|c| in_audience.as_ref().is_none_or(|a| a.contains(&c.id)))
        .filter(|c| {
            input
                .stage
                .as_deref()
                .filter(|s| !s.is_empty())
                .is_none_or(|s| text(&c.values, "stage").as_deref() == Some(s))
        })
        .filter(|c| {
            city.as_deref().is_none_or(|q| {
                text(&c.values, "city").is_some_and(|v| v.to_lowercase().contains(q))
            })
        })
        .collect();
    let mut m = Map::new();
    m.insert("sequence".into(), json!(id));
    let enrolled: HashSet<String> = records
        .all(org, "enrollments", &m)
        .await?
        .into_iter()
        .filter_map(|e| text(&e.values, "contact"))
        .collect();
    let (mut added, mut already, mut skipped) = (0, 0, 0);
    let now = now_ms();
    for c in chosen.iter().take(sequences::MAX_ENROLL) {
        if enrolled.contains(&c.id) {
            already += 1;
            continue;
        }
        if sequences::finished_stage(&text(&c.values, "stage").unwrap_or_default()) {
            skipped += 1;
            continue;
        }
        if input.dry_run {
            added += 1;
            continue;
        }
        let (step, days) = sequences::next_reaching_step(&steps, 0).unwrap_or((0, 0));
        let mut v = Map::new();
        v.insert(
            "title".into(),
            json!(text(&c.values, "name").unwrap_or_default()),
        );
        v.insert("sequence".into(), json!(id));
        v.insert("contact".into(), json!(c.id));
        v.insert("status".into(), json!("active"));
        v.insert("stepIndex".into(), json!(step));
        v.insert(
            "nextAt".into(),
            json!(instant(sequences::due_after(now, days))),
        );
        v.insert("lastEvent".into(), json!("Enrolled"));
        v.insert(
            "history".into(),
            json!(history_add(None, now, "enrolled", step, "Enrolled")),
        );
        records
            .create(org, "enrollments", &v, None, &Actor::person(by))
            .await?;
        added += 1;
    }
    Ok(
        json!({ "enrolled": added, "already": already, "skipped": skipped, "dryRun": input.dry_run }),
    )
}

async fn cancel_open_tasks(
    records: &Records,
    org: &str,
    enrollment: &str,
    actor: &str,
) -> ApiResult<()> {
    let mut m = Map::new();
    m.insert("enrollment".into(), json!(enrollment));
    for t in records.all(org, "tasks", &m).await? {
        if text(&t.values, "status").as_deref() == Some("open") {
            let mut set = Map::new();
            set.insert("status".into(), json!("cancelled"));
            save(records, org, "tasks", &t, set, actor).await?;
        }
    }
    Ok(())
}

/// The person of a contact wrote to us (`replied`) or wants no more messages (`opted-out`): every sequence they were
/// in by then ends for them at once. A reply leaves the sequences alone that go on after one.
pub async fn stop_for(
    records: &Records,
    org: &str,
    contact: &str,
    status: &str,
    what: &str,
    at: i64,
) -> ApiResult<()> {
    let mut mine = Map::new();
    mine.insert("contact".into(), json!(contact));
    for e in records.all(org, "enrollments", &mine).await? {
        let runs = text(&e.values, "status").is_some_and(|s| s == "active" || s == "paused");
        // Somebody put in a sequence after they wrote is meant to get it.
        let before = parse_instant(&e.created_at).is_none_or(|c| c <= at);
        if !runs || !before {
            continue;
        }
        let seq = text(&e.values, "sequence").unwrap_or_default();
        let seq = records.get(org, "sequences", &seq).await?;
        let goes_on = seq.is_some_and(|s| flag(&s.values, "stopOnReply") == Some(false));
        if status == "replied" && goes_on {
            continue;
        }
        cancel_open_tasks(records, org, &e.id, SYSTEM).await?;
        let step = usize::try_from(int(&e.values, "stepIndex").unwrap_or(0)).unwrap_or(0);
        let history = history_add(text(&e.values, "history"), at, status, step, what);
        let set = crate::campaign_engine::set(vec![
            ("status", json!(status)),
            ("nextAt", Value::Null),
            ("waitingTask", Value::Null),
            ("lastEvent", json!(what)),
            ("history", json!(history)),
        ]);
        crate::social::keep(records, org, "enrollments", &e.id, &set, SYSTEM).await?;
    }
    Ok(())
}

async fn enrollment_action(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, action)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let who = manager(&state, &headers, &org).await?;
    let records = &state.records;
    let e = live(records, &org, "enrollments", &id).await?;
    let status = text(&e.values, "status").unwrap_or_default();
    if action == "remove" {
        cancel_open_tasks(records, &org, &id, &who.email).await?;
        records
            .set_deleted(
                &org,
                "enrollments",
                &id,
                true,
                None,
                &Actor::person(&who.email),
            )
            .await?;
        return Ok(Json(json!({ "removed": true })));
    }
    let next = sequences::transition(&status, &action).map_err(refuse)?;
    let now = now_ms();
    let mut set = Map::new();
    set.insert("status".into(), json!(next));
    let step = usize::try_from(int(&e.values, "stepIndex").unwrap_or(0)).unwrap_or(0);
    let label = if action == "pause" {
        "Paused"
    } else {
        "Resumed"
    };
    set.insert("lastEvent".into(), json!(label));
    set.insert(
        "history".into(),
        json!(history_add(
            text(&e.values, "history"),
            now,
            &action,
            step,
            label
        )),
    );
    if action == "resume" {
        if status == "failed" {
            // The failed step is tried again.
            records
                .db
                .collection::<Document>(SENDS)
                .delete_one(doc! { "_id": format!("{org}:{id}:{step}") })
                .await?;
        }
        if text(&e.values, "waitingTask").is_none() {
            let at = text(&e.values, "nextAt")
                .and_then(|n| parse_instant(&n))
                .unwrap_or(now);
            set.insert("nextAt".into(), json!(instant(at)));
        }
    }
    let e = save(records, &org, "enrollments", &e, set, &who.email).await?;
    Ok(Json(json!({ "enrollment": e.json() })))
}

#[derive(Deserialize)]
struct CompleteInput {
    #[serde(default)]
    note: String,
    /// It was left out instead of done.
    #[serde(default)]
    skipped: bool,
}

/// A task is done or left out. A DM sent by hand: the task is done and the enrollment moves past any waits to its next step (or finishes).
async fn complete_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<CompleteInput>,
) -> ApiResult<Json<Value>> {
    let who = viewer(&state, &headers, &org).await?;
    let records = &state.records;
    if input.note.chars().count() > sequences::MAX_NOTE {
        return Err(refuse("Keep the note under 500 characters."));
    }
    let task = records
        .get(&org, "tasks", &id)
        .await?
        .filter(|t| t.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("Task not found"))?;
    if text(&task.values, "status").as_deref() != Some("open") {
        return Err(crate::common::conflict("This task is already closed."));
    }
    if input.skipped && text(&task.values, "enrollment").is_some() {
        return Err(refuse(
            "A sequence waits for this one. Do it, or take the person off the sequence.",
        ));
    }
    let now = now_ms();
    let mut set = Map::new();
    let status = if input.skipped { "skipped" } else { "done" };
    set.insert("status".into(), json!(status));
    set.insert("doneAt".into(), json!(instant(now)));
    if !input.note.trim().is_empty() {
        set.insert("note".into(), json!(input.note.trim()));
    }
    let task = save(records, &org, "tasks", &task, set, &who.email).await?;
    if let Some(eid) = text(&task.values, "enrollment")
        && let Some(e) = records
            .get(&org, "enrollments", &eid)
            .await?
            .filter(|e| e.deleted_at.is_none())
        && text(&e.values, "waitingTask").as_deref() == Some(id.as_str())
    {
        let seq = live(
            records,
            &org,
            "sequences",
            &text(&e.values, "sequence").unwrap_or_default(),
        )
        .await?;
        let steps = sequences::parse_steps(&text(&seq.values, "steps").unwrap_or_default())
            .unwrap_or_default();
        let step = usize::try_from(int(&e.values, "stepIndex").unwrap_or(0)).unwrap_or(0);
        records
            .db
            .collection::<Document>(SENDS)
            .update_one(
                doc! { "_id": format!("{org}:{eid}:{step}") },
                doc! { "$set": { "status": "sent" } },
            )
            .await?;
        let mut set = advance(
            &steps,
            step,
            now,
            text(&e.values, "history"),
            "task_done",
            "DM sent by hand",
        );
        set.insert("waitingTask".into(), Value::Null);
        save(records, &org, "enrollments", &e, set, &who.email).await?;
    }
    Ok(Json(json!({ "task": task.json() })))
}

/// The values that move an enrollment past step `step`: on to the next step that reaches the contact, or done.
fn advance(
    steps: &[Step],
    step: usize,
    now: i64,
    history: Option<String>,
    kind: &str,
    what: &str,
) -> Map<String, Value> {
    let mut set = Map::new();
    match sequences::next_reaching_step(steps, step + 1) {
        Some((next, days)) => {
            set.insert("stepIndex".into(), json!(next));
            set.insert(
                "nextAt".into(),
                json!(instant(sequences::due_after(now, days))),
            );
            set.insert("lastEvent".into(), json!(what));
            set.insert(
                "history".into(),
                json!(history_add(history, now, kind, step, what)),
            );
        }
        None => {
            set.insert("status".into(), json!("done"));
            set.insert("nextAt".into(), Value::Null);
            set.insert("lastEvent".into(), json!("Every step done"));
            let h = history_add(history, now, kind, step, what);
            set.insert(
                "history".into(),
                json!(history_add(Some(h), now, "done", step, "Every step done")),
            );
        }
    }
    set
}

/// Sends counted against today's limit: claimed or sent steps since the start of today on the sequence's clock.
pub async fn sent_today(
    records: &Records,
    org: &str,
    seq: &str,
    now: i64,
    offset: i64,
) -> ApiResult<u64> {
    let start = day_start(&day_key(now, offset), offset).unwrap_or(now - DAY_MS);
    Ok(records
        .db
        .collection::<Document>(SENDS)
        .count_documents(doc! { "orgId": org, "sequence": seq, "status": { "$in": ["claimed", "sent"] }, "at": { "$gte": start } })
        .await?)
}

async fn overview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let records = &state.records;
    let now = now_ms();
    let mut counts: HashMap<String, HashMap<String, i64>> = HashMap::new();
    for e in every(records, &org, "enrollments").await? {
        let seq = text(&e.values, "sequence").unwrap_or_default();
        *counts
            .entry(seq)
            .or_default()
            .entry(text(&e.values, "status").unwrap_or_default())
            .or_default() += 1;
    }
    let mut out = Vec::new();
    for s in every(records, &org, "sequences").await? {
        let offset = int(&s.values, "utcOffsetMinutes").unwrap_or(0);
        out.push(json!({
            "id": s.id,
            "sentToday": sent_today(records, &org, &s.id, now, offset).await?,
            "counts": counts.get(&s.id).cloned().unwrap_or_default(),
        }));
    }
    Ok(Json(json!({ "items": out })))
}

async fn run_now(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    let origin = state.cfg.public_origin.clone();
    let sent = run(&state.records, &org, now_ms(), &origin, "user").await?;
    Ok(Json(json!({ "sent": sent })))
}

/// The address of a contact's unsubscribe page.
pub async fn unsubscribe_url(
    records: &Records,
    origin: &str,
    org: &str,
    email: &str,
) -> ApiResult<String> {
    let key = crate::api_public::signing_key(&records.db).await?;
    let sig = crate::rules::sign(&key, org, email);
    let mut url = url::Url::parse(&format!(
        "{}/api/p/{org}/unsubscribe",
        origin.trim_end_matches('/')
    ))
    .map_err(|e| ApiError::internal(&e))?;
    url.query_pairs_mut()
        .append_pair("e", &email.trim().to_lowercase())
        .append_pair("t", &sig);
    Ok(url.to_string())
}

/// One pass over every active sequence of an organization; returns how many steps went out.
pub async fn run(
    records: &Records,
    org: &str,
    now: i64,
    origin: &str,
    trigger: &str,
) -> ApiResult<usize> {
    let mut active = Map::new();
    active.insert("active".into(), json!(true));
    let mut total = 0;
    for seq in records.all(org, "sequences", &active).await? {
        let Ok(steps) = checked(&seq) else { continue };
        let offset = int(&seq.values, "utcOffsetMinutes").unwrap_or(0);
        let quiet = (
            int(&seq.values, "quietStart").unwrap_or(21),
            int(&seq.values, "quietEnd").unwrap_or(9),
        );
        if sequences::in_quiet_hours(
            now,
            u32::try_from(quiet.0).unwrap_or(0),
            u32::try_from(quiet.1).unwrap_or(0),
            offset,
        ) {
            continue;
        }
        let limit = int(&seq.values, "dailyLimit").unwrap_or(50);
        let left = sequences::left_today(
            limit,
            i64::try_from(sent_today(records, org, &seq.id, now, offset).await?).unwrap_or(0),
        );
        if left == 0 {
            continue;
        }
        let mut m = Map::new();
        m.insert("sequence".into(), json!(seq.id));
        m.insert("status".into(), json!("active"));
        let mut due: Vec<(i64, RecordView)> = records
            .all(org, "enrollments", &m)
            .await?
            .into_iter()
            .filter(|e| text(&e.values, "waitingTask").is_none())
            .filter_map(|e| {
                text(&e.values, "nextAt")
                    .and_then(|n| parse_instant(&n))
                    .filter(|at| *at <= now)
                    .map(|at| (at, e))
            })
            .collect();
        due.sort_by_key(|(at, _)| *at);
        let started = now;
        let mut log = Vec::new();
        let mut used = 0;
        for (_, e) in due {
            if used >= left {
                break;
            }
            if let Some(step) = send_step(records, org, &seq, &steps, &e, now, origin).await? {
                if step.counts {
                    used += 1;
                    total += 1;
                }
                log.push(step.log);
            }
        }
        log_run(
            &records.db,
            org,
            "outreach",
            &format!(
                "Sequence: {}",
                text(&seq.values, "name").unwrap_or_default()
            ),
            trigger,
            started,
            &log,
        )
        .await;
    }
    Ok(total)
}

struct Sent {
    counts: bool,
    log: RunStep,
}

/// Handles one due enrollment. None when another runner already claimed the step.
#[allow(clippy::too_many_lines)]
async fn send_step(
    records: &Records,
    org: &str,
    seq: &RecordView,
    steps: &[Step],
    e: &RecordView,
    now: i64,
    origin: &str,
) -> ApiResult<Option<Sent>> {
    let index = usize::try_from(int(&e.values, "stepIndex").unwrap_or(0)).unwrap_or(0);
    let history = text(&e.values, "history");
    let name = text(&e.values, "title").unwrap_or_default();
    let stop = |status: &str, what: &str| {
        let mut set = Map::new();
        set.insert("status".into(), json!(status));
        set.insert("nextAt".into(), Value::Null);
        set.insert("lastEvent".into(), json!(what));
        set.insert(
            "history".into(),
            json!(history_add(history.clone(), now, status, index, what)),
        );
        set
    };
    let step_log = |ok: bool, detail: &str| RunStep {
        label: format!("{name}: step {}", index + 1),
        ok,
        detail: detail.to_owned(),
    };
    let Some(contact) = records
        .get(
            org,
            "contacts",
            &text(&e.values, "contact").unwrap_or_default(),
        )
        .await?
        .filter(|c| c.deleted_at.is_none())
    else {
        save(
            records,
            org,
            "enrollments",
            e,
            stop("failed", "The contact no longer exists"),
            SYSTEM,
        )
        .await?;
        return Ok(Some(Sent {
            counts: false,
            log: step_log(false, "The contact no longer exists"),
        }));
    };
    let stage = text(&contact.values, "stage").unwrap_or_default();
    if sequences::finished_stage(&stage) {
        save(
            records,
            org,
            "enrollments",
            e,
            stop("done", "The contact is converted or lost"),
            SYSTEM,
        )
        .await?;
        return Ok(None);
    }
    if flag(&seq.values, "stopOnReply") != Some(false) && sequences::replied_stage(&stage) {
        save(
            records,
            org,
            "enrollments",
            e,
            stop("replied", "The contact replied"),
            SYSTEM,
        )
        .await?;
        return Ok(None);
    }
    let Some(step) = steps.get(index) else {
        save(
            records,
            org,
            "enrollments",
            e,
            stop("done", "Every step done"),
            SYSTEM,
        )
        .await?;
        return Ok(None);
    };
    let email = text(&contact.values, "email");
    let phone = text(&contact.values, "phone");
    if step.kind == "email"
        && !crate::rules::allows(&list(&contact.values, "optedOut"), "marketing")
    {
        save(
            records,
            org,
            "enrollments",
            e,
            stop("opted-out", "Opted out of marketing email"),
            SYSTEM,
        )
        .await?;
        return Ok(Some(Sent {
            counts: false,
            log: step_log(true, "Opted out of marketing email"),
        }));
    }
    if step.kind == "whatsapp" && flag(&contact.values, "whatsappOptedOut") == Some(true) {
        save(
            records,
            org,
            "enrollments",
            e,
            stop("opted-out", "Opted out of WhatsApp"),
            SYSTEM,
        )
        .await?;
        return Ok(Some(Sent {
            counts: false,
            log: step_log(true, "Opted out of WhatsApp"),
        }));
    }
    if matches!(step.kind.as_str(), "email" | "whatsapp")
        && let Some(why) =
            crate::do_not_contact::holds(records, org, &contact.values, &step.kind).await?
    {
        let set = stop("opted-out", why);
        save(records, org, "enrollments", e, set, SYSTEM).await?;
        return Ok(Some(Sent {
            counts: false,
            log: step_log(true, why),
        }));
    }
    let missing = match step.kind.as_str() {
        "email" if email.is_none() => Some("The contact has no email address"),
        "whatsapp" if phone.is_none() => Some("The contact has no phone number"),
        _ => None,
    };
    let claim = doc! { "_id": format!("{org}:{}:{index}", e.id), "orgId": org, "sequence": &seq.id, "enrollment": &e.id, "step": i64::try_from(index).unwrap_or(0), "at": now, "status": if missing.is_some() { "skipped" } else { "claimed" } };
    if records
        .db
        .collection::<Document>(SENDS)
        .insert_one(claim)
        .await
        .is_err()
    {
        return Ok(None);
    }
    if let Some(why) = missing {
        save(
            records,
            org,
            "enrollments",
            e,
            advance(steps, index, now, history, "skipped", why),
            SYSTEM,
        )
        .await?;
        return Ok(Some(Sent {
            counts: false,
            log: step_log(true, &format!("Skipped: {why}")),
        }));
    }
    let company = text(&contact.values, "company");
    let fill = |t: &str| sequences::fill(t, &name, company.as_deref());
    let mut task = Map::new();
    task.insert("contact".into(), json!(contact.id));
    task.insert("enrollment".into(), json!(e.id));
    let seq_name = text(&seq.values, "name").unwrap_or_default();
    match step.kind.as_str() {
        "email" => {
            let unsubscribe =
                unsubscribe_url(records, origin, org, email.as_deref().unwrap_or_default()).await?;
            task.insert(
                "title".into(),
                json!(format!("Email to {name} · {seq_name}, step {}", index + 1)),
            );
            task.insert("kind".into(), json!("email"));
            task.insert("status".into(), json!("queued"));
            task.insert("toEmail".into(), json!(email));
            task.insert("subject".into(), json!(fill(&step.subject)));
            task.insert(
                "body".into(),
                json!(format!(
                    "{}\n\nUnsubscribe: {unsubscribe}",
                    fill(&step.body)
                )),
            );
        }
        "whatsapp" => {
            task.insert(
                "title".into(),
                json!(format!(
                    "WhatsApp to {name} · {seq_name}, step {}",
                    index + 1
                )),
            );
            task.insert("kind".into(), json!("whatsapp"));
            task.insert("status".into(), json!("queued"));
            task.insert("toPhone".into(), json!(phone));
            task.insert("subject".into(), json!(step.template));
            let media = crate::whatsapp::media(records, org, &step.template, None);
            task.insert("mediaUrl".into(), json!(media.await?.ok().flatten()));
            task.insert(
                "body".into(),
                json!(
                    step.params
                        .iter()
                        .map(|p| fill(p))
                        .collect::<Vec<_>>()
                        .join("\n")
                ),
            );
        }
        _ => {
            task.insert(
                "title".into(),
                json!(format!("{name} · {seq_name}, step {}", index + 1)),
            );
            task.insert("kind".into(), json!("dm"));
            task.insert("status".into(), json!("open"));
            task.insert("body".into(), json!(fill(&step.body)));
            if let Some(owner) = text(&contact.values, "owner") {
                task.insert("assignee".into(), json!(owner));
            }
            if let Some(h) = text(&contact.values, "handle")
                .map(|h| h.trim_start_matches('@').to_owned())
                .filter(|h| {
                    !h.is_empty()
                        && h.chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
                })
            {
                task.insert(
                    "link".into(),
                    json!(format!("https://www.instagram.com/{h}/")),
                );
            }
        }
    }
    let made = records
        .create(org, "tasks", &task, None, &Actor::person(SYSTEM))
        .await;
    let made = match made {
        Ok(t) => t,
        Err(err) => {
            records
                .db
                .collection::<Document>(SENDS)
                .update_one(
                    doc! { "_id": format!("{org}:{}:{index}", e.id) },
                    doc! { "$set": { "status": "failed" } },
                )
                .await?;
            let why = format!("Could not queue the step: {}", err.message);
            save(records, org, "enrollments", e, stop("failed", &why), SYSTEM).await?;
            return Ok(Some(Sent {
                counts: false,
                log: step_log(false, &why),
            }));
        }
    };
    if step.kind == "task" {
        let mut set = Map::new();
        set.insert("waitingTask".into(), json!(made.id));
        set.insert("nextAt".into(), Value::Null);
        set.insert("lastEvent".into(), json!("DM task waiting"));
        set.insert(
            "history".into(),
            json!(history_add(history, now, "task", index, "DM task waiting")),
        );
        save(records, org, "enrollments", e, set, SYSTEM).await?;
    } else {
        records
            .db
            .collection::<Document>(SENDS)
            .update_one(
                doc! { "_id": format!("{org}:{}:{index}", e.id) },
                doc! { "$set": { "status": "sent" } },
            )
            .await?;
        let what = if step.kind == "email" {
            "Email queued"
        } else {
            "WhatsApp queued"
        };
        save(
            records,
            org,
            "enrollments",
            e,
            advance(steps, index, now, history, "sent", what),
            SYSTEM,
        )
        .await?;
    }
    // The first message to a new contact makes it contacted.
    let mut set = Map::new();
    set.insert("lastActivity".into(), json!(instant(now - now % MINUTE_MS)));
    if stage == "new" {
        set.insert("stage".into(), json!("contacted"));
    }
    save(records, org, "contacts", &contact, set, SYSTEM).await?;
    Ok(Some(Sent {
        counts: true,
        log: step_log(true, &text(&made.values, "title").unwrap_or_default()),
    }))
}
