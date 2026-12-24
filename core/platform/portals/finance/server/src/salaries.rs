//! The salaries of a payroll run. HR sends every salary line by event while it drafts a run; when the approved run
//! arrives, each line becomes a `salaries` record here: who is paid, and what the bank did. The records (and so their
//! events, which HR and Logs follow by `hr.payroll-lines:<id>`) never carry an amount. The amounts stay in
//! `_payroll_lines` and are shown only to owners and admins, on the run's page.

use crate::billing::{major, minor};
use crate::gateway;
use crate::intake::BY;
use crate::locks::hold;
use crate::routes::{
    check, log_line, not_own, obj, one, one_error, opt_text, refuse, save, status_of, view,
};
use crate::rules::{self, text};
use futures::TryStreamExt;
use mongodb::Collection;
use mongodb::bson::{Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

pub const EVENTS: &str = "hr.payroll-lines.*";
pub const RUNS: &str = "hr.payroll-runs.updated";
const LINES: &str = "_payroll_lines";
const RUN: &str = "hr.payroll-runs:";
const LINE: &str = "hr.payroll-lines:";
/// Reasons HR's line is held for that a person in Finance cannot lift.
const UNPAYABLE: [&str; 3] = ["Nothing to pay", "Net pay below zero", "No salary set"];

/// One salary line as HR last sent it; the amounts in minor units.
struct Line {
    id: String,
    values: Map<String, Value>,
    net: i64,
}

impl Line {
    fn money(&self, key: &str) -> i64 {
        self.values
            .get(key)
            .and_then(Value::as_f64)
            .map_or(0, minor)
    }
}

/// HR took back a run it had approved: Finance must not release it with the old figures. HR's next approval puts it
/// back to waiting. `withdrawn` is not `returned`, which HR answers by making its run a draft again.
pub async fn withdraw(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let changed = ev.data["changed"]
        .as_array()
        .is_some_and(|c| c.iter().any(|f| f == "status"));
    let (true, Some("draft"), Some(id)) = (
        changed,
        ev.data["values"]["status"].as_str(),
        ev.data["id"].as_str(),
    ) else {
        return Ok(());
    };
    let org = &ev.org_id;
    match records
        .find_by_source(org, "payroll", &format!("{RUN}{id}"))
        .await?
    {
        Some(run) if status_of(&run) == "awaiting-release" => {
            let set = obj(json!({
                "status": "withdrawn", "returnNote": ev.data["values"]["returnNote"], "returnedBy": ev.actor,
            }));
            save(records, org, "payroll", &run, set, BY).await?;
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Keeps what HR's salary lines say, and puts the change on the run when it waits for release.
pub async fn take(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let (Some(id), Some(run)) = (ev.data["id"].as_str(), ev.data["values"]["run"].as_str()) else {
        return Ok(());
    };
    let org = &ev.org_id;
    let lines: Collection<Document> = records.db.collection(LINES);
    let key = format!("{org}|{id}");
    // An older event that comes late changes nothing.
    let newer = doc! { "_id": &key, "at": { "$gt": &ev.occurred_at } };
    if lines.find_one(newer).await?.is_some() {
        return Ok(());
    }
    let gone = ev.kind.ends_with(".deleted");
    lines
        .update_one(
            doc! { "_id": &key },
            doc! { "$set": {
                "orgId": org, "line": id, "run": run, "at": &ev.occurred_at, "gone": gone,
                "values": ev.data["values"].to_string(),
            } },
        )
        .upsert(true)
        .await?;
    match records
        .find_by_source(org, "payroll", &format!("{RUN}{run}"))
        .await?
    {
        Some(r) if status_of(&r) == "awaiting-release" => sync(records, org, &r).await,
        _ => Ok(()),
    }
}

async fn lines_of(records: &Records, org: &str, run: &RecordView) -> ApiResult<Vec<Line>> {
    let Some(id) = run.source.as_deref().and_then(|s| s.strip_prefix(RUN)) else {
        return Ok(Vec::new());
    };
    let coll: Collection<Document> = records.db.collection(LINES);
    let rows: Vec<Document> = coll
        .find(doc! { "orgId": org, "run": id, "gone": { "$ne": true } })
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .filter_map(|d| {
            let values: Map<String, Value> =
                serde_json::from_str(d.get_str("values").ok()?).ok()?;
            let net = values.get("net").and_then(Value::as_f64).map_or(0, minor);
            Some(Line {
                id: d.get_str("line").ok()?.to_owned(),
                values,
                net,
            })
        })
        .collect())
}

/// Why HR's line is not paid with the run, if it is not.
fn held_because(l: &Line) -> Option<String> {
    if l.values.get("held").and_then(Value::as_bool) == Some(true) {
        return Some(text(&l.values, "holdReason").unwrap_or_else(|| "Held by HR".into()));
    }
    let issues: Vec<&str> = l
        .values
        .get("issues")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|i| match i {
            "no-compensation" => Some("No salary set"),
            "no-bank" => Some("No bank account"),
            "negative-net" => Some("Net pay below zero"),
            "unsupported-currency" => Some("Currency not supported"),
            _ => None,
        })
        .collect();
    if !issues.is_empty() {
        return Some(issues.join(", "));
    }
    (l.net <= 0).then(|| "Nothing to pay".to_owned())
}

/// An own payroll event: a run that starts to wait for release gets its salaries from HR's lines.
pub async fn on_run(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if !matches!(
        ev.kind.as_str(),
        "finance.payroll.created" | "finance.payroll.updated"
    ) || ev.data["values"]["status"] != "awaiting-release"
    {
        return Ok(());
    }
    let id = ev.data["id"].as_str().unwrap_or_default();
    match records.get(&ev.org_id, "payroll", id).await? {
        Some(r) if r.deleted_at.is_none() && status_of(&r) == "awaiting-release" => {
            sync(records, &ev.org_id, &r).await
        }
        _ => Ok(()),
    }
}

fn run_lock(id: &str) -> String {
    format!("payroll:{id}")
}

async fn salaries(records: &Records, org: &str, run: &str) -> ApiResult<Vec<RecordView>> {
    records
        .all(org, "salaries", &obj(json!({ "run": run })))
        .await
}

/// Makes the run's salaries what HR's lines say. Runs again without harm.
async fn sync(records: &Records, org: &str, run: &RecordView) -> ApiResult<()> {
    hold(records, org, &run_lock(&run.id), async {
        let actor = Actor::person(BY);
        let lines = lines_of(records, org, run).await?;
        let mut have: HashMap<String, RecordView> = salaries(records, org, &run.id)
            .await?
            .into_iter()
            .filter_map(|r| Some((r.source.clone()?, r)))
            .collect();
        for l in &lines {
            let why = held_because(l);
            let v = |k: &str| l.values.get(k).cloned().unwrap_or(Value::Null);
            let values = obj(json!({
                "employee": v("employeeName"), "employeeEmail": v("employeeEmail"), "employeeCode": v("employeeCode"),
                "department": v("department"), "run": run.id, "month": v("month"),
                "status": if why.is_some() { "held" } else { "waiting" }, "holdReason": why,
            }));
            let source = format!("{LINE}{}", l.id);
            match have.remove(&source) {
                Some(r) if values.iter().all(|(k, v)| r.values.get(k) == Some(v)) => {}
                Some(r) => {
                    save(records, org, "salaries", &r, values, BY).await?;
                }
                None => {
                    let values = rules::stamped("salaries", values, None);
                    records
                        .create(org, "salaries", &values, Some(source), &actor)
                        .await?;
                }
            }
        }
        for gone in have.into_values() {
            records
                .set_deleted(org, "salaries", &gone.id, true, None, &actor)
                .await?;
        }
        Ok(())
    })
    .await
}

/// A payroll run with its salaries, how many stand where, and the amounts when `money` is set.
pub async fn page(records: &Records, org: &str, id: &str, money: bool) -> ApiResult<Value> {
    let run = one(records, org, "payroll", id).await?;
    let lines: HashMap<String, Line> = lines_of(records, org, &run)
        .await?
        .into_iter()
        .map(|l| (format!("{LINE}{}", l.id), l))
        .collect();
    let mut counts: HashMap<String, (usize, i64)> = HashMap::new();
    let mut rows = Vec::new();
    for s in salaries(records, org, id).await? {
        let line = s.source.as_ref().and_then(|k| lines.get(k));
        let slot = counts.entry(status_of(&s)).or_default();
        slot.0 += 1;
        slot.1 += line.map_or(0, |l| l.net);
        let mut row = view(&s);
        if let Some(l) = line.filter(|_| money) {
            row["pay"] = json!({
                "gross": major(l.money("gross")), "deductions": major(l.money("deductions")), "net": major(l.net),
                "employer": major(l.money("employer")),
            });
        }
        rows.push(row);
    }
    rows.sort_by(|a, b| {
        a["values"]["employee"]
            .as_str()
            .cmp(&b["values"]["employee"].as_str())
    });
    let totals: Map<String, Value> = ["waiting", "processing", "paid", "failed", "held"]
        .iter()
        .map(|s| {
            let (count, net) = counts.get(*s).copied().unwrap_or_default();
            let net = if money {
                json!(major(net))
            } else {
                Value::Null
            };
            ((*s).to_owned(), json!({ "count": count, "net": net }))
        })
        .collect();
    Ok(json!({ "run": run, "salaries": rows, "totals": totals, "money": money }))
}

/// What happened to some salaries of a released run.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SalaryStep {
    /// The salaries' ids, at most 200.
    pub ids: Vec<String>,
    /// processing (sent to the bank, or sent again after it failed), paid, failed, hold, or release (pay a held one).
    pub outcome: String,
    /// The bank reference, for paid.
    pub reference: String,
    /// Why, for failed and hold.
    pub note: String,
}

/// The status a step leads to, when a salary may take it.
fn next(outcome: &str, status: &str) -> Option<&'static str> {
    match (outcome, status) {
        ("processing", "waiting" | "failed") => Some("processing"),
        ("paid", "waiting" | "processing" | "failed") => Some("paid"),
        // The bank may also send a paid salary back.
        ("failed", "waiting" | "processing" | "paid") => Some("failed"),
        ("hold", "waiting" | "failed") => Some("held"),
        ("release", "held") => Some("waiting"),
        _ => None,
    }
}

async fn move_one(
    records: &Records,
    org: &str,
    by: &str,
    run: &RecordView,
    s: &SalaryStep,
    id: &str,
) -> Result<(), (String, String)> {
    let missing = || {
        (
            String::new(),
            "This salary is not part of the run.".to_owned(),
        )
    };
    let current = match one(records, org, "salaries", id).await {
        Ok(r) if text(&r.values, "run").as_deref() == Some(&run.id) => r,
        _ => return Err(missing()),
    };
    let name = text(&current.values, "employee").unwrap_or_default();
    let no = |why: String| (name.clone(), why);
    not_own(
        records,
        org,
        by,
        &current,
        "employeeEmail",
        "pay your own salary",
    )
    .await
    .map_err(|e| no(e.message))?;
    gateway::free(records, org, by, "salaries", id)
        .await
        .map_err(|e| no(e.message))?;
    let status = status_of(&current);
    let to = next(&s.outcome, &status).ok_or_else(|| {
        no(format!(
            "A salary that is {status} cannot be marked {}.",
            s.outcome
        ))
    })?;
    let held_for = text(&current.values, "holdReason").unwrap_or_default();
    if s.outcome == "release" && UNPAYABLE.iter().any(|u| held_for.contains(u)) {
        return Err(no("There is nothing to pay on this salary.".into()));
    }
    let tries = rules::number(&current.values, "attempts");
    let note = s.note.trim();
    let reference = s.reference.trim();
    let mut set = obj(json!({
        "status": to,
        "log": log_line(&current, by, &s.outcome, if note.is_empty() { reference } else { note }),
    }));
    set.extend(obj(match to {
        "processing" => json!({ "attempts": tries + 1.0, "error": null }),
        "paid" => json!({
            "attempts": tries.max(1.0), "reference": reference, "paidAt": rules::now_rfc3339(), "error": null,
        }),
        "failed" => json!({ "attempts": tries.max(1.0), "error": note, "paidAt": null }),
        "held" => json!({ "holdReason": note }),
        _ => json!({ "holdReason": null }),
    }));
    save(records, org, "salaries", &current, set, by)
        .await
        .map(|_| ())
        .map_err(|e| no(e.message))
}

/// Moves salaries of a released run on. Each is checked on its own: the answer says which were not moved and why.
/// The run is paid once every salary that is not held is, and released again when one comes back or is let go.
pub async fn step(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    s: &SalaryStep,
) -> ApiResult<Value> {
    if s.ids.is_empty() || s.ids.len() > 200 {
        return Err(one_error("ids", "Choose between 1 and 200 salaries."));
    }
    match s.outcome.as_str() {
        "processing" | "release" => {}
        "paid" => {
            if s.reference.trim().is_empty() || s.reference.trim().chars().count() > 200 {
                return Err(one_error("reference", "Enter the bank reference."));
            }
        }
        "failed" => check(rules::required_note(
            &s.note,
            500,
            "Say why the payment failed.",
        ))?,
        "hold" => check(rules::required_note(&s.note, 500, "Say why it is held."))?,
        _ => {
            return Err(one_error(
                "outcome",
                "Choose processing, paid, failed, hold or release.",
            ));
        }
    }
    hold(records, org, &run_lock(id), async {
        let run = one(records, org, "payroll", id).await?;
        if !matches!(status_of(&run).as_str(), "released" | "completed") {
            return Err(refuse(
                "Release the payroll run before paying its salaries.",
            ));
        }
        let mut skipped = Vec::new();
        for one_id in &s.ids {
            if let Err((employee, why)) = move_one(records, org, by, &run, s, one_id).await {
                skipped.push(json!({ "id": one_id, "employee": employee, "why": why }));
            }
        }
        let done = s.ids.len() - skipped.len();
        if done == 0 {
            let why = skipped[0]["why"].as_str().unwrap_or_default().to_owned();
            return Err(refuse(why));
        }
        let finished = close_run(records, org, by, &run).await?;
        Ok(json!({ "done": done, "skipped": skipped, "completed": finished }))
    })
    .await
}

/// A run is paid once every salary that is not held is, and open again when one comes back. Answers whether it is paid.
async fn close_run(records: &Records, org: &str, by: &str, run: &RecordView) -> ApiResult<bool> {
    let now: Vec<String> = salaries(records, org, &run.id)
        .await?
        .iter()
        .map(status_of)
        .collect();
    // What is held is not part of this payment: paying it later opens the run again.
    let finished = now.iter().any(|s| s == "paid")
        && now.iter().all(|s| matches!(s.as_str(), "paid" | "held"));
    let set = match (finished, status_of(run).as_str()) {
        (true, "released") => json!({
            "status": "completed", "completedAt": rules::now_rfc3339(), "completedBy": by,
        }),
        (false, "completed") => json!({
            "status": "released", "completedAt": null, "completedBy": null,
        }),
        _ => return Ok(finished),
    };
    save(records, org, "payroll", run, obj(set), by).await?;
    Ok(finished)
}

/// What a salary is paid through the gateway, with its run: a released one, the net of HR's line.
pub async fn to_pay(
    records: &Records,
    org: &str,
    salary: &RecordView,
) -> ApiResult<(RecordView, i64)> {
    let run = text(&salary.values, "run").unwrap_or_default();
    let run = one(records, org, "payroll", &run).await?;
    if status_of(&run) != "released" {
        return Err(refuse(
            "Release the payroll run before paying its salaries.",
        ));
    }
    let lines = lines_of(records, org, &run).await?;
    let mine = |l: &&Line| salary.source.as_deref() == Some(&format!("{LINE}{}", l.id));
    let net = lines.iter().find(mine).map_or(0, |l| l.net);
    Ok((run, net))
}

/// Writes down what the bank did with a salary the gateway paid, and what that makes of its run.
pub async fn bank_said(
    records: &Records,
    org: &str,
    salary: &RecordView,
    set: Map<String, Value>,
) -> ApiResult<()> {
    let run = text(&salary.values, "run").unwrap_or_default();
    hold(records, org, &run_lock(&run), async {
        save(records, org, "salaries", salary, set, BY).await?;
        let run = one(records, org, "payroll", &run).await?;
        close_run(records, org, BY, &run).await.map(|_| ())
    })
    .await
}

/// The bank payment of a whole run.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct RunPaid {
    /// The bank reference of the payment.
    pub reference: String,
}

/// Marks a released run paid in one go, when HR sent no salaries to mark one by one.
pub async fn run_paid(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    p: &RunPaid,
) -> ApiResult<Value> {
    if p.reference.trim().is_empty() || p.reference.trim().chars().count() > 200 {
        return Err(one_error("reference", "Enter the bank reference."));
    }
    hold(records, org, &run_lock(id), async {
        let run = one(records, org, "payroll", id).await?;
        if status_of(&run) != "released" {
            return Err(refuse("Only a released run can be marked paid."));
        }
        if !salaries(records, org, id).await?.is_empty() {
            return Err(refuse("Mark the salaries of this run paid instead."));
        }
        let set = obj(json!({
            "status": "completed", "completedAt": rules::now_rfc3339(), "completedBy": by,
            "paymentReference": opt_text(&p.reference),
        }));
        let saved = save(records, org, "payroll", &run, set, by).await?;
        Ok(json!({ "record": view(&saved) }))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(v: Value) -> Line {
        let values = v.as_object().unwrap().clone();
        let net = values.get("net").and_then(Value::as_f64).map_or(0, minor);
        Line {
            id: "l1".into(),
            values,
            net,
        }
    }

    #[test]
    fn says_why_a_salary_is_held() {
        assert_eq!(
            held_because(&line(json!({ "net": 10.5, "issues": ["pending-leave"] }))),
            None
        );
        for (v, why) in [
            (
                json!({ "net": 10, "held": true, "holdReason": "Notice period" }),
                "Notice period",
            ),
            (json!({ "net": 10, "held": true }), "Held by HR"),
            (
                json!({ "net": 10, "issues": ["no-bank", "no-compensation"] }),
                "No bank account, No salary set",
            ),
            (
                json!({ "net": -5, "issues": ["negative-net"] }),
                "Net pay below zero",
            ),
            (
                json!({ "net": 5, "issues": ["unsupported-currency"] }),
                "Currency not supported",
            ),
            (json!({ "net": 0 }), "Nothing to pay"),
        ] {
            assert_eq!(held_because(&line(v)).as_deref(), Some(why));
        }
    }

    #[test]
    fn a_salary_moves_only_the_allowed_ways() {
        assert_eq!(next("processing", "failed"), Some("processing"));
        assert_eq!(next("paid", "waiting"), Some("paid"));
        assert_eq!(next("failed", "paid"), Some("failed"));
        assert_eq!(next("hold", "failed"), Some("held"));
        assert_eq!(next("release", "held"), Some("waiting"));
        assert_eq!(next("paid", "held"), None);
        assert_eq!(next("paid", "paid"), None);
        assert_eq!(next("hold", "processing"), None);
    }
}
