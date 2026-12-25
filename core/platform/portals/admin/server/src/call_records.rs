//! Recording the sound of a team call, only while everyone in it agreed. One person asks; the recording runs once all who
//! are in the call said yes, waits while somebody joins who did not say so yet, and ends when one of them says no, when
//! anyone stops it, or when the person who asked leaves. The browser of who asked mixes the sound and sends the file
//! afterwards: like the call itself, nothing passes through the server while people talk.
//!
//! A row of `_chat_recordings` keeps who agreed, the file (`portal_engine::blobs`) and what was said, written down by the
//! speech service of Integrations (`stt.transcribe`), which reads the file over a link that works for an hour. Only the
//! people who agreed hear and read it. It is kept as long as its call; one that is deleted keeps who did it and when.

use crate::calls::{self, CALLS, EVENT};
use crate::chat::{self, Gather, Me, coll, iso, strings};
use crate::chat_files::{Voice, sound_of};
use crate::routes::one;
use crate::signup::LINE;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::IndexModel;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::asks::Asked;
use portal_engine::blobs;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::live::Audience;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use portal_engine::seal::token;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

pub const RECORDINGS: &str = "_chat_recordings";
const KIND: &str = "call";
/// The longest recording: 90 minutes, and a little for a slow clock.
const MOST_SECONDS: f64 = 5_410.0;
/// Writing down a long call takes minutes; one that takes longer than this failed.
const WAIT: Duration = Duration::from_secs(900);
const STUCK_MS: i64 = 15 * 60_000;
/// How long Integrations may read the file.
const SHARED: Duration = Duration::from_secs(3600);
const DAY_MS: i64 = 86_400_000;
/// As long as the call itself.
const KEPT_MS: i64 = 400 * DAY_MS;

pub async fn ensure(records: &Records) -> Result<(), mongodb::error::Error> {
    coll(&records.db, RECORDINGS)
        .create_indexes([
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "call": 1 })
                .build(),
            IndexModel::builder().keys(doc! { "at": 1 }).build(),
        ])
        .await
        .map(|_| ())
}

fn now_ms() -> i64 {
    DateTime::now().timestamp_millis()
}

// ---- While the call goes on ----

/// How the recording of a live call stands: `asking` while somebody in it did not agree yet, `on`, `refused` or `done`.
pub fn live_json(c: &Document) -> Value {
    let Ok(r) = c.get_document("recording") else {
        return Value::Null;
    };
    let agreed = strings(r, "agreed");
    let refused = r.get_str("refusedBy").ok();
    let status = if !r.get_bool("open").unwrap_or(false) || c.get_str("status") != Ok("live") {
        if refused.is_some() { "refused" } else { "done" }
    } else if strings(c, "joined").iter().all(|p| agreed.contains(p)) {
        "on"
    } else {
        "asking"
    };
    json!({ "id": r.get_str("id").unwrap_or_default(), "by": r.get_str("by").unwrap_or_default(), "status": status,
        "agreed": agreed, "refusedBy": refused })
}

/// When everyone agreed the recording may be kept later on.
async fn note(records: &Records, c: &Document) -> ApiResult<()> {
    let live = live_json(c);
    if live["status"] == "on" {
        let set = doc! { "began": true, "agreed": strings(c.get_document("recording").unwrap_or(&Document::new()), "agreed") };
        coll(&records.db, RECORDINGS)
            .update_one(
                doc! { "_id": live["id"].as_str().unwrap_or_default() },
                doc! { "$set": set },
            )
            .await?;
    }
    Ok(())
}

/// `me` asks to record, agrees, says no, or stops it.
pub async fn act(
    records: &Records,
    org: &str,
    me: &Me,
    call: &str,
    action: &str,
) -> ApiResult<Value> {
    let db = &records.db;
    let c = calls::one_call(db, org, call, me).await?;
    if c.get_str("status") != Ok("live") || !strings(&c, "joined").contains(&me.email) {
        return Err(ApiError::bad_request("Join the call first."));
    }
    let going = doc! { "_id": call, "status": "live", "recording.open": true };
    let over = || {
        ApiError::new(
            StatusCode::CONFLICT,
            "Nobody records this call now. Look again.",
        )
    };
    let (which, change) = match action {
        "ask" => {
            let id = token(12);
            let row = doc! { "_id": &id, "orgId": org, "call": call, "by": &me.email, "agreed": [&me.email], "began": false, "at": DateTime::now() };
            coll(db, RECORDINGS).insert_one(row).await?;
            let r = doc! { "id": &id, "by": &me.email, "agreed": [&me.email], "open": true };
            (
                doc! { "_id": call, "status": "live", "recording.open": { "$ne": true } },
                doc! { "$set": { "recording": r } },
            )
        }
        "agree" => (
            going,
            doc! { "$addToSet": { "recording.agreed": &me.email } },
        ),
        "refuse" => (
            going,
            doc! { "$set": { "recording.open": false, "recording.refusedBy": &me.email }, "$pull": { "recording.agreed": &me.email } },
        ),
        "stop" => (going, doc! { "$set": { "recording.open": false } }),
        _ => return Err(one("action", "Say ask, agree, refuse or stop.")),
    };
    let done = coll(db, CALLS).update_one(which, change).await?;
    if done.matched_count == 0 {
        return Err(if action == "ask" {
            ApiError::new(
                StatusCode::CONFLICT,
                "Somebody asked already, or records this call.",
            )
        } else {
            over()
        });
    }
    let c = calls::reload(db, call).await?;
    note(records, &c).await?;
    calls::tell(records, org, &c, "recording", json!({ "email": me.email })).await;
    Ok(calls::call_json(&c, now_ms()))
}

/// Who asked for the recording left: it ends. Somebody else left: those who stay may all have agreed now.
pub async fn left(records: &Records, me: &Me, call: &str) -> ApiResult<()> {
    let mine = doc! { "_id": call, "recording.by": &me.email };
    coll(&records.db, CALLS)
        .update_one(mine, doc! { "$set": { "recording.open": false } })
        .await?;
    note(records, &calls::reload(&records.db, call).await?).await
}

// ---- Afterwards ----

/// One recording as the people who agreed see it, without what was said.
fn row_json(r: &Document, now: i64) -> Value {
    let text = |k: &str| r.get_str(k).unwrap_or_default();
    let stuck = r.get_i64("writingSince").is_ok_and(|t| now - t > STUCK_MS);
    let (words, why) = match text("words") {
        "writing" if stuck => ("failed", "It took too long. Try again."),
        w => (w, text("why")),
    };
    json!({
        "id": text("_id"), "call": text("call"), "by": text("by"), "at": iso(r.get_datetime("at").ok().copied()), "agreed": strings(r, "agreed"),
        "seconds": r.get_f64("seconds").unwrap_or(0.0),
        "peaks": r.get_array("peaks").map(|p| p.iter().filter_map(Bson::as_i64).collect::<Vec<_>>()).unwrap_or_default(),
        "words": words, "why": why, "deletedBy": r.get_str("deletedBy").ok(), "deletedAt": iso(r.get_datetime("deletedAt").ok().copied()),
    })
}

/// The recordings of these calls that `me` agreed to, by call, oldest first.
pub async fn of_calls(
    records: &Records,
    org: &str,
    me: &Me,
    ids: &[&str],
) -> ApiResult<HashMap<String, Vec<Value>>> {
    let which =
        doc! { "orgId": org, "call": { "$in": ids }, "agreed": &me.email, "seconds": { "$gt": 0 } };
    let rows = coll(&records.db, RECORDINGS)
        .find(which)
        .sort(doc! { "at": 1 })
        .await?
        .gather()
        .await?;
    let mut out: HashMap<String, Vec<Value>> = HashMap::new();
    for r in rows {
        let call = r.get_str("call").unwrap_or_default().to_owned();
        out.entry(call).or_default().push(row_json(&r, now_ms()));
    }
    Ok(out)
}

/// A recording `me` agreed to; for everybody else there is none.
async fn mine(records: &Records, org: &str, me: &Me, id: &str) -> ApiResult<Document> {
    coll(&records.db, RECORDINGS)
        .find_one(doc! { "_id": id, "orgId": org, "agreed": &me.email })
        .await?
        .ok_or_else(|| ApiError::not_found("This recording is gone, or it is not yours."))
}

fn still_there(r: &Document) -> ApiResult<&str> {
    r.get_str("blob")
        .map_err(|_| ApiError::not_found("This recording is gone."))
}

/// Keeps the sound of a recording everyone agreed to; only the browser of who asked has it.
pub async fn keep(
    records: &Records,
    org: &str,
    me: &Me,
    id: &str,
    bytes: &[u8],
    about: &Voice,
) -> ApiResult<Value> {
    let db = &records.db;
    let waits = doc! { "_id": id, "orgId": org, "by": &me.email, "began": true, "seconds": { "$exists": false } };
    let gone = || ApiError::not_found("This recording was not agreed to, or it is kept already.");
    coll(db, RECORDINGS)
        .find_one(waits.clone())
        .await?
        .ok_or_else(gone)?;
    if bytes.len() > blobs::MAX_BYTES {
        return Err(one("file", "A recording can be at most 25 MB."));
    }
    let mime = sound_of(bytes).ok_or_else(|| one("file", "This is not a recording."))?;
    let mut set = about
        .within(MOST_SECONDS)?
        .ok_or_else(|| one("seconds", "Say how long the recording is."))?;
    let kept = blobs::put(db, org, KIND, "call", mime, bytes, &me.email).await?;
    set.insert("blob", &kept.id);
    let done = coll(db, RECORDINGS)
        .update_one(waits, doc! { "$set": set })
        .await?;
    if done.matched_count == 0 {
        blobs::remove(db, org, &kept.id).await?;
        return Err(gone());
    }
    write_down(records, org, me, id).await
}

/// Starts writing down what was said and answers at once; the people of the recording hear when it is done.
pub async fn write_down(records: &Records, org: &str, me: &Me, id: &str) -> ApiResult<Value> {
    let r = mine(records, org, me, id).await?;
    still_there(&r)?;
    let words = row_json(&r, now_ms())["words"].clone();
    if words == "writing" || words == "done" {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "It is written down already, or being written down.",
        ));
    }
    let set = doc! { "words": "writing", "why": "", "writingSince": now_ms() };
    let row = coll(&records.db, RECORDINGS);
    row.update_one(doc! { "_id": id }, doc! { "$set": set })
        .await?;
    let (records, org, by) = (records.clone(), org.to_owned(), me.email.clone());
    let r = mine(&records, &org, me, id).await?;
    let answer = row_json(&r, now_ms());
    tokio::spawn(async move {
        if let Err(e) = listen(&records, &org, &by, &r).await {
            tracing::warn!(error = %e.message, "what was said in a call could not be kept");
        }
    });
    Ok(answer)
}

/// Asks Integrations for the words and keeps them, or why there are none.
async fn listen(records: &Records, org: &str, by: &str, r: &Document) -> ApiResult<()> {
    let id = r.get_str("_id").unwrap_or_default();
    let Some(t) = blobs::share(&records.db, org, still_there(r)?, SHARED).await? else {
        return Err(ApiError::not_found("This recording is gone."));
    };
    let url = format!(
        "{}/api/public/chat/media/{t}",
        portal_engine::config::portal_url("admin")
    );
    let asked = Asked {
        kind: "stt.transcribe",
        connection: "",
        args: json!({ "url": url }),
        by,
    };
    let set = match LINE.ask_within(records, org, asked, WAIT).await {
        Ok(heard) => doc! { "words": "done", "why": "", "lines": lines_of(&heard) },
        Err(why) => doc! { "words": "failed", "why": why.0 },
    };
    // Nothing is kept of a recording that was deleted meanwhile.
    coll(&records.db, RECORDINGS)
        .update_one(
            doc! { "_id": id, "blob": { "$exists": true } },
            doc! { "$set": set },
        )
        .await?;
    say(records, org, r).await;
    Ok(())
}

/// The people of the recording look again.
async fn say(records: &Records, org: &str, r: &Document) {
    let body = json!({ "type": "recorded", "callId": r.get_str("call").unwrap_or_default() });
    records
        .live
        .publish(org, EVENT, body, Audience::people(strings(r, "agreed")))
        .await;
}

fn lines_of(heard: &Value) -> Vec<Document> {
    let all = heard["segments"].as_array().cloned().unwrap_or_default();
    let mut lines: Vec<Document> = all
        .iter()
        .filter_map(|s| {
            let text = s["text"].as_str()?.trim();
            (!text.is_empty()).then(|| {
                doc! { "at": s["start"].as_i64().unwrap_or(0), "text": text, "speaker": s["speaker"].as_str().unwrap_or_default() }
            })
        })
        .collect();
    let whole = heard["text"].as_str().unwrap_or_default().trim();
    if lines.is_empty() && !whole.is_empty() {
        lines.push(doc! { "at": 0_i64, "text": whole, "speaker": "" });
    }
    lines
}

/// One recording with what was said in it.
pub async fn read(records: &Records, org: &str, me: &Me, id: &str) -> ApiResult<Value> {
    let r = mine(records, org, me, id).await?;
    let mut out = row_json(&r, now_ms());
    let lines: Vec<Value> = r
        .get_array("lines")
        .map(|a| a.iter().filter_map(Bson::as_document).map(|l| json!({ "at": l.get_i64("at").unwrap_or(0),
            "text": l.get_str("text").unwrap_or_default(), "speaker": l.get_str("speaker").unwrap_or_default() })).collect())
        .unwrap_or_default();
    out["lines"] = json!(lines);
    Ok(out)
}

/// Who asked for it, or a manager who is in it, deletes the sound and the words; who and when stays.
pub async fn delete(records: &Records, org: &str, me: &Me, id: &str) -> ApiResult<Value> {
    let r = mine(records, org, me, id).await?;
    if r.get_str("by") != Ok(me.email.as_str()) && !me.manages {
        return Err(ApiError::forbidden(
            "Only who asked for the recording, or an owner or admin who is in it, deletes it.",
        ));
    }
    let blob = still_there(&r)?;
    let set = doc! { "deletedBy": &me.email, "deletedAt": DateTime::now(), "words": "", "why": "" };
    coll(&records.db, RECORDINGS)
        .update_one(
            doc! { "_id": id },
            doc! { "$set": set, "$unset": { "blob": "", "lines": "", "peaks": "" } },
        )
        .await?;
    blobs::remove(&records.db, org, blob).await?;
    say(records, org, &r).await;
    Ok(json!({ "deleted": id }))
}

/// Removes recordings older than their calls are kept, and requests of more than a day ago that nothing came of.
pub async fn sweep(records: &Records, now: i64) -> ApiResult<u64> {
    let before = |ms: i64| doc! { "$lt": DateTime::from_millis(now - ms) };
    let old = doc! { "$or": [ { "at": before(KEPT_MS) }, { "at": before(DAY_MS), "seconds": { "$exists": false } } ] };
    let rows = coll(&records.db, RECORDINGS)
        .find(old)
        .await?
        .gather()
        .await?;
    for r in &rows {
        let text = |k: &str| r.get_str(k).unwrap_or_default();
        blobs::remove(&records.db, text("orgId"), text("blob")).await?;
        coll(&records.db, RECORDINGS)
            .delete_one(doc! { "_id": text("_id") })
            .await?;
    }
    Ok(rows.len() as u64)
}

pub fn schedule() -> Schedule {
    Schedule::every(
        "admin.call-recordings",
        Duration::from_secs(3600),
        |records| async move {
            sweep(&records, now_ms())
                .await
                .map(|_| ())
                .map_err(|e| e.message)
        },
    )
}

// ---- Routes ----

type OrgId = Path<(String, String)>;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Act {
    action: String,
}

async fn acted(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Json(b): Json<Act>,
) -> ApiResult<Json<Value>> {
    let me = chat::me(&s, &h, &org).await?;
    Ok(Json(act(&s.records, &org, &me, &id, &b.action).await?))
}

async fn upload(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
    Query(about): Query<Voice>,
    mut parts: Multipart,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let me = chat::me(&s, &h, &org).await?;
    let bad = |e: axum::extract::multipart::MultipartError| ApiError::bad_request(e.body_text());
    while let Some(part) = parts.next_field().await.map_err(bad)? {
        if part.name() == Some("file") {
            let bytes = part.bytes().await.map_err(bad)?;
            let kept = keep(&s.records, &org, &me, &id, &bytes, &about).await?;
            return Ok((StatusCode::CREATED, Json(kept)));
        }
    }
    Err(ApiError::bad_request("Send the file in a part named file."))
}

async fn one_recording(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let me = chat::me(&s, &h, &org).await?;
    Ok(Json(read(&s.records, &org, &me, &id).await?))
}

async fn removed(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let me = chat::me(&s, &h, &org).await?;
    Ok(Json(delete(&s.records, &org, &me, &id).await?))
}

async fn again(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Json<Value>> {
    let me = chat::me(&s, &h, &org).await?;
    Ok(Json(write_down(&s.records, &org, &me, &id).await?))
}

async fn heard(
    State(s): State<AppState>,
    h: HeaderMap,
    Path((org, id)): OrgId,
) -> ApiResult<Response> {
    let me = chat::me(&s, &h, &org).await?;
    let r = mine(&s.records, &org, &me, &id).await?;
    let (b, bytes) = blobs::read(&s.records.db, &org, still_there(&r)?)
        .await?
        .ok_or_else(|| ApiError::not_found("This recording is gone."))?;
    Ok(blobs::respond(&b, bytes, &h))
}

/// The file for the speech service, by a token that ends after an hour.
async fn shared(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(t): Path<String>,
) -> ApiResult<Response> {
    let (b, bytes) = blobs::shared(&s.records.db, &t)
        .await?
        .filter(|(b, _)| b.kind == KIND)
        .ok_or_else(|| ApiError::not_found("This link has ended."))?;
    Ok(blobs::respond(&b, bytes, &h))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/admin/chat/calls/{id}/recording", post(acted))
        .route(
            "/o/{org}/admin/chat/recordings/{id}",
            get(one_recording).delete(removed),
        )
        .route("/o/{org}/admin/chat/recordings/{id}/sound", get(heard))
        .route("/o/{org}/admin/chat/recordings/{id}/words", post(again))
}

/// The upload apart: it takes bodies larger than JSON.
pub fn uploads() -> Router<AppState> {
    Router::new().route("/o/{org}/admin/chat/recordings/{id}/file", post(upload))
}

pub fn public_router() -> Router<AppState> {
    Router::new().route("/public/chat/media/{token}", get(shared))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn everyone_in_the_call_has_to_agree() {
        let call = |joined: &[&str], r: Document| doc! { "status": "live", "joined": joined, "recording": r };
        let open = doc! { "id": "r", "by": "a", "agreed": ["a", "b"], "open": true };
        let status = |c: &Document| live_json(c)["status"].as_str().unwrap().to_owned();
        assert_eq!(live_json(&doc! { "status": "live" }), Value::Null);
        assert_eq!(status(&call(&["a", "b"], open.clone())), "on");
        assert_eq!(status(&call(&["a", "b", "c"], open.clone())), "asking");
        let mut over = call(&["a", "b"], open.clone());
        over.insert("status", "ended");
        assert_eq!(status(&over), "done");
        let mut no = open;
        no.extend(doc! { "open": false, "refusedBy": "b" });
        assert_eq!(status(&call(&["a", "b"], no)), "refused");
    }

    #[test]
    fn what_was_said_is_kept_line_by_line() {
        let heard = json!({ "text": "Hi there", "segments": [ { "start": 1200, "text": " Hi ", "speaker": "1" }, { "text": " " }, { "start": 2000 } ] });
        assert_eq!(
            lines_of(&heard),
            [doc! { "at": 1200_i64, "text": "Hi", "speaker": "1" }]
        );
        assert_eq!(
            lines_of(&json!({ "text": "Hi there" })),
            [doc! { "at": 0_i64, "text": "Hi there", "speaker": "" }]
        );
        assert!(lines_of(&json!({})).is_empty());
    }

    #[test]
    fn a_writing_that_never_ends_failed() {
        let r = doc! { "words": "writing", "writingSince": 0_i64 };
        assert_eq!(row_json(&r, STUCK_MS)["words"], "writing");
        assert_eq!(row_json(&r, STUCK_MS + 1)["words"], "failed");
    }
}
