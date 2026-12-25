//! The dashboards: spend and calls of a window, the AI features, the history by person and app, spend by model, the
//! prompt library, and people's own AI apps.

use crate::calls::{all_time, calls_in, row};
use crate::desk::{Desk, Window, now_iso, obj, pick};
use crate::intake::OWN_CALLS;
use crate::limits;
use crate::stats::{self, Call, FeatureRow, Group};
use crate::util::{iso, text, text_or};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::RecordView;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

type Query = HashMap<String, String>;

/// A value to group by: "other" when a call does not say.
pub fn named_or_other(s: &str) -> String {
    if s.is_empty() { "other" } else { s }.to_owned()
}

/// Calls grouped by feature, under the features' names.
pub fn by_feature(calls: &[&Call], top: usize, names: &HashMap<String, String>) -> Vec<Group> {
    let mut groups = stats::group_by(calls, top, |c| c.feature.clone().unwrap_or_default());
    for g in &mut groups {
        if let Some(n) = names.get(&g.key) {
            g.name.clone_from(n);
        } else if g.key.is_empty() {
            g.name = "Not set".into();
        }
    }
    groups
}

/// How many records have each value of a field, `otherwise` when it is empty.
fn values_of(rows: &[RecordView], key: &str, otherwise: &str) -> Vec<String> {
    rows.iter()
        .map(|r| text(&r.values, key).unwrap_or_else(|| otherwise.to_owned()))
        .collect()
}

fn refs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

impl Desk {
    async fn calls_of(&self, w: &Window) -> ApiResult<Vec<Call>> {
        calls_in(&self.records, &self.org, w.since, w.now + 1).await
    }

    /// The records of a module made in the window.
    async fn made_in(&self, module: &str, w: &Window) -> ApiResult<Vec<RecordView>> {
        let since = iso(w.since);
        Ok(self
            .every(module)
            .await?
            .into_iter()
            .filter(|r| r.created_at >= since)
            .collect())
    }

    pub async fn overview(&self, days: Option<f64>) -> ApiResult<Value> {
        let w = self.window(days).await?;
        let length = w.now - w.since;
        let all = calls_in(&self.records, &self.org, w.since - length, w.now + 1).await?;
        let (current, previous): (Vec<&Call>, Vec<&Call>) =
            all.iter().partition(|c| c.at_ms >= w.since);
        let totals = stats::totals(&current);
        let before = stats::totals(&previous);
        let names = self.feature_names().await?;
        let newest = |some: Vec<&&Call>| -> Vec<Value> {
            some.into_iter().take(10).map(|c| row(c, &names)).collect()
        };
        let checks = self.made_in("checks", &w).await?;
        let risks = values_of(&checks, "risk", "pending");
        let actions = values_of(&checks, "action", "none");
        let statuses = values_of(&checks, "status", "pending");
        let mut runs = self.made_in("flow-runs", &w).await?;
        runs.retain(|r| text_or(&r.values, "mode") != "test");
        let run_status = values_of(&runs, "status", "running");
        let run_channel = values_of(&runs, "channel", "whatsapp");
        let flows = self.every("flows").await?;
        let active = flows
            .iter()
            .filter(|f| text_or(&f.values, "status") == "active")
            .count() as u64;
        Ok(json!({
            "rangeDays": w.days,
            "since": iso(w.since),
            "until": iso(w.now),
            "totals": totals,
            "previous": before,
            "change": stats::change_between(&totals, &before),
            "daily": w.daily(&current),
            "byModel": stats::group_by(&current, 8, |c| c.model.clone()),
            "byFeature": by_feature(&current, 8, &names),
            "byPerson": stats::group_by(&current, 8, |c| c.person.clone()),
            "byChannel": stats::group_by(&current, 8, |c| named_or_other(&c.channel)),
            "byApp": stats::group_by(&current, 8, |c| named_or_other(&c.app)),
            "byProvider": stats::group_by(&current, 8, |c| named_or_other(&c.provider)),
            "recentErrors": newest(current.iter().filter(|c| c.failed()).collect()),
            "latest": newest(current.iter().collect()),
            "unpricedModels": stats::unpriced_models(&current),
            "monitoring": stats::monitoring_summary(&refs(&risks), &refs(&actions), &refs(&statuses)),
            "automation": stats::automation_summary(&refs(&run_status), &refs(&run_channel), active, flows.len() as u64),
        }))
    }

    /* ----------------------------- features ------------------------------ */

    /// Every feature with its usage in the window, and the calls of the window.
    pub async fn feature_rows(&self, w: &Window) -> ApiResult<(Vec<FeatureRow>, Vec<Call>)> {
        let features = self.every("features").await?;
        let prompts = self.every("prompts").await?;
        let calls = self.calls_of(w).await?;
        Ok((stats::feature_rows(&features, &prompts, &calls), calls))
    }

    pub async fn features_dashboard(&self, days: Option<f64>) -> ApiResult<Value> {
        let w = self.window(days).await?;
        let (rows, calls) = self.feature_rows(&w).await?;
        let featured: Vec<&Call> = calls.iter().filter(|c| c.feature.is_some()).collect();
        Ok(json!({
            "rangeDays": w.days,
            "totals": stats::feature_totals(&rows),
            "areas": stats::feature_areas(&rows),
            "daily": w.daily(&featured),
            "features": rows,
        }))
    }

    pub async fn feature_detail(&self, days: Option<f64>) -> ApiResult<Value> {
        let w = self.window(days).await?;
        let (rows, calls) = self.feature_rows(&w).await?;
        let feature = rows
            .into_iter()
            .find(|r| r.id == self.id)
            .ok_or_else(|| ApiError::not_found("That AI feature no longer exists."))?;
        let mine: Vec<&Call> = calls
            .iter()
            .filter(|c| c.feature.as_ref() == Some(&self.id))
            .collect();
        let names = HashMap::from([(feature.id.clone(), feature.name.clone())]);
        let recent: Vec<Value> = mine.iter().take(20).map(|c| row(c, &names)).collect();
        Ok(json!({
            "rangeDays": w.days,
            "daily": w.daily(&mine),
            "byModel": stats::group_by(&mine, 10, |c| c.model.clone()),
            "byPerson": stats::group_by(&mine, 10, |c| c.person.clone()),
            "recent": recent,
            "feature": feature,
        }))
    }

    /// Switch the feature of the address on or off, remembering who did.
    pub async fn switch_feature(&self, enabled: bool) -> ApiResult<RecordView> {
        let feature = self.one("features", "AI feature").await?;
        let change =
            json!({ "enabled": enabled, "switchedBy": self.email, "switchedAt": now_iso() });
        self.patch("features", &feature, obj(change)).await
    }

    /* ------------------------- history and spend ------------------------- */

    pub async fn history(&self, q: &Query) -> ApiResult<Value> {
        let w = self.window(crate::desk::days_of(q)).await?;
        let calls = self.calls_of(&w).await?;
        let wanted = |key: &str, has: &str| {
            pick(q, key).is_none_or(|v| v.to_lowercase() == has.to_lowercase())
        };
        let chosen: Vec<&Call> = calls
            .iter()
            .filter(|c| {
                wanted("person", &c.person)
                    && wanted("channel", &c.channel)
                    && wanted("app", &c.app)
            })
            .collect();
        let by = |top: usize, of: fn(&Call) -> &str| {
            stats::group_by(&chosen, top, |c| named_or_other(of(c)))
        };
        Ok(json!({
            "rangeDays": w.days,
            "totals": stats::totals(&chosen),
            "daily": w.daily(&chosen),
            "byPerson": stats::group_by(&chosen, 50, |c| c.person.clone()),
            "byChannel": by(10, |c| &c.channel),
            "byApp": by(50, |c| &c.app),
            "byDevice": by(20, |c| &c.device),
            "byFeature": by_feature(&chosen, 50, &self.feature_names().await?),
            "byModel": stats::group_by(&chosen, 20, |c| c.model.clone()),
        }))
    }

    pub async fn spend(&self, days: Option<f64>) -> ApiResult<Value> {
        let w = self.window(days).await?;
        let calls = self.calls_of(&w).await?;
        let chosen: Vec<&Call> = calls.iter().collect();
        let rates = self.every("rate-cards").await?;
        Ok(json!({
            "rangeDays": w.days,
            "totals": stats::totals(&chosen),
            "allTime": all_time(&self.records, &self.org).await?,
            "daily": w.daily(&chosen),
            "byTask": stats::group_by(&chosen, 50, |c| c.task.clone()),
            "byModel": stats::group_by(&chosen, 50, |c| c.model.clone()),
            "unpricedModels": stats::unpriced_models(&chosen),
            "rates": rates.iter().map(RecordView::json).collect::<Vec<_>>(),
            "providerPrices": self.provider_prices().await?,
        }))
    }

    pub async fn library_dashboard(&self, days: Option<f64>) -> ApiResult<Value> {
        crate::notetaker::sync_prompts(&self.records, &self.org).await?;
        let w = self.window(days).await?;
        let (rows, _) = self.feature_rows(&w).await?;
        let prompts = self.every("prompts").await?;
        Ok(json!(stats::summarise_library(&prompts, &rows, w.days)))
    }

    /* --------------------------- own AI apps ----------------------------- */

    /// What people did with their own AI apps: the calls the apps made to the portals' tools, and the model usage
    /// that was reported for them.
    pub async fn own_apps(&self, days: Option<f64>) -> ApiResult<Value> {
        let w = self.window(days).await?;
        let calls = self.calls_of(&w).await?;
        let own: Vec<&Call> = calls
            .iter()
            .filter(|c| c.channel == limits::OWN_AI_APP)
            .collect();
        let tools = self.own_calls(&w).await?;
        Ok(json!({
            "rangeDays": w.days,
            "totals": stats::totals(&own),
            "daily": w.daily(&own),
            "byPerson": stats::group_by(&own, 50, |c| c.person.clone()),
            "byModel": stats::group_by(&own, 20, |c| c.model.clone()),
            "tools": OwnTools::of(&tools, &w),
        }))
    }

    async fn own_calls(&self, w: &Window) -> ApiResult<Vec<Document>> {
        let mut rows = self
            .records
            .db
            .collection::<Document>(OWN_CALLS)
            .find(doc! { "orgId": &self.org, "at": { "$gte": DateTime::from_millis(w.since) } })
            .sort(doc! { "at": -1 })
            .limit(50_000)
            .await?;
        let mut out = Vec::new();
        while rows.advance().await? {
            out.push(rows.deserialize_current()?);
        }
        Ok(out)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolGroup {
    key: String,
    calls: u64,
    failed_calls: u64,
    people: u64,
    last_at: Option<String>,
}

/// The calls of people's own AI apps, counted.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OwnTools {
    calls: u64,
    failed_calls: u64,
    writes: u64,
    people: u64,
    daily: Vec<Value>,
    by_person: Vec<ToolGroup>,
    by_app: Vec<ToolGroup>,
    by_client: Vec<ToolGroup>,
    by_tool: Vec<ToolGroup>,
}

fn part<'a>(d: &'a Document, key: &str) -> &'a str {
    d.get_str(key).unwrap_or_default()
}

fn failed(d: &Document) -> bool {
    !d.get_bool("ok").unwrap_or(true)
}

fn people(rows: &[&Document]) -> u64 {
    rows.iter()
        .map(|d| part(d, "person"))
        .collect::<HashSet<_>>()
        .len() as u64
}

/// The busiest first, at most 50.
fn tool_groups(rows: &[&Document], key: impl Fn(&Document) -> String) -> Vec<ToolGroup> {
    let mut groups: BTreeMap<String, Vec<&Document>> = BTreeMap::new();
    for d in rows {
        groups.entry(key(d)).or_default().push(d);
    }
    let mut out: Vec<ToolGroup> = groups
        .into_iter()
        .map(|(key, list)| ToolGroup {
            key: named_or_other(&key),
            calls: list.len() as u64,
            failed_calls: list.iter().filter(|d| failed(d)).count() as u64,
            people: people(&list),
            last_at: list
                .iter()
                .filter_map(|d| d.get_datetime("at").ok())
                .max()
                .map(|t| iso(t.timestamp_millis())),
        })
        .collect();
    out.sort_by_key(|g| std::cmp::Reverse(g.calls));
    out.truncate(50);
    out
}

impl OwnTools {
    fn of(rows: &[Document], w: &Window) -> Self {
        let all: Vec<&Document> = rows.iter().collect();
        let offset = w.settings.utc_offset_minutes;
        let mut days: HashMap<String, u64> = HashMap::new();
        for at in all.iter().filter_map(|d| d.get_datetime("at").ok()) {
            let day = crate::util::day_of(at.timestamp_millis(), offset);
            *days.entry(day).or_default() += 1;
        }
        Self {
            calls: all.len() as u64,
            failed_calls: all.iter().filter(|d| failed(d)).count() as u64,
            writes: all.iter().filter(|d| part(d, "kind") != "read").count() as u64,
            people: people(&all),
            daily: stats::day_keys(w.since, w.now, offset)
                .into_iter()
                .map(|date| json!({ "calls": days.get(&date).copied().unwrap_or(0), "date": date }))
                .collect(),
            by_person: tool_groups(&all, |d| part(d, "person").to_owned()),
            by_app: tool_groups(&all, |d| part(d, "app").to_owned()),
            by_client: tool_groups(&all, |d| part(d, "client").to_owned()),
            by_tool: tool_groups(&all, |d| format!("{}: {}", part(d, "app"), part(d, "tool"))),
        }
    }
}
