//! Which model answers which kind of question. A question may name its kind (`task`), or the organization says which
//! features are of a kind ("crm.score.*"). Everything else is ordinary chat. A kind without a model of its own takes
//! chat's, and without that the model of the default AI connection answers.
//!
//! Pictures, speech and transcripts (`media.rs`) have a default too, which takes no features: without one, the first
//! connection that can does the work with its usual model.

use crate::ai_catalogue::{self, one, rows};
use crate::providers::Category;
use crate::routes::{Ext, find, manager};
use crate::store::{self, Conn};
use crate::{Integrations, dispatch};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::put;
use axum::{Extension, Json, Router};
use mongodb::Database;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// One document per organization: `tasks.<task>` with a connection, a model and features.
const COLL: &str = "_ai_defaults";
/// The kinds of question, and what they are for.
pub const TASKS: [(&str, &str, &str); 6] = [
    (
        "chat",
        "Chat and writing",
        "Every question that is of no other kind.",
    ),
    (
        "quick",
        "Short and cheap",
        "Labels, short answers and checks that run often.",
    ),
    (
        "reasoning",
        "Hard thinking",
        "Plans, scores and long analyses, where a good answer matters most.",
    ),
    ("image", "Pictures", "Pictures made from a description."),
    ("speech", "Reading aloud", "Texts read aloud."),
    ("transcript", "Writing down", "Recordings turned into text."),
];
/// What the media kinds are asked as.
const MEDIA: [(&str, &str); 3] = [
    ("image", "image.generate"),
    ("speech", "tts.speak"),
    ("transcript", "stt.transcribe"),
];

/// The work of `media.rs` that a kind stands for; none for a question answered with text.
fn work_of(task: &str) -> Option<&'static str> {
    MEDIA.iter().find(|(id, _)| *id == task).map(|(_, w)| *w)
}

/// The connection and model chosen for a kind of media work; both empty when none is.
pub async fn media(db: &Database, org: &str, work: &str) -> Result<(String, String), String> {
    let Some((task, _)) = MEDIA.iter().find(|(_, w)| *w == work) else {
        return Ok(Default::default());
    };
    let d = kept(db, org).await.map_err(|e| e.to_string())?;
    let c = read(d.as_ref(), task);
    Ok((c.connection, c.model))
}

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/ai-defaults", put(set_route))
        .layer(Extension(ext))
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Choice {
    connection: String,
    model: String,
    features: Vec<String>,
}

fn read(d: Option<&Document>, task: &str) -> Choice {
    let t = d
        .and_then(|d| d.get_document("tasks").ok())
        .and_then(|t| t.get_document(task).ok());
    let s = |k: &str| {
        t.and_then(|t| t.get_str(k).ok())
            .unwrap_or_default()
            .to_owned()
    };
    Choice {
        connection: s("connection"),
        model: s("model"),
        features: t
            .and_then(|t| t.get_array("features").ok())
            .into_iter()
            .flatten()
            .filter_map(|b| b.as_str().map(str::to_owned))
            .collect(),
    }
}

async fn kept(db: &Database, org: &str) -> mongodb::error::Result<Option<Document>> {
    db.collection::<Document>(COLL)
        .find_one(doc! { "_id": org })
        .await
}

/// Is `feature` ("crm.score.user") one that `pattern` ("crm.score.*") means?
fn fits(pattern: &str, feature: &str) -> bool {
    pattern
        .strip_suffix('*')
        .map_or(pattern == feature, |start| feature.starts_with(start))
}

/// Every kind with the model that answers it and what is wrong with that model.
pub async fn json(records: &Records, org: &str) -> ApiResult<Value> {
    let d = kept(&records.db, org).await?;
    let mut out = Vec::new();
    for (id, name, help) in TASKS {
        let c = read(d.as_ref(), id);
        let known = if c.model.is_empty() {
            None
        } else {
            one(records, org, &c.connection, &c.model).await?
        };
        out.push(json!({ "task": id, "name": name, "help": help,
            "kind": match id { "image" => "image", _ if work_of(id).is_some() => "audio", _ => "text" }, "connection": c.connection, "model": c.model,
            "features": c.features, "warning": known.and_then(|k| k.get("warning").cloned()).unwrap_or_else(|| json!("")) }));
    }
    Ok(json!(out))
}

/// The models of a connection that answer some kind of question.
pub async fn used(db: &Database, org: &str, conn: &str) -> ApiResult<Vec<String>> {
    let d = kept(db, org).await?;
    Ok(TASKS
        .iter()
        .map(|(id, _, _)| read(d.as_ref(), id))
        .filter(|c| c.connection == conn && !c.model.is_empty())
        .map(|c| c.model)
        .collect())
}

/// A removed connection answers nothing any more; the features of the kind stay.
pub async fn forget(db: &Database, org: &str, conn: &str) -> ApiResult<()> {
    let coll = db.collection::<Document>(COLL);
    for (id, _, _) in TASKS {
        coll.update_one(
            doc! { "_id": org, format!("tasks.{id}.connection"): conn },
            doc! { "$set": { format!("tasks.{id}.connection"): "", format!("tasks.{id}.model"): "" } },
        )
        .await?;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Set {
    pub task: String,
    /// Empty with an empty model: the kind has no model of its own.
    #[serde(default)]
    pub connection: String,
    #[serde(default)]
    pub model: String,
    /// "portal.feature", or "portal.start*"; left out, they stay as they are.
    #[serde(default)]
    pub features: Option<Vec<String>>,
}

fn features(task: &str, given: &[String]) -> ApiResult<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for f in given.iter().map(|f| f.trim()).filter(|f| !f.is_empty()) {
        let start = f.strip_suffix('*').unwrap_or(f);
        let good = f.len() <= 120
            && start.contains('.')
            && start
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c));
        if !good {
            return Err(ApiError::bad_request(format!(
                "\"{f}\": write a feature like crm.score.user, or crm.score.* for all that start so."
            )));
        }
        if !out.iter().any(|o| o == f) {
            out.push(f.to_owned());
        }
    }
    if task == "chat" && !out.is_empty() {
        return Err(ApiError::bad_request(
            "Chat answers everything else: it takes no features.",
        ));
    }
    if work_of(task).is_some() && !out.is_empty() {
        return Err(ApiError::bad_request("Only questions have features."));
    }
    if out.len() > 50 {
        return Err(ApiError::bad_request("At most 50 features."));
    }
    Ok(out)
}

/// Chooses the model of a kind. Says what is wrong with it, when something is.
pub async fn set(state: &AppState, org: &str, s: &Set) -> ApiResult<String> {
    let records = &state.records;
    if !TASKS.iter().any(|(id, _, _)| *id == s.task) {
        return Err(ApiError::bad_request("Unknown kind of question."));
    }
    let (connection, model) = (s.connection.trim(), s.model.trim());
    if connection.is_empty() != model.is_empty() {
        return Err(ApiError::bad_request("Choose a connection and a model."));
    }
    let mut warning = String::new();
    if !model.is_empty() {
        let d = find(state, org, connection).await?;
        if d.get_str("slot") != Ok(Category::Ai.id()) {
            return Err(ApiError::bad_request("This is not an AI connection."));
        }
        let provider = d.get_str("provider").unwrap_or_default();
        if work_of(&s.task).is_some_and(|w| !crate::media::serves(provider, w)) {
            return Err(ApiError::bad_request("This connection cannot do that."));
        }
        let wanted = match s.task.as_str() {
            "image" => "image",
            "speech" | "transcript" => "audio",
            _ => "text",
        };
        // A connection whose models were never read takes any name; else it has to be one of them.
        let known = one(records, org, connection, model).await?;
        if let Some(k) = &known {
            if k.get("kind").is_some_and(|k| k != wanted) {
                return Err(ApiError::bad_request(if wanted == "text" {
                    "This model does not answer questions with text."
                } else {
                    "This model is not of that kind."
                }));
            }
            warning = crate::oauth::value_str(k.get("warning").unwrap_or(&Value::Null));
        } else if !rows(records, org, doc! { "values.connection": connection })
            .await?
            .is_empty()
            || model.len() > 200
            || model.contains(char::is_whitespace)
        {
            return Err(ApiError::bad_request(
                "The connection has no such model. Read its models again, then choose.",
            ));
        }
    }
    let task = &s.task;
    let mut set = doc! { format!("tasks.{task}.connection"): connection, format!("tasks.{task}.model"): model };
    if let Some(given) = &s.features {
        let given = features(task, given)?;
        set.insert(
            format!("tasks.{task}.features"),
            given.into_iter().map(Bson::String).collect::<Vec<_>>(),
        );
    }
    records
        .db
        .collection::<Document>(COLL)
        .update_one(doc! { "_id": org }, doc! { "$set": set })
        .upsert(true)
        .await?;
    Ok(warning)
}

/// The connection and the model a question goes to when it names no model itself. A connection kept for the portal
/// that asks answers with its own model.
pub async fn pick(
    records: &Records,
    org: &str,
    portal: &str,
    requester: &str,
    task: &str,
    feature: &str,
) -> Result<(Document, String), String> {
    let slot = Category::Ai.id();
    let d = kept(&records.db, org).await.map_err(|e| e.to_string())?;
    let full = format!("{portal}.{feature}");
    let of = |id: &str| read(d.as_ref(), id);
    let questions = || {
        let ids = TASKS.iter().map(|(id, _, _)| *id);
        ids.filter(|id| work_of(id).is_none())
    };
    let kind = questions()
        .find(|id| *id == task)
        .or_else(|| questions().find(|id| of(id).features.iter().any(|f| fits(f, &full))))
        .unwrap_or("chat");
    let choice = [of(kind), of("chat")]
        .into_iter()
        .find(|c| !c.model.is_empty());
    let Some(choice) = choice else {
        let d = dispatch::pick(records, org, portal, requester, slot).await?;
        return Ok((d, String::new()));
    };
    let own = store::coll(&records.db)
        .count_documents(
            doc! { "org": org, "slot": slot, "portals": portal, "active": { "$ne": false } },
        )
        .await
        .map_err(|e| e.to_string())?;
    if own > 0 {
        let d = dispatch::pick(records, org, portal, requester, slot).await?;
        return Ok((d, String::new()));
    }
    let d = dispatch::pick_named(records, org, portal, requester, slot, &choice.connection).await?;
    // A model that was switched off answers nothing: the connection's own does.
    let over = one(records, org, &choice.connection, &choice.model)
        .await
        .map_err(|e| e.message)?
        .is_some_and(|m| m.get("status").is_some_and(|s| s == "ended" || s == "gone"));
    Ok((d, if over { String::new() } else { choice.model }))
}

/// Every (connection, model) that answers something: the kinds' and each connection's own.
pub async fn in_use(db: &Database, org: &str, conns: &[Conn]) -> ApiResult<Vec<(String, String)>> {
    let d = kept(db, org).await?;
    Ok(TASKS
        .iter()
        .map(|(id, _, _)| read(d.as_ref(), id))
        .map(|c| (c.connection, c.model))
        .chain(
            conns
                .iter()
                .filter(|c| c.provider.category == Category::Ai)
                .map(|c| (c.id.clone(), c.cfg("model"))),
        )
        .filter(|(_, m)| !m.is_empty())
        .collect())
}

async fn set_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Set>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    set(&state, &org, &b).await?;
    Ok(Json(
        ai_catalogue::overview(&ext, &state.records, &org).await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_feature_is_named_whole_or_by_its_start() {
        assert!(fits("crm.score.user", "crm.score.user"));
        assert!(!fits("crm.score", "crm.score.user"));
        assert!(fits("crm.score.*", "crm.score.user"));
        assert!(!fits("crm.score.*", "marketing.score.user"));
        let list = |f: &[&str]| f.iter().map(|f| (*f).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            features("quick", &list(&[" crm.a ", "crm.a", "", "crm.*"])).unwrap(),
            list(&["crm.a", "crm.*"])
        );
        for bad in ["*", "crm", "crm.a b", "crm.*.a"] {
            assert!(features("quick", &list(&[bad])).is_err(), "{bad}");
        }
        assert!(features("chat", &list(&["crm.a"])).is_err());
        assert!(features("image", &list(&["crm.a"])).is_err());
        let many: Vec<String> = (0..51).map(|n| format!("crm.f{n}")).collect();
        assert!(features("quick", &many).is_err());
    }
}
