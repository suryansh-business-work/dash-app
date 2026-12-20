//! What AI costs: every question this portal asks is kept with its feature, the agent or person who asked and the
//! tokens it used. Integrations tells what a model costs, in dollars for a million tokens; a question to a model
//! without a price is counted, and said to be without one.

use crate::agents::Agent;
use crate::analytics::window;
use crate::common::refuse;
use crate::store;
use crate::util::{DAY_MS, day_start, now_ms, num, text};
use crate::{runs, whatsapp};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::ai::{AiAsk, extract_json, validate};
use portal_engine::calendar::add_days;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::records::Records;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// One document per question, with the id of the request.
pub const CALLS: &str = "_ai_calls";
const KEEP_DAYS: i64 = 400;
/// Where an answer says which question it belongs to.
const SOURCE: &str = "marketing.ai-requests:";

pub fn bindings() -> [String; 3] {
    [
        "ai-answers.created",
        "deliveries.created",
        "deliveries.updated",
    ]
    .map(|k| format!("integrations.{k}"))
}

/// Adds to the document of a question; its answer and who asked may come in any order, or at the same moment.
async fn note(records: &Records, id: &str, set: Document) -> ApiResult<()> {
    let coll = records.db.collection::<Document>(CALLS);
    let mut tries = 0;
    loop {
        let done = coll
            .update_one(doc! { "_id": id }, doc! { "$set": set.clone() })
            .upsert(true)
            .await;
        match done {
            Err(e) if e.to_string().contains("E11000") && tries < 3 => tries += 1,
            r => {
                r?;
                return Ok(());
            }
        }
    }
}

/// Asks AI for JSON of type `T` and keeps what it took. `feature` is the key of the prompt.
pub async fn ask_json<T: DeserializeOwned + JsonSchema>(
    records: &Records,
    org: &str,
    feature: &str,
    by: &str,
    ask: AiAsk,
) -> ApiResult<T> {
    let schema =
        serde_json::to_value(schemars::schema_for!(T)).map_err(|e| ApiError::internal(&e))?;
    let began = now_ms();
    let answer = records.ai().ask_text(org, ask.schema(schema.clone())).await;
    let ms = now_ms() - began;
    let id = answer.as_ref().map_or_else(
        |_| uuid::Uuid::new_v4().simple().to_string(),
        |a| a.request.clone(),
    );
    let said = answer.and_then(|a| {
        extract_json(&a.text)
            .filter(|v| validate(&schema, v).is_ok())
            .and_then(|v| serde_json::from_value::<T>(v).ok())
            .ok_or_else(|| {
                ApiError::new(
                    axum::http::StatusCode::BAD_GATEWAY,
                    "The AI answer was not in the expected format. Try again.",
                )
            })
    });
    let error = said.as_ref().err().map(|e| e.message.clone());
    let set = doc! {
        "orgId": org, "feature": feature, "by": by, "agent": runs::agent(), "at": began, "ms": ms, "ok": error.is_none(),
        "error": error.clone().unwrap_or_default(), "expireAt": DateTime::from_millis(began + KEEP_DAYS * DAY_MS),
    };
    note(records, &id, set).await?;
    runs::called("AI", feature, ms, error.as_deref(), Some(&id));
    said
}

/// The tokens and model of an answer, as Integrations tells them.
pub async fn on_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let source = ev.data["source"].as_str().unwrap_or_default();
    let Some(id) = source.strip_prefix(SOURCE) else {
        return Ok(());
    };
    let Some(v) = ev.data["values"].as_object() else {
        return Ok(());
    };
    let tokens = |k: &str| num(v, k).unwrap_or(0.0).max(0.0);
    let (given, said) = (tokens("tokensIn"), tokens("tokensOut"));
    if given + said <= 0.0 {
        return Ok(());
    }
    let model = text(v, "model").unwrap_or_default();
    let mut set = doc! { "orgId": &ev.org_id, "in": given, "out": said, "model": &model };
    if let Some(usd) = prices(records, &ev.org_id).await?.cost(&model, given, said) {
        set.insert("usd", usd);
    }
    note(records, id, set).await
}

// ---- Prices ----

/// Dollars for a million tokens in and out, by model.
pub struct Prices(Vec<(String, f64, f64)>);

pub async fn prices(records: &Records, org: &str) -> ApiResult<Prices> {
    let models = whatsapp::mirrored(records, org, whatsapp::MODELS).await?;
    let mut list: Vec<(String, f64, f64)> = models
        .iter()
        .filter_map(|(_, v)| Some((text(v, "model")?, num(v, "priceIn")?, num(v, "priceOut")?)))
        .collect();
    list.sort_by_key(|(m, _, _)| std::cmp::Reverse(m.len()));
    Ok(Prices(list))
}

impl Prices {
    /// A dated version costs what its model does.
    fn cost(&self, model: &str, given: f64, said: f64) -> Option<f64> {
        let same = |m: &str| {
            model == m
                || model
                    .strip_prefix(m)
                    .is_some_and(|rest| rest.starts_with('-'))
        };
        let (_, per_in, per_out) = self.0.iter().find(|(m, _, _)| same(m))?;
        Some((given * per_in + said * per_out) / 1e6)
    }
}

// ---- The report ----

#[derive(Default, Clone)]
pub struct Sum {
    calls: i64,
    failed: i64,
    tokens: f64,
    usd: f64,
    unpriced: i64,
}

impl Sum {
    fn add(&mut self, d: &Document, prices: &Prices) {
        let n = |k: &str| d.get_f64(k).unwrap_or(0.0);
        let (given, said) = (n("in"), n("out"));
        self.calls += 1;
        self.failed += i64::from(d.get_bool("ok") == Ok(false));
        self.tokens += given + said;
        let model = d.get_str("model").unwrap_or_default();
        let usd = d.get_f64("usd").ok();
        match usd.or_else(|| prices.cost(model, given, said)) {
            Some(usd) => self.usd += usd,
            None => self.unpriced += i64::from(given + said > 0.0),
        }
    }

    pub fn json(&self) -> Value {
        json!({ "calls": self.calls, "failed": self.failed, "tokens": self.tokens, "usd": (self.usd * 1e6).round() / 1e6, "unpriced": self.unpriced })
    }
}

async fn calls(records: &Records, filter: Document) -> ApiResult<Vec<Document>> {
    let coll = records.db.collection::<Document>(CALLS);
    let found = coll.find(filter).limit(100_000).await?;
    Ok(found.try_collect().await?)
}

/// What some questions took together.
pub async fn of(records: &Records, org: &str, ids: &[String]) -> ApiResult<Sum> {
    let mut sum = Sum::default();
    if ids.is_empty() {
        return Ok(sum);
    }
    let prices = prices(records, org).await?;
    for d in calls(
        records,
        doc! { "orgId": org, "_id": { "$in": ids.to_vec() } },
    )
    .await?
    {
        sum.add(&d, &prices);
    }
    Ok(sum)
}

/// What AI took from `start` until `end`: together, and by feature, agent, person and model.
pub async fn report(records: &Records, org: &str, start: i64, end: i64) -> ApiResult<Value> {
    let prices = prices(records, org).await?;
    let mut total = Sum::default();
    let mut by: [BTreeMap<String, Sum>; 4] = Default::default();
    let filter = doc! { "orgId": org, "at": { "$gte": start, "$lt": end } };
    for d in calls(records, filter).await? {
        total.add(&d, &prices);
        for (n, key) in ["feature", "agent", "by", "model"].iter().enumerate() {
            let k = d.get_str(key).unwrap_or_default();
            if !k.is_empty() {
                by[n].entry(k.to_owned()).or_default().add(&d, &prices);
            }
        }
    }
    let mut names: HashMap<String, String> = HashMap::new();
    for p in records.ai().prompts(org).await? {
        let get = |k: &str| p[k].as_str().unwrap_or_default().to_owned();
        names.insert(get("key"), get("name"));
    }
    for a in store::find::<Agent>(records, org, doc! {}).await? {
        names.insert(a.id, a.data.name);
    }
    let rows = |m: &BTreeMap<String, Sum>| {
        let mut rows: Vec<(&String, &Sum)> = m.iter().collect();
        rows.sort_by(|a, b| {
            b.1.usd
                .total_cmp(&a.1.usd)
                .then(b.1.tokens.total_cmp(&a.1.tokens))
        });
        rows.into_iter()
            .map(|(k, s)| {
                let mut v = s.json();
                v["key"] = json!(k);
                v["name"] = json!(names.get(k).unwrap_or(k));
                v
            })
            .collect::<Vec<_>>()
    };
    let mut out = total.json();
    for (n, key) in ["byFeature", "byAgent", "byPerson", "byModel"]
        .iter()
        .enumerate()
    {
        out[*key] = json!(rows(&by[n]));
    }
    Ok(out)
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Days {
    /// The first day, yyyy-MM-dd.
    from: String,
    /// The last day, yyyy-MM-dd; at most 366 days later.
    to: String,
}

pub fn tools() -> Vec<McpTool> {
    vec![McpTool::read(
        "get_ai_spending",
        "What Marketing's AI took in a range of days: questions, tokens and dollars, together and by feature, agent, person and model. `unpriced` questions went to a model without a price in Integrations, so the dollars leave them out.",
        |c: ToolCall, d: Days| async move {
            window(&d.from, &d.to).map_err(refuse)?;
            let records = &c.state.records;
            let offset = crate::api_planner::clock(records, &c.org).await?;
            let at = |day: &str| day_start(day, offset).unwrap_or_default();
            report(records, &c.org, at(&d.from), at(&add_days(&d.to, 1))).await
        },
    )]
}

/// The name of an agent that may be gone.
pub async fn agent_name(records: &Records, org: &str, id: &str) -> ApiResult<Option<String>> {
    if id.is_empty() {
        return Ok(None);
    }
    Ok(store::seek::<Agent>(records, org, id)
        .await?
        .map(|a| a.data.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dated_model_costs_what_its_model_does() {
        let p = Prices(vec![
            ("big-mini".into(), 1.0, 2.0),
            ("big".into(), 10.0, 20.0),
        ]);
        assert_eq!(p.cost("big-2026-05", 1e6, 1e6), Some(30.0));
        assert_eq!(p.cost("big-mini-2026", 1e6, 0.0), Some(1.0));
        assert_eq!(p.cost("bigger", 1e6, 0.0), None);
    }
}
