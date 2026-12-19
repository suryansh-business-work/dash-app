//! Rate limits on DashApp's own requests (README "Rate limits"). The platform team writes the rules in the Tech portal
//! and says which organization's rules count for DashApp itself; Tech tells them to every portal by
//! `tech.traffic-rules.snapshot`. Each portal keeps them in its own database and asks its own memory on every request
//! to its API and `/mcp`, so no request waits for another portal, and a portal goes on limiting while Tech is away.
//!
//! What was refused goes back by events: `<portal>.blocked-requests.created` when a caller goes over a limit (Tech lists
//! it, Logs keeps it), and the counts of a minute in `<portal>.traffic.snapshot`.
//!
//! A platform admin in the Tech portal is never stopped, so a rule that is wrong can always be undone.

pub mod place;
pub mod rules;

use crate::error::ApiError;
use crate::events::{Envelope, OUTBOX};
use crate::http::AppState;
use crate::links::token_hash;
use crate::ratelimit::client_ip;
use crate::records::Records;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use place::{After, Book, Breach, Place, Verdict};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// The rules of an organization that count for DashApp itself, or that they no longer do.
pub const RULES: &str = "tech.traffic-rules.snapshot";
/// `<portal>.blocked-requests.created`
pub const BLOCKED: &str = "blocked-requests";
/// `<portal>.traffic.snapshot`
pub const COUNTS: &str = "traffic.snapshot";
/// The role a platform admin has for a rule's exemptions.
pub const PLATFORM_ADMIN: &str = "platform-admin";
/// Who says what a limiter refused or counted.
pub const ACTOR: &str = "limits@platform";
const STORE: &str = "_traffic_rules";

/// What [`RULES`] says. Without a book the organization's rules count no more.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Told {
    /// When Tech wrote it (epoch milliseconds): an older one never replaces a newer one.
    pub at: i64,
    pub book: Option<Book>,
}

/// The limiter of this process, by the organization whose rules they are.
#[derive(Default)]
pub struct Traffic(Mutex<HashMap<String, (i64, Place)>>);

impl Traffic {
    fn all(&self) -> MutexGuard<'_, HashMap<String, (i64, Place)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Goes by exactly these books.
    fn renew(&self, books: Vec<(String, Told)>) {
        let now = DateTime::now().timestamp_millis();
        let mut all = self.all();
        all.retain(|org, _| books.iter().any(|(o, _)| o == org));
        for (org, told) in books {
            let Some(book) = told.book else { continue };
            let (at, place) = all.entry(org).or_default();
            if *at != told.at {
                *at = told.at;
                place.renew(book, now);
            }
        }
    }

    fn idle(&self) -> bool {
        self.all().is_empty()
    }

    /// Counts a request with every organization's rules; the first refusal wins.
    fn ask(&self, req: &rules::Request, now: i64) -> (Option<Verdict>, Vec<(String, Breach)>) {
        let mut breaches = Vec::new();
        let mut tightest: Option<Verdict> = None;
        for (org, (_, place)) in self.all().iter_mut() {
            let (mut verdict, After { breach, .. }) = place.ask(req, now);
            breaches.extend(breach.map(|b| (org.clone(), b)));
            if !place.headers() {
                verdict.left = None;
            }
            if !verdict.allowed {
                return (Some(verdict), breaches);
            }
            if verdict.left.is_some() {
                tightest = Some(verdict);
            }
        }
        (tightest, breaches)
    }
}

/// The request as a rule reads it. Keys and tokens only as a hash; nothing of a body or a query.
fn facts(state: &AppState, req: &Request) -> Option<rules::Request> {
    let path = req.uri().path();
    let mcp = path == "/mcp" || path.starts_with("/mcp/");
    if !mcp && !path.starts_with("/api/") {
        return None;
    }
    let h = req.headers();
    let portal = &state.records.def.id;
    let user = state.auth.user(h);
    let admin = user.as_ref().is_some_and(|u| u.admin);
    if admin && portal == "tech" {
        return None;
    }
    let surface = match &user {
        Some(_) if !mcp => "portal",
        _ => "api",
    };
    Some(rules::Request {
        channel: "rest".into(),
        surface: surface.into(),
        app: portal.clone(),
        path: Some(path.chars().take(300).collect()),
        method: Some(req.method().to_string()),
        ip: client_ip(h).unwrap_or_default(),
        user_id: user.map(|u| u.email),
        roles: if admin {
            vec![PLATFORM_ADMIN.to_owned()]
        } else {
            Vec::new()
        },
        api_key_id: key_of(h).map(|k| token_hash(&k).chars().take(16).collect()),
        ..rules::Request::default()
    })
}

fn key_of(h: &HeaderMap) -> Option<String> {
    let word = |name: &str| h.get(name)?.to_str().ok().map(str::to_owned);
    word("x-api-key").or_else(|| {
        word("authorization")?
            .strip_prefix("Bearer ")
            .map(str::to_owned)
    })
}

fn with_headers(mut res: Response, v: &Verdict) -> Response {
    for (name, value) in v.headers() {
        let name = HeaderName::from_bytes(name.as_bytes());
        if let (Ok(name), Ok(value)) = (name, HeaderValue::from_str(&value)) {
            res.headers_mut().insert(name, value);
        }
    }
    res
}

/// Around the whole app: lets a request in, or answers 429 and says so.
pub(crate) async fn guard(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let traffic = &state.records.traffic;
    let facts = if traffic.idle() {
        None
    } else {
        facts(&state, &req)
    };
    let Some(facts) = facts else {
        return next.run(req).await;
    };
    let now = DateTime::now().timestamp_millis();
    let (verdict, breaches) = traffic.ask(&facts, now);
    for (org, breach) in breaches {
        if let Err(e) = tell(&state.records, &org, &breach, now).await {
            tracing::warn!(error = %e, "telling about a refused request failed");
        }
    }
    match verdict {
        Some(v) if !v.allowed => {
            let refused = ApiError::new(StatusCode::TOO_MANY_REQUESTS, v.message.clone());
            let mut res = with_headers(refused.into_response(), &v);
            let h = res.headers_mut();
            h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            // Public routes answer other websites; without this their page could not read why it was refused.
            h.insert(
                header::ACCESS_CONTROL_ALLOW_ORIGIN,
                HeaderValue::from_static("*"),
            );
            res
        }
        Some(v) => with_headers(next.run(req).await, &v),
        None => next.run(req).await,
    }
}

async fn queue(
    records: &Records,
    org: &str,
    what: &str,
    data: Value,
) -> mongodb::error::Result<()> {
    let me = &records.def.id;
    let ev = Envelope::new(&format!("{me}.{what}"), me, org, ACTOR, 0, data);
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    Ok(())
}

/// A breach as Tech and Logs keep it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Blocked {
    /// The rule's id and name.
    pub rule_id: String,
    pub rule: String,
    /// `enforce` or `monitor`.
    pub mode: String,
    /// What the rule counts per, and whose allowance it was.
    pub key_by: String,
    pub client: String,
    pub surface: String,
    pub app: String,
    pub method: String,
    pub path: String,
    pub hits: i64,
    pub limit: i64,
    pub retry_after: i64,
    pub ip: String,
    pub user_email: String,
    pub at: i64,
    pub until: Option<i64>,
}

async fn tell(records: &Records, org: &str, b: &Breach, now: i64) -> mongodb::error::Result<()> {
    let r = &b.request;
    let until = b.block.until;
    let values = Blocked {
        rule_id: b.rule.id.clone(),
        rule: b.rule.name.clone(),
        mode: if b.enforced { "enforce" } else { "monitor" }.into(),
        key_by: b.rule.key_by.clone(),
        client: b.block.client.clone(),
        surface: r.surface.clone(),
        app: r.app.clone(),
        method: r.method.clone().unwrap_or_default(),
        path: pattern(r.path.as_deref().unwrap_or_default()),
        hits: b.hits,
        limit: b.rule.limit,
        retry_after: until.map_or(0, |u| (u - now).div_euclid(1000)),
        ip: r.ip.clone(),
        user_email: r.user_id.clone().unwrap_or_default(),
        at: now,
        until,
    };
    let title = format!("{} went over {}", values.client, values.rule);
    let data =
        json!({ "id": crate::seal::token(12), "title": title, "values": values, "changed": [] });
    queue(records, org, &format!("{BLOCKED}.created"), data).await
}

/// A path without what it is about: ids, and the token of a personal link.
fn pattern(path: &str) -> String {
    let mut parts: Vec<&str> = path.split('/').collect();
    for i in 1..parts.len() {
        let after_link = matches!(parts[i - 1], "t" | "shared" | "attachment" | "unsubscribe");
        let id = parts[i].len() >= 12 && parts[i].bytes().any(|b| b.is_ascii_digit());
        if !parts[i].is_empty() && (after_link || id || parts[i].len() > 40) {
            parts[i] = ":id";
        }
    }
    parts.join("/")
}

/// Keeps what Tech said, and goes by it at once.
pub(crate) async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    if ev.kind != RULES || ev.source != "tech" || ev.org_id.is_empty() {
        return Ok(());
    }
    let told: Told =
        serde_json::from_value(ev.data.clone()).map_err(|e| format!("{RULES}: {e}"))?;
    let body = serde_json::to_string(&told).map_err(|e| e.to_string())?;
    // A clock that runs ahead must not keep later rules out.
    let at = told.at.min(DateTime::now().timestamp_millis());
    let store = records.db.collection::<Document>(STORE);
    let newer = doc! { "_id": &ev.org_id, "at": { "$lt": at } };
    let written = store
        .update_one(newer, doc! { "$set": { "at": at, "body": body } })
        .upsert(true)
        .await;
    match written {
        Ok(_) => {}
        Err(e) if crate::tenancy::is_duplicate(&e) => {}
        Err(e) => return Err(e.to_string()),
    }
    load(records).await.map_err(|e| e.to_string())
}

/// Reads the rules from the database: at start, when Tech said something, and every minute for what another replica
/// heard.
pub(crate) async fn load(records: &Records) -> mongodb::error::Result<()> {
    let store = records.db.collection::<Document>(STORE);
    let rows: Vec<Document> = store.find(doc! {}).await?.try_collect().await?;
    let one = |d: &Document| {
        let told: Told = serde_json::from_str(d.get_str("body").ok()?).ok()?;
        let org = d.get_str("_id").ok()?.to_owned();
        told.book.is_some().then_some((org, told))
    };
    records.traffic.renew(rows.iter().filter_map(one).collect());
    Ok(())
}

/// Tells Tech what was counted since the last time.
pub(crate) async fn flush(records: &Records) -> mongodb::error::Result<()> {
    let mut all = Vec::new();
    for (org, (_, place)) in records.traffic.all().iter_mut() {
        let counts = place.take_counts();
        if !counts.is_empty() {
            all.push((org.clone(), counts));
        }
    }
    if !records.events {
        return Ok(());
    }
    for (org, counts) in all {
        queue(records, &org, COUNTS, json!({ "counts": counts })).await?;
    }
    Ok(())
}

pub(crate) async fn run(records: Records) {
    let mut every = tokio::time::interval(Duration::from_secs(60));
    loop {
        every.tick().await;
        let done = async {
            load(&records).await?;
            flush(&records).await
        };
        if let Err(e) = done.await {
            tracing::warn!(error = %e, "keeping the rate limits failed");
        }
    }
}

#[cfg(test)]
mod tests;
