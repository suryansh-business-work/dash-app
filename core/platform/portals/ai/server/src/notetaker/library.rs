//! The Note Taker's prompts in the prompt library. The prompts are shipped with the portal (`notes`) and an organization
//! tunes them; what a notes call really sends is the engine's prompt of the organization. So that people find them with
//! the others, each one has a library prompt of its own (kind "feature") and its AI feature, which links the two and
//! gives the prompt its calls and cost. The library follows the engine's text, and a change a person makes in the library
//! goes to the engine at once, so the next meeting is written with it.

use super::is_private;
use crate::desk::{Desk, bad_field, obj};
use crate::intake::{BY, known_feature};
use crate::library::is_feature;
use crate::util::{text, text_or};
use crate::versions::keep_version;
use portal_engine::ai::PromptEdit;
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use serde_json::{Map, Value, json};

const FEATURE: &str = "ai";
/// The kind of prompt the rules of the notes are (the others are requests).
const RULES_ROLE: &str = "system";

/// The Note Taker's prompts of one organization, as the engine has them.
async fn engine_prompts(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let all = records.ai().prompts(org).await?;
    Ok(all
        .into_iter()
        .filter(|p| p["key"].as_str().is_some_and(is_private))
        .collect())
}

/// The category a new library prompt gets: "general" while the organization still offers it, else its first one.
fn category(records: &Records, org: &str) -> String {
    let def = records.def_for(org);
    let offered: Vec<String> = def
        .modules
        .iter()
        .find(|m| m.id == "prompts")
        .and_then(|m| m.fields.iter().find(|f| f.key == "category"))
        .map(|f| {
            f.options
                .iter()
                .filter(|o| !o.hidden)
                .map(|o| o.value.clone())
                .collect()
        })
        .unwrap_or_default();
    if offered.iter().any(|c| c == "general") {
        "general".into()
    } else {
        offered
            .into_iter()
            .next()
            .unwrap_or_else(|| "general".into())
    }
}

/// Makes sure every Note Taker prompt is in the library with the text the engine has, and that the AI feature of each
/// request links to its prompt and to the rules (which is how the library knows what a prompt cost).
pub async fn sync(records: &Records, org: &str) -> ApiResult<()> {
    let desk = Desk::background(records, [org, BY, org, ""]);
    let mut made: Vec<(String, String, String)> = Vec::new();
    for p in engine_prompts(records, org).await? {
        let key = text_or(&obj(p.clone()), "key");
        let model = text_or(&obj(p.clone()), "model");
        let want = obj(json!({
            "title": p["name"], "key": key, "kind": "feature", "role": p["role"],
            "category": category(records, org), "description": p["description"], "prompt": p["content"],
            "defaultPrompt": p["defaultContent"], "model": (!model.is_empty()).then_some(&model), "status": "approved",
        }));
        let found = records
            .all(org, "prompts", &obj(json!({ "key": key })))
            .await?
            .into_iter()
            .next();
        let row = match found {
            None => desk.create("prompts", &want).await?,
            Some(row) => follow(&desk, row, &want).await?,
        };
        let role = p["role"].as_str().unwrap_or("user").to_owned();
        made.push((key, role, row.id));
    }
    link_features(&desk, &made).await
}

/// The library prompt with the text and model the engine has now.
async fn follow(desk: &Desk, row: RecordView, want: &Map<String, Value>) -> ApiResult<RecordView> {
    let differs = ["prompt", "model"]
        .iter()
        .any(|k| text_or(&row.values, k) != text_or(want, k));
    if !differs {
        return Ok(row);
    }
    let mut values = row.values.clone();
    for k in ["prompt", "model", "defaultPrompt"] {
        match want.get(k) {
            Some(v) if !v.is_null() => values.insert(k.into(), v.clone()),
            _ => values.insert(k.into(), Value::Null),
        };
    }
    keep_version(&desk.records, &desk.org, &row, &values).await?;
    desk.patch("prompts", &row, values).await
}

/// Each request's AI feature names the library prompt of the request and the one of the rules.
async fn link_features(desk: &Desk, made: &[(String, String, String)]) -> ApiResult<()> {
    let rules = made.iter().find(|(_, role, _)| role == RULES_ROLE);
    for (key, _, id) in made.iter().filter(|(_, role, _)| role != RULES_ROLE) {
        let Some(feature) = known_feature(&desk.records, &desk.org, FEATURE, key).await? else {
            continue;
        };
        let mut set = Map::new();
        let mut want = |field: &str, id: &str| {
            if text(&feature.values, field).as_deref() != Some(id) {
                set.insert(field.into(), id.into());
            }
        };
        want("userPrompt", id);
        if let Some((_, _, rules_id)) = rules {
            want("systemPrompt", rules_id);
        }
        if text_or(&feature.values, "description").starts_with("Found by its first call") {
            set.insert(
                "description".into(),
                "Writes the notes of a recorded meeting from its transcript.".into(),
            );
        }
        if !set.is_empty() {
            desk.patch("features", &feature, set).await?;
        }
    }
    Ok(())
}

/// A Note Taker prompt that a person changed in the library: its text and model become the organization's prompt of
/// the engine. The engine's own rules apply (the placeholders the request needs); a refusal names the library field.
pub async fn push(
    records: &Records,
    org: &str,
    values: &Map<String, Value>,
    by: &str,
) -> ApiResult<()> {
    let key = text_or(values, "key");
    if !is_feature(values) || !is_private(&key) {
        return Ok(());
    }
    let ai = records.ai();
    let now = ai.prompt(org, &key).await?;
    let (content, model) = (text_or(values, "prompt"), text_or(values, "model"));
    if now["content"] == json!(content) && now["model"] == json!(model) {
        return Ok(());
    }
    let done = if content == now["defaultContent"].as_str().unwrap_or_default() && model.is_empty()
    {
        ai.reset_prompt(org, &key).await
    } else {
        let edit = PromptEdit {
            content: &content,
            model: Some(model.as_str()).filter(|m| !m.is_empty()),
            enabled: None,
            version: now["version"].as_i64().unwrap_or(0),
        };
        ai.save_prompt(org, &key, &edit, by).await
    };
    done.map(|_| ()).map_err(|e| {
        let why = match &e.extra {
            Some(("fields", Value::Object(f))) => {
                f.get("content").and_then(Value::as_str).map(str::to_owned)
            }
            _ => None,
        };
        match why {
            Some(why) => bad_field("prompt", why),
            None => e,
        }
    })
}
