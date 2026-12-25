//! The domains the organization's email really goes out from: every address of its email connections. Each is checked
//! once a day (SPF, DKIM, DMARC, mail servers, block lists; [`domain`]), keeps the score it had before, and whoever
//! runs the organization gets an email when a score goes down. A lookup that broke looks like a missing record, so a
//! lower score only counts when the next look, an hour later, says so too.

use crate::rules::{single_email, text};
use crate::warmup::domain::{self, Dns, STALE_MS};
use crate::warmup::provider::{Accounts, Provider};
use crate::{notices, routes, warmup};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::IndexModel;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::records::{Actor, Records};
use portal_engine::schedule::{self, Schedule};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::Duration;

const DOMAINS: &str = "_sending_domains";
const HOUR_MS: i64 = 3_600_000;
/// The most domains one round checks for an organization.
const PER_ROUND: usize = 10;
/// Mailboxes of everyone: nobody here can change their records.
const PUBLIC: [&str; 9] = [
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "hotmail.com",
    "live.com",
    "yahoo.com",
    "icloud.com",
    "zoho.com",
    "proton.me",
];

fn rows(records: &Records) -> mongodb::Collection<Document> {
    records.db.collection(DOMAINS)
}

/// The row of an organization that says when its connections were last asked for.
fn asked_row(org: &str) -> Document {
    doc! { "_id": format!("{org}:") }
}

pub async fn ensure(records: &Records) -> Result<(), String> {
    let index = IndexModel::builder()
        .keys(doc! { "orgId": 1, "domain": 1 })
        .build();
    let made = rows(records).create_index(index).await;
    made.map(|_| ()).map_err(|e| e.to_string())
}

/// The organization's own domains among the addresses it sends from.
fn own_domains(found: &Accounts) -> BTreeSet<String> {
    found
        .senders
        .iter()
        .chain(&found.gmail)
        .filter_map(|a| single_email(&a.address))
        .filter_map(|e| e.rsplit_once('@').map(|(_, d)| d.to_lowercase()))
        .filter(|d| !PUBLIC.contains(&d.as_str()))
        .collect()
}

/// Brings the kept domains in line with the connections, once a day.
async fn discover(
    records: &Records,
    org: &str,
    provider: &dyn Provider,
    now: i64,
) -> ApiResult<()> {
    let asked = rows(records).find_one(asked_row(org)).await?;
    let at = asked.as_ref().and_then(|d| d.get_datetime("askedAt").ok());
    if at.is_some_and(|t| now - t.timestamp_millis() < STALE_MS) {
        return Ok(());
    }
    let actor = Actor::person("domains@communications");
    let found = provider.accounts(org, &actor).await?;
    let mine = own_domains(&found);
    for d in &mine {
        rows(records)
            .update_one(
                doc! { "_id": format!("{org}:{d}") },
                doc! { "$setOnInsert": { "orgId": org, "domain": d } },
            )
            .upsert(true)
            .await?;
    }
    let keep: Vec<&String> = mine.iter().collect();
    rows(records)
        .delete_many(doc! { "orgId": org, "domain": { "$nin": keep } })
        .await?;
    rows(records)
        .update_one(
            asked_row(org),
            doc! { "$set": { "askedAt": DateTime::from_millis(now) } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

async fn kept(records: &Records, org: &str) -> ApiResult<Vec<Document>> {
    let mut found = rows(records)
        .find(doc! { "orgId": org })
        .sort(doc! { "domain": 1 })
        .await?;
    let mut all = Vec::new();
    while found.advance().await? {
        all.push(found.deserialize_current()?);
    }
    Ok(all)
}

/// Is it time for another look? A lower score is looked at again after an hour.
fn is_due(d: &Document, now: i64) -> bool {
    let wait = if d.get_bool("doubt").unwrap_or(false) {
        HOUR_MS
    } else {
        STALE_MS
    };
    // The round comes every hour, not to the second.
    let looked = d.get_datetime("lookedAt").ok();
    looked.is_none_or(|t| now - t.timestamp_millis() >= wait - HOUR_MS / 10)
}

/// Looks a domain up and keeps the answer; `sure` when a person asked, so a lower score counts at once. Answers what
/// is kept now, and the score before when it went down.
async fn check(
    records: &Records,
    dns: &dyn Dns,
    d: &Document,
    sure: bool,
    now: i64,
) -> ApiResult<(Value, Option<i64>)> {
    let name = d.get_str("domain").unwrap_or_default();
    let findings = domain::gather(dns, name).await;
    let result = domain::result_json(name, &findings, now);
    let score = result["score"].as_i64().unwrap_or(0);
    let before = d.get_i64("score").ok();
    let lower = before.filter(|b| score < *b);
    let id = doc! { "_id": d.get_str("_id").unwrap_or_default() };
    let looked = DateTime::from_millis(now);
    if lower.is_some() && !sure && !d.get_bool("doubt").unwrap_or(false) {
        let doubt = doc! { "$set": { "doubt": true, "lookedAt": looked } };
        rows(records).update_one(id, doubt).await?;
        return Ok((shown(d), None));
    }
    let mut set =
        doc! { "score": score, "result": result.to_string(), "lookedAt": looked, "doubt": false };
    if let Some(b) = before {
        set.insert("before", b);
    }
    let mut next = d.clone();
    next.extend(set.clone());
    rows(records).update_one(id, doc! { "$set": set }).await?;
    Ok((shown(&next), lower))
}

fn shown(d: &Document) -> Value {
    let name = d.get_str("domain").unwrap_or_default();
    let read = |s: &str| serde_json::from_str::<Value>(s).ok();
    let mut out = d
        .get_str("result")
        .ok()
        .and_then(read)
        .unwrap_or_else(|| domain::unchecked(name));
    out["before"] = json!(d.get_i64("before").ok());
    out
}

/// One round of an organization: what it sends from, and a look at every domain whose turn it is.
pub async fn round(records: &Records, org: &str, svc: &warmup::Stack, now: i64) -> ApiResult<()> {
    // Integrations may be away for a moment: what is known is still checked, and it is asked again next hour.
    discover(records, org, svc.provider.as_ref(), now)
        .await
        .ok();
    let all = kept(records, org).await?;
    for d in all.iter().filter(|d| is_due(d, now)).take(PER_ROUND) {
        let (result, was) = check(records, svc.dns.as_ref(), d, false, now).await?;
        if let Some(was) = was {
            notices::domain_dropped(records, org, &result, was).await?;
        }
    }
    Ok(())
}

pub async fn list(records: &Records, org: &str) -> ApiResult<Value> {
    let svc = warmup::stack(records);
    let asked = discover(records, org, svc.provider.as_ref(), routes::now_ms()).await;
    let all = kept(records, org).await?;
    if all.is_empty() {
        asked?;
    }
    Ok(json!({ "items": all.iter().map(shown).collect::<Vec<_>>() }))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct One {
    /// One of the sending domains, from list_sending_domains.
    domain: String,
}

/// Checks one of the domains now. Nothing else is looked up for a person.
pub async fn check_now(records: &Records, org: &str, one: &One) -> ApiResult<Value> {
    let name = one.domain.trim().to_lowercase();
    let all = kept(records, org).await?;
    let Some(d) = all.iter().find(|d| d.get_str("domain") == Ok(&name)) else {
        let why = "Choose a domain one of your email connections sends from.";
        return Err(routes::invalid(&[("domain", why.to_owned())]));
    };
    let dns = warmup::stack(records).dns;
    let (result, _) = check(records, dns.as_ref(), d, true, routes::now_ms()).await?;
    Ok(result)
}

/// What a lower score means, in one line each.
pub fn told(result: &Value) -> (String, String) {
    let fixes: Vec<&str> = result["fixes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let name = result.as_object().map(|r| text(r, "domain"));
    (name.unwrap_or_default(), fixes.join(" "))
}

async fn list_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    routes::viewer(&s, &headers, &org).await?;
    Ok(Json(list(&s.records, &org).await?))
}

async fn check_route(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(one): Json<One>,
) -> ApiResult<Json<Value>> {
    routes::viewer(&s, &headers, &org).await?;
    Ok(Json(check_now(&s.records, &org, &one).await?))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/email/domains", get(list_route))
        .route("/o/{org}/email/domains/check", post(check_route))
}

pub fn schedule() -> Schedule {
    Schedule::every(
        "communications.sending-domains",
        Duration::from_secs(3600),
        |records| async move {
            let svc = warmup::stack(&records);
            for org in schedule::orgs(&records).await? {
                round(&records, &org, &svc, routes::now_ms())
                    .await
                    .map_err(|e| e.message)?;
            }
            Ok(())
        },
    )
    .lease(Duration::from_secs(1800))
}
