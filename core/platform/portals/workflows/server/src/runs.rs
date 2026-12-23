//! Starting runs (by hand, on an event, from another workflow, again) under the limits, and what people do with one:
//! pause, go on, stop, retry from the failed step, run again, undo its changes, rate it.

use crate::agent;
use crate::approvals;
use crate::check;
use crate::drawing::{Drawing, Edge, Node, read_inputs};
use crate::flows::Who;
use crate::runner::{self, End};
use crate::store::{
    self, AGAIN, FAILED, Live, OPEN, PAUSED, Parent, QUEUED, RUNNING, Run, STOPPED, SUCCEEDED,
    Settings, Step, Store, WAITING, new_id, now, short,
};
use crate::values::{event_matches, text_of};
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, MAX_HOPS};
use portal_engine::records::{Actor, Records};
use serde_json::{Map, Value, json};

/// Workflows that start each other go at most this deep.
const MAX_DEPTH: i32 = 3;

pub fn busy(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, message)
}

/// Emails a colleague through the portal's own messages.
pub async fn mail(
    records: &Records,
    org: &str,
    to: &str,
    subject: &str,
    body: &str,
) -> ApiResult<()> {
    let mail = portal_engine::mail::Mail::new(to, subject, body).value("person", to);
    records
        .mail()
        .send(org, mail, &Actor::person("workflows@automation"))
        .await
        .map(|_| ())
}

async fn working(records: &Records, org: &str, workflow: Option<&str>) -> ApiResult<i64> {
    let mut filter = doc! { "orgId": org, "status": { "$in": [RUNNING, WAITING, PAUSED] } };
    match workflow {
        Some(w) => filter.insert("workflow", w),
        None => filter.insert("status", RUNNING),
    };
    let n = store::of(records).runs().count_documents(filter).await?;
    Ok(i64::try_from(n).unwrap_or(i64::MAX))
}

/// Runs started in the last 24 hours, tests left out.
async fn today(records: &Records, org: &str, workflow: Option<&str>) -> ApiResult<i64> {
    let mut filter =
        doc! { "orgId": org, "test": false, "createdAt": { "$gt": store::later(-86_400) } };
    if let Some(w) = workflow {
        filter.insert("workflow", w);
    }
    let n = store::of(records).runs().count_documents(filter).await?;
    Ok(i64::try_from(n).unwrap_or(i64::MAX))
}

/// Keeps a new run and starts it, or puts it in line when enough are running. `run` says what, who and why.
pub async fn begin(records: &Records, mut run: Run) -> ApiResult<Run> {
    let s = store::of(records);
    let org = run.org_id.clone();
    let settings = s.settings(&org).await?;
    if settings.paused {
        return Err(busy("All workflows are paused. Resume them first."));
    }
    let limits = run.drawing.limits.clone();
    if !run.test {
        if today(records, &org, None).await? >= settings.max_runs_per_day {
            return Err(busy(format!(
                "The organization had {} runs in 24 hours, its limit.",
                settings.max_runs_per_day
            )));
        }
        if limits.runs_per_day > 0
            && today(records, &org, Some(&run.workflow)).await? >= limits.runs_per_day
        {
            return Err(busy(format!(
                "This workflow had {} runs in 24 hours, its limit.",
                limits.runs_per_day
            )));
        }
    }
    let full = !run.test
        && limits.at_once > 0
        && working(records, &org, Some(&run.workflow)).await? >= limits.at_once;
    if full && limits.when_busy == "skip" {
        return Err(busy("This workflow is already running."));
    }
    // A run started by another one does not stand in line: the other one holds a place and waits for it.
    let line = run.parent.is_none()
        && (full || working(records, &org, None).await? >= settings.max_parallel_runs);
    run.id = new_id();
    run.status = if line { QUEUED } else { WAITING }.into();
    run.created_at = Some(now());
    run.touched_at = Some(now());
    run.error = String::new();
    s.runs().insert_one(&run).await.map_err(|e| {
        if store::duplicate(&e) {
            busy("This event already started it.")
        } else {
            e.into()
        }
    })?;
    if !line {
        runner::go(records, &org, &run.id, &[WAITING]).await?;
    }
    Ok(s.run(&org, &run.id).await?.unwrap_or(run))
}

/// Starts the runs in line that have room now, oldest first.
pub async fn start_waiting(records: &Records, org: &str) -> ApiResult<()> {
    let s = store::of(records);
    let settings = s.settings(org).await?;
    if settings.paused {
        return Ok(());
    }
    let line: Vec<Run> = s
        .runs()
        .find(doc! { "orgId": org, "status": QUEUED })
        .sort(doc! { "createdAt": 1 })
        .limit(50)
        .await?
        .try_collect()
        .await?;
    for run in line {
        if working(records, org, None).await? >= settings.max_parallel_runs {
            break;
        }
        let most = run.drawing.limits.at_once;
        if run.test || most <= 0 || working(records, org, Some(&run.workflow)).await? < most {
            runner::go(records, org, &run.id, &[QUEUED]).await?;
        }
    }
    Ok(())
}

/// The organizations with runs in line.
pub async fn lines(records: &Records) -> ApiResult<()> {
    let orgs = store::of(records)
        .raw(store::RUNS)
        .distinct("orgId", doc! { "status": QUEUED })
        .await?;
    for org in orgs.iter().filter_map(|o| o.as_str()) {
        start_waiting(records, org).await?;
    }
    Ok(())
}

/// A run of the version that is live, for whoever made it live.
pub async fn of_live(records: &Records, live: &Live) -> ApiResult<Run> {
    let org = &live.org_id;
    let gone = || ApiError::not_found("This workflow does not exist.");
    let record = records
        .get(org, "workflows", &live.workflow)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(gone)?;
    let revision = store::of(records)
        .revision(org, &live.workflow, live.revision)
        .await?
        .ok_or_else(gone)?;
    Ok(Run {
        org_id: org.clone(),
        workflow: live.workflow.clone(),
        name: record.values.get("name").map(text_of).unwrap_or_default(),
        revision: live.revision,
        drawing: revision.drawing,
        person: live.person.clone(),
        platform_admin: live.platform_admin,
        ..Run::default()
    })
}

pub async fn live(records: &Records, org: &str, workflow: &str) -> ApiResult<Option<Live>> {
    Ok(store::of(records)
        .live()
        .find_one(doc! { "_id": workflow, "orgId": org })
        .await?)
}

/// The inputs of a run, or which are wrong.
pub fn inputs(d: &Drawing, given: &Value) -> ApiResult<Value> {
    let given = given.as_object().cloned().unwrap_or_default();
    read_inputs(d, &given)
        .map(Value::Object)
        .map_err(ApiError::invalid)
}

/// The run a "Run a workflow" step starts.
pub async fn start_child(
    records: &Records,
    run: &Run,
    step: &Step,
    workflow: &str,
    given: &Value,
) -> ApiResult<()> {
    if run.depth + 1 >= MAX_DEPTH {
        return Err(ApiError::bad_request(
            "Stopped: too many workflows started each other.",
        ));
    }
    let parent = Parent {
        run: run.id.clone(),
        step: step.id.clone(),
    };
    let there =
        doc! { "orgId": &run.org_id, "parent.step": &step.id, "status": { "$in": OPEN.to_vec() } };
    if store::of(records).runs().find_one(there).await?.is_some() {
        return Ok(());
    }
    let live = live(records, &run.org_id, workflow)
        .await?
        .ok_or_else(|| ApiError::bad_request("The workflow to run is not live."))?;
    let child = of_live(records, &live).await?;
    let child = Run {
        inputs: inputs(&child.drawing, given).map_err(|e| with_fields(&e))?,
        test: run.test,
        trigger: "workflow".into(),
        trigger_label: run.name.clone(),
        started_by: run.started_by.clone(),
        person: run.person.clone(),
        platform_admin: run.platform_admin,
        hops: run.hops,
        depth: run.depth + 1,
        parent: Some(parent),
        ..child
    };
    begin(records, child).await.map(|_| ())
}

/// The wrong inputs by name, for a message without a form.
pub fn with_fields(e: &ApiError) -> ApiError {
    let fields: Vec<String> = match &e.extra {
        Some(("fields", Value::Object(f))) => f
            .iter()
            .map(|(k, why)| format!("{k}: {}", text_of(why)))
            .collect(),
        _ => return ApiError::new(e.status, e.message.clone()),
    };
    ApiError::bad_request(format!("Inputs: {}", fields.join("; ")))
}

/// An event of another portal: starts every live workflow of the organization that waits for it.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let s = store::of(records);
    let waiting: Vec<Live> = s
        .live()
        .find(doc! { "orgId": &ev.org_id, "events": &ev.kind })
        .await?
        .try_collect()
        .await?;
    if waiting.is_empty() || ev.hops >= MAX_HOPS {
        return Ok(());
    }
    let mut parts = ev.kind.split('.');
    let (portal, module, action) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    let book = records.definitions();
    if book.portal(portal).is_none() {
        // Without it nobody knows which of its fields are private, and rules would read empty values.
        let why = format!(
            "{portal} did not say yet what its records are made of, so its events start nothing."
        );
        for live in waiting {
            skipped(&s, &live, &why).await?;
        }
        return Ok(());
    }
    let mut data = ev.data.clone();
    if let Some(values) = data["values"].as_object() {
        data["values"] = Value::Object(book.shareable(portal, module, values));
    }
    if !book.title_shareable(portal, module) {
        data["title"] = json!("");
    }
    let seen = json!({ "id": data["id"], "title": data["title"], "type": ev.kind, "portal": portal,
        "module": module, "action": action, "actor": ev.actor, "values": data["values"],
        "changed": data["changed"] });
    for live in waiting {
        if let Err(e) = start_on(records, &live, ev, &data, &seen).await {
            // A limit, or the same event twice: said on the workflow, never a lost event.
            if e.status.is_server_error() {
                return Err(e);
            }
            skipped(&s, &live, &e.message).await?;
        }
    }
    Ok(())
}

/// Says on the workflow why an event did not start it.
async fn skipped(s: &Store<'_>, live: &Live, why: &str) -> ApiResult<()> {
    s.live()
        .update_one(
            doc! { "_id": &live.workflow, "orgId": &live.org_id },
            doc! { "$set": { "skipped": short(why, 300), "skippedAt": now() } },
        )
        .await?;
    Ok(())
}

async fn start_on(
    records: &Records,
    live: &Live,
    ev: &Envelope,
    data: &Value,
    seen: &Value,
) -> ApiResult<()> {
    let run = of_live(records, live).await?;
    let start = run
        .drawing
        .starts
        .events
        .iter()
        .find(|s| s.event == ev.kind && event_matches(&s.rules, s.mode == "any", data));
    let Some(start) = start else {
        return Ok(());
    };
    if ev.hops > 0 && runner::own_change(records, &live.workflow, ev).await? {
        return Ok(());
    }
    let once = if start.once {
        format!("record:{}", text_of(&data["id"]))
    } else {
        ev.id.clone()
    };
    let dedupe = format!("{}|{once}", live.workflow);
    let store = store::of(records);
    if store
        .runs()
        .find_one(doc! { "dedupe": &dedupe })
        .await?
        .is_some()
    {
        return Ok(());
    }
    let mut filled = Map::new();
    for i in &run.drawing.inputs {
        // An input takes the event's field of the same name, else its own default.
        if let Some(v) = data["values"].get(&i.key) {
            filled.insert(i.key.clone(), v.clone());
        }
    }
    let given = inputs(&run.drawing, &Value::Object(filled)).map_err(|e| with_fields(&e))?;
    let title = text_of(&data["title"]);
    begin(
        records,
        Run {
            trigger: "event".into(),
            trigger_label: short(&format!("{} {title}", ev.kind), 200),
            hops: i32::try_from(ev.hops).unwrap_or(0) + 1,
            inputs: given,
            event: seen.clone(),
            dedupe: Some(dedupe),
            ..run
        },
    )
    .await
    .map(|_| ())
}

pub async fn find(records: &Records, org: &str, id: &str) -> ApiResult<Run> {
    store::of(records)
        .run(org, id)
        .await?
        .ok_or_else(|| ApiError::not_found("This run does not exist."))
}

async fn again(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    Ok(find(records, org, id).await?.line())
}

async fn hold(records: &Records, filter: mongodb::bson::Document, held: bool) -> ApiResult<u64> {
    let done = store::of(records)
        .runs()
        .update_many(
            filter,
            doc! { "$set": { "status": PAUSED, "held": held, "touchedAt": now() } },
        )
        .await?;
    Ok(done.modified_count)
}

pub async fn pause(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let open = doc! { "_id": id, "orgId": org, "status": { "$in": [QUEUED, RUNNING, WAITING] } };
    if hold(records, open, false).await? == 0 {
        return Err(busy("Only a run that has not ended can be paused."));
    }
    again(records, org, id).await
}

async fn not_paused(records: &Records, org: &str) -> ApiResult<()> {
    if store::of(records).settings(org).await?.paused {
        return Err(busy("All workflows are paused. Resume them first."));
    }
    Ok(())
}

pub async fn resume(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    not_paused(records, org).await?;
    if !runner::go(records, org, id, &[PAUSED]).await? {
        return Err(busy("This run is not paused."));
    }
    again(records, org, id).await
}

pub async fn stop(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    let end = End {
        status: STOPPED,
        error: format!("Stopped by {by}."),
        ..End::default()
    };
    if runner::finish(records, org, id, &OPEN, None, end)
        .await?
        .is_none()
    {
        return Err(busy("This run has already ended."));
    }
    again(records, org, id).await
}

/// Goes on from what failed or was cut short; what already worked is kept.
async fn agents_go_on(records: &Records, org: &str, run: &str) -> ApiResult<()> {
    let steps = store::of(records).steps();
    let failed =
        doc! { "orgId": org, "run": run, "kind": agent::KIND, "status": FAILED, "exit": null };
    let found: Vec<Step> = steps.find(failed).await?.try_collect().await?;
    for mut step in found {
        agent::retried(&mut step.log);
        steps
            .replace_one(
                doc! { "_id": &step.id, "orgId": org, "status": FAILED },
                &step,
            )
            .await?;
    }
    Ok(())
}

pub async fn retry(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    not_paused(records, org).await?;
    let run = find(records, org, id).await?;
    if ![FAILED, STOPPED].contains(&run.status.as_str()) {
        return Err(busy("Only a failed or stopped run can be retried."));
    }
    agents_go_on(records, org, id).await?;
    store::of(records)
        .steps()
        .update_many(
            doc! { "orgId": org, "run": id, "$or": [{ "status": STOPPED },
            { "status": FAILED, "exit": null }, { "kind": "finish" }] },
            doc! { "$set": { "status": AGAIN, "failures": 0, "wait": null, "wakeAt": null } },
        )
        .await?;
    store::of(records)
        .runs()
        .update_one(
            doc! { "_id": id, "orgId": org },
            doc! { "$set": { "error": "", "errorNode": "", "finishedAt": null, "revived": 0 } },
        )
        .await?;
    runner::go(records, org, id, &[FAILED, STOPPED]).await?;
    again(records, org, id).await
}

/// A new run with the same inputs and event: of the live version, or the same one for a test or a workflow that is
/// not live.
pub async fn rerun(
    records: &Records,
    org: &str,
    id: &str,
    by: &str,
    admin: bool,
) -> ApiResult<Run> {
    let old = find(records, org, id).await?;
    let base = match live(records, org, &old.workflow).await? {
        Some(live) if !old.test && old.trigger != "undo" => of_live(records, &live).await?,
        _ if !old.test => {
            return Err(busy("This workflow is not live, so it cannot run again."));
        }
        _ => old.clone(),
    };
    let given = inputs(&base.drawing, &old.inputs).map_err(|e| with_fields(&e))?;
    let run = Run {
        org_id: org.to_owned(),
        workflow: base.workflow,
        name: base.name,
        revision: base.revision,
        drawing: base.drawing,
        test: old.test,
        trigger: "again".into(),
        trigger_label: old.trigger_label,
        started_by: by.to_owned(),
        person: by.to_owned(),
        platform_admin: admin,
        inputs: given,
        event: old.event,
        origin: Some(old.id),
        ..Run::default()
    };
    begin(records, run).await
}

/// What undoing a run would do: the records it changed or deleted, which are put back, and the ones it created, which
/// can be deleted.
pub async fn changes(records: &Records, run: &Run) -> ApiResult<(Vec<Step>, Vec<Step>)> {
    let found: Vec<Step> = store::of(records)
        .steps()
        .find(doc! { "orgId": &run.org_id, "run": &run.id, "$or": [
        { "kind": "change_record", "status": SUCCEEDED, "changed": { "$ne": null } },
        { "kind": agent::KIND, "touched.0": { "$exists": true } }] })
        .sort(doc! { "seq": -1 })
        .await?
        .try_collect()
        .await?;
    let done = found.into_iter().flat_map(|s| {
        if s.kind == agent::KIND {
            agent::changes(&s).into_iter().rev().collect()
        } else {
            vec![s]
        }
    });
    Ok(done.partition(|s| s.before.is_object()))
}

/// A step of an undo: `update` puts the old values back, `restore` brings a deleted record back, `delete` removes one
/// the run created.
fn undo_node(n: usize, step: &Step, action: &str, title: &str, rows: Vec<Value>) -> Node {
    let config = json!({ "portal": step.input["portal"], "module": step.input["module"], "action": action,
        "record": step.output["record"], "title": format!("Undo: {title}"), "values": rows, "onError": "continue" });
    Node {
        id: format!("undo-{}", n + 1),
        kind: "change_record".into(),
        title: format!("Put back: {}", step.title),
        config: config.as_object().cloned().unwrap_or_default(),
        ..Node::default()
    }
}

/// Puts back what a run changed or deleted in other portals, last change first, as a run of its own. With
/// `delete_created` the records it created are deleted too (they can be brought back from the portal's bin).
pub async fn undo(
    records: &Records,
    org: &str,
    id: &str,
    by: &str,
    admin: bool,
    delete_created: bool,
) -> ApiResult<Run> {
    let old = find(records, org, id).await?;
    if !old.ended() {
        return Err(busy("Stop the run before you undo it."));
    }
    if let Some(done) = &old.undone_by {
        let before = store::of(records).run(org, done).await?;
        if before.is_some_and(|r| r.status != FAILED && r.status != STOPPED) {
            return Err(busy("This run was already undone."));
        }
    }
    let (updates, created) = changes(records, &old).await?;
    let created = if delete_created { created } else { Vec::new() };
    if updates.is_empty() && created.is_empty() {
        return Err(busy("This run changed no record that can be put back."));
    }
    let mut nodes = Vec::new();
    let mut given = Map::new();
    for step in &updates {
        let node = format!("undo-{}", nodes.len() + 1);
        if step.input["action"] == json!("delete") {
            nodes.push(undo_node(
                nodes.len(),
                step,
                "restore",
                &old.name,
                Vec::new(),
            ));
            continue;
        }
        // Only the fields this step set, as they were. One the portal shows in neither state is private to it.
        let rows: Vec<Value> = step.input["values"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(k, _)| {
                step.before.get(k.as_str()).is_some()
                    || step.output["after"].get(k.as_str()).is_some()
            })
            .map(|(k, _)| {
                given.insert(format!("{node}-{k}"), step.before[k.as_str()].clone());
                json!({ "key": k, "value": format!("{{{{input.{node}-{k}}}}}") })
            })
            .collect();
        if !rows.is_empty() {
            nodes.push(undo_node(nodes.len(), step, "update", &old.name, rows));
        }
    }
    for step in &created {
        let title = format!("Delete: {}", step.title);
        let node = undo_node(nodes.len(), step, "delete", &old.name, Vec::new());
        nodes.push(Node { title, ..node });
    }
    let mut d = Drawing::blank();
    let mut last = "start".to_owned();
    for node in nodes {
        d.edges.push(Edge {
            from: last,
            exit: "next".into(),
            to: node.id.clone(),
        });
        last = node.id.clone();
        d.nodes.push(node);
    }
    d.tidy();
    let run = begin(
        records,
        Run {
            org_id: org.to_owned(),
            workflow: old.workflow.clone(),
            name: old.name.clone(),
            revision: old.revision,
            drawing: d,
            trigger: "undo".into(),
            started_by: by.to_owned(),
            person: by.to_owned(),
            platform_admin: admin,
            inputs: Value::Object(given),
            origin: Some(old.id.clone()),
            ..Run::default()
        },
    )
    .await?;
    store::of(records)
        .runs()
        .update_one(
            doc! { "_id": id, "orgId": org },
            doc! { "$set": { "undoneBy": &run.id } },
        )
        .await?;
    Ok(run)
}

pub async fn rate(
    records: &Records,
    org: &str,
    id: &str,
    stars: i32,
    comment: &str,
    by: &str,
) -> ApiResult<Value> {
    if !(0..=5).contains(&stars) {
        return Err(ApiError::bad_request(
            "Give one to five stars, or 0 to take it back.",
        ));
    }
    let done = store::of(records)
        .runs()
        .update_one(
            doc! { "_id": id, "orgId": org, "status": { "$nin": OPEN.to_vec() } },
            doc! { "$set": { "rating": stars, "comment": short(comment.trim(), 1000), "ratedBy": by } },
        )
        .await?;
    if done.matched_count == 0 {
        return Err(busy("Rate a run once it has ended."));
    }
    again(records, org, id).await
}

/// Stops every workflow of the organization where it is, until someone resumes them all.
pub async fn pause_all(records: &Records, org: &str, by: &str) -> ApiResult<u64> {
    let changed = change_settings(records, org, |s| {
        s.paused = true;
        by.clone_into(&mut s.paused_by);
        s.paused_at = Some(store::iso(now()));
    });
    changed.await?;
    let open = doc! { "orgId": org, "status": { "$in": [QUEUED, RUNNING, WAITING] } };
    hold(records, open, true).await
}

pub async fn resume_all(records: &Records, org: &str) -> ApiResult<u64> {
    change_settings(records, org, |s| {
        s.paused = false;
        s.paused_by.clear();
        s.paused_at = None;
    })
    .await?;
    let held: Vec<Run> = store::of(records)
        .runs()
        .find(doc! { "orgId": org, "status": PAUSED, "held": true })
        .sort(doc! { "createdAt": 1 })
        .await?
        .try_collect()
        .await?;
    let mut woken = 0;
    for run in held {
        woken += u64::from(runner::go(records, org, &run.id, &[PAUSED]).await?);
    }
    Ok(woken)
}

async fn change_settings(
    records: &Records,
    org: &str,
    change: impl Fn(&mut Settings),
) -> ApiResult<()> {
    let s = store::of(records);
    for _ in 0..5 {
        let mut settings = s.settings(org).await?;
        let version = settings.version;
        change(&mut settings);
        settings.version += 1;
        if s.save_settings(org, &settings, version).await? {
            return Ok(());
        }
    }
    Err(busy("The settings keep changing. Try again."))
}

/// Removes runs that ended longer ago than the organization keeps them, with their steps and questions.
pub async fn clean_up(records: &Records, org: &str) -> ApiResult<u64> {
    let s = store::of(records);
    let days = s.settings(org).await?.retention_days.max(1);
    let mut gone = 0;
    for _ in 0..20 {
        let old: Vec<Run> = s
            .runs()
            .find(doc! { "orgId": org, "status": { "$nin": OPEN.to_vec() }, "finishedAt": { "$lt": store::later(-days * 86_400) } })
            .limit(200)
            .await?
            .try_collect()
            .await?;
        if old.is_empty() {
            break;
        }
        let ids: Vec<&String> = old.iter().map(|r| &r.id).collect();
        s.steps()
            .delete_many(doc! { "orgId": org, "run": { "$in": &ids } })
            .await?;
        s.approvals()
            .delete_many(doc! { "orgId": org, "run": { "$in": &ids } })
            .await?;
        gone += s
            .runs()
            .delete_many(doc! { "orgId": org, "_id": { "$in": &ids } })
            .await?
            .deleted_count;
    }
    Ok(gone)
}

/// How far a run is, for its page: every step, what it asks, the run that waits for it and what can be undone.
pub async fn detail(records: &Records, run: &Run, who: &Who) -> ApiResult<Value> {
    let s = store::of(records);
    let (org, id) = (&run.org_id, &run.id);
    let steps: Vec<Step> = s
        .steps()
        .find(doc! { "orgId": org, "run": id })
        .sort(doc! { "seq": 1 })
        .await?
        .try_collect()
        .await?;
    let asks: Vec<store::Approval> = s
        .approvals()
        .find(doc! { "orgId": org, "run": id })
        .sort(doc! { "createdAt": 1 })
        .await?
        .try_collect()
        .await?;
    let children: Vec<Run> = s
        .runs()
        .find(doc! { "orgId": org, "parent.run": id })
        .await?
        .try_collect()
        .await?;
    let (updates, created) = changes(records, run).await?;
    let mut out = run.line();
    let created: Vec<Value> = created
        .iter()
        .map(|s| json!({ "changed": s.changed, "title": s.title, "record": s.output["record"] }))
        .collect();
    let more = json!({ "drawing": run.drawing, "inputs": run.inputs, "event": run.event, "output": run.output,
        "parent": run.parent, "origin": run.origin, "undoneBy": run.undone_by, "comment": run.comment,
        "ratedBy": run.rated_by,
        "stepRows": steps.iter().map(Step::json).collect::<Vec<_>>(),
        "approvals": asks.iter().map(|a| approvals::shown(a, who)).collect::<Vec<_>>(),
        "children": children.iter().map(|c| json!({ "id": c.id, "name": c.name, "status": c.status,
            "step": c.parent.as_ref().map(|p| &p.step) })).collect::<Vec<_>>(),
        "undo": { "updates": updates.iter().map(|u| json!({ "changed": u.changed, "title": u.title })).collect::<Vec<_>>(),
            "created": created } });
    if let (Some(out), Some(more)) = (out.as_object_mut(), more.as_object()) {
        out.extend(more.clone());
    }
    Ok(out)
}

/// The drawing of a run by hand: sound enough to run, whether live or a test of a draft.
pub fn runnable(d: &Drawing, settings: &Settings) -> ApiResult<()> {
    let issues = check::check(d, &settings.blocked);
    if check::blocks(&issues) {
        return Err(not_sound(&issues));
    }
    Ok(())
}

pub fn not_sound(issues: &[crate::drawing::Issue]) -> ApiError {
    ApiError {
        extra: Some(("issues", json!(issues))),
        ..ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "The workflow is not ready. Fix what is marked first.",
        )
    }
}
