//! Deliveries that stay "sent" or "started": a report got lost, or the provider has no address to post to. The
//! provider is asked what became of them, after two hours and once more after a day, and the answer is written like a
//! report.

use crate::calls::{logged, watched};
use crate::dispatch::MODULE;
use crate::health::{TESTING, testing};
use crate::http::{Ctx, json_or_error, truncate};
use crate::messaging::exotel_host;
use crate::oauth::value_str;
use crate::receipts::{self, Report};
use crate::routes::{Ext, manager, opened};
use crate::store::{self, Conn};
use crate::{Integrations, aisensy};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Extension, Json, Router};
use futures::TryStreamExt;
use mongodb::IndexModel;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

/// Which delivery was asked about, and which time.
const ASKED: &str = "_status_asks";
const HOUR_MS: i64 = 3_600_000;
/// The provider is asked this long after sending, at the latest.
const TIMES: [i64; 2] = [24 * HOUR_MS, 2 * HOUR_MS];
const OLDEST: i64 = 3 * 24 * HOUR_MS;
/// Deliveries asked about in one run.
const BATCH: i64 = 100;

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/connections/{id}/reconcile", post(ask_route))
        .layer(Extension(ext))
}

pub async fn init(db: &mongodb::Database) -> mongodb::error::Result<()> {
    let gone = IndexOptions::builder()
        .expire_after(Duration::from_secs(4 * 86_400))
        .build();
    db.collection::<Document>(ASKED)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "at": 1 })
                .options(gone)
                .build(),
        )
        .await?;
    Ok(())
}

/// Providers that answer for one message or call.
pub fn supported(provider: &str) -> bool {
    matches!(
        provider,
        "twilio-sms" | "twilio-voice" | "plivo-sms" | "exotel" | "resend" | "aisensy"
    )
}

/// What the provider says became of `reference`, in the words of its own reports. None while it is still on its way.
pub async fn ask(ctx: &Ctx, c: &Conn, reference: &str) -> Result<Option<Report>, String> {
    // The id goes into an address.
    let plain = |x: char| x.is_ascii_alphanumeric() || x == '-' || x == '_';
    if reference.is_empty() || reference.len() > 100 || !reference.chars().all(plain) {
        return Ok(None);
    }
    let twilio = |what: &str| {
        let sid = c.cfg("account_sid");
        let url =
            format!("https://api.twilio.com/2010-04-01/Accounts/{sid}/{what}/{reference}.json");
        ctx.http
            .get(ctx.url(&url))
            .basic_auth(&sid, Some(c.secret("auth_token")))
    };
    let req = match c.provider.id.as_str() {
        "twilio-sms" => twilio("Messages"),
        "twilio-voice" => twilio("Calls"),
        "plivo-sms" => {
            let id = c.cfg("auth_id");
            let url = format!("https://api.plivo.com/v1/Account/{id}/Message/{reference}/");
            ctx.http
                .get(ctx.url(&url))
                .basic_auth(&id, Some(c.secret("auth_token")))
        }
        "exotel" => {
            let url = format!(
                "{}/v1/Accounts/{}/Calls/{reference}.json",
                exotel_host(c),
                c.cfg("account_sid")
            );
            ctx.http
                .get(ctx.url(&url))
                .basic_auth(c.cfg("api_key"), Some(c.secret("api_token")))
        }
        "resend" => ctx
            .http
            .get(ctx.url(&format!("https://api.resend.com/emails/{reference}")))
            .bearer_auth(c.secret("api_key")),
        _ => {
            return Err(format!(
                "{} is not asked about its messages.",
                c.provider.name
            ));
        }
    };
    let v = json_or_error(req.send().await.map_err(|e| e.to_string())?).await?;
    let said = match c.provider.id.as_str() {
        "twilio-sms" => {
            json!({ "MessageSid": reference, "MessageStatus": v["status"], "ErrorCode": v["error_code"],
            "ErrorMessage": v["error_message"] })
        }
        "twilio-voice" => {
            json!({ "CallSid": reference, "CallStatus": v["status"], "CallDuration": v["duration"] })
        }
        "plivo-sms" => {
            let m = if v["message_state"].is_null() {
                &v["objects"][0]
            } else {
                &v
            };
            json!({ "MessageUUID": reference, "Status": m["message_state"], "ErrorCode": m["error_code"] })
        }
        "exotel" => json!({ "CallSid": reference, "Status": v["Call"]["Status"],
            "ConversationDuration": v["Call"]["Duration"] }),
        _ => {
            json!({ "type": format!("email.{}", value_str(&v["last_event"])), "data": { "email_id": reference } })
        }
    };
    Ok(receipts::read(c, &said).pop())
}

/// Asks about the deliveries of one connection that had no news; how many were asked, and how many have news now.
/// `by_hand`: somebody pressed the button, so also those that were asked about before.
pub async fn connection(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    by_hand: bool,
) -> ApiResult<(u64, u64)> {
    let now = DateTime::now().timestamp_millis();
    let iso = |ms: i64| {
        DateTime::from_millis(ms)
            .try_to_rfc3339_string()
            .unwrap_or_default()
    };
    let youngest = if by_hand { 60_000 } else { TIMES[1] };
    let rows: Vec<Document> = records
        .coll(MODULE)
        .find(
            doc! { "orgId": &conn.org, "deletedAt": Bson::Null, "values.connectionId": &conn.id,
            "values.status": { "$in": ["sent", "initiated"] },
            "values.sentAt": { "$gte": iso(now - OLDEST), "$lte": iso(now - youngest) } },
        )
        .sort(doc! { "values.sentAt": -1 })
        .limit(BATCH)
        .await?
        .try_collect()
        .await?;
    if conn.provider.id == "aisensy" {
        return together(ext, records, conn, rows, by_hand).await;
    }
    let (mut asked, mut news) = (0, 0);
    for d in &rows {
        let values = d.get_document("values").cloned().unwrap_or_default();
        let age = age(&values, now);
        if !by_hand && !first_time(records, d.get_str("_id").unwrap_or_default(), age).await? {
            continue;
        }
        let reference = values.get_str("reference").unwrap_or_default();
        let (said, calls) = watched(
            records,
            conn,
            "what became of it",
            ask(&ext.ctx, conn, reference),
        )
        .await;
        asked += u64::from(!calls.is_empty());
        match said {
            Ok(Some(report)) => {
                let now = RecordView::from_doc(d).values;
                if receipts::after(&now, &report, conn.provider.category).is_some() {
                    receipts::apply(records, conn, &[report]).await?;
                    news += 1;
                }
            }
            Ok(None) => {}
            // One it does not know is no reason to stop; a provider that answers nobody is.
            Err(e) => {
                let known = calls.last().is_some_and(|c| c.status == Some(404));
                if !known {
                    return if asked > 1 || news > 0 {
                        Ok((asked, news))
                    } else {
                        Err(ApiError::bad_request(truncate(&e, 300)))
                    };
                }
            }
        }
    }
    Ok((asked, news))
}

fn age(values: &Document, now: i64) -> i64 {
    let sent = values.get_str("sentAt").unwrap_or_default();
    DateTime::parse_rfc3339_str(sent).map_or(0, |t| now - t.timestamp_millis())
}

/// The same for a provider that answers for a whole campaign, not for one message.
async fn together(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    rows: Vec<Document>,
    by_hand: bool,
) -> ApiResult<(u64, u64)> {
    let now = DateTime::now().timestamp_millis();
    let mut due = Vec::new();
    for d in rows {
        let age = d.get_document("values").map_or(0, |v| age(v, now));
        if by_hand || first_time(records, d.get_str("_id").unwrap_or_default(), age).await? {
            due.push(d);
        }
    }
    let said = aisensy::news(&ext.ctx, conn, &due);
    let (asked, reports) = logged(records, conn, "what became of it", said)
        .await
        .map_err(|e| ApiError::bad_request(truncate(&e, 300)))?;
    let mut told = HashSet::new();
    for d in &due {
        let v = RecordView::from_doc(d).values;
        let reference = v.get("reference").map(value_str).unwrap_or_default();
        let fits = |r: &&Report| r.refs.contains(&reference);
        let mine = reports.iter().filter(fits);
        if mine
            .clone()
            .any(|r| receipts::after(&v, r, conn.provider.category).is_some())
        {
            told.insert(reference.clone());
        }
    }
    let news: Vec<Report> = reports
        .into_iter()
        .filter(|r| r.refs.iter().any(|x| told.contains(x)))
        .collect();
    receipts::apply(records, conn, &news).await?;
    Ok((asked, told.len() as u64))
}

/// Was this delivery not asked about yet, for its age?
async fn first_time(records: &Records, id: &str, age: i64) -> ApiResult<bool> {
    let Some(nth) = TIMES.iter().position(|t| age >= *t) else {
        return Ok(false);
    };
    let mark = doc! { "_id": format!("{id}|{nth}"), "at": DateTime::now() };
    match records
        .db
        .collection::<Document>(ASKED)
        .insert_one(mark)
        .await
    {
        Ok(_) => Ok(true),
        Err(e) if store::duplicate(&e) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// The schedule: every connection that has deliveries without news.
pub async fn sweep(ext: &Integrations, records: &Records) -> Result<(), String> {
    let now = DateTime::now().timestamp_millis();
    let iso = |ms: i64| {
        DateTime::from_millis(ms)
            .try_to_rfc3339_string()
            .unwrap_or_default()
    };
    let waiting = records
        .coll(MODULE)
        .aggregate([
            doc! { "$match": { "deletedAt": Bson::Null, "values.status": { "$in": ["sent", "initiated"] },
                "values.sentAt": { "$gte": iso(now - OLDEST), "$lte": iso(now - TIMES[1]) } } },
            doc! { "$group": { "_id": { "org": "$orgId", "connection": "$values.connectionId" } } },
        ])
        .await
        .map_err(|e| e.to_string())?;
    let groups: Vec<Document> = waiting.try_collect().await.map_err(|e| e.to_string())?;
    let which: HashMap<String, String> = groups
        .iter()
        .filter_map(|g| g.get_document("_id").ok())
        .filter_map(|g| {
            Some((
                g.get_str("connection").ok()?.to_owned(),
                g.get_str("org").ok()?.to_owned(),
            ))
        })
        .collect();
    for (id, org) in which {
        let found = store::coll(&records.db)
            .find_one(doc! { "_id": &id, "org": &org, "active": { "$ne": false } })
            .await
            .map_err(|e| e.to_string())?;
        let Some(conn) = found.and_then(|d| store::open(&ext.vault, &d).ok()) else {
            continue;
        };
        if !supported(&conn.provider.id) {
            continue;
        }
        if let Err(e) = connection(ext, records, &conn, false).await {
            tracing::warn!(org, error = %e.message, "asking what became of messages failed");
        }
    }
    Ok(())
}

/// The button, and the tool.
pub async fn by_hand(
    ext: &Integrations,
    state: &AppState,
    org: &str,
    id: &str,
) -> ApiResult<Value> {
    let (_, conn) = opened(ext, state, org, id).await?;
    if !supported(&conn.provider.id) {
        return Err(ApiError::bad_request(format!(
            "{} cannot be asked: it only reports by itself.",
            conn.provider.name
        )));
    }
    let (asked, news) = connection(ext, &state.records, &conn, true).await?;
    Ok(json!({ "asked": asked, "news": news }))
}

async fn ask_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    testing(&state, &headers, &org, TESTING)?;
    Ok(Json(by_hand(&ext, &state, &org, &id).await?))
}
