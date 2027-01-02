//! What happens on the social accounts, told to the portals: `integrations.social-accounts.updated`,
//! `…social-posts.updated`, `…social-comments.created`, `…social-messages.created`, `…social-mentions.created` and
//! `…social-ads.updated` (what was spent on boosted posts and ads).
//!
//! An account is read every 15 minutes (X every 6 hours, as it bills each read) when its settings say so, and Meta's
//! webhooks bring the same sooner. Both make the same event of the same comment or message, with an id that never
//! changes, so it is told once. The first time the last seven days are read.

use crate::calls::logged;
use crate::health::tester;
use crate::http::truncate;
use crate::inbound::queue;
use crate::oauth::{self, value_str};
use crate::providers::{self, Category};
use crate::routes::{Ext, One, opened};
use crate::social::{ADS, MENTIONS, MESSAGES, READ, on};
use crate::social_read::{self as read, each, instant, iso, own, supported};
use crate::store::{self, Conn, Status};
use crate::webhooks::{expires, expiry};
use crate::{Integrations, inbound, signatures, social};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Extension, Json, Router};
use futures::{StreamExt, TryStreamExt};
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

const ACCOUNTS: &str = "integrations.social-accounts.updated";
const POSTS: &str = "integrations.social-posts.updated";
const COMMENTS: &str = "integrations.social-comments.created";
const CHATS: &str = "integrations.social-messages.created";
const NAMED: &str = "integrations.social-mentions.created";
const SPENT: &str = "integrations.social-ads.updated";

/// What was told, by the id of its event.
const SEEN: &str = "_social_seen";
/// The posts as they were told, and how many comments were read under each.
const KNOWN: &str = "_social_posts";
/// Who writes to an account: name and picture for a week.
const PEOPLE: &str = "_social_people";
const DAY: u64 = 86_400;
const SEEN_DAYS: u64 = 60;
/// Older comments are not told, as what was told is forgotten some day.
const OLD_MS: i64 = 45 * 86_400_000;
const FIRST_MS: i64 = 7 * 86_400_000;
const EVERY: Duration = Duration::from_secs(900);
const EVERY_X: Duration = Duration::from_secs(6 * 3600);
/// After a problem.
const LATER: Duration = Duration::from_secs(1800);
const BUSY: Duration = Duration::from_secs(900);
const AT_ONCE: usize = 4;

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/connections/{id}/social", post(read_route))
        .route(
            "/o/{org}/connections/{id}/social/subscribe",
            post(subscribe_route),
        )
        .layer(Extension(ext))
}

pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    expires(db, SEEN).await?;
    expires(db, KNOWN).await?;
    expires(db, PEOPLE).await
}

/// Does the provider post what happens to an address?
pub fn posts(provider: &str) -> bool {
    matches!(provider, "facebook" | "instagram")
}

fn wanted(conn: &Conn) -> bool {
    [READ, MESSAGES, MENTIONS, ADS].iter().any(|s| on(conn, s))
}

/// The token an account is read and written with; a new one is kept.
pub async fn token(
    ext: &Integrations,
    records: &Records,
    conn: &mut Conn,
) -> Result<String, String> {
    if conn.provider.id == "facebook" {
        let t = conn.secret("page_token");
        return if t.is_empty() {
            Err("Facebook is not authorized yet: open Integrations and press Authorize.".into())
        } else {
            Ok(t)
        };
    }
    let (token, changed) = oauth::access_token(&ext.ctx, conn).await?;
    if changed {
        store::save_secrets(&records.db, &ext.vault, conn)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(token)
}

/* ----------------------------------- telling -------------------------------- */

fn key_of(conn: &Conn, what: &str, id: &str) -> String {
    hex::encode(&Sha256::digest(format!("{}|{what}|{id}", conn.id))[..16])
}

async fn tell(
    records: &Records,
    conn: &Conn,
    kind: &str,
    key: &str,
    title: &str,
    mut values: Value,
) -> Result<(), String> {
    if !records.events {
        return Ok(());
    }
    values["connection"] = json!(conn.id);
    if values["network"].is_null() {
        values["network"] = json!(conn.provider.id);
    }
    let mut ev = Envelope::new(
        kind,
        "integrations",
        &conn.org,
        "integrations@events",
        0,
        json!({ "id": key, "title": truncate(title, 200), "changed": [], "source": null, "values": values }),
    );
    if kind.ends_with(".created") {
        ev.id = format!("social-{key}");
    }
    queue(records, &ev).await.map_err(|e| e.message)
}

/// Tells each of these that was not told yet; returns how many. `what` and the value at `id` name it.
async fn tell_new(
    records: &Records,
    conn: &Conn,
    kind: &str,
    (what, id): (&str, &str),
    items: Vec<Value>,
    since: i64,
) -> Result<usize, String> {
    let seen = records.db.collection::<Document>(SEEN);
    let since = since.max(DateTime::now().timestamp_millis() - OLD_MS);
    let mut told = 0;
    for v in items {
        let name = value_str(&v[id]);
        if name.is_empty() || instant(&v["at"]).is_some_and(|at| at < since) {
            continue;
        }
        let key = key_of(conn, what, &name);
        let known = seen
            .find_one(doc! { "_id": &key })
            .await
            .map_err(|e| e.to_string())?;
        if known.is_some() {
            continue;
        }
        let title = value_str(&v["text"]);
        tell(records, conn, kind, &key, &title, v).await?;
        let row = doc! { "_id": &key, "org": &conn.org, "connection": &conn.id,
        "expireAt": expiry(Duration::from_secs(SEEN_DAYS * DAY)) };
        match seen.insert_one(row).await {
            Err(e) if !store::duplicate(&e) => return Err(e.to_string()),
            _ => told += 1,
        }
    }
    Ok(told)
}

/// Adds who writes to the messages of people, asking the network once a week for each.
async fn introduce(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    token: &str,
    items: &mut [Value],
) -> Result<(), String> {
    let coll = records.db.collection::<Document>(PEOPLE);
    let mut met: HashMap<String, Value> = HashMap::new();
    for m in items.iter_mut() {
        let id = value_str(&m["person"]);
        if !met.contains_key(&id) {
            let key = key_of(conn, "person", &id);
            let found = coll
                .find_one(doc! { "_id": &key, "expireAt": { "$gt": DateTime::now() } })
                .await
                .map_err(|e| e.to_string())?;
            let who = match found.and_then(|d| d.get_str("who").map(str::to_owned).ok()) {
                Some(w) => serde_json::from_str(&w).unwrap_or_default(),
                None => {
                    let who = read::person(&ext.ctx, conn, token, &id).await;
                    coll.replace_one(
                        doc! { "_id": &key },
                        doc! { "org": &conn.org, "who": who.to_string(), "expireAt": expiry(Duration::from_secs(7 * DAY)) },
                    )
                    .upsert(true)
                    .await
                    .map_err(|e| e.to_string())?;
                    who
                }
            };
            met.insert(id.clone(), who);
        }
        for k in ["name", "handle", "picture"] {
            let better = &met[&id][k];
            if better.as_str().is_some_and(|s| !s.is_empty()) {
                m[k] = better.clone();
            }
        }
    }
    Ok(())
}

/* ----------------------------------- reading -------------------------------- */

/// Which posts of Marketing these are, by what Integrations published.
async fn ours(
    records: &Records,
    conn: &Conn,
    ids: &[String],
) -> Result<HashMap<String, String>, String> {
    let filter = doc! { "orgId": &conn.org, "values.connectionId": &conn.id, "values.reference": { "$in": ids } };
    let found: Vec<Document> = records
        .coll(crate::dispatch::MODULE)
        .find(filter)
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    Ok(found
        .iter()
        .filter_map(|d| {
            let at = d.get_document("values").ok()?.get_str("reference").ok()?;
            let record = d.get_str("source").ok()?.strip_prefix("marketing.posts:")?;
            Some((at.to_owned(), record.to_owned()))
        })
        .collect())
}

/// What one reading brought.
#[derive(Default)]
struct Found {
    account: Value,
    told: usize,
    /// What could not be read, while the rest was.
    notes: Vec<String>,
}

impl Found {
    fn keep(&mut self, what: &str, r: Result<usize, String>) {
        match r {
            Ok(n) => self.told += n,
            Err(e) => self.notes.push(format!("{what}: {e}")),
        }
    }
}

async fn read_posts(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    token: &str,
    profile: &Value,
    since: i64,
) -> Result<usize, String> {
    let known = records.db.collection::<Document>(KNOWN);
    let mut all = read::posts(&ext.ctx, conn, token, profile).await?;
    let ids: Vec<String> = all.iter().map(|p| value_str(&p["id"])).collect();
    let records_of = ours(records, conn, &ids).await?;
    let (mut changed, mut rows, mut told, mut failed) = (Vec::new(), Vec::new(), 0, None);
    for (p, id) in all.iter_mut().zip(&ids) {
        p["record"] = json!(records_of.get(id));
        let key = key_of(conn, "post", id);
        let hash = hex::encode(&Sha256::digest(p.to_string())[..16]);
        let before = known
            .find_one(doc! { "_id": &key })
            .await
            .map_err(|e| e.to_string())?;
        let was = |k: &str| before.as_ref().and_then(|d| d.get(k)).cloned();
        let mut comments = p["comments"].as_i64().map_or(Bson::Null, Bson::Int64);
        if was("read") != Some(comments.clone())
            && comments != Bson::Int64(0)
            && conn.provider.id != "x"
        {
            match read::comments(&ext.ctx, conn, token, id).await {
                Ok(mut found) => {
                    for c in &mut found {
                        c["postText"] = p["text"].clone();
                        c["postUrl"] = p["url"].clone();
                    }
                    let one = ("comment", "comment");
                    told += tell_new(records, conn, COMMENTS, one, found, since).await?;
                }
                // Asked again the next time; the other posts go on.
                Err(e) => {
                    comments = Bson::Int64(-1);
                    failed = Some(e);
                }
            }
        }
        rows.push(doc! { "_id": &key, "org": &conn.org, "connection": &conn.id, "hash": &hash, "read": comments,
            "expireAt": expiry(Duration::from_secs(SEEN_DAYS * DAY)) });
        if was("hash") != Some(Bson::String(hash)) {
            changed.push(p.clone());
        }
    }
    if !changed.is_empty() {
        let id = uuid::Uuid::new_v4().simple().to_string();
        tell(
            records,
            conn,
            POSTS,
            &id,
            &conn.name,
            json!({ "posts": changed }),
        )
        .await?;
    }
    for row in rows {
        known
            .replace_one(doc! { "_id": row.get_str("_id").unwrap_or_default() }, row)
            .upsert(true)
            .await
            .map_err(|e| e.to_string())?;
    }
    failed.map_or(Ok(told), Err)
}

/// What was spent on ads, told when anything changed.
async fn read_ads(ext: &Integrations, records: &Records, conn: &Conn) -> Result<usize, String> {
    let all = read::ads(&ext.ctx, &conn.secret("access_token")).await?;
    let hash = hex::encode(&Sha256::digest(json!(all).to_string())[..16]);
    let known = records.db.collection::<Document>(KNOWN);
    let key = key_of(conn, "ads", "all");
    let before = known
        .find_one(doc! { "_id": &key })
        .await
        .map_err(|e| e.to_string())?;
    if before.is_some_and(|d| d.get_str("hash") == Ok(hash.as_str())) {
        return Ok(0);
    }
    let told = all.len();
    let id = uuid::Uuid::new_v4().simple().to_string();
    tell(records, conn, SPENT, &id, &conn.name, json!({ "ads": all })).await?;
    let row = doc! { "_id": &key, "org": &conn.org, "connection": &conn.id, "hash": &hash,
    "expireAt": expiry(Duration::from_secs(SEEN_DAYS * DAY)) };
    known
        .replace_one(doc! { "_id": &key }, row)
        .upsert(true)
        .await
        .map_err(|e| e.to_string())?;
    Ok(told)
}

async fn read_all(
    ext: &Integrations,
    records: &Records,
    conn: &mut Conn,
    since: i64,
) -> Result<Found, String> {
    let token = token(ext, records, conn).await?;
    let ctx = &ext.ctx;
    let mut f = Found {
        account: read::profile(ctx, conn, &token).await?,
        ..Found::default()
    };
    if on(conn, READ) {
        let r = read_posts(ext, records, conn, &token, &f.account, since).await;
        f.keep("Posts and comments", r);
    }
    if conn.provider.id == "x" && on(conn, READ) {
        let r = async {
            let (replies, named) = read::answers_on_x(ctx, conn, &token).await?;
            let n = tell_new(
                records,
                conn,
                COMMENTS,
                ("comment", "comment"),
                replies,
                since,
            )
            .await?;
            Ok(n + tell_new(records, conn, NAMED, ("mention", "id"), named, since).await?)
        }
        .await;
        f.keep("Replies", r);
    }
    if on(conn, MESSAGES) {
        let r = async {
            let mut chats = read::chats(ctx, conn, &token, since).await?;
            introduce(ext, records, conn, &token, &mut chats).await?;
            tell_new(records, conn, CHATS, ("message", "message"), chats, since).await
        }
        .await;
        f.keep("Direct messages", r);
    }
    if on(conn, ADS) {
        let r = read_ads(ext, records, conn).await;
        f.keep("Ad spend", r);
    }
    if on(conn, MENTIONS) {
        let r = async {
            let named = read::mentions(ctx, conn, &token).await?;
            tell_new(records, conn, NAMED, ("mention", "id"), named, since).await
        }
        .await;
        f.keep("Mentions", r);
    }
    Ok(f)
}

/// What may be done on the account from here, for the portal's buttons.
fn can(conn: &Conn) -> Value {
    let id = conn.provider.id.as_str();
    let write = on(conn, social::SETTING);
    json!({
        "reply": id == "x" || write,
        "hide": write && id != "linkedin",
        "remove": write && matches!(id, "facebook" | "instagram" | "youtube" | "linkedin"),
        "message": on(conn, MESSAGES),
        "private": on(conn, MESSAGES),
        "mentions": on(conn, MENTIONS) || id == "x",
        "hashtags": id == "facebook" && on(conn, MENTIONS),
    })
}

fn reconnect(e: &str) -> bool {
    e.starts_with("401 ") || e.contains("access token") || e.contains("not authorized")
}

/// Tells how the account stands, once a day and when something changed.
async fn tell_account(
    records: &Records,
    d: &Document,
    conn: &Conn,
    mut values: Value,
) -> Result<(), String> {
    let hooks = d.get_document("inbound").ok();
    let heard = hooks.and_then(|i| i.get_datetime("lastAt").ok());
    values["name"] = json!(value_str(&values["name"]));
    values["label"] = json!(conn.name);
    values["can"] = can(conn);
    values["webhooks"] = json!({ "possible": posts(&conn.provider.id), "address": inbound::token_of(d).is_some(),
        "signed": signatures::configured(conn), "lastAt": heard.and_then(|t| t.try_to_rfc3339_string().ok()) });
    // A sign-in that renews itself does not end for the people who use it.
    let ends = d.get_datetime("tokenExpiresAt").ok();
    let ends = ends.filter(|_| conn.secret("refresh_token").is_empty());
    values["expiresAt"] = json!(ends.and_then(|t| t.try_to_rfc3339_string().ok()));
    let day = DateTime::now().timestamp_millis() / 86_400_000;
    let hash = hex::encode(&Sha256::digest(format!("{day}|{values}"))[..16]);
    let before = d.get_document("social").ok();
    if before.and_then(|s| s.get_str("hash").ok()) == Some(hash.as_str()) {
        return Ok(());
    }
    values["at"] = json!(DateTime::now().try_to_rfc3339_string().ok());
    tell(records, conn, ACCOUNTS, &conn.id, &conn.name, values).await?;
    store::coll(&records.db)
        .update_one(
            doc! { "_id": &conn.id },
            doc! { "$set": { "social.hash": hash } },
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Reads one account when nobody else does, and keeps how it went. Nothing when it is being read already.
pub async fn one(
    ext: &Integrations,
    records: &Records,
    org: &str,
    id: &str,
) -> Result<Option<usize>, String> {
    let coll = store::coll(&records.db);
    let now = DateTime::now();
    let free = doc! { "_id": id, "org": org, "$or": [{ "social.busyUntil": { "$exists": false } },
    { "social.busyUntil": { "$lte": now } }] };
    let claim = doc! { "$set": { "social.busyUntil": expiry(BUSY) } };
    let Some(d) = coll
        .find_one_and_update(free, claim)
        .await
        .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    let first = DateTime::from_millis(now.timestamp_millis() - FIRST_MS);
    let since = d
        .get_document("social")
        .ok()
        .and_then(|m| m.get_datetime("since").ok())
        .copied()
        .unwrap_or(first);
    let mut conn = store::open(&ext.vault, &d)?;
    let shadow = conn.clone();
    let todo = read_all(ext, records, &mut conn, since.timestamp_millis());
    let out = logged(records, &shadow, "social", todo).await;
    let (mut values, status, error) = match &out {
        Ok(f) => (f.account.clone(), "connected", f.notes.join(" ")),
        Err(e) if reconnect(e) => (json!({}), "reconnect", e.clone()),
        Err(e) => (json!({}), "error", e.clone()),
    };
    values["status"] = json!(status);
    values["error"] = json!(truncate(&error, 400));
    let every = if conn.provider.id == "x" {
        EVERY_X
    } else {
        EVERY
    };
    let next = if error.is_empty() {
        every
    } else {
        LATER.max(every)
    };
    let set = doc! { "social.at": store::now(), "social.since": since, "social.error": truncate(&error, 400),
    "social.told": i64::try_from(out.as_ref().map_or(0, |f| f.told)).unwrap_or(0), "social.nextAt": expiry(next) };
    coll.update_one(
        doc! { "_id": id },
        doc! { "$set": set, "$unset": { "social.busyUntil": "" } },
    )
    .await
    .map_err(|e| e.to_string())?;
    tell_account(records, &d, &conn, values).await?;
    out.map(|f| Some(f.told))
}

/// The schedule: every account that is due.
pub async fn sweep(ext: &Integrations, records: &Records) -> Result<(), String> {
    let on: Vec<Document> = [READ, MESSAGES, MENTIONS, ADS]
        .iter()
        .map(|s| doc! { format!("config.{s}"): "yes" })
        .collect();
    let due = doc! { "active": { "$ne": false }, "status": Status::Connected.as_str(), "$and": [{ "$or": on },
    { "$or": [{ "social.nextAt": { "$exists": false } }, { "social.nextAt": { "$lte": DateTime::now() } }] }] };
    let all = store::waiting(&records.db, due, "social.nextAt").await?;
    futures::stream::iter(all)
        .for_each_concurrent(AT_ONCE, |d| async move {
            let (org, id) = (
                d.get_str("org").unwrap_or_default(),
                d.get_str("_id").unwrap_or_default(),
            );
            if let Err(e) = one(ext, records, org, id).await {
                tracing::warn!(org, connection = id, error = %e, "reading a social account failed");
            }
        })
        .await;
    introduce_new(ext, records).await
}

/// Accounts that are only posted to are not read, but Marketing has to know they are there to post to: each is told
/// once, and again when something about it changes (`changed`).
async fn introduce_new(ext: &Integrations, records: &Records) -> Result<(), String> {
    let networks: Vec<&str> = providers::registry()
        .providers
        .iter()
        .filter(|p| p.category == Category::Social)
        .map(|p| p.id.as_str())
        .collect();
    let new = doc! { "provider": { "$in": networks }, "active": { "$ne": false }, "status": Status::Connected.as_str(),
    "social.hash": { "$exists": false } };
    for d in store::waiting(&records.db, new, "createdAt").await? {
        changed(ext, records, &d, "updated").await;
    }
    Ok(())
}

/// A connection was added, changed, stopped or removed. An account that is read tells itself with the next reading; one
/// that is only posted to is told here, by its name; and one that was told and does not work any more, as switched off.
pub async fn changed(ext: &Integrations, records: &Records, d: &Document, action: &str) {
    let Ok(conn) = store::open(&ext.vault, d) else {
        return;
    };
    let connected = d.get_str("status") == Ok(Status::Connected.as_str());
    let works = action != "deleted" && connected && d.get_bool("active").unwrap_or(true);
    if conn.provider.category != Category::Social
        || works && wanted(&conn)
        || !works && d.get_document("social").is_err()
    {
        return;
    }
    let status = match (works, action != "deleted" && !connected) {
        (true, _) => "connected",
        (_, true) => "reconnect",
        _ => "off",
    };
    let why = d.get_str("statusMessage").unwrap_or_default();
    let values = json!({ "status": status, "error": why, "name": conn.account("name") });
    if let Err(e) = tell_account(records, d, &conn, values).await {
        tracing::warn!(org = %conn.org, error = %e, "telling about a social account failed");
    }
}

/// Marketing started: every account and post is told again with the next reading.
pub async fn retell(records: &Records) -> Result<(), String> {
    let had = doc! { "social": { "$exists": true } };
    let again = doc! { "$unset": { "social.hash": "", "social.nextAt": "" } };
    store::coll(&records.db)
        .update_many(had, again)
        .await
        .map_err(|e| e.to_string())?;
    records
        .db
        .collection::<Document>(KNOWN)
        .update_many(doc! {}, doc! { "$unset": { "hash": "" } })
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/* ---------------------------------- webhooks -------------------------------- */

/// One thing a post of Meta brought.
struct Heard {
    setting: &'static str,
    what: &'static str,
    values: Value,
}

fn message(conn: &Conn, m: &Value) -> Option<Value> {
    let me = conn.account("id");
    let (from, to) = (
        value_str(&m["sender"]["id"]),
        value_str(&m["recipient"]["id"]),
    );
    let x = &m["message"];
    let out = x["is_echo"] == true || from == me;
    let person = if out { to } else { from };
    if person.is_empty() || person == me || x["is_deleted"] == true {
        return None;
    }
    let tapped = &m["postback"];
    let (id, text) = if tapped.is_object() {
        (&tapped["mid"], &tapped["title"])
    } else {
        (&x["mid"], &x["text"])
    };
    let files: Vec<Value> = each(&x["attachments"])
        .iter()
        .take(10)
        .filter(|a| a["payload"]["url"].is_string())
        .map(|a| json!({ "kind": a["type"], "url": a["payload"]["url"] }))
        .chain(
            x["reply_to"]["story"]["url"]
                .as_str()
                .map(|u| json!({ "kind": "story", "url": u })),
        )
        .collect();
    let text = truncate(value_str(text).trim(), 4000);
    (!value_str(id).is_empty() && !(text.is_empty() && files.is_empty())).then(|| {
        json!({ "message": id, "person": person, "text": text, "files": files, "out": out, "at": iso(&m["timestamp"]) })
    })
}

fn comment(conn: &Conn, field: &str, v: &Value) -> Option<Value> {
    let (id, post, parent, text, who) = match field {
        "comments" | "live_comments" => (
            &v["id"],
            &v["media"]["id"],
            &v["parent_id"],
            &v["text"],
            &v["from"]["username"],
        ),
        "feed"
            if v["item"] == "comment" && matches!(v["verb"].as_str(), Some("add" | "edited")) =>
        {
            (
                &v["comment_id"],
                &v["post_id"],
                &v["parent_id"],
                &v["message"],
                &v["from"]["name"],
            )
        }
        _ => return None,
    };
    let by = value_str(&v["from"]["id"]);
    if value_str(id).is_empty() || own(conn, &by, &value_str(who)) {
        return None;
    }
    let parent = (parent != post).then_some(parent);
    Some(
        json!({ "comment": id, "post": post, "parent": parent, "text": truncate(value_str(text).trim(), 4000),
        "authorId": by, "author": who, "at": iso(&v["created_time"]), "url": v["permalink_url"] }),
    )
}

/// Everything in one entry that is for the portals.
async fn entry(
    ext: &Integrations,
    conn: &Conn,
    token: &str,
    e: &Value,
) -> Result<Vec<Heard>, String> {
    let mut out = Vec::new();
    for m in each(&e["messaging"]) {
        if let Some(values) = message(conn, m) {
            out.push(Heard {
                setting: MESSAGES,
                what: "message",
                values,
            });
        }
    }
    for c in each(&e["changes"]) {
        let (field, v) = (value_str(&c["field"]), &c["value"]);
        if let Some(mut values) = comment(conn, &field, v) {
            if values["at"].is_null() {
                values["at"] = iso(&e["time"]);
            }
            out.push(Heard {
                setting: READ,
                what: "comment",
                values,
            });
        } else if field == "mentions"
            && let Some(values) = read::named(&ext.ctx, conn, token, v).await?
        {
            out.push(Heard {
                setting: READ,
                what: "mention",
                values,
            });
        } else if field == "mention" && v["verb"] != "remove" {
            let post = value_str(&v["post_id"]);
            let id = [&v["comment_id"], &v["post_id"]]
                .map(value_str)
                .into_iter()
                .find(|s| !s.is_empty());
            let values = json!({ "id": id, "kind": "mention", "text": truncate(&value_str(&v["message"]), 4000),
                "author": v["sender_name"], "url": format!("https://www.facebook.com/{post}"), "at": iso(&v["created_time"]) });
            out.push(Heard {
                setting: MENTIONS,
                what: "mention",
                values,
            });
        }
    }
    Ok(out)
}

/// The account an entry is about: this connection's, or another one of the organization made with the same app, as
/// Meta knows one address per app.
async fn account_of(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    id: &str,
) -> Result<Option<Conn>, String> {
    if conn.account("id") == id {
        return Ok(Some(conn.clone()));
    }
    let other = doc! { "org": &conn.org, "provider": &conn.provider.id, "active": { "$ne": false },
    "account.id": id, "config.client_id": conn.cfg("client_id") };
    let d = store::coll(&records.db)
        .find_one(other)
        .await
        .map_err(|e| e.to_string())?;
    d.map(|d| store::open(&ext.vault, &d)).transpose()
}

/// Handles what Meta posted about accounts: what the log shows of it. The signature was checked before.
pub async fn hear(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    active: bool,
    posted: &Value,
) -> Result<Vec<Value>, String> {
    let object = if conn.provider.id == "instagram" {
        "instagram"
    } else {
        "page"
    };
    let mut items = Vec::new();
    if !posts(&conn.provider.id) || posted["object"] != object {
        return Ok(items);
    }
    for e in each(&posted["entry"]) {
        let Some(mut conn) = account_of(ext, records, conn, &value_str(&e["id"])).await? else {
            items.push(json!({ "what": "account", "reference": e["id"], "state": "unknown account", "who": "" }));
            continue;
        };
        let token = token(ext, records, &mut conn).await?;
        for h in entry(ext, &conn, &token, e).await? {
            let mut one = [h.values];
            let id = value_str(&one[0][if h.what == "mention" { "id" } else { h.what }]);
            let who = if h.what == "message" {
                &one[0]["person"]
            } else {
                &one[0]["author"]
            };
            let state = if !active || !on(&conn, h.setting) {
                "off"
            } else {
                "told"
            };
            items.push(json!({ "what": h.what, "reference": id, "state": state,
                "who": crate::webhooks::masked(&value_str(who)) }));
            if state == "off" {
                continue;
            }
            let (kind, at) = match h.what {
                "message" => (CHATS, "message"),
                "comment" => (COMMENTS, "comment"),
                _ => (NAMED, "id"),
            };
            if h.what == "message" {
                introduce(ext, records, &conn, &token, &mut one).await?;
            }
            tell_new(records, &conn, kind, (h.what, at), one.to_vec(), 0).await?;
        }
    }
    Ok(items)
}

/// Asks Meta to post what happens on this account to the app's address.
pub async fn subscribe(
    ext: &Integrations,
    state: &AppState,
    org: &str,
    id: &str,
) -> ApiResult<Value> {
    let (_, mut conn) = opened(ext, state, org, id).await?;
    if !posts(&conn.provider.id) {
        return Err(ApiError::bad_request(
            "Only Facebook and Instagram post what happens to an address; the others are read.",
        ));
    }
    let insta = conn.provider.id == "instagram";
    let mut fields: Vec<&str> = Vec::new();
    if on(&conn, READ) {
        fields.extend(if insta {
            ["comments", "live_comments"].as_slice()
        } else {
            &["feed"]
        });
    }
    if on(&conn, MENTIONS) {
        fields.push("mention");
    }
    if on(&conn, MESSAGES) {
        fields.extend(["messages", "messaging_postbacks"]);
        fields.extend((!insta).then_some("message_echoes"));
    }
    if fields.is_empty() {
        return Err(ApiError::bad_request(
            "Edit the connection first and switch on what it should tell of.",
        ));
    }
    let token = token(ext, &state.records, &mut conn)
        .await
        .map_err(ApiError::bad_request)?;
    let at = if insta {
        read::insta(&conn, "me")
    } else {
        read::graph(&conn.account("id"))
    };
    let url = format!("{at}/subscribed_apps");
    let body = [("subscribed_fields", fields.join(","))];
    let shadow = conn.clone();
    let ask = social::form(&ext.ctx, &url, &token, &body);
    logged(&state.records, &shadow, "subscribe", ask)
        .await
        .map_err(ApiError::bad_request)?;
    Ok(json!({ "fields": fields }))
}

/* ----------------------------------- by hand -------------------------------- */

/// Reads an account now, for a person or an agent.
pub async fn by_hand(
    ext: &Integrations,
    state: &AppState,
    org: &str,
    id: &str,
) -> ApiResult<Value> {
    let (d, conn) = opened(ext, state, org, id).await?;
    if !supported(&conn.provider.id) {
        return Err(ApiError::bad_request(format!(
            "{} tells nothing that could be read here.",
            conn.provider.name
        )));
    }
    if !wanted(&conn) {
        return Err(ApiError::bad_request(
            "Reading is off: edit the connection and switch on \"Read figures and comments\".",
        ));
    }
    store::must_work(&d)?;
    let told = one(ext, &state.records, org, id)
        .await
        .map_err(ApiError::bad_request)?;
    Ok(json!({ "told": told, "busy": told.is_none() }))
}

async fn read_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): One,
) -> ApiResult<Json<Value>> {
    tester(&state, &headers, &org).await?;
    Ok(Json(by_hand(&ext, &state, &org, &id).await?))
}

async fn subscribe_route(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): One,
) -> ApiResult<Json<Value>> {
    tester(&state, &headers, &org).await?;
    Ok(Json(subscribe(&ext, &state, &org, &id).await?))
}
