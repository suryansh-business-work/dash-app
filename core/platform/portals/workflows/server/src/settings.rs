//! The organization's rules for every workflow: limits, how long runs are kept, what is told by email, and safety.

use crate::flows::Who;
use crate::net;
use crate::store::{self, Settings};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub async fn get(records: &Records, org: &str, who: &Who) -> ApiResult<Value> {
    let s = store::of(records).settings(org).await?;
    Ok(json!({ "settings": s, "mayEdit": who.manager }))
}

fn tidy(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = list
        .iter()
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    out.sort();
    out.dedup();
    out
}

pub async fn save(records: &Records, org: &str, who: &Who, mut next: Settings) -> ApiResult<Value> {
    who.managers_only("change the settings")?;
    let current = store::of(records).settings(org).await?;
    let mut wrong = BTreeMap::new();
    for (key, value, low, high) in [
        ("maxParallelRuns", next.max_parallel_runs, 1, 50),
        ("maxRunsPerDay", next.max_runs_per_day, 1, 100_000),
        ("maxStepsPerRun", next.max_steps_per_run, 5, 2000),
        ("maxTokensPerRun", next.max_tokens_per_run, 1000, 5_000_000),
        ("approvalHours", next.approval_hours, 1, 720),
        ("retentionDays", next.retention_days, 1, 730),
    ] {
        if !(low..=high).contains(&value) {
            wrong.insert(key.to_owned(), format!("Between {low} and {high}."));
        }
    }
    next.ask_first = tidy(&next.ask_first);
    next.blocked = tidy(&next.blocked);
    next.allowed_hosts = tidy(&next.allowed_hosts);
    next.ai_model = next.ai_model.trim().to_owned();
    if next.ai_model.chars().count() > 100 {
        wrong.insert("aiModel".into(), "Use at most 100 characters.".into());
    }
    let portals = portal_engine::catalog::catalog().ids();
    let known = |p: &str| portals.iter().any(|id| id == p);
    if let Some(p) = next.ask_first.iter().find(|p| !known(p)) {
        wrong.insert("askFirst".into(), format!("\"{p}\" is not a portal."));
    }
    let portal_of = |p: &String| p.split('.').next().unwrap_or_default().to_owned();
    if let Some(p) = next.blocked.iter().find(|p| !known(&portal_of(p))) {
        wrong.insert(
            "blocked".into(),
            format!("\"{p}\" is not a portal or portal.module."),
        );
    }
    let bad = next
        .allowed_hosts
        .iter()
        .find(|h| net::address(&format!("https://{h}/"), &[]).is_err());
    if let Some(h) = bad {
        wrong.insert(
            "allowedHosts".into(),
            format!("\"{h}\" is not a public address such as api.example.com."),
        );
    }
    if !wrong.is_empty() {
        return Err(ApiError::invalid(wrong));
    }
    let version = next.version;
    // Pausing everything has its own buttons.
    next.paused = current.paused;
    next.paused_by.clone_from(&current.paused_by);
    next.paused_at.clone_from(&current.paused_at);
    next.version = version + 1;
    if !store::of(records)
        .save_settings(org, &next, version)
        .await?
    {
        return Err(ApiError::conflict(json!(current)));
    }
    get(records, org, who).await
}
