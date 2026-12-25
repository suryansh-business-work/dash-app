//! AI call workflows: a conversation drawn as steps (say, ask, read data, check, act, end) with branches between
//! them, and plain words for when the AI enters it. An AI call reads every active workflow (at most ten) described
//! in a few lines each, with the lead's live data; the preview shows exactly those words for a real lead.
//!
//! The lists below are the allow-lists: a step is one of these kinds, reads one of these sources, and runs one of
//! these actions. A workflow is checked whole before every save.

use crate::leads::comms;
use crate::leads::people;
use crate::leads::service;
use crate::rules::text;
use crate::store;
use futures::TryStreamExt;
use mongodb::bson::{self, DateTime, Document, doc};
use portal_engine::clock::Clock;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use portal_engine::tenancy;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

pub const WORKFLOWS: &str = "crm_call_workflows";
pub const KINDS: [&str; 7] = ["start", "say", "ask", "data", "condition", "action", "end"];
pub const SOURCES: [&str; 5] = [
    "lead_profile",
    "previous_calls",
    "lead_stage",
    "notes",
    "agent_profile",
];
pub const ACTIONS: [&str; 3] = ["set_lead_stage", "schedule_callback", "add_note"];
pub const MAX_STEPS: usize = 60;
pub const MAX_BRANCHES: usize = 150;
/// How far from the corner of the canvas a step may stand.
const MOST_AWAY: i32 = 20_000;
/// Active workflows one call reads.
pub const PER_CALL: i64 = 10;
const NOT_FOUND: &str = "Call workflow not found";

/// Where a step may go next, and when.
#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Branch {
    /// The step it goes to.
    pub to: String,
    /// When to take it ("they said yes"); empty: always.
    pub when: String,
}

/// One step of the conversation.
#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Step {
    /// Its id inside the workflow: lowercase letters, digits and dashes.
    pub id: String,
    /// start, say, ask, data, condition, action or end.
    pub kind: String,
    /// What is said, asked or checked.
    pub text: String,
    /// The data a `data` step reads: lead_profile, previous_calls, lead_stage, notes or agent_profile.
    pub source: String,
    /// What an `action` step does: set_lead_stage, schedule_callback or add_note.
    pub action: String,
    /// The stage `set_lead_stage` moves the lead to.
    pub stage: String,
    pub next: Vec<Branch>,
    /// Where the step stands on the canvas.
    pub x: i32,
    pub y: i32,
}

/// A workflow as it is saved.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct WorkflowInput {
    pub name: String,
    pub description: String,
    /// When the AI enters it, in plain words.
    pub entry: String,
    pub active: Option<bool>,
    pub steps: Vec<Step>,
    /// The version it was read at (an update only).
    pub version: Option<i64>,
}

fn id_ok(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn long(s: &str, max: usize) -> bool {
    s.chars().count() > max
}

/// Every mistake, by field (`steps.2.text`).
pub fn check(w: &WorkflowInput) -> BTreeMap<String, String> {
    let mut f = BTreeMap::new();
    let name = w.name.trim();
    if name.chars().count() < 2 || long(name, 120) {
        f.insert("name".into(), "Name must be 2 to 120 characters".into());
    }
    if long(&w.description, 1000) {
        f.insert(
            "description".into(),
            "Keep the description under 1000 characters".into(),
        );
    }
    if w.entry.trim().is_empty() || long(&w.entry, 1000) {
        f.insert(
            "entry".into(),
            "Say when the AI enters this workflow (up to 1000 characters)".into(),
        );
    }
    if w.steps.is_empty() || w.steps.len() > MAX_STEPS {
        f.insert("steps".into(), format!("Add 1 to {MAX_STEPS} steps"));
        return f;
    }
    let ids: Vec<&str> = w.steps.iter().map(|s| s.id.as_str()).collect();
    let mut seen = HashSet::new();
    let mut branches = 0;
    for (i, s) in w.steps.iter().enumerate() {
        let at = |k: &str| format!("steps.{i}.{k}");
        if !id_ok(&s.id) {
            f.insert(
                at("id"),
                "Use lowercase letters, digits and dashes (up to 64)".into(),
            );
        } else if !seen.insert(s.id.as_str()) {
            f.insert(at("id"), "Another step has this id".into());
        }
        if !KINDS.contains(&s.kind.as_str()) {
            f.insert(at("kind"), "Pick a kind of step".into());
        }
        let needs_text = matches!(s.kind.as_str(), "say" | "ask" | "condition");
        if needs_text && s.text.trim().is_empty() {
            f.insert(at("text"), "Write what the AI says, asks or checks".into());
        }
        if long(&s.text, 1000) {
            f.insert(at("text"), "Keep it under 1000 characters".into());
        }
        if s.kind == "data" && !SOURCES.contains(&s.source.as_str()) {
            f.insert(at("source"), "Pick the data to read".into());
        }
        if s.kind == "action" {
            if !ACTIONS.contains(&s.action.as_str()) {
                f.insert(at("action"), "Pick the action".into());
            } else if s.action == "set_lead_stage" && s.stage.trim().is_empty() {
                f.insert(at("stage"), "Pick the stage".into());
            }
        }
        if s.kind == "end" && !s.next.is_empty() {
            f.insert(at("next"), "An end step goes nowhere".into());
        }
        if s.kind != "end" && s.next.is_empty() && i + 1 < w.steps.len() {
            f.insert(at("next"), "Say where the conversation goes next".into());
        }
        for (j, b) in s.next.iter().enumerate() {
            branches += 1;
            if !ids.contains(&b.to.as_str()) || b.to == s.id {
                f.insert(
                    format!("steps.{i}.next.{j}.to"),
                    "Pick another step of this workflow".into(),
                );
            }
            if long(&b.when, 300) {
                f.insert(
                    format!("steps.{i}.next.{j}.when"),
                    "Keep the condition under 300 characters".into(),
                );
            }
        }
        if i > 0 && s.kind == "start" {
            f.insert(at("kind"), "Only the first step is the start".into());
        }
    }
    if branches > MAX_BRANCHES {
        f.insert("steps".into(), format!("At most {MAX_BRANCHES} branches"));
    }
    f
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.trim().replace('"', "'"))
}

/// What one step asks of the AI, in a few words.
pub fn step_line(s: &Step) -> String {
    match s.kind.as_str() {
        "say" => format!("say {}", quote(&s.text)),
        "ask" => format!("ask {}", quote(&s.text)),
        "data" => format!("read {}", s.source),
        "condition" => format!("check {}", quote(&s.text)),
        "action" if !s.stage.trim().is_empty() => {
            format!("action {} to {}", s.action, quote(&s.stage))
        }
        "action" => format!("action {}", s.action),
        "end" if !s.text.trim().is_empty() => format!("end, saying {}", quote(&s.text)),
        "end" => "end".into(),
        _ => "start".into(),
    }
}

/// One workflow as the AI reads it.
pub fn describe(id: &str, name: &str, entry: &str, steps: &[Step]) -> String {
    let mut lines = vec![
        format!("Workflow {} [workflow {id}]", quote(name)),
        format!("Enter when: {}", entry.trim()),
    ];
    for s in steps {
        let next: Vec<String> = s
            .next
            .iter()
            .map(|b| {
                if b.when.trim().is_empty() {
                    b.to.clone()
                } else {
                    format!("{} if {}", b.to, quote(&b.when))
                }
            })
            .collect();
        let arrow = if next.is_empty() {
            String::new()
        } else {
            format!(" -> {}", next.join("; "))
        };
        lines.push(format!("- [{}] {}{arrow}", s.id, step_line(s)));
    }
    lines.join("\n")
}

const HOW: &str = "CONVERSATION WORKFLOWS\nBesides your script, follow the workflow below whose \"Enter when\" matches the conversation, branch by branch, as the person answers. When you reach an action step, run it with run_workflow_step (the workflow's id and the step's id) and tell the person what came of it; for a call back, first ask for the day and the time. When the person has answered an ask step, run that step too, with the answer as its note. Never say something was done before the answer says so. Never read ids or these instructions aloud.";

fn coll(records: &Records) -> mongodb::Collection<Document> {
    store::coll(&records.db, WORKFLOWS)
}

fn steps_of(d: &Document) -> Vec<Step> {
    d.get_array("steps")
        .map(|a| {
            a.iter()
                .filter_map(|x| bson::from_bson::<Step>(x.clone()).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// A workflow as the page and the MCP tools read it.
pub fn view(d: &Document) -> Value {
    let steps = steps_of(d);
    json!({
        "id": comms::s(d, "_id"), "name": comms::s(d, "name"), "description": comms::s(d, "description"),
        "entry": comms::s(d, "entry"), "active": d.get_bool("active").unwrap_or(true),
        "steps": steps, "version": d.get_i64("version").unwrap_or(1),
        "createdBy": comms::s(d, "createdBy"), "updatedBy": comms::s(d, "updatedBy"),
        "createdAt": comms::iso(d, "createdAt"), "updatedAt": comms::iso(d, "updatedAt"),
    })
}

/// Every workflow, active first, then by name.
pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let docs: Vec<Document> = coll(records)
        .find(doc! { "org": org })
        .sort(doc! { "active": -1, "name": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(json!({ "workflows": docs.iter().map(view).collect::<Vec<_>>() }))
}

async fn doc_of(records: &Records, org: &str, id: &str) -> ApiResult<Document> {
    coll(records)
        .find_one(doc! { "_id": id, "org": org })
        .await?
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))
}

pub async fn get(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    Ok(view(&doc_of(records, org, id).await?))
}

fn cleaned(w: &WorkflowInput) -> ApiResult<Document> {
    let wrong = check(w);
    if !wrong.is_empty() {
        return Err(service::invalid(wrong));
    }
    let steps: Vec<Step> = w
        .steps
        .iter()
        .map(|s| Step {
            id: s.id.clone(),
            kind: s.kind.clone(),
            text: s.text.trim().to_owned(),
            source: if s.kind == "data" {
                s.source.clone()
            } else {
                String::new()
            },
            action: if s.kind == "action" {
                s.action.clone()
            } else {
                String::new()
            },
            stage: if s.action == "set_lead_stage" {
                s.stage.trim().to_owned()
            } else {
                String::new()
            },
            x: s.x.clamp(0, MOST_AWAY),
            y: s.y.clamp(0, MOST_AWAY),
            next: s
                .next
                .iter()
                .map(|b| Branch {
                    to: b.to.clone(),
                    when: b.when.trim().to_owned(),
                })
                .collect(),
        })
        .collect();
    Ok(doc! {
        "name": w.name.trim(), "description": w.description.trim(), "entry": w.entry.trim(),
        "active": w.active.unwrap_or(true), "steps": bson::to_bson(&steps).map_err(|e| ApiError::internal(&e))?,
    })
}

pub async fn create(records: &Records, org: &str, w: &WorkflowInput, by: &str) -> ApiResult<Value> {
    let mut d = cleaned(w)?;
    let now = DateTime::now();
    d.extend(doc! {
        "_id": uuid::Uuid::new_v4().simple().to_string(), "org": org, "version": 1_i64,
        "createdBy": by, "updatedBy": by, "createdAt": now, "updatedAt": now,
    });
    coll(records).insert_one(d.clone()).await?;
    Ok(view(&d))
}

/// Saves a change, refused when somebody saved in between.
pub async fn update(
    records: &Records,
    org: &str,
    id: &str,
    w: &WorkflowInput,
    by: &str,
) -> ApiResult<Value> {
    let mut set = cleaned(w)?;
    let current = doc_of(records, org, id).await?;
    let version = current.get_i64("version").unwrap_or(1);
    if w.version.is_some_and(|v| v != version) {
        return Err(ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "Somebody changed this workflow meanwhile. Open it again.",
        ));
    }
    set.extend(doc! { "version": version + 1, "updatedBy": by, "updatedAt": DateTime::now() });
    coll(records)
        .update_one(
            doc! { "_id": id, "org": org, "version": version },
            doc! { "$set": set },
        )
        .await?;
    get(records, org, id).await
}

pub async fn delete(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    doc_of(records, org, id).await?;
    coll(records)
        .delete_one(doc! { "_id": id, "org": org })
        .await?;
    Ok(json!({ "deleted": id }))
}

/// The live data an AI call reads: the lead's, and for whom the agent calls (the team member who started it).
async fn lead_data(records: &Records, org: &str, lead: &str, by: &str) -> ApiResult<Vec<String>> {
    let l = service::lead(records, org, lead).await?;
    let v = &l.values;
    let keep = [
        "name",
        "leadType",
        "pipelineStage",
        "city",
        "company",
        "source",
    ];
    let profile: serde_json::Map<String, Value> = keep
        .iter()
        .filter_map(|k| text(v, k).map(|t| ((*k).to_owned(), json!(t))))
        .collect();
    let calls: Vec<Document> = store::coll(&records.db, comms::COMMS)
        .find(doc! { "org": org, "lead": lead, "type": "CALL", "summary.status": "READY" })
        .sort(doc! { "createdAt": -1 })
        .limit(5)
        .await?
        .try_collect()
        .await?;
    let previous: Vec<Value> = calls
        .iter()
        .map(|d| json!({ "at": comms::iso(d, "createdAt"), "summary": d.get_document("summary").ok().map(|x| comms::s(x, "text")) }))
        .collect();
    let agent = json!({
        "company": tenancy::org_name(&records.db, org).await?,
        "callsFor": people::team_name(records, org, by).await?,
    });
    Ok(vec![
        format!("agent_profile: {agent}"),
        format!("lead_profile: {}", Value::Object(profile)),
        format!(
            "lead_stage: {}",
            json!(text(v, "pipelineStage").unwrap_or_default())
        ),
        format!("previous_calls: {}", json!(previous)),
    ])
}

/// One step of a workflow, with the workflow's name.
pub async fn step(
    records: &Records,
    org: &str,
    workflow: &str,
    id: &str,
) -> ApiResult<Option<(String, Step)>> {
    let d = doc_of(records, org, workflow).await?;
    let found = steps_of(&d).into_iter().find(|s| s.id == id);
    Ok(found.map(|s| (comms::s(&d, "name"), s)))
}

/// The words an AI call reads about the workflows: the chosen one, or every active one (at most ten), with the lead's
/// live data; with the ids of those workflows. Empty when there is none.
pub async fn instructions(
    records: &Records,
    org: &str,
    lead: &str,
    only: Option<&str>,
    by: &str,
) -> ApiResult<(String, Vec<String>)> {
    let filter = match only.filter(|s| !s.is_empty()) {
        Some(id) => doc! { "org": org, "_id": id },
        None => doc! { "org": org, "active": true },
    };
    let docs: Vec<Document> = coll(records)
        .find(filter)
        .sort(doc! { "name": 1 })
        .limit(PER_CALL)
        .await?
        .try_collect()
        .await?;
    if let Some(id) = only.filter(|s| !s.is_empty())
        && docs.is_empty()
    {
        return Err(ApiError::not_found(format!("{NOT_FOUND}: {id}")));
    }
    if docs.is_empty() {
        return Ok(Default::default());
    }
    let mut parts = vec![HOW.to_owned()];
    let live = lead_data(records, org, lead, by).await?;
    parts.push(format!(
        "LIVE DATA (it is {} now, on the organization's clock)\n{}",
        Clock::of(records, org).await?.now().await?,
        live.join("\n")
    ));
    for d in &docs {
        parts.push(describe(
            &comms::s(d, "_id"),
            &comms::s(d, "name"),
            &comms::s(d, "entry"),
            &steps_of(d),
        ));
    }
    let ids = docs.iter().map(|d| comms::s(d, "_id")).collect();
    Ok((parts.join("\n\n"), ids))
}

/// What the AI would read about this workflow on a call with this lead.
pub async fn preview(
    records: &Records,
    org: &str,
    id: &str,
    lead: &str,
    by: &str,
) -> ApiResult<Value> {
    doc_of(records, org, id).await?;
    let (words, _) = instructions(records, org, lead, Some(id), by).await?;
    Ok(json!({ "workflow": id, "lead": lead, "instructions": words }))
}

#[cfg(test)]
mod unit {
    use super::*;

    fn step(id: &str, kind: &str, text: &str, next: &[(&str, &str)]) -> Step {
        Step {
            id: id.into(),
            kind: kind.into(),
            text: text.into(),
            next: next
                .iter()
                .map(|(to, when)| Branch {
                    to: (*to).into(),
                    when: (*when).into(),
                })
                .collect(),
            ..Step::default()
        }
    }

    #[test]
    fn a_workflow_is_described_in_a_few_lines() {
        let steps = vec![
            step("start", "start", "", &[("ask-1", "")]),
            step(
                "ask-1",
                "ask",
                "Are you free \"today\"?",
                &[("bye", "they said no"), ("act", "")],
            ),
            Step {
                id: "act".into(),
                kind: "action".into(),
                action: "set_lead_stage".into(),
                stage: "won".into(),
                next: vec![Branch {
                    to: "bye".into(),
                    when: String::new(),
                }],
                ..Step::default()
            },
            Step {
                id: "data".into(),
                kind: "data".into(),
                source: "notes".into(),
                ..Step::default()
            },
            step("bye", "end", "Thanks", &[]),
        ];
        let text = describe("w1", "Booking", "They want to book", &steps);
        assert!(
            text.starts_with("Workflow \"Booking\" [workflow w1]\nEnter when: They want to book"),
            "{text}"
        );
        assert!(
            text.contains(
                "- [ask-1] ask \"Are you free 'today'?\" -> bye if \"they said no\"; act"
            ),
            "{text}"
        );
        assert!(
            text.contains("- [act] action set_lead_stage to \"won\" -> bye"),
            "{text}"
        );
        assert!(text.contains("- [data] read notes"), "{text}");
        assert!(text.contains("- [bye] end, saying \"Thanks\""), "{text}");
        assert_eq!(step_line(&step("e", "end", "", &[])), "end");
        assert_eq!(
            step_line(&Step {
                kind: "action".into(),
                action: "add_note".into(),
                ..Step::default()
            }),
            "action add_note"
        );
        assert_eq!(step_line(&step("c", "condition", "x", &[])), "check \"x\"");
        assert_eq!(step_line(&step("s", "say", "hi", &[])), "say \"hi\"");
    }

    #[test]
    fn every_mistake_is_said_at_its_field() {
        let w = WorkflowInput {
            name: "x".into(),
            entry: String::new(),
            description: "d".repeat(1001),
            steps: vec![
                step("Bad id", "start", "", &[("nowhere", "")]),
                step("a", "say", "", &[("a", "")]),
                step("a", "fly", "t", &[]),
                Step {
                    id: "d".into(),
                    kind: "data".into(),
                    next: vec![Branch {
                        to: "e".into(),
                        when: "w".repeat(301),
                    }],
                    ..Step::default()
                },
                Step {
                    id: "act".into(),
                    kind: "action".into(),
                    action: "set_lead_stage".into(),
                    next: vec![Branch {
                        to: "e".into(),
                        when: String::new(),
                    }],
                    ..Step::default()
                },
                Step {
                    id: "act2".into(),
                    kind: "action".into(),
                    action: "launch".into(),
                    next: vec![Branch {
                        to: "e".into(),
                        when: String::new(),
                    }],
                    ..Step::default()
                },
                step("s2", "start", "", &[]),
                step("e", "end", "", &[("a", "")]),
            ],
            ..WorkflowInput::default()
        };
        let f = check(&w);
        for k in [
            "name",
            "entry",
            "description",
            "steps.0.id",
            "steps.0.next.0.to",
            "steps.1.text",
            "steps.1.next.0.to",
            "steps.2.id",
            "steps.2.kind",
            "steps.3.source",
            "steps.3.next.0.when",
            "steps.4.stage",
            "steps.5.action",
            "steps.6.kind",
            "steps.6.next",
            "steps.7.next",
        ] {
            assert!(f.contains_key(k), "{k}: {f:?}");
        }
        assert_eq!(
            check(&WorkflowInput {
                name: "ok".into(),
                entry: "e".into(),
                ..WorkflowInput::default()
            })["steps"],
            "Add 1 to 60 steps"
        );
        let many = WorkflowInput {
            name: "ok".into(),
            entry: "e".into(),
            steps: (0..2)
                .map(|i| {
                    step(
                        &format!("s{i}"),
                        "say",
                        "t",
                        &(0..80)
                            .map(|_| (if i == 0 { "s1" } else { "s0" }, ""))
                            .collect::<Vec<_>>(),
                    )
                })
                .collect(),
            ..WorkflowInput::default()
        };
        assert_eq!(check(&many)["steps"], "At most 150 branches");
        let good = WorkflowInput {
            name: "ok".into(),
            entry: "e".into(),
            steps: vec![step("s", "say", "t", &[])],
            ..WorkflowInput::default()
        };
        assert!(check(&good).is_empty());
    }
}
