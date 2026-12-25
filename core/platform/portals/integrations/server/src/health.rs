//! Is every connection well? Testing one by hand or once a day, what needs a person's attention, and the diagnostics
//! of one connection. When a working connection breaks (or works again, or its sign-in is about to end), an alert is
//! written, and the other portals hear it as `integrations.alerts.created`.

use crate::adapters;
use crate::calls::watched;
use crate::carrier;
use crate::dispatch;
use crate::inbound;
use crate::providers::{self, AuthKind, Category};
use crate::routes::{Ext, TESTS, find, manager};
use crate::store::{self, Conn, Status};
use crate::{
    Integrations, ai_catalogue, ai_defaults, ai_limits, receipts, sends, signatures, templates,
    webhooks,
};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Extension, Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{self, Bson, DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{Actor, Records};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Instant;

/// Tests and questions a person asks of a provider.
pub const TESTING: Limit = Limit::per_minute(30, 60);
/// Test sends: each is real, and the provider may bill it.
pub const SENDING: Limit = Limit::per_minute(10, 20);
const DAY_MS: i64 = 86_400_000;
/// Warn this long before a sign-in ends.
const EXPIRING_MS: i64 = 7 * DAY_MS;
/// Connections tested again in one run of the schedule.
const BATCH: i64 = 20;

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/attention", get(attention_route))
        .route(
            "/o/{org}/connections/{id}/diagnostics",
            get(diagnostics_route),
        )
        .layer(Extension(ext))
}

pub fn testing(state: &AppState, headers: &HeaderMap, org: &str, limit: Limit) -> ApiResult<()> {
    let scope = if limit.per_org == SENDING.per_org {
        "connection-send"
    } else {
        "connection-test"
    };
    state
        .limiter
        .check(scope, client_ip(headers).as_deref(), org, limit)
}

/// Only a manager, and not too often: whoever makes the portal call a provider by hand.
pub async fn tester(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<()> {
    manager(state, headers, org).await?;
    testing(state, headers, org, TESTING)
}

/// What a test came to.
pub struct Tested {
    pub result: Result<String, String>,
    pub millis: u64,
    pub after: Document,
}

/// Tests a connection, keeps what came of it and writes the Test log. `by` is who asked.
pub async fn test(
    ext: &Integrations,
    records: &Records,
    d: &Document,
    by: &str,
) -> ApiResult<Tested> {
    run(ext, records, d, by, false).await
}

/// `daily`: a provider that could not answer proves nothing, so the connection stays as it was, and only a change or
/// a failure goes to the log.
async fn run(
    ext: &Integrations,
    records: &Records,
    d: &Document,
    by: &str,
    daily: bool,
) -> ApiResult<Tested> {
    let mut conn = store::open(&ext.vault, d).map_err(ApiError::bad_request)?;
    let was = d.get_str("status").unwrap_or_default().to_owned();
    let before = conn.secrets.clone();
    let shadow = conn.clone();
    let started = Instant::now();
    let (result, calls) = watched(
        records,
        &shadow,
        "test",
        adapters::test(&ext.ctx, &mut conn),
    )
    .await;
    let millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    if conn.secrets != before {
        store::save_secrets(&records.db, &ext.vault, &conn).await?;
    }
    let unsure = result.is_err()
        && calls
            .last()
            .is_some_and(|c| c.status.is_none_or(|s| s >= 500 || s == 429));
    if daily && unsure {
        return Ok(Tested {
            result,
            millis,
            after: d.clone(),
        });
    }
    let after = keep(records, &conn, &result).await?;
    let now = after.get_str("status").unwrap_or_default();
    if !daily || result.is_err() || now != was {
        log(records, by, &conn, &result, millis).await?;
    }
    // A test says whether it works, and Meta which number it is.
    inbound::tell_number(ext, records, &after, "updated").await;
    if result.is_ok() {
        templates::due(records, &conn.id).await;
    }
    if daily {
        let (working, broken) = (Status::Connected.as_str(), Status::Error.as_str());
        if was == working && now == broken {
            let why = result.as_ref().err().cloned().unwrap_or_default();
            let text = format!("{} stopped working: {why}", conn.name);
            alert(ext, records, &conn, &after, "failed", &text).await?;
        } else if was == broken && now == working {
            let text = format!("{} works again.", conn.name);
            alert(ext, records, &conn, &after, "recovered", &text).await?;
        }
    }
    Ok(Tested {
        result,
        millis,
        after,
    })
}

async fn keep(
    records: &Records,
    conn: &Conn,
    result: &Result<String, String>,
) -> ApiResult<Document> {
    let (ok, message) = match result {
        Ok(m) => (true, m.clone()),
        Err(e) => (false, crate::http::truncate(e, 400)),
    };
    let mut set = doc! { "lastTest": { "ok": ok, "message": &message, "at": store::now() }, "account": bson::to_document(&conn.account).unwrap_or_default() };
    if ok {
        set.insert("status", Status::Connected.as_str());
        set.insert("statusMessage", Bson::Null);
    } else if conn.provider.auth != AuthKind::Oauth || !conn.secret("access_token").is_empty() {
        // Sends skip it until a test passes; an unauthorized OAuth connection keeps asking for authorization.
        set.insert("status", Status::Error.as_str());
        set.insert("statusMessage", &message);
    }
    store::coll(&records.db)
        .find_one_and_update(
            doc! { "_id": &conn.id, "org": &conn.org },
            doc! { "$set": set },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| ApiError::not_found("No such connection."))
}

/// Keeps a test in the Test log (the `tests` module): who ran it, what the provider said, how long it took.
async fn log(
    records: &Records,
    by: &str,
    conn: &Conn,
    result: &Result<String, String>,
    millis: u64,
) -> ApiResult<()> {
    let (ok, message) = match result {
        Ok(m) => (true, crate::http::truncate(m, 400)),
        Err(e) => (false, crate::http::truncate(e, 400)),
    };
    let word = if ok { "passed" } else { "failed" };
    let mut values = Map::new();
    for (k, v) in [
        ("summary", json!(format!("{} {word}", conn.name))),
        ("connection", json!(conn.name)),
        ("connectionId", json!(conn.id)),
        ("provider", json!(conn.provider.name)),
        ("slot", json!(providers::slot_name(conn.provider.slot()))),
        ("result", json!(word)),
        ("message", json!(message)),
        ("durationMs", json!(millis)),
        ("testedBy", json!(by)),
    ] {
        values.insert(k.into(), v);
    }
    records
        .create(&conn.org, TESTS, &values, None, &Actor::person(by))
        .await?;
    Ok(())
}

/// An alert about a connection that needs somebody, or no longer does: kept here, and heard by the other portals.
pub async fn alert(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    d: &Document,
    kind: &str,
    message: &str,
) -> ApiResult<()> {
    let origin = ext.origin.trim_end_matches('/');
    let values = json!({
        "kind": kind, "title": format!("{}: {}", providers::slot_name(conn.provider.slot()), conn.name),
        "message": crate::http::truncate(message, 400), "connection": conn.id, "connectionName": conn.name,
        "provider": conn.provider.name, "slot": conn.provider.slot(),
        "isDefault": d.get_bool("isDefault").unwrap_or(false),
        "link": format!("{origin}/o/{}/connections", conn.org),
    });
    let values = values.as_object().cloned().unwrap_or_default();
    let by = Actor::person("integrations@events");
    records
        .create(&conn.org, "alerts", &values, None, &by)
        .await?;
    Ok(())
}

/// Providers whose test may cost money: only people run it.
fn costs(provider: &str) -> bool {
    matches!(provider, "reacher" | "surepass" | "cashfree")
}

/// The schedule: every switched-on connection not tested for a day.
pub async fn sweep(ext: &Integrations, records: &Records) -> Result<(), String> {
    let now = DateTime::now();
    let later = |ms: i64| DateTime::from_millis(now.timestamp_millis() + ms);
    for _ in 0..BATCH {
        let taken = store::coll(&records.db)
            .find_one_and_update(
                doc! { "active": { "$ne": false }, "owner": { "$exists": false }, "status": { "$in": [Status::Connected.as_str(), Status::Error.as_str()] },
                    "$and": [
                        { "$or": [{ "retest.nextAt": { "$exists": false } }, { "retest.nextAt": { "$lte": now } }] },
                        { "$or": [{ "lastTest.at": { "$lte": later(-DAY_MS) } },
                            { "lastTest": Bson::Null, "createdAt": { "$lte": later(-DAY_MS) } }] }] },
                doc! { "$set": { "retest.nextAt": later(3_600_000) } },
            )
            .await
            .map_err(|e| e.to_string())?;
        let Some(d) = taken else {
            return Ok(());
        };
        let org = d.get_str("org").unwrap_or_default();
        if let Err(e) = again(ext, records, &d).await {
            tracing::warn!(org, error = %e.message, "a daily connection test failed");
        }
    }
    Ok(())
}

async fn again(ext: &Integrations, records: &Records, d: &Document) -> ApiResult<()> {
    let provider = d.get_str("provider").unwrap_or_default();
    let after = if costs(provider) {
        d.clone()
    } else {
        run(ext, records, d, "integrations@schedule", true)
            .await?
            .after
    };
    let conn = store::open(&ext.vault, &after).map_err(ApiError::bad_request)?;
    let coll = store::coll(&records.db);
    if carrier::has_balance(provider)
        && let Ok(b) = carrier::keep_balance(ext, records, &conn).await
    {
        let low = carrier::is_low(&conn, &b);
        let told = after
            .get_document("alerted")
            .is_ok_and(|a| a.get_bool("balance").unwrap_or(false));
        if low && !told {
            let text = format!("{} has {:.2} {} left.", conn.name, b.amount, b.currency);
            alert(ext, records, &conn, &after, "low-balance", &text).await?;
        }
        if low != told {
            coll.update_one(
                doc! { "_id": &conn.id },
                doc! { "$set": { "alerted.balance": low } },
            )
            .await?;
        }
    }
    if let Some(at) = ends(&after, &conn)
        && after
            .get_document("alerted")
            .ok()
            .and_then(|a| a.get_i64("expiry").ok())
            != Some(at)
    {
        let text = format!(
            "The sign-in of {} ends on {}: authorize it again.",
            conn.name,
            day_of(at)
        );
        alert(ext, records, &conn, &after, "expiring", &text).await?;
        coll.update_one(
            doc! { "_id": &conn.id },
            doc! { "$set": { "alerted.expiry": at } },
        )
        .await?;
    }
    Ok(())
}

fn day_of(ms: i64) -> String {
    DateTime::from_millis(ms)
        .try_to_rfc3339_string()
        .unwrap_or_default()
        .chars()
        .take(10)
        .collect()
}

/// When a sign-in that cannot renew itself ends, if that is soon.
fn ends(d: &Document, conn: &Conn) -> Option<i64> {
    if conn.provider.auth != AuthKind::Oauth || !conn.secret("refresh_token").is_empty() {
        return None;
    }
    let at = d.get_datetime("tokenExpiresAt").ok()?.timestamp_millis();
    (at - DateTime::now().timestamp_millis() < EXPIRING_MS).then_some(at)
}

/// What somebody should look at, worst first.
pub async fn attention(ext: &Integrations, records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let docs: Vec<Document> = store::coll(&records.db)
        .find(store::all_of(org))
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?;
    let opened: Vec<Conn> = docs
        .iter()
        .filter_map(|d| store::open(&ext.vault, d).ok())
        .collect();
    let used = ai_defaults::in_use(&records.db, org, &opened).await?;
    let endings = if used.is_empty() {
        Vec::new()
    } else {
        ai_catalogue::endings(records, org, &used).await?
    };
    let mut out: Vec<(u8, Value)> = Vec::new();
    for d in &docs {
        let Some(conn) = opened
            .iter()
            .find(|c| d.get_str("_id") == Ok(c.id.as_str()))
        else {
            continue;
        };
        let active = d.get_bool("active").unwrap_or(true);
        let default = d.get_bool("isDefault").unwrap_or(false);
        let status = d.get_str("status").unwrap_or_default();
        let slot = providers::slot_name(conn.provider.slot());
        let mut add = |rank: u8, reason: &str, text: String, action: &str| {
            let level = if rank < 2 { "error" } else { "warning" };
            out.push((
                rank,
                json!({ "connection": conn.id, "name": conn.name, "provider": conn.provider.id, "slot": conn.provider.slot(),
                    "reason": reason, "level": level, "text": text, "action": action, "isDefault": default }),
            ));
        };
        if !active {
            if default {
                add(
                    1,
                    "off",
                    format!("It is the default for {slot}, but switched off: nothing is sent."),
                    "on",
                );
            }
            continue;
        }
        if status == Status::NeedsAuthorization.as_str() {
            let why = d.get_str("statusMessage").unwrap_or("Press Authorize.");
            add(u8::from(!default), "authorize", why.to_owned(), "authorize");
            continue;
        }
        if status == Status::Error.as_str() {
            let why = d
                .get_str("statusMessage")
                .unwrap_or("The last test failed.");
            add(u8::from(!default), "failed", why.to_owned(), "test");
            continue;
        }
        if let Some(at) = ends(d, conn) {
            add(
                2,
                "expiring",
                format!("Its sign-in ends on {}.", day_of(at)),
                "authorize",
            );
        }
        if let Ok(b) = d.get_document("balance")
            && b.get_bool("low").unwrap_or(false)
        {
            let amount = b.get_f64("amount").unwrap_or(0.0);
            let currency = b.get_str("currency").unwrap_or_default();
            add(
                2,
                "low-balance",
                format!("Only {amount:.2} {currency} left."),
                "balance",
            );
        }
        for (_, _, status, say) in endings.iter().filter(|(c, ..)| *c == conn.id) {
            let rank = if status == "ending" { 2 } else { 1 };
            add(rank, "model", say.clone(), "models");
        }
        if d.get_document("lastTest").is_err() {
            add(3, "untested", "It was never tested.".into(), "test");
        }
        let unread = d
            .get_document("mail")
            .ok()
            .and_then(|m| m.get_str("error").ok())
            .filter(|e| !e.is_empty());
        if let Some(why) = unread {
            let action = if why.starts_with("Press Authorize") {
                "authorize"
            } else {
                "diagnostics"
            };
            add(
                2,
                "mail",
                format!("Its inbox could not be read: {why}"),
                action,
            );
        }
        if crate::warmup::state(conn) == Some("reauthorize") {
            add(
                2,
                "warmup",
                "Email warm-up is on, but Google has not given the permission to change mail yet: authorize it again and agree to it.".into(),
                "authorize",
            );
        }
        let failed = d
            .get_document("templates")
            .ok()
            .and_then(|t| t.get_str("error").ok())
            .filter(|e| !e.is_empty());
        if let Some(why) = failed
            && templates::readable(conn).is_ok()
        {
            add(
                3,
                "templates",
                format!("Its templates could not be read: {why}"),
                "diagnostics",
            );
        }
    }
    out.sort_by_key(|(rank, _)| *rank);
    Ok(out.into_iter().map(|(_, v)| v).collect())
}

async fn attention_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    Ok(Json(
        json!({ "items": attention(&ext, &state.records, &org).await? }),
    ))
}

/// One line of the diagnostics: `state` is ok, warn, bad or info.
pub fn line(id: &str, state: &str, label: &str, detail: impl Into<String>) -> Value {
    json!({ "id": id, "state": state, "label": label, "detail": detail.into() })
}

fn when(d: Option<DateTime>) -> Option<String> {
    d.and_then(|t| t.try_to_rfc3339_string().ok())
}

/// How deliveries of the connection went: `(sent since, of them reported, failed in the last day)`.
async fn sent(records: &Records, conn: &Conn) -> ApiResult<(u64, u64, u64)> {
    let now = DateTime::now().timestamp_millis();
    let iso = |ms: i64| when(Some(DateTime::from_millis(ms))).unwrap_or_default();
    let mine =
        doc! { "orgId": &conn.org, "deletedAt": Bson::Null, "values.connectionId": &conn.id };
    let count = async |more: Document| -> ApiResult<u64> {
        let mut f = mine.clone();
        f.extend(more);
        Ok(records.coll(dispatch::MODULE).count_documents(f).await?)
    };
    // Three days, without the last hour: a report takes a moment.
    let span = doc! { "$gte": iso(now - 3 * DAY_MS), "$lte": iso(now - 3_600_000) };
    let all = count(doc! { "values.sentAt": &span }).await?;
    let silent =
        count(doc! { "values.sentAt": &span, "values.status": { "$in": ["sent", "initiated"] } })
            .await?;
    let day = DateTime::from_millis(now - DAY_MS);
    let failed =
        count(doc! { "values.status": "failed", "createdAt": { "$gte": Bson::DateTime(day) } })
            .await?;
    Ok((all, all - silent.min(all), failed))
}

/// Everything that can be wrong with one connection, checked without calling its provider.
#[allow(clippy::too_many_lines)]
pub async fn diagnostics(
    ext: &Integrations,
    records: &Records,
    d: &Document,
) -> ApiResult<Vec<Value>> {
    let conn = store::open(&ext.vault, d).map_err(ApiError::bad_request)?;
    let id = conn.provider.id.as_str();
    let slot = providers::slot_name(conn.provider.slot());
    let mut out = Vec::new();
    let status = d.get_str("status").unwrap_or_default();
    out.push(if !d.get_bool("active").unwrap_or(true) {
        line("on", "bad", "Switched off", "Nothing is sent through it.")
    } else if status == Status::Connected.as_str() {
        line("on", "ok", "Switched on and working", "")
    } else {
        let why = d.get_str("statusMessage").unwrap_or_default();
        line("on", "bad", "Not working", why)
    });
    let kept: Vec<&str> = d
        .get_array("portals")
        .map(|a| a.iter().filter_map(Bson::as_str).collect())
        .unwrap_or_default();
    out.push(if !kept.is_empty() {
        line(
            "use",
            "ok",
            "Kept for some portals",
            format!("{} send through it.", kept.join(", ")),
        )
    } else if d.get_bool("isDefault").unwrap_or(false) {
        line(
            "use",
            "ok",
            "The default",
            format!("Portals use it for {slot}."),
        )
    } else {
        line(
            "use",
            "warn",
            "Not in use",
            format!("Another connection is the default for {slot}."),
        )
    });
    let last = d.get_document("lastTest").ok();
    out.push(match last {
        None => line("test", "warn", "Never tested", ""),
        Some(t) => {
            let ok = t.get_bool("ok").unwrap_or(false);
            let state = if ok { "ok" } else { "bad" };
            let said = t.get_str("message").unwrap_or_default();
            let at = when(t.get_datetime("at").ok().copied()).unwrap_or_default();
            let mut l = line(
                "test",
                state,
                if ok {
                    "The last test passed"
                } else {
                    "The last test failed"
                },
                said,
            );
            l["at"] = json!(at);
            l
        }
    });
    if let Some(at) = ends(d, &conn) {
        let detail = format!("Authorize it again before {}.", day_of(at));
        out.push(line("sign-in", "warn", "The sign-in ends soon", detail));
    }
    let (all, reported, failed) = sent(records, &conn).await?;
    if failed > 0 {
        let detail = format!("{failed} in the last day: see Deliveries.");
        out.push(line("failed", "warn", "Sends that failed", detail));
    }
    let waiting = sends::waiting(records, &conn.org, &conn.id)
        .await
        .map_err(ApiError::bad_request)?;
    if waiting > 0 {
        let detail = format!("{waiting} wait for their next try.");
        out.push(line(
            "waiting",
            "info",
            "The provider was busy or not reachable",
            detail,
        ));
    }
    let receives = conn.provider.category == Category::Whatsapp;
    if receives || receipts::supported(id) {
        posts(ext, records, d, &conn, (all, reported), &mut out).await?;
    }
    if conn.provider.category == Category::Whatsapp {
        out.push(templates_line(d, &conn));
    }
    if conn.provider.category == Category::Ai {
        let known = ai_limits::known(&records.db, &conn.org).await?;
        let off: Vec<&str> = known["off"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if !off.is_empty() {
            let detail = format!("The AI portal stops: {}.", off.join(", "));
            out.push(line("off", "info", "AI features switched off", detail));
        }
        let detail = format!("{} of their own are set.", known["limits"]);
        out.push(if known["on"] == true {
            line("limits", "ok", "The AI portal's limits hold", detail)
        } else {
            line(
                "limits",
                "info",
                "No default AI limit",
                "The AI portal's limits are switched off, or were never saved there.",
            )
        });
    }
    if let Ok(b) = d.get_document("balance") {
        let low = b.get_bool("low").unwrap_or(false);
        let detail = format!(
            "{:.2} {}",
            b.get_f64("amount").unwrap_or(0.0),
            b.get_str("currency").unwrap_or_default()
        );
        let mut l = line(
            "balance",
            if low { "warn" } else { "ok" },
            "Credit left",
            detail,
        );
        l["at"] = json!(when(b.get_datetime("at").ok().copied()));
        out.push(l);
    }
    Ok(out)
}

/// What the provider posts to the connection's address.
async fn posts(
    ext: &Integrations,
    records: &Records,
    d: &Document,
    conn: &Conn,
    (all, reported): (u64, u64),
    out: &mut Vec<Value>,
) -> ApiResult<()> {
    let id = conn.provider.id.as_str();
    let automatic = receipts::told_per_message(id);
    if automatic && !ext.origin.starts_with("https://") {
        out.push(line(
            "address",
            "warn",
            "No delivery reports",
            "This server has no public https address, so the provider is not told where to report.",
        ));
    } else if !automatic && inbound::token_of(d).is_none() {
        out.push(line(
            "address",
            "warn",
            "The provider has no address yet",
            "Open \"Receive messages and reports\" and add the address at the provider.",
        ));
    } else {
        let last = d
            .get_document("inbound")
            .ok()
            .and_then(|i| i.get_datetime("lastAt").ok())
            .copied();
        let (state, label) = match (last, all) {
            (Some(_), _) => ("ok", "The provider posts here"),
            (None, 0) => ("info", "Nothing posted yet"),
            (None, _) => ("warn", "Sent, but the provider never posted"),
        };
        let mut l = line("address", state, label, "");
        l["at"] = json!(when(last));
        out.push(l);
    }
    match signatures::configured(conn) {
        Some(true) => out.push(line("signature", "ok", "Posts are checked", "")),
        Some(false) => out.push(line(
            "signature",
            "warn",
            "Posts are not checked",
            "Add the webhook secret, and only posts signed by the provider are taken.",
        )),
        None => out.push(line(
            "signature",
            "info",
            "The provider does not sign its posts",
            "The address itself is the secret.",
        )),
    }
    let day = webhooks::day(records, &conn.id).await?;
    let n = |k: &str| day.get(k).copied().unwrap_or(0);
    let wrong = n("refused") + n("unreadable") + n("failed");
    if wrong > 0 {
        let detail = format!(
            "In the last day: {} with a wrong signature, {} unreadable, {} not handled.",
            n("refused"),
            n("unreadable"),
            n("failed")
        );
        out.push(line("posts", "bad", "Posts that were not taken", detail));
    }
    if receipts::supported(id) && all > 0 {
        let state = if reported == 0 { "warn" } else { "ok" };
        out.push(line(
            "reports",
            state,
            "Delivery reports",
            format!("{reported} of {all} sends of the last three days were reported on."),
        ));
    }
    Ok(())
}

fn templates_line(d: &Document, conn: &Conn) -> Value {
    if let Err(why) = templates::readable(conn) {
        return line("templates", "info", "Templates are not read", why);
    }
    let Ok(t) = d.get_document("templates") else {
        return line("templates", "info", "Templates are read soon", "");
    };
    let at = when(t.get_datetime("at").ok().copied());
    let error = t.get_str("error").unwrap_or_default();
    let mut l = if error.is_empty() && at.is_some() {
        let n = t.get_i64("count").unwrap_or(0);
        line(
            "templates",
            "ok",
            "Templates are read",
            format!("{n} kept."),
        )
    } else if error.is_empty() {
        line("templates", "info", "Templates are read soon", "")
    } else {
        line("templates", "warn", "Templates could not be read", error)
    };
    l["at"] = json!(at);
    l
}

async fn diagnostics_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    let d = find(&state, &org, &id).await?;
    Ok(Json(
        json!({ "checks": diagnostics(&ext, &state.records, &d).await? }),
    ))
}
