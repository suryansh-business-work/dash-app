//! Questions to people: who may answer, what an answer does to the run, and what it teaches about the AI's decisions.

use crate::agent;
use crate::flows::{Who, patch};
use crate::runner::{fail, pass, settle};
use crate::runs::busy;
use crate::steps::decision_source;
use crate::store::{self, AGAIN, Approval, Step, iso, now, short};
use crate::values::text_of;
use futures::TryStreamExt;
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use portal_engine::tenancy::not_your_own;
use serde::Deserialize;
use serde_json::{Map, Value, json};

fn may_answer(a: &Approval, who: &Who) -> bool {
    who.platform
        || if a.approvers.is_empty() {
            who.manager
        } else {
            a.approvers.contains(&who.email.to_lowercase())
        }
}

/// A question, with whether this person may answer it now.
pub fn shown(a: &Approval, who: &Who) -> Value {
    let mut v = a.json();
    v["mayAnswer"] = json!(a.status == "open" && may_answer(a, who));
    v
}

/// The questions this person may answer (managers see every one), newest first; `status` open by default.
pub async fn list(records: &Records, org: &str, who: &Who, status: &str) -> ApiResult<Value> {
    let mut filter = doc! { "orgId": org };
    if status == "closed" {
        filter.insert("status", doc! { "$ne": "open" });
    } else {
        filter.insert("status", "open");
    }
    if !who.manager {
        filter.insert("approvers", who.email.to_lowercase());
    }
    let all: Vec<Approval> = store::of(records)
        .approvals()
        .find(filter)
        .sort(doc! { "createdAt": -1 })
        .limit(200)
        .await?
        .try_collect()
        .await?;
    let items: Vec<Value> = all.iter().map(|a| shown(a, who)).collect();
    Ok(json!({ "items": items }))
}

pub async fn decide(
    records: &Records,
    org: &str,
    who: &Who,
    id: &str,
    choice: &str,
    comment: &str,
) -> ApiResult<Value> {
    let s = store::of(records);
    let a = s
        .approvals()
        .find_one(doc! { "_id": id, "orgId": org })
        .await?
        .filter(|a| who.manager || may_answer(a, who))
        .ok_or_else(|| ApiError::not_found("This question does not exist."))?;
    if !may_answer(&a, who) {
        return Err(ApiError::forbidden(format!(
            "Only {} may answer this.",
            a.approvers.join(", ")
        )));
    }
    if a.kind != "unsure" {
        not_your_own(
            &records.db,
            org,
            &who.email,
            &a.started_by,
            "answer a question of a run you started",
        )
        .await?;
    }
    let Some(option) = a.options.iter().find(|o| o.key == choice) else {
        return Err(ApiError::bad_request("Pick one of the answers."));
    };
    let comment = short(comment.trim(), 2000);
    let taken = s
        .approvals()
        .update_one(
            doc! { "_id": id, "orgId": org, "status": "open" },
            doc! { "$set": { "status": "answered", "choice": choice, "comment": &comment, "by": &who.email,
                "answeredAt": now() } },
        )
        .await?;
    if taken.matched_count == 0 {
        return Err(busy("Somebody answered this already, or its time is up."));
    }
    let by = who.email.clone();
    let mut unsure = None;
    settle(
        records,
        org,
        &a.step,
        &[a.kind.as_str()],
        |step, run| match a.kind.as_str() {
            "allow" if choice == "allow" => {
                step.status = AGAIN.into();
                step.allowed = true;
                step.wait = None;
                step.wake_at = None;
            }
            "allow" if step.kind == agent::KIND => {
                let why = format!("{by} refused this. {comment}");
                agent::answered(step, &json!({ "error": why.trim() }));
            }
            _ if step.kind == agent::KIND => {
                let said = json!({ "answer": option.label, "comment": comment, "by": by });
                agent::answered(step, &said);
            }
            "allow" => fail(
                step,
                run,
                &format!("{by} refused the change. {comment}"),
                false,
            ),
            "unsure" => {
                unsure = Some(step.clone());
                let ai = step.output.clone();
                pass(
                    step,
                    choice,
                    json!({ "choice": choice, "confidence": 100, "reason": comment,
                    "madeBy": "person", "by": by, "ai": ai }),
                );
            }
            _ => pass(
                step,
                choice,
                json!({ "choice": choice, "label": option.label, "comment": comment, "by": by }),
            ),
        },
    )
    .await?;
    if let Some(step) = unsure {
        learned(records, org, who, &step, choice).await?;
    }
    let done = s
        .approvals()
        .find_one(doc! { "_id": id, "orgId": org })
        .await?;
    Ok(done.as_ref().unwrap_or(&a).json())
}

/// A person chose where the AI was not sure: that also judges the AI's choice.
async fn learned(
    records: &Records,
    org: &str,
    who: &Who,
    step: &Step,
    choice: &str,
) -> ApiResult<()> {
    let source = decision_source(step);
    let Some(d) = records.find_by_source(org, "decisions", &source).await? else {
        return Ok(());
    };
    judge(
        records,
        org,
        who,
        &d.id,
        d.values.get("choice").map(text_of).as_deref() == Some(choice),
        choice,
    )
    .await
    .map(|_| ())
}

async fn judge(
    records: &Records,
    org: &str,
    who: &Who,
    id: &str,
    right: bool,
    better: &str,
) -> ApiResult<Value> {
    let better = if right { Value::Null } else { json!(better) };
    let set = json!({ "verdict": if right { "right" } else { "wrong" }, "better": better,
        "reviewedBy": who.email, "reviewedAt": iso(now()) });
    let set = set.as_object().cloned().unwrap_or_default();
    Ok(patch(records, org, "decisions", id, &set, &who.actor())
        .await?
        .json())
}

/// What a person thinks of a decision.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Verdict {
    pub right: bool,
    /// The choice that would have been right.
    pub better: String,
    /// A rule for next time, told to every later decision.
    pub lesson: String,
}

/// Keeps a person's verdict on a decision of the AI, with a lesson for the next ones when they write one.
pub async fn review(
    records: &Records,
    org: &str,
    who: &Who,
    id: &str,
    v: &Verdict,
) -> ApiResult<Value> {
    let (right, better, lesson) = (v.right, v.better.trim(), v.lesson.trim());
    if !who.manager {
        return Err(ApiError::forbidden(
            "Only owners and admins review AI decisions.",
        ));
    }
    let decision = records
        .get(org, "decisions", id)
        .await?
        .ok_or_else(|| ApiError::not_found("This decision does not exist."))?;
    let choices = decision
        .values
        .get("options")
        .map(text_of)
        .unwrap_or_default();
    if !right && !better.is_empty() && !choices.lines().any(|c| c == better) {
        return Err(ApiError::bad_request("Pick one of the choices it had."));
    }
    let out = judge(records, org, who, id, right, better).await?;
    if !lesson.is_empty() {
        let mut values = Map::new();
        values.insert("text".into(), json!(short(lesson, 300)));
        values.insert("active".into(), json!(true));
        let workflow = decision
            .values
            .get("workflowId")
            .map(text_of)
            .unwrap_or_default();
        if records
            .get(org, "workflows", &workflow)
            .await?
            .is_some_and(|w| w.deleted_at.is_none())
        {
            values.insert("workflow".into(), json!(workflow));
        }
        records
            .create(org, "lessons", &values, None, &who.actor())
            .await?;
    }
    Ok(out)
}
