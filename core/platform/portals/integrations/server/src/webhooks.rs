//! What providers post to a connection's address: messages people send, delivery reports and news about templates.
//! Every post is logged with how it ended, without its text. The body itself is kept sealed for three days, only so
//! that it can be handled once more after something was fixed here.

use crate::inbound;
use crate::oauth::value_str;
use crate::receipts;
use crate::rings;
use crate::routes::{Ext, find, manager};
use crate::signatures::{self, Post, Signature, same};
use crate::store::{self, Conn};
use crate::{Integrations, payments, pickup, social_sync, templates};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

pub const LOG: &str = "_webhooks";
pub const BODIES: &str = "_webhook_bodies";
const LOG_DAYS: u64 = 14;
const BODY_HOURS: u64 = 72;
/// A provider posts for all its customers from a few addresses.
const POSTS: Limit = Limit::per_minute(3000, 6000);
/// Refused posts are only counted, not worth a row each.
const REFUSED: Limit = Limit::per_minute(60, 600);

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/webhooks", get(log))
        .route("/o/{org}/webhooks/{id}/replay", post(replay))
        .layer(Extension(ext))
}

/// What providers call: no session, the address itself is the key.
pub fn public_routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/inbound/{id}/{token}", get(receive).post(receive))
        .layer(Extension(ext))
}

pub fn expiry(d: Duration) -> DateTime {
    DateTime::from_system_time(std::time::SystemTime::now() + d)
}

/// An index that removes rows at their `expireAt`.
pub async fn expires(db: &Database, coll: &str) -> mongodb::error::Result<()> {
    db.collection::<Document>(coll)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "expireAt": 1 })
                .options(IndexOptions::builder().expire_after(Duration::ZERO).build())
                .build(),
        )
        .await?;
    Ok(())
}

pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    expires(db, LOG).await?;
    expires(db, BODIES).await?;
    db.collection::<Document>(LOG)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "org": 1, "connection": 1, "at": -1 })
                .build(),
        )
        .await?;
    Ok(())
}

async fn connection(state: &AppState, id: &str, token: &str) -> ApiResult<Document> {
    store::coll(&state.records.db)
        .find_one(doc! { "_id": id })
        .await?
        .filter(|d| inbound::token_of(d).is_some_and(|t| same(t, token)))
        .ok_or_else(|| ApiError::not_found("No such address."))
}

fn pairs(text: &[u8]) -> Vec<(String, String)> {
    url::form_urlencoded::parse(text).into_owned().collect()
}

fn object(fields: &[(String, String)]) -> Value {
    Value::Object(
        fields
            .iter()
            .map(|(k, v)| (k.clone(), json!(v)))
            .collect::<Map<_, _>>(),
    )
}

/// JSON as it is; a form or a query as an object of its fields.
fn parse(body: &[u8], query: &[(String, String)]) -> Option<(Value, Vec<(String, String)>)> {
    if body.is_empty() {
        return (!query.is_empty()).then(|| (object(query), query.to_vec()));
    }
    if let Ok(v) = serde_json::from_slice::<Value>(body)
        && (v.is_object() || v.is_array())
    {
        return Some((v, Vec::new()));
    }
    let fields = pairs(body);
    let form = fields.iter().any(|(_, v)| !v.is_empty())
        && std::str::from_utf8(body).is_ok_and(|s| !s.trim_start().starts_with(['{', '[', '<']));
    form.then(|| (object(&fields), fields))
}

/// Phone numbers and addresses as far as they help to find a message: "+9198•••10", "a•••@acme.com".
pub fn masked(who: &str) -> String {
    let who = who.trim();
    if let Some((name, host)) = who.split_once('@') {
        let head: String = name.chars().take(1).collect();
        return format!("{head}•••@{host}");
    }
    let n = who.chars().count();
    if n < 7 {
        return who.to_owned();
    }
    let head: String = who.chars().take(4).collect();
    let tail: String = who.chars().skip(n - 2).collect();
    format!("{head}•••{tail}")
}

/// What one post held and what came of it.
#[derive(Debug, Default)]
struct Handled {
    messages: usize,
    reports: usize,
    /// Calls that ring.
    calls: usize,
    matched: usize,
    unknown: usize,
    templates: bool,
    /// News of a payment gateway.
    payments: usize,
    /// Comments, chats and mentions of a social account.
    social: usize,
    /// Messages were left alone: the connection is switched off.
    off: bool,
    items: Vec<Value>,
}

impl Handled {
    fn kind(&self) -> &'static str {
        if self.messages > 0 {
            "messages"
        } else if self.calls > 0 {
            "calls"
        } else if self.reports > 0 {
            "reports"
        } else if self.templates {
            "templates"
        } else if self.payments > 0 {
            "payments"
        } else if self.social > 0 {
            "social"
        } else {
            "other"
        }
    }

    fn result(&self) -> &'static str {
        if self.off && self.messages + self.social + self.calls > 0 {
            "off"
        } else if self.kind() == "other" {
            "ignored"
        } else if self.reports > 0 && self.matched == 0 && self.messages == 0 {
            "unknown"
        } else {
            "handled"
        }
    }
}

/// Handles a post. Doing it twice changes nothing: a message has the same event id again, and a delivery only moves
/// forward.
async fn process(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    active: bool,
    posted: &Value,
) -> ApiResult<Handled> {
    let mut h = Handled {
        off: !active,
        ..Handled::default()
    };
    let messages = inbound::read(conn, posted);
    h.messages = messages.len();
    for m in &messages {
        h.items.push(
            json!({ "what": "message", "reference": m.id, "state": m.kind, "who": masked(&m.from) }),
        );
        if active {
            inbound::tell_message(records, conn, m).await?;
        }
    }
    if let Some(ring) = rings::read(conn, posted) {
        h.calls = 1;
        h.items.push(
            json!({ "what": "call", "reference": ring.reference, "state": "ringing", "who": masked(&ring.from) }),
        );
        if active {
            rings::tell(records, conn, &ring).await?;
        }
    }
    let reports = receipts::read(conn, posted);
    h.reports = reports.len();
    h.items.extend(reports.iter().map(|r| {
        json!({ "what": "report", "reference": r.refs.first(), "state": r.state.as_str(), "who": masked(&r.to) })
    }));
    let tally = receipts::apply(records, conn, &reports).await?;
    h.matched = tally.matched;
    h.unknown = tally.unknown;
    h.templates = templates::on_post(records, conn, posted).await?;
    if let Some(news) = payments::hear(records, conn, posted).await? {
        h.payments = 1;
        h.items
            .push(json!({ "what": "payment", "reference": news.reference, "state": news.state, "who": "" }));
    }
    let heard = social_sync::hear(ext, records, conn, active, posted).await;
    let heard = heard.map_err(ApiError::bad_request)?;
    h.social = heard.len();
    h.items.extend(heard);
    h.items.truncate(20);
    Ok(h)
}

/// What the log shows of a post.
fn row(conn: &Conn, sign: Signature, size: usize, end: &ApiResult<Handled>) -> Document {
    let mut d = doc! {
        "_id": uuid::Uuid::new_v4().simple().to_string(), "org": &conn.org, "connection": &conn.id,
        "provider": &conn.provider.id, "at": store::now(), "signature": sign.as_str(),
        "size": i64::try_from(size).unwrap_or(i64::MAX), "replays": 0,
        "expireAt": expiry(Duration::from_secs(LOG_DAYS * 86_400)),
    };
    d.extend(ended(end));
    d
}

fn ended(end: &ApiResult<Handled>) -> Document {
    let n = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    match end {
        Ok(h) => doc! {
            "kind": h.kind(), "result": h.result(), "messages": n(h.messages), "reports": n(h.reports),
            "matched": n(h.matched), "unknown": n(h.unknown), "error": "",
            "items": mongodb::bson::to_bson(&h.items).unwrap_or_default(),
        },
        Err(e) => doc! {
            "kind": "other", "result": "failed", "messages": 0_i64, "reports": 0_i64, "matched": 0_i64,
            "unknown": 0_i64, "error": &e.message, "items": [],
        },
    }
}

fn aad(id: &str) -> String {
    format!("webhook|{id}")
}

/// Refused posts: one row a minute for a connection and reason, counting.
async fn log_refused(records: &Records, conn: &Conn, result: &str, size: usize) -> ApiResult<()> {
    let minute = DateTime::now().timestamp_millis() / 60_000;
    records
        .db
        .collection::<Document>(LOG)
        .update_one(
            doc! { "_id": format!("{}-{result}-{minute}", conn.id) },
            doc! {
                "$setOnInsert": { "org": &conn.org, "connection": &conn.id, "provider": &conn.provider.id,
                    "at": store::now(), "kind": "other", "result": result,
                    "signature": if result == "refused" { "bad" } else { "unchecked" },
                    "size": i64::try_from(size).unwrap_or(i64::MAX), "replays": 0, "items": [],
                    "expireAt": expiry(Duration::from_secs(LOG_DAYS * 86_400)) },
                "$inc": { "times": 1 },
            },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// Meta checks an address before it uses it: it sends the verify token and wants its challenge back.
fn challenge(token: &str, query: &[(String, String)]) -> Option<ApiResult<String>> {
    let q = |k: &str| query.iter().find(|(x, _)| x == k).map(|(_, v)| v.as_str());
    match (q("hub.verify_token"), q("hub.challenge")) {
        (Some(t), Some(c)) if same(t, token) => Some(Ok(c.to_owned())),
        (None, None) => query
            .is_empty()
            .then(|| Ok("This address is ready.".to_owned())),
        _ => Some(Err(ApiError::forbidden("The verify token does not match."))),
    }
}

async fn receive(
    State(state): State<AppState>,
    Extension(ext): Ext,
    Path((id, token)): Path<(String, String)>,
    method: Method,
    uri: axum::http::Uri,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Response> {
    let ip = client_ip(&headers);
    state.limiter.check("inbound", ip.as_deref(), &id, POSTS)?;
    let d = match connection(&state, &id, &token).await {
        Ok(d) => d,
        Err(e) => {
            // Guessing addresses gets slow soon.
            state
                .limiter
                .check("inbound-refused", ip.as_deref(), &id, REFUSED)?;
            return Err(e);
        }
    };
    let query = pairs(uri.query().unwrap_or_default().as_bytes());
    if method == Method::GET
        && let Some(answer) = challenge(&token, &query)
    {
        return answer.map(|text| (StatusCode::OK, text).into_response());
    }
    let conn = store::open(&ext.vault, &d).map_err(ApiError::bad_request)?;
    let records = &state.records;
    let parsed = parse(&body, &query);
    let no_fields = Vec::new();
    let url = inbound::url(&state.cfg.public_origin, &id, &token);
    let sign = signatures::check(
        &conn,
        &Post {
            url: &url,
            headers: &headers,
            body: &body,
            fields: parsed.as_ref().map_or(&no_fields, |(_, f)| f),
        },
    );
    if sign == Signature::Bad {
        log_refused(records, &conn, "refused", body.len()).await?;
        return Err(ApiError::forbidden("The signature does not match."));
    }
    let Some((mut posted, _)) = parsed else {
        log_refused(records, &conn, "unreadable", body.len()).await?;
        return Err(ApiError::bad_request(
            "The body is neither JSON nor a form.",
        ));
    };
    // Razorpay names its event in a header only; with the body it is there for a replay too.
    if let Some(event) = headers.get("x-razorpay-event-id")
        && let Some(o) = posted.as_object_mut()
    {
        o.insert("_event".into(), json!(event.to_str().unwrap_or_default()));
    }
    // The address says which leg of a call is meant (`voice.rs`); a form body would hide it.
    for (k, v) in query.iter().filter(|(k, _)| k == "leg" || k == "ref") {
        if let Some(o) = posted.as_object_mut() {
            o.insert(k.clone(), json!(v));
        }
    }
    // Switched off, a connection neither sends nor receives. What was sent before still gets its reports, and the
    // provider its 200, or it would post again.
    let active = d.get_bool("active").unwrap_or(true);
    let ring = rings::read(&conn, &posted).filter(|_| active && pickup::on(&conn));
    let end = process(&ext, records, &conn, active, &posted).await;
    let row = row(&conn, sign, body.len(), &end);
    let key = row.get_str("_id").unwrap_or_default().to_owned();
    let mut kept = Map::new();
    kept.insert("posted".into(), posted);
    let sealed = ext
        .vault
        .seal(&kept, &aad(&key))
        .map_err(|e| ApiError::internal(&e))?;
    records
        .db
        .collection::<Document>(BODIES)
        .insert_one(doc! { "_id": &key, "org": &conn.org, "connection": &conn.id, "body": store::binary(sealed),
            "expireAt": expiry(Duration::from_secs(BODY_HOURS * 3600)) })
        .await?;
    records
        .db
        .collection::<Document>(LOG)
        .insert_one(row)
        .await?;
    receipts::heard(records, &id).await?;
    end?;
    // A call that rings people is answered with what the carrier does next; every other post with nothing.
    Ok(match ring {
        Some(ring) => pickup::xml(pickup::first(&conn, &ring)),
        None => StatusCode::OK.into_response(),
    })
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct LogQuery {
    pub connection: String,
    pub result: String,
    pub limit: i64,
}

fn view(d: &Document, replayable: bool) -> Value {
    let s = |k: &str| d.get_str(k).unwrap_or_default();
    let n = |k: &str| match d.get(k) {
        Some(mongodb::bson::Bson::Int32(i)) => i64::from(*i),
        Some(mongodb::bson::Bson::Int64(i)) => *i,
        _ => 0,
    };
    json!({
        "id": s("_id"), "connection": s("connection"), "provider": s("provider"),
        "at": d.get_datetime("at").ok().map(|t| t.timestamp_millis()),
        "signature": s("signature"), "kind": s("kind"), "result": s("result"), "error": s("error"),
        "messages": n("messages"), "reports": n("reports"), "matched": n("matched"), "unknown": n("unknown"),
        "size": n("size"), "times": n("times").max(1), "replays": n("replays"),
        "items": d.get("items").cloned().map(mongodb::bson::Bson::into_relaxed_extjson).unwrap_or(json!([])),
        "replayable": replayable,
    })
}

/// The organization's webhook log, newest first.
pub async fn rows(records: &Records, org: &str, q: &LogQuery) -> ApiResult<Vec<Value>> {
    let mut filter = doc! { "org": org };
    if !q.connection.is_empty() {
        filter.insert("connection", &q.connection);
    }
    if !q.result.is_empty() {
        filter.insert("result", &q.result);
    }
    let limit = if q.limit <= 0 { 50 } else { q.limit.min(200) };
    let found: Vec<Document> = records
        .db
        .collection::<Document>(LOG)
        .find(filter)
        .sort(doc! { "at": -1, "_id": -1 })
        .limit(limit)
        .await?
        .try_collect()
        .await?;
    let ids: Vec<&str> = found.iter().filter_map(|d| d.get_str("_id").ok()).collect();
    let kept: Vec<Document> = records
        .db
        .collection::<Document>(BODIES)
        .find(doc! { "_id": { "$in": ids }, "expireAt": { "$gt": DateTime::now() } })
        .projection(doc! { "_id": 1 })
        .await?
        .try_collect()
        .await?;
    let kept: Vec<&str> = kept.iter().filter_map(|d| d.get_str("_id").ok()).collect();
    Ok(found
        .iter()
        .map(|d| view(d, kept.contains(&d.get_str("_id").unwrap_or_default())))
        .collect())
}

async fn log(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<LogQuery>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    Ok(Json(
        json!({ "webhooks": rows(&state.records, &org, &q).await? }),
    ))
}

/// Handles a logged post once more, with the code and the settings of now.
pub async fn again(
    ext: &Integrations,
    state: &AppState,
    org: &str,
    id: &str,
    by: &str,
) -> ApiResult<Value> {
    let db = &state.records.db;
    let log = db.collection::<Document>(LOG);
    let d = log
        .find_one(doc! { "_id": id, "org": org })
        .await?
        .ok_or_else(|| ApiError::not_found("No such webhook in the log."))?;
    let kept = db
        .collection::<Document>(BODIES)
        .find_one(doc! { "_id": id, "org": org, "expireAt": { "$gt": DateTime::now() } })
        .await?
        .and_then(|b| store::sealed_bytes(&b, "body"))
        .ok_or_else(|| {
            ApiError::bad_request("Its body is no longer kept, so it cannot be handled again.")
        })?;
    let posted = ext
        .vault
        .open(&kept, &aad(id))
        .map_err(|e| ApiError::internal(&e))?
        .remove("posted")
        .unwrap_or_default();
    let c = find(state, org, d.get_str("connection").unwrap_or_default()).await?;
    let conn = store::open(&ext.vault, &c).map_err(ApiError::bad_request)?;
    let active = c.get_bool("active").unwrap_or(true);
    let end = process(ext, &state.records, &conn, active, &posted).await;
    let mut set = ended(&end);
    set.insert("replayedAt", store::now());
    set.insert("replayedBy", by);
    log.update_one(
        doc! { "_id": id },
        doc! { "$set": set, "$inc": { "replays": 1 } },
    )
    .await?;
    end?;
    let after = log
        .find_one(doc! { "_id": id })
        .await?
        .ok_or_else(|| ApiError::not_found("No such webhook in the log."))?;
    Ok(view(&after, true))
}

async fn replay(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (user, _) = manager(&state, &headers, &org).await?;
    Ok(Json(again(&ext, &state, &org, &id, &user.email).await?))
}

/// Counts of the last day by result, for the diagnostics.
pub async fn day(records: &Records, conn: &str) -> ApiResult<HashMap<String, i64>> {
    let since = DateTime::from_millis(DateTime::now().timestamp_millis() - 86_400_000);
    let rows: Vec<Document> = records
        .db
        .collection::<Document>(LOG)
        .aggregate([
            doc! { "$match": { "connection": conn, "at": { "$gte": since } } },
            doc! { "$group": { "_id": "$result", "n": { "$sum": { "$ifNull": ["$times", 1] } } } },
        ])
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .map(|d| {
            let n = d
                .get("n")
                .map(|b| value_str(&b.clone().into_relaxed_extjson()))
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            (d.get_str("_id").unwrap_or_default().to_owned(), n)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_json_forms_and_queries() {
        let q = pairs(b"a=1&b=x%20y");
        assert_eq!(parse(b"", &q).unwrap().0, json!({ "a": "1", "b": "x y" }));
        assert!(parse(b"", &[]).is_none());
        assert_eq!(parse(b"[1]", &[]).unwrap().0, json!([1]));
        assert_eq!(
            parse(b"Sid=SM1&Status=sent", &[]).unwrap().1,
            pairs(b"Sid=SM1&Status=sent")
        );
        for bad in [&b"{\"a\":"[..], b"<xml a=\"1\">", b"hello", b"\xff\xfe=1"] {
            assert!(parse(bad, &[]).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn masks_people() {
        assert_eq!(masked("+919876543210"), "+919•••10");
        assert_eq!(masked("asha@acme.com"), "a•••@acme.com");
        assert_eq!(masked("12"), "12");
    }
}
