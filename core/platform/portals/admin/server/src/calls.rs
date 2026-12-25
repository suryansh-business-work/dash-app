//! Team calls: audio or video between the people of a chat thread, browser to browser (WebRTC). The server only rings,
//! keeps who joined, and passes the offers, answers and network candidates of one browser to another through the live
//! stream (`admin.call`); the sound and picture never pass through it. A call nobody answers in a minute is missed.
//! Recording one, when everyone agrees, is in `call_records.rs`.

use crate::call_records;
use crate::chat::{self, Gather, Me, coll};
use crate::routes::one;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::live::Audience;
use portal_engine::records::Records;
use portal_engine::seal::token;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

pub const CALLS: &str = "_chat_calls";
/// The live event of calls (`admin.call`).
pub const EVENT: &str = "call";
/// A call rings this long before it is missed.
pub const RINGS_MS: i64 = 60_000;
/// Calls are kept this long.
const KEPT: Duration = Duration::from_secs(400 * 86_400);
/// The most a signal may carry (an offer with many candidates stays well below).
const MOST_SIGNAL: usize = 64 * 1024;

pub async fn ensure(records: &Records) -> Result<(), mongodb::error::Error> {
    let ttl = IndexOptions::builder().expire_after(KEPT).build();
    coll(&records.db, CALLS)
        .create_indexes([
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "people": 1, "startedAt": -1 })
                .build(),
            IndexModel::builder()
                .keys(doc! { "startedAt": 1 })
                .options(ttl)
                .build(),
        ])
        .await
        .map(|_| ())
}

fn iso(d: Option<&DateTime>) -> Value {
    d.and_then(|d| d.try_to_rfc3339_string().ok())
        .map_or(Value::Null, Value::String)
}

fn list_of(d: &Document, k: &str) -> Vec<String> {
    d.get_array(k)
        .map(|a| {
            a.iter()
                .filter_map(Bson::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// What a call is now; a ringing one nobody took for a minute is missed.
fn status_of(c: &Document, now: i64) -> &str {
    let status = c.get_str("status").unwrap_or("ended");
    let started = c
        .get_datetime("startedAt")
        .map(|d| d.timestamp_millis())
        .unwrap_or(0);
    if status == "ringing" && now - started > RINGS_MS {
        "missed"
    } else {
        status
    }
}

pub fn call_json(c: &Document, now: i64) -> Value {
    let at = |k: &str| c.get_datetime(k).ok();
    let length = match (at("answeredAt"), at("endedAt")) {
        (Some(a), Some(e)) => (e.timestamp_millis() - a.timestamp_millis()).max(0),
        _ => 0,
    };
    json!({
        "id": c.get_str("_id").unwrap_or_default(), "thread": c.get_str("thread").unwrap_or_default(),
        "by": c.get_str("by").unwrap_or_default(), "video": c.get_bool("video").unwrap_or(false),
        "people": list_of(c, "people"), "joined": list_of(c, "joined"), "declined": list_of(c, "declined"),
        "status": status_of(c, now), "startedAt": iso(at("startedAt")), "answeredAt": iso(at("answeredAt")),
        "endedAt": iso(at("endedAt")), "durationMs": length, "sharing": c.get_str("sharing").ok(),
        "recording": call_records::live_json(c),
    })
}

pub async fn tell(records: &Records, org: &str, c: &Document, what: &str, extra: Value) {
    let mut body =
        json!({ "type": what, "call": call_json(c, DateTime::now().timestamp_millis()) });
    if let (Value::Object(b), Value::Object(e)) = (&mut body, extra) {
        b.extend(e);
    }
    records
        .live
        .publish(org, EVENT, body, Audience::people(list_of(c, "people")))
        .await;
}

pub async fn one_call(db: &Database, org: &str, id: &str, me: &Me) -> ApiResult<Document> {
    coll(db, CALLS)
        .find_one(doc! { "_id": id, "orgId": org, "people": &me.email })
        .await?
        .ok_or_else(|| ApiError::not_found("This call is gone, or it is not yours."))
}

pub async fn reload(db: &Database, id: &str) -> ApiResult<Document> {
    coll(db, CALLS)
        .find_one(doc! { "_id": id })
        .await?
        .ok_or_else(|| ApiError::not_found("This call is gone."))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Start {
    pub thread: String,
    pub video: bool,
}

/// Rings the other people of a thread; when the thread has a call going, that one is answered instead.
pub async fn start(records: &Records, org: &str, me: &Me, s: &Start) -> ApiResult<Value> {
    let db = &records.db;
    let t = chat::thread(db, org, &s.thread, &me.email).await?;
    let mut people = t
        .get_array("members")
        .map(|a| {
            a.iter()
                .filter_map(Bson::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if !people.contains(&me.email) {
        people.push(me.email.clone());
    }
    if people.len() < 2 {
        return Err(one(
            "thread",
            "Nobody else is in this conversation to call.",
        ));
    }
    let now = DateTime::now();
    let since = DateTime::from_millis(now.timestamp_millis() - RINGS_MS);
    let going = doc! { "orgId": org, "thread": &s.thread, "$or": [ { "status": "live" }, { "status": "ringing", "startedAt": { "$gte": since } } ] };
    if let Some(c) = coll(db, CALLS).find_one(going).await? {
        let id = c.get_str("_id").unwrap_or_default().to_owned();
        return join(records, org, me, &id).await;
    }
    let c = doc! { "_id": token(12), "orgId": org, "thread": &s.thread, "by": &me.email, "video": s.video, "people": &people,
    "joined": [&me.email], "declined": [], "status": "ringing", "startedAt": now };
    coll(db, CALLS).insert_one(&c).await?;
    tell(records, org, &c, "ring", json!({})).await;
    Ok(call_json(&c, now.timestamp_millis()))
}

/// `me` takes the call: everyone in it hears who joined, and the ones already in send them an offer.
pub async fn join(records: &Records, org: &str, me: &Me, id: &str) -> ApiResult<Value> {
    let db = &records.db;
    let c = one_call(db, org, id, me).await?;
    if matches!(
        status_of(&c, DateTime::now().timestamp_millis()),
        "ended" | "missed" | "declined"
    ) {
        return Err(ApiError::bad_request("This call is over."));
    }
    let mut set = doc! { "status": "live" };
    if c.get_datetime("answeredAt").is_err() && c.get_str("by") != Ok(me.email.as_str()) {
        set.insert("answeredAt", DateTime::now());
    }
    coll(db, CALLS).update_one(doc! { "_id": id }, doc! { "$addToSet": { "joined": &me.email }, "$pull": { "declined": &me.email }, "$set": set }).await?;
    let c = reload(db, id).await?;
    tell(records, org, &c, "joined", json!({ "email": me.email })).await;
    Ok(call_json(&c, DateTime::now().timestamp_millis()))
}

/// `me` does not take it; when nobody but the caller is left, the call ends as declined.
pub async fn decline(records: &Records, org: &str, me: &Me, id: &str) -> ApiResult<Value> {
    let db = &records.db;
    one_call(db, org, id, me).await?;
    coll(db, CALLS)
        .update_one(
            doc! { "_id": id },
            doc! { "$addToSet": { "declined": &me.email } },
        )
        .await?;
    let c = reload(db, id).await?;
    let (people, declined) = (list_of(&c, "people"), list_of(&c, "declined"));
    let caller = c.get_str("by").unwrap_or_default();
    if c.get_str("status") == Ok("ringing")
        && people.iter().all(|p| p == caller || declined.contains(p))
    {
        coll(db, CALLS)
            .update_one(
                doc! { "_id": id },
                doc! { "$set": { "status": "declined", "endedAt": DateTime::now() } },
            )
            .await?;
    }
    let c = reload(db, id).await?;
    tell(records, org, &c, "declined", json!({ "email": me.email })).await;
    Ok(call_json(&c, DateTime::now().timestamp_millis()))
}

/// `me` hangs up; the call ends when nobody is left in it.
pub async fn leave(records: &Records, org: &str, me: &Me, id: &str) -> ApiResult<Value> {
    let db = &records.db;
    one_call(db, org, id, me).await?;
    coll(db, CALLS)
        .update_one(
            doc! { "_id": id },
            doc! { "$pull": { "joined": &me.email } },
        )
        .await?;
    let mine = doc! { "_id": id, "sharing": &me.email };
    coll(db, CALLS)
        .update_one(mine, doc! { "$unset": { "sharing": "" } })
        .await?;
    call_records::left(records, me, id).await?;
    let c = reload(db, id).await?;
    let alone = (list_of(&c, "joined").len() < 2 && c.get_str("status") == Ok("live"))
        || list_of(&c, "joined").is_empty();
    if alone && c.get_datetime("endedAt").is_err() {
        let status = if c.get_datetime("answeredAt").is_ok() {
            "ended"
        } else {
            "missed"
        };
        coll(db, CALLS)
            .update_one(
                doc! { "_id": id },
                doc! { "$set": { "status": status, "endedAt": DateTime::now(), "joined": [] } },
            )
            .await?;
    }
    let c = reload(db, id).await?;
    tell(records, org, &c, "left", json!({ "email": me.email })).await;
    Ok(call_json(&c, DateTime::now().timestamp_millis()))
}

/// `me` starts or stops showing their screen. One person at a time does; the picture itself goes from browser to browser.
pub async fn screen(records: &Records, org: &str, me: &Me, id: &str, on: bool) -> ApiResult<Value> {
    let db = &records.db;
    let c = one_call(db, org, id, me).await?;
    let mut free = doc! { "_id": id, "joined": &me.email };
    if on {
        free.insert("sharing", doc! { "$in": [Bson::Null, me.email.as_str()] });
    } else {
        free.insert("sharing", &me.email);
    }
    let change = if on {
        doc! { "$set": { "sharing": &me.email } }
    } else {
        doc! { "$unset": { "sharing": "" } }
    };
    let done = coll(db, CALLS).update_one(free, change).await?;
    if on && done.matched_count == 0 {
        return Err(if list_of(&c, "joined").contains(&me.email) {
            ApiError::new(
                StatusCode::CONFLICT,
                "Someone else shows their screen. Ask them to stop first.",
            )
        } else {
            ApiError::bad_request("Join the call first.")
        });
    }
    let c = reload(db, id).await?;
    tell(records, org, &c, "screen", json!({ "email": me.email })).await;
    Ok(call_json(&c, DateTime::now().timestamp_millis()))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shows {
    on: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Signal {
    pub to: String,
    pub kind: String,
    pub data: Value,
}

/// Passes an offer, an answer or a network candidate from `me` to one other person who is in the call.
pub async fn signal(
    records: &Records,
    org: &str,
    me: &Me,
    id: &str,
    s: &Signal,
) -> ApiResult<Value> {
    let c = one_call(&records.db, org, id, me).await?;
    if !matches!(s.kind.as_str(), "offer" | "answer" | "candidate") {
        return Err(one("kind", "Say offer, answer or candidate."));
    }
    if s.data.to_string().len() > MOST_SIGNAL {
        return Err(one("data", "This signal is too large."));
    }
    let to = s.to.trim().to_lowercase();
    let joined = list_of(&c, "joined");
    if !joined.contains(&me.email) || !list_of(&c, "people").contains(&to) || to == me.email {
        return Err(ApiError::bad_request(
            "Join the call first, and signal someone else who is in it.",
        ));
    }
    let body =
        json!({ "type": "signal", "callId": id, "from": me.email, "kind": s.kind, "data": s.data });
    records
        .live
        .publish(org, EVENT, body, Audience::people([to]))
        .await;
    Ok(json!({ "sent": true }))
}

/// The calls `me` was in, newest first (50).
pub async fn history(records: &Records, org: &str, me: &Me) -> ApiResult<Value> {
    let now = DateTime::now().timestamp_millis();
    let rows = coll(&records.db, CALLS)
        .find(doc! { "orgId": org, "people": &me.email })
        .sort(doc! { "startedAt": -1 })
        .limit(50)
        .await?
        .gather()
        .await?;
    let ids: Vec<&str> = rows.iter().filter_map(|c| c.get_str("_id").ok()).collect();
    let mut recorded = call_records::of_calls(records, org, me, &ids).await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|c| {
            let mut v = call_json(c, now);
            let own = recorded.remove(c.get_str("_id").unwrap_or_default());
            v["recordings"] = json!(own.unwrap_or_default());
            v
        })
        .collect();
    Ok(json!({ "items": items, "ice": ice_servers() }))
}

/// Where browsers find their way to each other: `CHAT_ICE_SERVERS` (a JSON list of RTCIceServer, e.g. with a TURN
/// relay of your own), else a public STUN server.
pub fn ice_servers() -> Value {
    std::env::var("CHAT_ICE_SERVERS")
        .ok()
        .and_then(|v| serde_json::from_str::<Value>(&v).ok())
        .filter(Value::is_array)
        .unwrap_or_else(|| json!([{ "urls": ["stun:stun.l.google.com:19302"] }]))
}

type OrgId = Path<(String, String)>;

async fn list(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let me = chat::me(&s, &h, &org).await?;
    Ok(Json(history(&s.records, &org, &me).await?))
}

async fn started(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Start>,
) -> ApiResult<Json<Value>> {
    let me = chat::me(&s, &h, &org).await?;
    Ok(Json(start(&s.records, &org, &me, &b).await?))
}

async fn joined(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let me = chat::me(&s, &h, &org).await?;
    Ok(Json(join(&s.records, &org, &me, &id).await?))
}

async fn declined(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let me = chat::me(&s, &h, &org).await?;
    Ok(Json(decline(&s.records, &org, &me, &id).await?))
}

async fn left(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let me = chat::me(&s, &h, &org).await?;
    Ok(Json(leave(&s.records, &org, &me, &id).await?))
}

async fn screened(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Json(b): Json<Shows>,
) -> ApiResult<Json<Value>> {
    let me = chat::me(&s, &h, &org).await?;
    Ok(Json(screen(&s.records, &org, &me, &id, b.on).await?))
}

async fn signalled(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Json(b): Json<Signal>,
) -> ApiResult<Json<Value>> {
    let me = chat::me(&s, &h, &org).await?;
    Ok(Json(signal(&s.records, &org, &me, &id, &b).await?))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/admin/chat/calls", get(list).post(started))
        .route("/o/{org}/admin/chat/calls/{id}/join", post(joined))
        .route("/o/{org}/admin/chat/calls/{id}/decline", post(declined))
        .route("/o/{org}/admin/chat/calls/{id}/leave", post(left))
        .route("/o/{org}/admin/chat/calls/{id}/screen", post(screened))
        .route("/o/{org}/admin/chat/calls/{id}/signal", post(signalled))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_nobody_took_is_missed_and_its_length_is_counted_from_the_answer() {
        let now = 10 * RINGS_MS;
        let ringing = doc! { "status": "ringing", "startedAt": DateTime::from_millis(now - 1000) };
        assert_eq!(status_of(&ringing, now), "ringing");
        let old =
            doc! { "status": "ringing", "startedAt": DateTime::from_millis(now - RINGS_MS - 1) };
        assert_eq!(status_of(&old, now), "missed");
        let done = doc! { "_id": "c", "status": "ended", "startedAt": DateTime::from_millis(0), "answeredAt": DateTime::from_millis(1000),
        "endedAt": DateTime::from_millis(61_000), "people": ["a", "b"] };
        assert_eq!(call_json(&done, now)["durationMs"], 60_000);
        assert_eq!(call_json(&doc! {}, now)["status"], "ended");
    }

    #[test]
    fn browsers_get_a_stun_server_unless_others_are_set() {
        assert!(ice_servers().is_array());
    }
}
