//! The WhatsApp templates the provider approved. They are read from the provider, kept as the `templates` module
//! (so the other portals hear `integrations.templates.created`, `.updated` and `.deleted`), and looked up again when
//! a message names one: its language, its header and how many values it needs.

use crate::Integrations;
use crate::adapters::Outbound;
use crate::http::{Ctx, json_or_error};
use crate::oauth::value_str;
use crate::providers::Category;
use crate::routes::{Ext, find, manager};
use crate::store::{self, Conn, Status};
use crate::template_shape::{key_of, read, status};
use crate::whatsapp;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Extension, Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

pub const MODULE: &str = "templates";
const EVERY: Duration = Duration::from_secs(6 * 3600);
const AFTER_ERROR: Duration = Duration::from_secs(3600);
const PAGES: usize = 20;
/// Connections read in one run of the schedule.
const BATCH: i64 = 25;

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/connections/{id}/templates/sync", post(sync_route))
        .layer(Extension(ext))
}

/// Can templates be read from this provider, and what is missing to do it?
pub fn readable(conn: &Conn) -> Result<(), &'static str> {
    let has = |k: &str| !conn.cfg(k).is_empty();
    match conn.provider.id.as_str() {
        "meta-whatsapp" | "wapi" if !has("business_account_id") => Err(
            "Add the WhatsApp Business account id to this connection, and its templates are read from Meta.",
        ),
        "aisensy" if !has("project_id") || conn.secret("project_key").is_empty() => Err(
            "Add the project id and the project API password to this connection, and its templates are read from AiSensy.",
        ),
        "meta-whatsapp" | "wapi" | "aisensy" | "wati" | "gupshup" | "interakt" => Ok(()),
        _ => Err("This provider has no template list."),
    }
}

/// The rows of a page, wherever the provider puts them.
fn rows(v: &Value) -> Vec<Value> {
    [
        "/data",
        "/templates",
        "/message_templates",
        "/messageTemplates",
        "/template",
        "/results/templates",
        "/results",
        "/data/templates",
        "/items",
    ]
    .iter()
    .find_map(|k| v.pointer(k).and_then(Value::as_array))
    .or_else(|| v.as_array())
    .cloned()
    .unwrap_or_default()
}

/// Asks for one page of the provider's list.
fn page(ctx: &Ctx, conn: &Conn, page: usize, after: &str) -> crate::http::Req {
    match conn.provider.id.as_str() {
        "meta-whatsapp" | "wapi" => {
            let req = ctx
                .http
                .get(ctx.url(&format!(
                    "https://graph.facebook.com/{}/{}/message_templates",
                    conn.cfg("api_version"),
                    conn.cfg("business_account_id")
                )))
                .bearer_auth(conn.secret("access_token"))
                .query(&[
                    (
                        "fields",
                        "id,name,language,category,status,components,rejected_reason",
                    ),
                    ("limit", "100"),
                ]);
            if after.is_empty() {
                req
            } else {
                req.query(&[("after", after)])
            }
        }
        "wati" => ctx
            .http
            .get(ctx.url(&format!(
                "{}/api/ext/v3/messageTemplates",
                conn.cfg("api_host").trim_end_matches('/')
            )))
            .bearer_auth(conn.secret("api_token"))
            .query(&[("page_number", page + 1), ("page_size", 100)]),
        "gupshup" => ctx
            .http
            .get(ctx.url(&format!(
                "https://api.gupshup.io/wa/app/{}/template",
                conn.cfg("app_id")
            )))
            .header("apikey", conn.secret("api_key")),
        "interakt" => ctx
            .http
            .get(ctx.url("https://api.interakt.ai/v1/public/track/organization/templates"))
            .header("Authorization", format!("Basic {}", conn.secret("api_key")))
            .query(&[("offset", page * 100), ("limit", 100)]),
        _ => ctx
            .http
            .get(ctx.url(&format!(
                "https://apis.aisensy.com/project-apis/v1/project/{}/wa_template/",
                conn.cfg("project_id")
            )))
            .header("X-AiSensy-Project-API-Pwd", conn.secret("project_key"))
            .query(&[("limit", 100), ("skip", page * 100)]),
    }
}

/// Every template of the connection's account, page after page.
pub async fn fetch(ctx: &Ctx, conn: &Conn) -> Result<Vec<Map<String, Value>>, String> {
    readable(conn)?;
    let mut out: Vec<Map<String, Value>> = Vec::new();
    let mut after = String::new();
    for n in 0..PAGES {
        let res = page(ctx, conn, n, &after).send().await;
        let v = json_or_error(res.map_err(|e| e.to_string())?).await?;
        let found = rows(&v);
        let before = out.len();
        for t in found.iter().filter_map(read) {
            let key = key_of(&t);
            if !out.iter().any(|o| key_of(o) == key) {
                out.push(t);
            }
        }
        after = value_str(&v["paging"]["cursors"]["after"]);
        let more = match conn.provider.id.as_str() {
            "meta-whatsapp" | "wapi" => v["paging"]["next"].is_string() && !after.is_empty(),
            "gupshup" => false,
            // A provider that does not know the paging sends the same page again.
            _ => found.len() >= 100 && out.len() > before,
        };
        if !more {
            break;
        }
    }
    Ok(out)
}

fn actor() -> Actor {
    Actor {
        email: "integrations@events".into(),
        hops: 0,
    }
}

async fn kept(records: &Records, org: &str, conn: &str) -> ApiResult<Vec<RecordView>> {
    let docs: Vec<Document> = records
        .coll(MODULE)
        .find(doc! { "orgId": org, "deletedAt": Bson::Null, "values.connection": conn })
        .await?
        .try_collect()
        .await?;
    Ok(docs.iter().map(RecordView::from_doc).collect())
}

pub fn differs(old: &Map<String, Value>, new: &Map<String, Value>) -> bool {
    let nothing = |v: &Value| v.is_null() || v.as_str() == Some("");
    new.iter().any(|(k, v)| {
        let was = old.get(k).unwrap_or(&Value::Null);
        match (was.as_f64(), v.as_f64()) {
            (Some(a), Some(b)) => (a - b).abs() > f64::EPSILON,
            _ => was != v && !(nothing(was) && nothing(v)),
        }
    })
}

/// Brings the kept templates in line with the provider's list. Only what changed is written, so only that is told.
async fn store_all(
    records: &Records,
    conn: &Conn,
    list: Vec<Map<String, Value>>,
) -> ApiResult<usize> {
    let mut old: HashMap<(String, String), RecordView> = HashMap::new();
    let mut gone = Vec::new();
    for r in kept(records, &conn.org, &conn.id).await? {
        if let Some(twin) = old.insert(key_of(&r.values), r) {
            gone.push(twin);
        }
    }
    let count = list.len();
    for mut t in list {
        let key = key_of(&t);
        t.insert("connection".into(), json!(conn.id));
        t.insert("connectionName".into(), json!(conn.name));
        t.insert("provider".into(), json!(conn.provider.name));
        match old.remove(&key) {
            None => {
                records
                    .create(&conn.org, MODULE, &t, None, &actor())
                    .await?;
            }
            Some(r) if differs(&r.values, &t) => {
                records
                    .update(&conn.org, MODULE, &r.id, &t, r.version, &actor())
                    .await?;
            }
            Some(_) => {}
        }
    }
    gone.extend(old.into_values());
    remove(records, &conn.org, &gone).await?;
    Ok(count)
}

async fn remove(records: &Records, org: &str, rows: &[RecordView]) -> ApiResult<()> {
    for r in rows {
        records
            .set_deleted(org, MODULE, &r.id, true, None, &actor())
            .await?;
    }
    Ok(())
}

/// The connection was removed: its templates go too.
pub async fn forget(records: &Records, org: &str, conn: &str) -> ApiResult<()> {
    let rows = kept(records, org, conn).await?;
    remove(records, org, &rows).await
}

fn later(d: Duration) -> DateTime {
    crate::webhooks::expiry(d)
}

/// Reads the provider's list and keeps it. `None` when another run is reading it right now.
pub async fn sync(ext: &Integrations, records: &Records, d: &Document) -> ApiResult<Option<usize>> {
    let conn = store::open(&ext.vault, d).map_err(ApiError::bad_request)?;
    readable(&conn).map_err(ApiError::bad_request)?;
    let coll = store::coll(&records.db);
    let turn = coll
        .update_one(
            doc! { "_id": &conn.id, "$or": [
            { "templates.busyUntil": { "$exists": false } },
            { "templates.busyUntil": { "$lte": DateTime::now() } }] },
            doc! { "$set": { "templates.busyUntil": later(Duration::from_secs(180)) } },
        )
        .await?;
    if turn.matched_count == 0 {
        return Ok(None);
    }
    let result =
        match crate::calls::logged(records, &conn, "templates", fetch(&ext.ctx, &conn)).await {
            Ok(list) => store_all(records, &conn, list).await,
            Err(e) => Err(ApiError::bad_request(crate::http::truncate(&e, 300))),
        };
    let set = match &result {
        Ok(n) => {
            doc! { "templates.at": store::now(), "templates.count": i64::try_from(*n).unwrap_or(i64::MAX),
            "templates.error": "", "templates.nextAt": later(EVERY) }
        }
        Err(e) => {
            doc! { "templates.error": &e.message, "templates.nextAt": later(AFTER_ERROR) }
        }
    };
    coll.update_one(
        doc! { "_id": &conn.id },
        doc! { "$set": set, "$unset": { "templates.busyUntil": "" } },
    )
    .await?;
    result.map(Some)
}

async fn sync_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    let d = find(&state, &org, &id).await?;
    let count = sync(&ext, &state.records, &d).await?;
    Ok(Json(json!({ "count": count, "busy": count.is_none() })))
}

/// The schedule: every connection whose list is older than a few hours.
pub async fn sweep(ext: &Integrations, records: &Records) -> Result<(), String> {
    let now = DateTime::now();
    let due: Vec<Document> = store::coll(&records.db)
        .find(doc! { "slot": Category::Whatsapp.id(), "active": { "$ne": false },
            "status": Status::Connected.as_str(),
            "$or": [{ "templates.nextAt": { "$exists": false } }, { "templates.nextAt": { "$lte": now } }] })
        .sort(doc! { "templates.nextAt": 1 })
        .limit(BATCH)
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    for d in &due {
        if let Err(e) = sync(ext, records, d).await {
            // A connection without the account id has no list: look again later, quietly.
            store::coll(&records.db)
                .update_one(
                    doc! { "_id": d.get_str("_id").unwrap_or_default() },
                    doc! { "$set": { "templates.nextAt": later(AFTER_ERROR) } },
                )
                .await
                .map_err(|e| e.to_string())?;
            tracing::debug!(error = %e.message, "reading templates failed");
        }
    }
    Ok(())
}

/// Makes the connection's list due now: after a test, or when the provider says that a template changed.
pub async fn due(records: &Records, conn: &str) {
    let res = store::coll(&records.db)
        .update_one(
            doc! { "_id": conn },
            doc! { "$set": { "templates.nextAt": store::now() } },
        )
        .await;
    if let Err(e) = res {
        tracing::warn!(error = %e, "marking the templates as due failed");
    }
}

/// News about templates in a provider's post: approved, refused, paused. A status is kept at once, the list is read
/// again soon.
pub async fn on_post(records: &Records, conn: &Conn, v: &Value) -> ApiResult<bool> {
    let mut news = v["type"] == "template-event";
    let changes: Vec<&Value> = v["entry"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e["changes"].as_array())
        .flatten()
        .filter(|c| value_str(&c["field"]).starts_with("message_template"))
        .collect();
    for change in changes {
        news = true;
        if change["field"] != "message_template_status_update" {
            continue;
        }
        let t = &change["value"];
        let key = (
            value_str(&t["message_template_name"]),
            value_str(&t["message_template_language"]),
        );
        let rows = kept(records, &conn.org, &conn.id).await?;
        if let Some(r) = rows.iter().find(|r| key_of(&r.values) == key) {
            let mut values = r.values.clone();
            values.insert("status".into(), json!(status(&value_str(&t["event"]))));
            let why = value_str(&t["reason"]).replace("NONE", "");
            values.insert("reason".into(), json!(why));
            if differs(&r.values, &values) {
                records
                    .update(&conn.org, MODULE, &r.id, &values, r.version, &actor())
                    .await?;
            }
        }
    }
    if news {
        due(records, &conn.id).await;
    }
    Ok(news)
}

/// What is known of a template, by its name or the provider's id.
pub async fn named(records: &Records, conn: &Conn, name: &str) -> ApiResult<Option<Value>> {
    let all = kept(records, &conn.org, &conn.id).await?;
    Ok(all
        .into_iter()
        .find(|r| {
            let is = |k: &str| r.values.get(k).is_some_and(|v| value_str(v) == name);
            is("name") || is("templateId")
        })
        .map(|r| Value::Object(r.values)))
}

/// Completes a message that names a template with what is known of it, and refuses what WhatsApp would refuse.
/// A template that is not in the list goes out as it is: the list may be older than the template.
pub async fn resolve(records: &Records, conn: &Conn, out: &mut Outbound) -> Result<(), String> {
    let Outbound::Message {
        template: Some(name),
        params,
        options,
        ..
    } = out
    else {
        return Ok(());
    };
    if conn.provider.category != Category::Whatsapp {
        return Ok(());
    }
    let rows: Vec<RecordView> = kept(records, &conn.org, &conn.id)
        .await
        .map_err(|e| e.message)?
        .into_iter()
        .filter(|r| {
            let is = |k: &str| r.values.get(k).is_some_and(|v| value_str(v) == *name);
            is("name") || is("templateId")
        })
        .collect();
    if rows.is_empty() {
        if params.is_empty() {
            params.extend(options.named.iter().map(|(_, v)| v.clone()));
        }
        options.named.clear();
        return Ok(());
    }
    let language = |r: &RecordView| r.values.get("language").map(value_str).unwrap_or_default();
    let wanted = if options.language.is_empty() {
        conn.cfg("language")
    } else {
        options.language.clone()
    };
    let found = match rows.iter().find(|r| language(r) == wanted) {
        Some(r) => r,
        // Asked for no language in particular: the one it has.
        None if options.language.is_empty() => &rows[0],
        None => {
            return Err(format!(
                "The template \"{name}\" has no language \"{wanted}\", only {}.",
                rows.iter().map(language).collect::<Vec<_>>().join(", ")
            ));
        }
    };
    let s = |k: &str| found.values.get(k).map(value_str).unwrap_or_default();
    match s("status").as_str() {
        "rejected" | "paused" | "disabled" => {
            let why = s("reason");
            return Err(format!(
                "The template \"{name}\" is {} at WhatsApp{}.",
                s("status"),
                if why.is_empty() {
                    why
                } else {
                    format!(" ({why})")
                }
            ));
        }
        "pending" => {
            return Err(format!(
                "WhatsApp has not approved the template \"{name}\" yet."
            ));
        }
        _ => {}
    }
    let header = s("header");
    if matches!(header.as_str(), "image" | "video" | "document") {
        if options.media_url.is_none() {
            return Err(format!(
                "The template \"{name}\" starts with a file ({header}): give its address in mediaUrl."
            ));
        }
    } else {
        options.media_url = None;
    }
    let names: Vec<String> = s("variableNames")
        .split(", ")
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .collect();
    if !names.is_empty() && !options.named.is_empty() {
        let mut ordered = Vec::new();
        for n in &names {
            let (_, v) = options
                .named
                .iter()
                .find(|(k, _)| k == n)
                .ok_or_else(|| format!("The template \"{name}\" needs a value for {n}."))?;
            ordered.push((n.clone(), v.clone()));
        }
        *params = ordered.iter().map(|(_, v)| v.clone()).collect();
        options.named = ordered;
    } else if !names.is_empty() && params.len() == names.len() {
        options.named = names.iter().cloned().zip(params.iter().cloned()).collect();
    } else {
        options.named.clear();
    }
    let needs = s("variables").parse::<f64>().unwrap_or(0.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let needs = needs as usize;
    if needs == 0 {
        params.clear();
    } else if params.len() != needs {
        return Err(format!(
            "The template \"{name}\" needs {needs} value{}, the message has {}.",
            if needs == 1 { "" } else { "s" },
            params.len()
        ));
    }
    if let Some(empty) = params.iter().position(|p| p.trim().is_empty()) {
        return Err(format!(
            "Value {} of the template \"{name}\" is empty.",
            empty + 1
        ));
    }
    // WhatsApp's own sign-in templates want the code on their button too.
    options.category = whatsapp::kind(&s("category")).unwrap_or_default().into();
    options.code_button = options.category == "authentication";
    options.language = language(found);
    let id = s("templateId");
    let by_name = s("name");
    *name = if conn.provider.id == "gupshup" && !id.is_empty() {
        id
    } else {
        by_name
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_what_is_missing() {
        use crate::mock_tests::conn;
        assert!(readable(&conn("wapi", json!({}), json!({}))).is_err());
        assert!(readable(&conn("aisensy", json!({ "project_id": "p" }), json!({}))).is_err());
        assert!(readable(&conn("wati", json!({}), json!({}))).is_ok());
        assert!(readable(&conn("smtp", json!({}), json!({}))).is_err());
    }

    #[test]
    fn writes_only_what_changed() {
        let map = |v: Value| v.as_object().unwrap().clone();
        let old = map(json!({ "name": "a", "variables": 2, "footer": null }));
        assert!(!differs(
            &old,
            &map(json!({ "name": "a", "variables": 2.0, "footer": "", "reason": null }))
        ));
        assert!(differs(&old, &map(json!({ "variables": 3 }))));
        assert!(differs(&old, &map(json!({ "footer": "Bye" }))));
    }
}
