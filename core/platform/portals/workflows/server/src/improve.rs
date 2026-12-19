//! What AI would change in a workflow, from how its runs went. An idea changes nothing by itself: applying one draws it
//! into the workflow as a new version, which still has to be made live.

use crate::builder;
use crate::check::check;
use crate::drawing::Drawing;
use crate::flows::{self, Who};
use crate::insights;
use crate::prompts;
use crate::runs::busy;
use crate::steps::json_in;
use crate::store::{self, iso, later, new_id, now, short, word};
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::ai::AiAsk;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const DAYS: i64 = 30;
const MAX_IDEAS: usize = 5;
/// A press on "Apply" holds the idea this long; after that the portal must have stopped in between.
const HELD_SECONDS: i64 = 240;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Idea {
    #[serde(rename = "_id")]
    pub id: String,
    pub org_id: String,
    pub workflow: String,
    pub title: String,
    /// Why, from the figures.
    pub detail: String,
    /// `low`, `medium` or `high`.
    pub impact: String,
    /// The change in plain words, for the builder.
    pub request: String,
    /// `new`, `applying`, `applied` or `dismissed`.
    pub status: String,
    pub by: String,
    /// The version it was drawn into.
    pub revision: Option<i64>,
    pub held: Option<DateTime>,
    pub at: DateTime,
}

impl Idea {
    fn json(&self) -> Value {
        json!({ "id": self.id, "title": self.title, "detail": self.detail, "impact": self.impact,
            "status": self.status, "by": self.by, "revision": self.revision, "at": iso(self.at) })
    }
}

pub async fn list(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    flows::find(records, org, id).await?;
    let rows: Vec<Idea> = store::of(records)
        .ideas()
        .find(doc! { "orgId": org, "workflow": id })
        .sort(doc! { "at": -1, "_id": 1 })
        .limit(50)
        .await?
        .try_collect()
        .await?;
    Ok(json!({ "items": rows.iter().map(Idea::json).collect::<Vec<_>>() }))
}

/// The errors that stopped runs, most frequent first.
async fn causes(records: &Records, org: &str, id: &str) -> ApiResult<Vec<String>> {
    let rows: Vec<Document> = store::of(records)
        .raw(store::RUNS)
        .aggregate([
            doc! { "$match": { "orgId": org, "workflow": id, "test": false, "status": "failed",
                "createdAt": { "$gt": later(-DAYS * 86_400) } } },
            doc! { "$group": { "_id": { "node": "$errorNode", "error": "$error" }, "count": { "$sum": 1 } } },
            doc! { "$sort": { "count": -1, "_id.error": 1 } },
            doc! { "$limit": 8 },
        ])
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .map(|d| {
            let of = |key: &str| {
                let id = d.get_document("_id").ok();
                id.and_then(|i| i.get_str(key).ok())
                    .unwrap_or_default()
                    .to_owned()
            };
            let error = short(&of("error"), 300);
            format!(
                "- {} times at {}: {error}",
                insights::int(d, "count"),
                of("node")
            )
        })
        .collect())
}

/// Asks AI what would make the workflow better. The ideas nobody used make room for the new ones.
pub async fn ask(records: &Records, org: &str, who: &Who, id: &str) -> ApiResult<Value> {
    flows::editable(records, org, who, id).await?;
    let figures = insights::figures(records, org, id, DAYS).await?;
    if figures["runs"] == json!(0) {
        return Err(busy(format!(
            "It has not run in the last {DAYS} days, so there is nothing to learn from yet."
        )));
    }
    let last = flows::latest(records, org, id).await?;
    let causes = causes(records, org, id).await?;
    let ask = AiAsk::new(prompts::IMPROVE)
        .system(prompts::IMPROVE_RULES)
        .var(
            "drawing",
            serde_json::to_string(&last.drawing).unwrap_or_default(),
        )
        .var("figures", figures.to_string())
        .var(
            "failures",
            if causes.is_empty() {
                "none".to_owned()
            } else {
                causes.join("\n")
            },
        )
        .by(&who.email)
        .schema(
            json!({ "type": "object", "required": ["ideas"], "properties": { "ideas": { "type": "array",
            "maxItems": MAX_IDEAS, "items": { "type": "object", "required": ["title", "detail", "impact", "request"],
            "properties": { "title": { "type": "string" }, "detail": { "type": "string" },
                "impact": { "enum": ["low", "medium", "high"] }, "request": { "type": "string" } } } } } }),
        );
    let said = records.ai().ask_text(org, ask).await?;
    let found = json_in(&said.text).unwrap_or(Value::Null);
    let Some(rows) = found["ideas"].as_array() else {
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            "AI did not answer with ideas. Ask again.",
        ));
    };
    let ideas: Vec<Idea> = rows
        .iter()
        .take(MAX_IDEAS)
        .map(|v| Idea {
            id: new_id(),
            org_id: org.to_owned(),
            workflow: id.to_owned(),
            title: short(&word(v, "title"), 200),
            detail: short(&word(v, "detail"), 1000),
            impact: match word(v, "impact").as_str() {
                i @ ("high" | "medium") => i.to_owned(),
                _ => "low".to_owned(),
            },
            request: short(&word(v, "request"), 2000),
            status: "new".into(),
            by: who.email.clone(),
            revision: None,
            held: None,
            at: now(),
        })
        // The builder needs at least a sentence.
        .filter(|i| !i.title.is_empty() && i.request.chars().count() >= 10)
        .collect();
    let table = store::of(records).ideas();
    table
        .delete_many(doc! { "orgId": org, "workflow": id, "status": "new" })
        .await?;
    if !ideas.is_empty() {
        table.insert_many(&ideas).await?;
    }
    list(records, org, id).await
}

/// Draws an idea into the workflow as its next version. Of two presses one wins.
pub async fn apply(
    records: &Records,
    org: &str,
    who: &Who,
    id: &str,
    idea: &str,
) -> ApiResult<Value> {
    flows::editable(records, org, who, id).await?;
    let table = store::of(records).ideas();
    let free = doc! { "_id": idea, "orgId": org, "workflow": id, "$or": [{ "status": "new" },
    { "status": "applying", "held": { "$lt": later(-HELD_SECONDS) } }] };
    let taken = table
        .find_one_and_update(
            free,
            doc! { "$set": { "status": "applying", "held": now() } },
        )
        .await?
        .ok_or_else(|| busy("This idea was used already, or is being drawn right now."))?;
    let mine = doc! { "_id": idea, "orgId": org, "status": "applying" };
    let done = draw(records, org, who, id, &taken).await;
    let set = match &done {
        Ok(flow) => {
            doc! { "status": "applied", "by": &who.email, "revision": flow["revision"].as_i64() }
        }
        Err(_) => doc! { "status": "new", "held": null },
    };
    table.update_one(mine, doc! { "$set": set }).await?;
    done
}

async fn draw(records: &Records, org: &str, who: &Who, id: &str, idea: &Idea) -> ApiResult<Value> {
    let last = flows::latest(records, org, id).await?;
    let current = Some(&last.drawing);
    let drawn = builder::build(records, org, &who.email, &idea.request, current).await?;
    let drawing: Drawing =
        serde_json::from_value(drawn["drawing"].clone()).map_err(|e| ApiError::internal(&e))?;
    let settings = store::of(records).settings(org).await?;
    let was = check(&last.drawing, &settings.blocked);
    let worse = check(&drawing, &settings.blocked)
        .into_iter()
        .find(|i| i.level == "error" && !was.contains(i));
    if let Some(i) = worse {
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            format!(
                "AI could not draw this without a problem ({}). Nothing was saved. Try again, or change it by hand.",
                i.message
            ),
        ));
    }
    if drawing == last.drawing {
        return Err(busy("AI found nothing to change for this idea."));
    }
    let note = format!("Idea: {}", idea.title);
    flows::save_drawing(records, org, who, id, last.number, drawing, &note).await
}

pub async fn dismiss(
    records: &Records,
    org: &str,
    who: &Who,
    id: &str,
    idea: &str,
) -> ApiResult<Value> {
    flows::editable(records, org, who, id).await?;
    let done = store::of(records)
        .ideas()
        .update_one(
            doc! { "_id": idea, "orgId": org, "workflow": id, "status": "new" },
            doc! { "$set": { "status": "dismissed", "by": &who.email } },
        )
        .await?;
    if done.matched_count == 0 {
        return Err(busy("This idea was used already."));
    }
    list(records, org, id).await
}
