//! The MCP tools for AI models: the catalogue, its prices and limits, and which model answers what.

use crate::Integrations;
use crate::ai_catalogue::{self, Limits, OwnPrice};
use crate::ai_defaults;
use crate::oauth::value_str;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct FindArgs {
    /// Part of a model's name, id or provider.
    #[serde(default)]
    query: String,
    /// text, image, audio, video, embedding, moderation or other; empty for all.
    #[serde(default)]
    kind: String,
    /// Only models with a warning: dear, ending, switched off.
    #[serde(default)]
    warnings: bool,
    /// How many, at most 200; 50 when left out.
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SyncArgs {
    /// The AI connection's id, from `list_connections`; empty for every AI connection.
    #[serde(default)]
    connection: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PriceArgs {
    /// The record's id, from `list_ai_catalogue`.
    id: String,
    /// Dollars for a million tokens of question; left out, the price that was read counts again.
    #[serde(default)]
    input: Option<f64>,
    /// Dollars for a million tokens of answer; left out, the price that was read counts again.
    #[serde(default)]
    output: Option<f64>,
    /// The day the model is switched off, like 2027-03-31; empty for what was read.
    #[serde(default)]
    ends: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct DefaultArgs {
    /// chat, quick or reasoning.
    task: String,
    /// The AI connection's id; empty together with the model for no model of its own.
    #[serde(default)]
    connection: String,
    /// The model's id, from `list_ai_catalogue`.
    #[serde(default)]
    model: String,
    /// The features of this kind, like crm.score.user or crm.score.*; left out, they stay as they are.
    #[serde(default)]
    features: Option<Vec<String>>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct LimitArgs {
    /// Dollars for a million tokens of question from which a model is dear; left out for no limit.
    #[serde(default)]
    dear_input: Option<f64>,
    /// Dollars for a million tokens of answer from which a model is dear; left out for no limit.
    #[serde(default)]
    dear_output: Option<f64>,
    /// How many days before a model is switched off people are warned, 1 to 365.
    warn_days: i64,
}

/// The catalogue, cut down to what was asked for.
fn found(v: &mut Value, a: &FindArgs) {
    let q = a.query.trim().to_lowercase();
    let all = v["models"].as_array().cloned().unwrap_or_default();
    let fits: Vec<Value> = all
        .into_iter()
        .filter(|m| {
            let has = |k: &str| value_str(&m[k]).to_lowercase().contains(&q);
            (a.kind.is_empty() || m["kind"] == json!(a.kind))
                && (!a.warnings || m["warning"].as_str().is_some_and(|w| !w.is_empty()))
                && (has("name") || has("model") || has("provider"))
        })
        .collect();
    v["total"] = json!(fits.len());
    v["models"] = fits
        .iter()
        .take(a.limit.unwrap_or(50).min(200))
        .map(|m| {
            let mut short = json!({});
            for k in [
                "id",
                "name",
                "model",
                "provider",
                "connection",
                "kind",
                "status",
                "priceIn",
                "priceOut",
                "priceSource",
                "ends",
                "replacement",
                "contextTokens",
                "vision",
                "reasoning",
                "warning",
            ] {
                short[k] = m[k].clone();
            }
            short
        })
        .collect();
}

pub fn tools(ext: &Arc<Integrations>) -> Vec<McpTool> {
    let (e1, e2) = (ext.clone(), ext.clone());
    vec![
        McpTool::read(
            "list_ai_catalogue",
            "The AI models the organization's connections can use, as they were read last: prices in dollars for a \
             million tokens, when one is switched off, warnings, the limits behind them, and which model answers which \
             kind of question.",
            move |call: ToolCall, a: FindArgs| {
                let ext = e1.clone();
                async move {
                    let mut v =
                        ai_catalogue::overview(&ext, &call.state.records, &call.org).await?;
                    found(&mut v, &a);
                    Ok(v)
                }
            },
        ),
        McpTool::write(
            "sync_ai_models",
            "Read the models of the AI connections from their providers now. It happens once a day anyway.",
            move |call: ToolCall, a: SyncArgs| {
                let ext = e2.clone();
                async move {
                    ai_catalogue::sync_now(&ext, &call.state, &call.org, &a.connection).await
                }
            },
        ),
        McpTool::write(
            "set_ai_model_price",
            "Write the organization's own price or end date of an AI model, when the provider's or the public one is \
             wrong or missing. It only changes the warnings and what people see.",
            |call: ToolCall, a: PriceArgs| async move {
                let p = OwnPrice {
                    input: a.input,
                    output: a.output,
                    ends: a.ends,
                };
                ai_catalogue::set_price(&call.state.records, &call.org, &a.id, &p).await?;
                Ok(json!({ "saved": true }))
            },
        ),
        McpTool::write(
            "set_ai_default",
            "Choose the model that answers one kind of question in every portal (chat, quick or reasoning), or that makes pictures (image), reads aloud (speech) or writes down recordings (transcript). Another \
             model may cost more; the answer says what is wrong with it.",
            |call: ToolCall, a: DefaultArgs| async move {
                let s = ai_defaults::Set {
                    task: a.task,
                    connection: a.connection,
                    model: a.model,
                    features: a.features,
                };
                let warning = ai_defaults::set(&call.state, &call.org, &s).await?;
                let defaults = ai_defaults::json(&call.state.records, &call.org).await?;
                Ok(json!({ "warning": warning, "defaults": defaults }))
            },
        )
        .confirmed(),
        McpTool::write(
            "set_ai_cost_limits",
            "From which price on an AI model counts as dear, and how long before its end people are warned. Nothing is \
             stopped by it: allowances are in the AI portal.",
            |call: ToolCall, a: LimitArgs| async move {
                let l = Limits {
                    dear_input: a.dear_input,
                    dear_output: a.dear_output,
                    warn_days: a.warn_days,
                };
                ai_catalogue::set_limits(&call.state.records, &call.org, l).await?;
                Ok(l.json())
            },
        ),
    ]
}
