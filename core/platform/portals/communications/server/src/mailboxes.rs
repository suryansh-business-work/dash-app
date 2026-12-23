//! Mail automation: the inboxes that are read for new emails, how reading each goes, and what Support does with its
//! mails. Integrations signs in, reads and keeps the tokens ([`crate::asks`]); Support opens the tickets and answers,
//! and its rule of each address is copied here from its events, to be seen next to the connection.

use crate::asks;
use crate::desk::{Answer, manager};
use crate::routes::viewer;
use crate::rules::{self, text};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const MODULE: &str = "mailboxes";
pub const EVENTS: [&str; 4] = [
    "support.mailboxes.created",
    "support.mailboxes.updated",
    "support.mailboxes.deleted",
    "support.mailboxes.restored",
];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/mailboxes", get(list_route).post(add_route))
        .route("/o/{org}/mailboxes/{id}/{action}", post(act_route))
}

/// What a person sees of Support's rule.
fn rule(r: &RecordView) -> Value {
    let t = |k: &str| text(&r.values, k);
    json!({
        "address": t("email"), "displayName": t("displayName"), "opens": t("ticketType"), "promise": t("slaLabel"),
        "ai": rules::flag(&r.values, "aiEnabled"), "answers": rules::flag(&r.values, "active"),
        "takes": rules::flag(&r.values, "fromInbox"),
    })
}

/// Every mailbox Integrations may show here with Support's rule for its address, the rules whose address is not
/// connected, and where the other portals are.
pub async fn list(records: &Records, org: &str, actor: &Actor) -> ApiResult<Value> {
    let mut said = asks::look(records, org, "mailbox.accounts", actor).await?;
    let rows = records.all(org, MODULE, &Map::new()).await?;
    // Rows from before, typed by hand, belong to no rule.
    let known: Vec<Value> = rows
        .iter()
        .filter(|r| !text(&r.values, "ruleId").is_empty())
        .map(rule)
        .collect();
    let mut items = said["items"]
        .as_array_mut()
        .map(std::mem::take)
        .unwrap_or_default();
    for m in &mut items {
        let found = known
            .iter()
            .find(|r| r["address"] == m["address"] && r["address"] != "");
        m["rule"] = found.cloned().unwrap_or(Value::Null);
    }
    let alone: Vec<&Value> = known
        .iter()
        .filter(|r| !items.iter().any(|m| m["address"] == r["address"]))
        .collect();
    Ok(json!({
        "items": items, "waiting": alone,
        "support": format!("{}/o/{org}/mail-automation", portal_url("support")),
        "integrations": format!("{}/o/{org}/connections", portal_url("integrations")),
    }))
}

#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct New {
    /// The id of a mailbox whose developer app the new one signs in through.
    pub like: String,
    /// What to call it.
    pub name: String,
}

/// A name for a new mailbox: 1 to 60 characters.
pub fn name_of(name: &str) -> ApiResult<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 60 {
        let why = "Give it a name of at most 60 characters".to_owned();
        return Err(crate::routes::invalid(&[("name", why)]));
    }
    Ok(name)
}

/// Another mailbox; the answer holds the address of the provider's sign-in page.
pub async fn add(records: &Records, org: &str, new: &New, actor: &Actor) -> ApiResult<Value> {
    let name = name_of(&new.name)?;
    let args = json!({ "like": new.like, "name": name });
    asks::ask(records, org, "mailbox.add", args, actor).await
}

/// `connect` (answers the address of the sign-in page), `read`, `stop` or `disconnect`.
pub async fn act(
    records: &Records,
    org: &str,
    id: &str,
    action: &str,
    actor: &Actor,
) -> ApiResult<Value> {
    if !matches!(action, "connect" | "read" | "stop" | "disconnect") {
        return Err(ApiError::not_found("No such action."));
    }
    let args = json!({ "connection": id });
    asks::ask(records, org, &format!("mailbox.{action}"), args, actor).await
}

/// "24 to 48 hours", as Support promises it.
fn promise(v: &Map<String, Value>) -> String {
    let n = |k: &str| v.get(k).and_then(Value::as_f64).filter(|n| *n > 0.0);
    match (n("slaMinHours"), n("slaMaxHours")) {
        (Some(a), Some(b)) if a < b => format!("{a} to {b} hours"),
        (Some(a), None) | (None | Some(_), Some(a)) => format!("{a} hours"),
        (None, None) => String::new(),
    }
}

/// Support saved or deleted the rule of an address.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let id = ev.data["id"].as_str().unwrap_or_default();
    let Some(v) = ev.data["values"].as_object() else {
        return Ok(());
    };
    if ev.source != "support" || id.is_empty() {
        return Ok(());
    }
    let org = &ev.org_id;
    let actor = Actor {
        email: "support@communications".into(),
        hops: ev.hops + 1,
    };
    let email = text(v, "mailbox").to_lowercase();
    let rows = records.all(org, MODULE, &Map::new()).await?;
    let mine = rows.iter().find(|r| text(&r.values, "ruleId") == id);
    let gone = ev.kind.ends_with(".deleted");
    for r in &rows {
        let same = text(&r.values, "email").to_lowercase() == email;
        // Another row of the address, or the rule itself when it is gone.
        let over = if mine.is_some_and(|m| m.id == r.id) {
            gone
        } else {
            same && !gone
        };
        if over {
            records
                .set_deleted(org, MODULE, &r.id, true, None, &actor)
                .await?;
        }
    }
    if gone || email.is_empty() {
        return Ok(());
    }
    let opens = if text(v, "ticketType") == "problem" {
        "problem"
    } else {
        "support"
    };
    let values = json!({
        "ruleId": id, "email": email, "displayName": text(v, "displayName"), "ticketType": opens,
        "slaLabel": promise(v), "aiEnabled": rules::flag(v, "aiEnabled"), "active": rules::flag(v, "active"),
        "fromInbox": rules::flag(v, "fromInbox"),
    });
    let values = values.as_object().cloned().unwrap_or_default();
    let Some(was) = mine else {
        records.create(org, MODULE, &values, None, &actor).await?;
        return Ok(());
    };
    // Support also writes when a mail came; that is no news here.
    if was.values == values {
        return Ok(());
    }
    match records
        .update(org, MODULE, &was.id, &values, was.version, &actor)
        .await?
    {
        Outcome::Conflict(_) => Err(ApiError::internal(&"the mailbox changed meanwhile")),
        _ => Ok(()),
    }
}

async fn list_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> Answer {
    let actor = Actor::person(&viewer(&state, &headers, &org).await?);
    Ok(Json(list(&state.records, &org, &actor).await?))
}

async fn add_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(new): Json<New>,
) -> Answer {
    let actor = manager(&state, &headers, &org).await?;
    Ok(Json(add(&state.records, &org, &new, &actor).await?))
}

async fn act_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, action)): Path<(String, String, String)>,
) -> Answer {
    let actor = manager(&state, &headers, &org).await?;
    Ok(Json(act(&state.records, &org, &id, &action, &actor).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promises_read_well() {
        let of = |a: Value, b: Value| {
            promise(
                json!({ "slaMinHours": a, "slaMaxHours": b })
                    .as_object()
                    .unwrap(),
            )
        };
        assert_eq!(of(json!(24), json!(48)), "24 to 48 hours");
        assert_eq!(of(json!(24), json!(24)), "24 hours");
        assert_eq!(of(Value::Null, json!(12)), "12 hours");
        assert_eq!(of(json!(4), Value::Null), "4 hours");
        assert_eq!(of(Value::Null, json!(0)), "");
    }
}
