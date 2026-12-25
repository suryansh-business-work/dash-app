//! The live runner. A run is a row with its steps; a background job moves it forward one step at a time and ends when
//! every open step waits for something. An answer (a moment, a person, another portal, a message, another run) is
//! written to its step and wakes the run with a new job. Every wake-up takes the next `turn`, so an older worker that
//! comes back notices and stops.

use crate::agent;
use crate::board::{Board, Next};
use crate::kinds;
use crate::net::Net;
use crate::runs;
use crate::steps::{self, ANSWER_SECONDS, Ctx, Did, Made, Send};
use crate::store::{
    self, AGAIN, Approval, FAILED, LOOPING, OPEN, RUNNING, Run, STOPPED, SUCCEEDED, Settings, Step,
    WAITING, limit, new_id, now, short,
};
use crate::values::text_of;
use futures::TryStreamExt;
use mongodb::bson::doc;
use mongodb::options::ReturnDocument;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::extension::BoxFuture;
use portal_engine::jobs::{JobCtx, NewJob, Step as JobStep};
use portal_engine::live::Audience;
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub const JOB: &str = "workflow-run";
/// One job step works this long before it hands over to the next.
const BUDGET: Duration = Duration::from_secs(20);
/// A slow step needs nearly the whole time limit of a job step.
const FRESH: Duration = Duration::from_secs(5);
const STEP_LIMIT: Duration = Duration::from_secs(97);
/// After this a step that still says "running" was cut off.
const CUT_OFF_SECONDS: i64 = 120;
/// The steps of a run that its event tells of.
const TOLD_STEPS: usize = 40;
const MAX_OUTPUT: usize = 300_000;
const MAX_DATA: usize = 6_000_000;

pub fn run_url(org: &str, run: &str) -> String {
    format!(
        "{}/o/{org}/runs/{run}",
        portal_engine::config::portal_url("workflows")
    )
}

/// Tells the open pages of whoever may see the run.
pub async fn tell(records: &Records, run: &Run, status: &str) {
    let data = json!({ "id": run.id, "workflow": run.workflow, "status": status });
    let who = Audience::people([run.started_by.clone(), run.person.clone()]);
    records.live().publish(&run.org_id, "run", data, who).await;
}

/// Starts the job that works on the run.
pub async fn launch(records: &Records, run: &Run) -> ApiResult<()> {
    // Work nobody started by hand belongs to no one's job list.
    let by = if run.started_by.is_empty() {
        "workflows@automation"
    } else {
        &run.started_by
    };
    let job = NewJob::new(JOB, &run.name, by)
        .params(json!({ "run": run.id, "turn": run.turn }))
        .url(&format!("/runs/{}", run.id));
    let job = records.jobs().start(&run.org_id, job).await?;
    store::of(records)
        .raw(store::RUNS)
        .update_one(
            doc! { "_id": &run.id, "orgId": &run.org_id },
            doc! { "$set": { "job": job.id } },
        )
        .await?;
    tell(records, run, RUNNING).await;
    Ok(())
}

/// Moves a run from one of `from` to running and starts its job. False when it is in none of them.
pub async fn go(records: &Records, org: &str, id: &str, from: &[&str]) -> ApiResult<bool> {
    let woken = store::of(records)
        .runs()
        .find_one_and_update(
            doc! { "_id": id, "orgId": org, "status": { "$in": from } },
            doc! { "$set": { "status": RUNNING, "touchedAt": now(), "held": false }, "$inc": { "turn": 1 } },
        )
        .return_document(ReturnDocument::After)
        .await?;
    let Some(mut run) = woken else {
        return Ok(false);
    };
    if run.started_at.is_none() {
        run.started_at = Some(now());
        store::of(records)
            .runs()
            .update_one(
                doc! { "_id": id, "orgId": org },
                doc! { "$set": { "startedAt": now() } },
            )
            .await?;
    }
    launch(records, &run).await?;
    Ok(true)
}

pub fn pass(step: &mut Step, exit: &str, output: Value) {
    step.status = SUCCEEDED.into();
    step.exit = Some(exit.to_owned());
    step.output = output;
    step.error.clear();
    step.wait = None;
    step.wake_at = None;
    step.finished_at = Some(now());
}

/// A failed try: another one later when the step has tries left, else what its "When it fails" says.
pub fn fail(step: &mut Step, run: &Run, why: &str, again: bool) {
    let config = run
        .drawing
        .node(&step.node)
        .map(|n| kinds::filled(&n.kind, &n.config))
        .unwrap_or_default();
    let number = |key: &str, default: i64| {
        #[allow(clippy::cast_possible_truncation)]
        config
            .get(key)
            .and_then(Value::as_f64)
            .map_or(default, |n| n as i64)
    };
    step.error = short(why, 1000);
    step.wait = None;
    step.wake_at = None;
    if again && i64::from(step.failures) < number("retries", 0) && !run.test {
        let wait = number("retryWait", 30).saturating_mul(1 << step.failures.clamp(0, 10));
        step.failures += 1;
        step.status = WAITING.into();
        step.wait = Some("retry".into());
        step.wake_at = Some(store::later(wait.clamp(1, 86_400)));
        return;
    }
    step.status = FAILED.into();
    step.finished_at = Some(now());
    step.exit = match config.get("onError").and_then(Value::as_str) {
        Some("continue") => Some("next".into()),
        Some("branch") => Some("error".into()),
        _ => None,
    };
    step.output = json!({ "error": step.error });
}

/// How many records a step changed.
fn changes_of(step: &Step) -> usize {
    step.touched.len() + usize::from(step.changed.is_some() && step.status == SUCCEEDED)
}

/// Writes an answer to a waiting step and wakes its run. None when the step no longer waits for it.
pub async fn settle<F>(
    records: &Records,
    org: &str,
    step_id: &str,
    on: &[&str],
    change: F,
) -> ApiResult<Option<Step>>
where
    F: FnOnce(&mut Step, &Run) + std::marker::Send,
{
    let s = store::of(records);
    let waiting = doc! { "_id": step_id, "orgId": org, "status": WAITING, "wait": { "$in": on } };
    let Some(mut step) = s.steps().find_one(waiting.clone()).await? else {
        return Ok(None);
    };
    let Some(run) = s.run(org, &step.run).await?.filter(|r| !r.ended()) else {
        return Ok(None);
    };
    let before = changes_of(&step);
    change(&mut step, &run);
    if s.steps().replace_one(waiting, &step).await?.matched_count == 0 {
        return Ok(None);
    }
    if changes_of(&step) > before {
        s.runs()
            .update_one(
                doc! { "_id": &run.id, "orgId": org },
                doc! { "$inc": { "changes": 1 } },
            )
            .await?;
    }
    if !go(records, org, &run.id, &[WAITING]).await? {
        tell(records, &run, &run.status).await;
    }
    Ok(Some(step))
}

/// How a run ended.
#[derive(Debug, Clone, Default)]
pub struct End {
    pub status: &'static str,
    pub output: Value,
    pub error: String,
    pub node: String,
}

/// Ends a run that is in one of `from` (and, for a worker, still its own turn), with everything that follows from it.
pub fn finish<'a>(
    records: &'a Records,
    org: &'a str,
    id: &'a str,
    from: &'a [&'a str],
    turn: Option<i64>,
    end: End,
) -> BoxFuture<'a, ApiResult<Option<Run>>> {
    Box::pin(async move {
        let mut filter = doc! { "_id": id, "orgId": org, "status": { "$in": from } };
        if let Some(turn) = turn {
            filter.insert("turn", turn);
        }
        let set = doc! { "status": end.status, "output": end.output.to_string(), "error": short(&end.error, 1000),
        "errorNode": end.node, "finishedAt": now(), "touchedAt": now() };
        let ended = store::of(records)
            .runs()
            .find_one_and_update(filter, doc! { "$set": set })
            .return_document(ReturnDocument::After)
            .await?;
        if let Some(run) = &ended {
            after(records, run).await?;
        }
        Ok(ended)
    })
}

/// What follows from a run's end: questions close, runs it started stop, the run that waits for it goes on, the next
/// in line starts, and people and other portals hear about it.
async fn after(records: &Records, run: &Run) -> ApiResult<()> {
    let s = store::of(records);
    let org = run.org_id.as_str();
    s.steps()
        .update_many(
            doc! { "orgId": org, "run": &run.id, "status": { "$in": [WAITING, RUNNING] } },
            doc! { "$set": { "status": STOPPED } },
        )
        .await?;
    s.approvals()
        .update_many(
            doc! { "orgId": org, "run": &run.id, "status": "open" },
            doc! { "$set": { "status": "cancelled" } },
        )
        .await?;
    let children: Vec<Run> = s
        .runs()
        .find(doc! { "orgId": org, "parent.run": &run.id, "status": { "$in": OPEN.to_vec() } })
        .await?
        .try_collect()
        .await?;
    for child in children {
        let end = End {
            status: STOPPED,
            error: "The run that started it ended.".into(),
            ..End::default()
        };
        finish(records, org, &child.id, &OPEN, None, end).await?;
    }
    if let Some(parent) = &run.parent {
        settle(records, org, &parent.step, &["run"], |step, whole| {
            if run.status == SUCCEEDED {
                pass(step, "next", json!({ "run": run.id, "output": run.output }));
            } else {
                let why = format!("\"{}\" {}: {}", run.name, run.status, run.error);
                fail(step, whole, &why, true);
            }
        })
        .await?;
    }
    tell(records, run, &run.status).await;
    if !run.test {
        publish(records, run).await?;
        if run.status == FAILED && run.started_by.is_empty() {
            warn_owner(records, run).await;
        }
    }
    runs::start_waiting(records, org).await
}

/// The call a run is about (its id or the carrier's reference), so the call's timeline can show the run: the call
/// itself when a call started the run, else the `call` of the event or of the run's inputs.
fn call_of(run: &Run) -> String {
    let said = |v: &Value| {
        v.as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let ev = &run.event;
    let own =
        (ev["portal"] == "communications" && ev["module"] == "calls").then(|| said(&ev["id"]));
    own.flatten()
        .or_else(|| said(&ev["values"]["call"]))
        .or_else(|| said(&run.inputs["call"]))
        .unwrap_or_default()
}

/// `workflows.runs.updated`: how a run ended, for the logs, the figures and whoever listens.
async fn publish(records: &Records, run: &Run) -> ApiResult<()> {
    let line = run.line();
    let mut values = json!({ "name": run.name, "status": run.status, "workflow": run.workflow, "trigger": run.trigger,
        "person": run.person, "error": run.error, "steps": run.steps, "tokens": run.tokens, "changes": run.changes,
        "seconds": line["seconds"] });
    let call = call_of(run);
    if !call.is_empty() {
        values["call"] = json!(call);
        // The call's timeline shows what was done, one line a step.
        let mut steps = steps_of(records, run).await?;
        steps.sort_by_key(|s| s.seq);
        let steps = steps.iter().take(TOLD_STEPS).map(
            |s| json!({ "key": s.key, "title": s.title, "status": s.status, "error": s.error }),
        );
        values["path"] = json!(steps.collect::<Vec<_>>());
    }
    let ev = Envelope::new(
        "workflows.runs.updated",
        "workflows",
        &run.org_id,
        &run.person,
        u32::try_from(run.hops).unwrap_or(0),
        json!({ "id": run.id, "title": run.name, "values": values, "changed": ["status"], "source": null }),
    );
    send_event(records, &ev).await
}

async fn send_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let sent = store::of(records)
        .raw(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await;
    match sent {
        Err(e) if !store::duplicate(&e) => return Err(e.into()),
        _ => records.outbox_ready.notify_one(),
    }
    Ok(())
}

/// Emails the workflow's owner that a run nobody watched failed, at most once an hour per workflow.
async fn warn_owner(records: &Records, run: &Run) {
    let warned = async {
        let s = store::of(records);
        if !s.settings(&run.org_id).await?.notify_failures {
            return Ok(());
        }
        let hour_ago = store::later(-3600);
        let first = s
            .live()
            .update_one(
                doc! { "_id": &run.workflow, "orgId": &run.org_id, "$or": [{ "warnedAt": null },
                { "warnedAt": { "$lt": hour_ago } }] },
                doc! { "$set": { "warnedAt": now() } },
            )
            .await?;
        if first.matched_count == 0 {
            return Ok(());
        }
        let record = records.get(&run.org_id, "workflows", &run.workflow).await?;
        let to = record
            .and_then(|r| r.values.get("owner").map(text_of))
            .filter(|o| !o.is_empty())
            .unwrap_or_else(|| run.person.clone());
        let body = format!(
            "A run of \"{}\" failed.\n\n{}\n\nSee what happened and run it again: {}",
            run.name,
            run.error,
            run_url(&run.org_id, &run.id)
        );
        runs::mail(
            records,
            &run.org_id,
            &to,
            &format!("{} failed", run.name),
            &body,
        )
        .await
    };
    if let Err(e) = warned.await {
        tracing::warn!(error = %e.message, run = %run.id, "the owner was not told about a failed run");
    }
}

async fn steps_of(records: &Records, run: &Run) -> ApiResult<Vec<Step>> {
    Ok(store::of(records)
        .steps()
        .find(doc! { "run": &run.id, "orgId": &run.org_id })
        .await?
        .try_collect()
        .await?)
}

/// One step of the background job.
pub async fn work(net: &Net, ctx: &JobCtx) -> Result<JobStep, String> {
    let id = ctx.params["run"].as_str().unwrap_or_default();
    let turn = ctx.params["turn"].as_i64().unwrap_or(-1);
    let found = store::of(&ctx.records)
        .runs()
        .find_one(doc! { "_id": id, "orgId": &ctx.org, "status": RUNNING, "turn": turn })
        .await
        .map_err(|e| e.to_string())?;
    let Some(run) = found else {
        return Ok(JobStep::done());
    };
    let worker = Worker {
        records: &ctx.records,
        net,
        run: &run,
        settings: store::of(&ctx.records)
            .settings(&ctx.org)
            .await
            .map_err(|e| e.to_string())?,
        turn,
        began: Instant::now(),
    };
    let more = worker.work().await.map_err(|e| e.message)?;
    Ok(if more {
        JobStep::progress()
    } else {
        JobStep::done()
    })
}

struct Worker<'a> {
    records: &'a Records,
    net: &'a Net,
    run: &'a Run,
    settings: Settings,
    turn: i64,
    began: Instant,
}

impl Worker<'_> {
    /// Is the run still running, and this worker's?
    async fn ours(&self) -> ApiResult<bool> {
        let held = store::of(self.records)
            .raw(store::RUNS)
            .update_one(
                doc! { "_id": &self.run.id, "orgId": &self.run.org_id, "status": RUNNING, "turn": self.turn },
                doc! { "$set": { "touchedAt": now() } },
            )
            .await?;
        Ok(held.matched_count == 1)
    }

    async fn end(&self, end: End) -> ApiResult<bool> {
        let org = &self.run.org_id;
        finish(
            self.records,
            org,
            &self.run.id,
            &[RUNNING],
            Some(self.turn),
            end,
        )
        .await?;
        Ok(false)
    }

    async fn load(&self) -> ApiResult<Board<'_>> {
        Ok(Board::new(
            &self.run.drawing,
            steps_of(self.records, self.run).await?,
        ))
    }

    /// Works until the run ends, waits or the time of this job step is up; true when there is more to do.
    async fn work(&self) -> ApiResult<bool> {
        let mut board = self.load().await?;
        let mut tokens = self.run.tokens;
        loop {
            if !self.ours().await? {
                return Ok(false);
            }
            if self.began.elapsed() > BUDGET {
                return Ok(true);
            }
            match board.next() {
                Next::Do { node, path } => {
                    let kind = self.run.drawing.node(&node).map_or("", |n| n.kind.as_str());
                    if steps::slow(kind) && self.began.elapsed() > FRESH {
                        return Ok(true);
                    }
                    if let Some(why) = self.over_limits(&board, tokens) {
                        return self
                            .end(End {
                                status: FAILED,
                                error: why,
                                node,
                                ..End::default()
                            })
                            .await;
                    }
                    let step = self.perform(&board, &node, &path).await?;
                    tokens += step.1;
                    board.steps.insert(step.0.key.clone(), step.0);
                }
                Next::Item { key, result } => self.next_item(&mut board, &key, result).await?,
                Next::Busy(key) => {
                    if !self.cut_off(&mut board, &key).await? {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        return Ok(true);
                    }
                }
                Next::Wait => {
                    if self.rest().await? {
                        return Ok(false);
                    }
                    board = self.load().await?;
                }
                Next::Failed(key) => {
                    let step = &board.steps[&key];
                    return self
                        .end(End {
                            status: FAILED,
                            error: format!("{}: {}", step.title, step.error),
                            node: step.node.clone(),
                            output: Value::Null,
                        })
                        .await;
                }
                Next::Finish(key) => return self.finished(&board, &key).await,
                Next::Done(last) => {
                    let output = board.output(last.as_deref());
                    return self
                        .end(End {
                            status: SUCCEEDED,
                            output,
                            ..End::default()
                        })
                        .await;
                }
            }
        }
    }

    /// A "Finish" step: its own result, or the last step's.
    async fn finished(&self, board: &Board<'_>, key: &str) -> ApiResult<bool> {
        let said = &board.steps[key].output;
        let failed = said["status"] == json!(FAILED);
        let message = text_of(&said["message"]);
        let output = if said["output"].is_null() {
            let before = board
                .steps
                .values()
                .filter(|s| s.left().is_some() && !["start", "merge"].contains(&s.kind.as_str()))
                .max_by_key(|s| s.seq);
            board.output(before.map(|s| s.key.as_str()))
        } else {
            said["output"].clone()
        };
        let node = if failed {
            board.steps[key].node.clone()
        } else {
            String::new()
        };
        self.end(End {
            status: if failed { FAILED } else { SUCCEEDED },
            output,
            error: if failed && message.is_empty() {
                "The workflow ended as failed.".into()
            } else {
                message
            },
            node,
        })
        .await
    }

    /// The limit the run has reached, in words.
    fn over_limits(&self, board: &Board<'_>, tokens: i64) -> Option<String> {
        let own = &self.run.drawing.limits;
        let most = limit(own.max_steps, self.settings.max_steps_per_run);
        if i64::try_from(board.steps.len()).unwrap_or(i64::MAX) > most {
            return Some(format!("Stopped after {most} steps, the limit of one run."));
        }
        let most = limit(own.max_tokens, self.settings.max_tokens_per_run);
        if tokens >= most {
            return Some(format!(
                "Stopped after {tokens} AI tokens; one run may use {most}."
            ));
        }
        (board.size() > MAX_DATA).then(|| "Its steps hold too much data for one run.".into())
    }

    /// Every open step waits: the run does too. False when an answer came in the meantime.
    async fn rest(&self) -> ApiResult<bool> {
        let runs = store::of(self.records).runs();
        let set = |status: &str| doc! { "$set": { "status": status, "touchedAt": now() } };
        let rested = runs
            .update_one(
                doc! { "_id": &self.run.id, "orgId": &self.run.org_id, "status": RUNNING, "turn": self.turn },
                set(WAITING),
            )
            .await?;
        if rested.matched_count == 0 {
            return Ok(true);
        }
        if self.load().await?.next() == Next::Wait {
            tell(self.records, self.run, WAITING).await;
            return Ok(true);
        }
        // Answered between the look and the rest. Take the run back, unless the answer woke it already.
        let taken = runs
            .update_one(
                doc! { "_id": &self.run.id, "orgId": &self.run.org_id, "status": WAITING, "turn": self.turn },
                set(RUNNING),
            )
            .await?;
        Ok(taken.matched_count == 0)
    }

    /// A step that says it is running: was it cut off by a restart? Then it runs again, unless that could do
    /// something outside twice. False while another worker may still have it.
    async fn cut_off(&self, board: &mut Board<'_>, key: &str) -> ApiResult<bool> {
        let mut step = board.steps[key].clone();
        let old = step
            .started_at
            .is_none_or(|t| t < store::later(-CUT_OFF_SECONDS));
        if step.turn != self.turn && !old {
            return Ok(false);
        }
        if step.kind == "http" && text_of(&step.input["method"]) != "GET" {
            fail(
                &mut step,
                self.run,
                "The portal restarted during the request, so it may or may not have gone through. Check before you retry.",
                false,
            );
        } else {
            step.status = AGAIN.into();
        }
        self.save(&step).await?;
        board.steps.insert(key.to_owned(), step);
        Ok(true)
    }

    async fn save(&self, step: &Step) -> ApiResult<()> {
        store::of(self.records)
            .steps()
            .replace_one(doc! { "_id": &step.id, "orgId": &step.org_id }, step)
            .upsert(true)
            .await?;
        Ok(())
    }

    /// Runs one step and writes how it went; the step, and the AI tokens it used.
    async fn perform(&self, board: &Board<'_>, id: &str, path: &str) -> ApiResult<(Step, i64)> {
        let key = format!("{path}{id}");
        let run = self.run;
        let node = run
            .drawing
            .node(id)
            .ok_or_else(|| ApiError::internal(&"a step of the order is not in the drawing"))?;
        let mut step = board.steps.get(&key).cloned().unwrap_or_else(|| Step {
            id: new_id(),
            org_id: run.org_id.clone(),
            run: run.id.clone(),
            workflow: run.workflow.clone(),
            key,
            path: path.to_owned(),
            node: id.to_owned(),
            kind: node.kind.clone(),
            ..Step::default()
        });
        let config = kinds::filled(&node.kind, &node.config);
        let scope = board.scope(run, path);
        step.title = node.name();
        step.status = RUNNING.into();
        step.input = steps::rendered(node, &config, &scope);
        step.output = Value::Null;
        step.exit = None;
        step.error.clear();
        step.attempt += 1;
        step.turn = self.turn;
        step.seq = board.last_seq() + 1;
        step.started_at = Some(now());
        step.finished_at = None;
        self.save(&step).await?;
        let input = step.input.clone();
        let ctx = Ctx {
            records: self.records,
            net: self.net,
            settings: &self.settings,
            run,
            node,
            config: &config,
            input: &input,
            scope: &scope,
            step: &step,
        };
        let made = tokio::time::timeout(STEP_LIMIT, steps::execute(&ctx))
            .await
            .unwrap_or_else(|_| steps::failed("It took too long.").into());
        let tokens = made.tokens;
        let out = self.apply(&mut step, made);
        self.save(&step).await?;
        store::of(self.records)
            .runs()
            .update_one(
                doc! { "_id": &run.id, "orgId": &run.org_id },
                doc! { "$inc": { "steps": 1, "tokens": tokens } },
            )
            .await?;
        if let Some(out) = out {
            self.deliver(&mut step, out).await?;
        }
        tell(self.records, run, RUNNING).await;
        Ok((step, tokens))
    }

    /// Writes how it went into the step; what still has to be sent.
    fn apply(&self, step: &mut Step, made: Made) -> Option<Send> {
        step.tokens += made.tokens;
        step.changed = made.changed.or(step.changed.take());
        if let Some(log) = made.log {
            step.log = log;
        }
        match made.did {
            Did::Left { exit, output } => {
                if output.to_string().len() > MAX_OUTPUT {
                    fail(step, self.run, "Its result is too large to keep.", false);
                } else {
                    pass(step, &exit, output);
                }
            }
            Did::End(output) => {
                pass(step, "", output);
                step.exit = None;
            }
            Did::Items(list) => {
                step.status = LOOPING.into();
                step.output = json!({ "list": list, "index": 0, "results": [], "failed": 0 });
            }
            Did::Go => {
                step.status = AGAIN.into();
                step.allowed = false;
            }
            Did::Failed { why, again } => fail(step, self.run, &why, again),
            Did::Wait {
                on,
                until,
                output,
                send,
            } => {
                step.status = WAITING.into();
                step.wait = Some(on.to_owned());
                step.wake_at = Some(until);
                step.output = output;
                step.sent = send.is_none();
                return send;
            }
        }
        None
    }

    /// Sends what a waiting step needs. When that fails the step fails like any other.
    async fn deliver(&self, step: &mut Step, send: Send) -> ApiResult<()> {
        let (records, run) = (self.records, self.run);
        let sent = match send {
            Send::Event(ev) => send_event(records, &ev).await,
            Send::Message(m) => {
                let source = steps::decision_source(step);
                steps::queue(records, run, &source, &m).await.map(|_| ())
            }
            Send::Run { workflow, inputs } => {
                runs::start_child(records, run, step, &workflow, &inputs).await
            }
            Send::Ask(approval) => ask(records, &self.settings, *approval).await,
        };
        match sent {
            Ok(()) => {
                store::of(records)
                    .steps()
                    .update_one(
                        doc! { "_id": &step.id, "orgId": &step.org_id, "attempt": step.attempt },
                        doc! { "$set": { "sent": true } },
                    )
                    .await?;
                step.sent = true;
            }
            Err(e) => {
                fail(step, run, &e.message, true);
                self.save(step).await?;
            }
        }
        Ok(())
    }

    /// Keeps the result of one item and goes on to the next, or leaves the loop.
    async fn next_item(
        &self,
        board: &mut Board<'_>,
        key: &str,
        result: Result<Value, String>,
    ) -> ApiResult<()> {
        let last = board.last_seq();
        let Some(step) = board.steps.get_mut(key) else {
            return Ok(());
        };
        let mut failed = step.output["failed"].as_i64().unwrap_or(0);
        let value = result.unwrap_or_else(|why| {
            failed += 1;
            json!({ "error": why })
        });
        let index = step.output["index"].as_u64().unwrap_or(0) + 1;
        let count = step.output["list"].as_array().map_or(0, Vec::len);
        let mut results = step.output["results"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        results.push(value);
        if index >= count as u64 {
            let output = json!({ "items": results, "count": count, "failed": failed });
            pass(step, "done", output);
            step.seq = last + 1;
        } else {
            step.output["index"] = json!(index);
            step.output["results"] = json!(results);
            step.output["failed"] = json!(failed);
        }
        self.save(&board.steps[key]).await
    }
}

/// Keeps a question and tells whoever may answer it.
async fn ask(records: &Records, settings: &Settings, a: Approval) -> ApiResult<()> {
    let org = a.org_id.as_str();
    let approvals = store::of(records).approvals();
    // A step that asks again closes what it asked before.
    approvals
        .update_many(
            doc! { "orgId": org, "step": &a.step, "status": "open" },
            doc! { "$set": { "status": "cancelled" } },
        )
        .await?;
    approvals.insert_one(&a).await?;
    let to = if a.approvers.is_empty() {
        portal_engine::tenancy::members(&records.db, org)
            .await?
            .into_iter()
            .filter(|m| m.role != "member")
            .map(|m| m.email)
            .take(20)
            .collect()
    } else {
        a.approvers.clone()
    };
    let data = json!({ "id": a.id, "title": a.title, "status": a.status });
    let who = Audience::people(to.clone());
    records.live().publish(org, "approval", data, who).await;
    if settings.notify_approvals {
        let url = format!(
            "{}/o/{org}/approvals",
            portal_engine::config::portal_url("workflows")
        );
        let body = format!(
            "\"{}\" waits for an answer until {}.\n\n{}\n\n{}\n\nAnswer here: {url}",
            a.workflow_name,
            store::iso(a.expires_at)
                .get(..16)
                .unwrap_or_default()
                .replace('T', " "),
            a.title,
            a.message
        );
        for person in to {
            if let Err(e) = runs::mail(records, org, &person, &a.title, &body).await {
                tracing::warn!(error = %e.message, "an approver was not emailed");
            }
        }
    }
    Ok(())
}

/// Every moment that has come: waits and retries that are over, questions nobody answered, answers that never came,
/// runs whose worker is gone. The organizations with runs in line.
pub async fn tick(records: &Records) -> ApiResult<()> {
    let s = store::of(records);
    let due: Vec<Step> = s
        .steps()
        .find(doc! { "status": WAITING, "wakeAt": { "$lte": now() } })
        .sort(doc! { "wakeAt": 1 })
        .limit(500)
        .await?
        .try_collect()
        .await?;
    for step in due {
        overdue(records, &step).await?;
    }
    // Saved as waiting, but the portal stopped before the question went out.
    let unsent: Vec<Step> = s
        .steps()
        .find(doc! { "status": WAITING, "sent": false, "startedAt": { "$lt": store::later(-CUT_OFF_SECONDS) } })
        .limit(500)
        .await?
        .try_collect()
        .await?;
    for step in unsent.iter().filter(|s| s.wait.as_deref() != Some("retry")) {
        let on = [step.wait.as_deref().unwrap_or_default()];
        settle(records, &step.org_id, &step.id, &on, |s, _| {
            s.status = AGAIN.into();
            s.wait = None;
        })
        .await?;
    }
    revive(records).await
}

async fn overdue(records: &Records, step: &Step) -> ApiResult<()> {
    let on = step.wait.clone().unwrap_or_default();
    if ["approval", "unsure", "allow"].contains(&on.as_str()) {
        let closed = store::of(records)
            .approvals()
            .update_many(
                doc! { "orgId": &step.org_id, "step": &step.id, "status": "open" },
                doc! { "$set": { "status": "expired", "answeredAt": now() } },
            )
            .await?;
        if closed.matched_count == 0 {
            return Ok(());
        }
    }
    settle(
        records,
        &step.org_id,
        &step.id,
        &[on.as_str()],
        |s, run| match on.as_str() {
            "time" => {
                let output = s.output.clone();
                pass(s, "next", output);
            }
            "retry" => {
                s.status = AGAIN.into();
                s.wait = None;
                s.wake_at = None;
            }
            "approval" if s.input["whenExpired"] == json!("branch") => {
                pass(s, "expired", json!({ "choice": "expired" }));
            }
            _ => {
                let why = if ["approval", "unsure", "allow"].contains(&on.as_str()) {
                    "Nobody answered in time.".to_owned()
                } else {
                    format!("No answer came within {} minutes.", ANSWER_SECONDS / 60)
                };
                if s.kind == agent::KIND {
                    agent::answered(s, &json!({ "error": why }));
                } else {
                    fail(s, run, &why, false);
                }
            }
        },
    )
    .await?;
    Ok(())
}

/// Runs that say they are running while nobody works on them: their job was cancelled, or the portal stopped.
async fn revive(records: &Records) -> ApiResult<()> {
    let s = store::of(records);
    let quiet: Vec<Run> = s
        .runs()
        .find(
            doc! { "status": RUNNING, "touchedAt": { "$lt": store::later(-CUT_OFF_SECONDS - 60) } },
        )
        .limit(200)
        .await?
        .try_collect()
        .await?;
    for run in quiet {
        let org = run.org_id.as_str();
        let job = match &run.job {
            Some(id) => records.jobs().get(org, id).await?,
            None => None,
        };
        let status = job.as_ref().map_or("", |j| j.status.as_str());
        if status == portal_engine::jobs::CANCELLED {
            let end = End {
                status: STOPPED,
                error: "Stopped from the jobs list.".into(),
                ..End::default()
            };
            finish(records, org, &run.id, &[RUNNING], Some(run.turn), end).await?;
        } else if run.revived >= 3 {
            let end = End {
                status: FAILED,
                error: "It was interrupted again and again. Run it again.".into(),
                ..End::default()
            };
            finish(records, org, &run.id, &[RUNNING], Some(run.turn), end).await?;
        } else if status != portal_engine::jobs::RUNNING {
            s.runs()
                .update_one(
                    doc! { "_id": &run.id, "orgId": org },
                    doc! { "$inc": { "revived": 1 } },
                )
                .await?;
            go(records, org, &run.id, &[RUNNING]).await?;
        }
    }
    Ok(())
}

/// Did this workflow itself change the record the event is about, a moment ago? Then it must not start on it again.
pub async fn own_change(records: &Records, workflow: &str, ev: &Envelope) -> ApiResult<bool> {
    let s = store::of(records);
    let record = text_of(&ev.data["id"]);
    let module = ev.kind.rsplit_once('.').map_or("", |(m, _)| m);
    let name = format!("{module}:{record}");
    let recent = doc! { "orgId": &ev.org_id, "workflow": workflow, "startedAt": { "$gt": store::later(-600) },
    "$or": [{ "changed": &name }, { "touched": &name }] };
    if s.steps().find_one(recent).await?.is_some() {
        return Ok(true);
    }
    let source = text_of(&ev.data["source"]);
    let step = source
        .strip_prefix("workflows.record-actions:")
        .map(step_of);
    let Some(step) = step.filter(|_| ev.kind.ends_with(".created")) else {
        return Ok(false);
    };
    let made = doc! { "_id": step, "orgId": &ev.org_id, "workflow": workflow };
    Ok(s.steps().find_one(made).await?.is_some())
}

/// The step in the id of a record action: an agent numbers the changes it asks for.
fn step_of(id: &str) -> &str {
    id.split('-').next().unwrap_or(id)
}

/// The answer of another portal to a record action.
pub async fn record_answer(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let source = text_of(&ev.data["source"]);
    let Some(id) = source.strip_prefix("workflows.record-actions:") else {
        return Ok(());
    };
    let v = &ev.data["values"];
    settle(
        records,
        &ev.org_id,
        step_of(id),
        &["record"],
        |step, run| {
            if step.kind == agent::KIND {
                // An answer that comes after its time is over belongs to an earlier turn.
                if agent::action_id(step) == id {
                    agent::record_answered(step, &ev.source, v);
                }
                return;
            }
            // Only the portal that was asked can answer.
            let portal = text_of(&step.input["portal"]);
            if portal != ev.source {
                return;
            }
            if v["status"] == json!("done") {
                let module = text_of(&step.input["module"]);
                let record = text_of(&v["record"]);
                step.changed = Some(format!("{portal}.{module}:{record}"));
                step.before = v["before"].clone();
                pass(
                    step,
                    "next",
                    json!({ "record": record, "before": v["before"], "after": v["after"] }),
                );
            } else {
                let why = text_of(&v["error"]);
                step.changed = None;
                fail(
                    step,
                    run,
                    if why.is_empty() {
                        "The portal refused it."
                    } else {
                        &why
                    },
                    true,
                );
            }
        },
    )
    .await?;
    Ok(())
}

/// How Integrations got on with a message.
pub async fn message_answer(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let source = text_of(&ev.data["source"]);
    let Some(id) = source.strip_prefix("workflows.messages:") else {
        return Ok(());
    };
    let v = &ev.data["values"];
    let status = text_of(&v["status"]);
    if !["sent", "delivered", "read", "failed"].contains(&status.as_str()) {
        return Ok(());
    }
    let Some(message) = records.get(&ev.org_id, "messages", id).await? else {
        return Ok(());
    };
    // `workflows.steps:<step>-<attempt>`
    let from = message.source.unwrap_or_default();
    let Some((step, attempt)) = from
        .strip_prefix("workflows.steps:")
        .and_then(|s| s.split_once('-'))
    else {
        return Ok(());
    };
    settle(records, &ev.org_id, step, &["message"], |step, run| {
        if step.attempt.to_string() != attempt {
            return;
        }
        if status == "failed" {
            let why = text_of(&v["error"]);
            fail(
                step,
                run,
                if why.is_empty() {
                    "The message was not sent."
                } else {
                    &why
                },
                true,
            );
        } else {
            let to = step.output["to"].clone();
            pass(
                step,
                "next",
                json!({ "to": to, "status": status, "message": id }),
            );
        }
    })
    .await?;
    Ok(())
}
