//! What this portal keeps next to the records: the signing key, AI apps that registered, sign-in codes, refresh tokens
//! (as hashes), the calls and the tools of every portal.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use mongodb::bson::{DateTime, Document, doc};
use mongodb::error::Error;
use mongodb::options::IndexOptions;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::mcp_access::{self, SETTINGS, Signer};
use portal_engine::records::Records;
use portal_engine::seal::{Sealer, token};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

/// The seed of the signing key, sealed with a key made from this server's `MCP_TOKEN`.
pub const SIGNING: &str = "mcp_signing";
/// AI apps that registered themselves.
pub const CLIENTS: &str = "mcp_clients";
/// Sign-in codes, as hashes.
pub const CODES: &str = "mcp_codes";
/// Refresh tokens, as hashes; used ones stay until they would have expired, so a second use is noticed.
pub const REFRESH: &str = "mcp_refresh";
/// Every tool call of every portal.
pub const CALLS: &str = "mcp_calls";
/// The tools of each portal.
pub const TOOLS: &str = "mcp_tools";
/// When each connection was last used.
pub const USED: &str = "mcp_last_used";
/// The secrets of shared connectors (hashes of their link and address), and what the link offered.
pub const SHARED: &str = "mcp_shared";
/// Who saved an organization's settings last.
pub const SAVED: &str = "mcp_settings_saved";

/// How long calls are kept.
pub const KEEP_CALLS_DAYS: u64 = 180;
/// Connections per event when every portal is told everything.
const BATCH: usize = 200;

pub fn coll(db: &Database, name: &str) -> Collection<Document> {
    db.collection::<Document>(name)
}

/// Saves the one row of a setting of an organization. Two people saving at once: the first one's version counts. The
/// very first save (`version` 0) makes the row; a second one at the same moment finds its id taken. Says whether it was
/// taken (nothing was saved).
pub async fn save_first(
    records: &Records,
    name: &str,
    org: &str,
    version: i64,
    by: &str,
    mut fields: Document,
) -> Result<bool, Error> {
    fields.extend(doc! { "version": version.saturating_add(1), "by": by, "at": DateTime::now() });
    let saved = coll(&records.db, name)
        .update_one(
            doc! { "_id": org, "version": version },
            doc! { "$set": fields },
        )
        .upsert(version == 0)
        .await;
    match saved {
        Ok(r) => Ok(r.matched_count == 0 && r.upserted_id.is_none()),
        Err(e) if e.to_string().contains("E11000") => Ok(true),
        Err(e) => Err(e),
    }
}

pub fn now_ms() -> i64 {
    DateTime::now().timestamp_millis()
}

/// A moment as records and answers show it.
pub fn iso(at: DateTime) -> String {
    at.try_to_rfc3339_string().unwrap_or_default()
}

pub async fn ensure_indexes(db: &Database) -> Result<(), Error> {
    let gone_after = |field: &str, secs: u64| {
        IndexModel::builder()
            .keys(doc! { field: 1 })
            .options(
                IndexOptions::builder()
                    .expire_after(Duration::from_secs(secs))
                    .build(),
            )
            .build()
    };
    let by = |keys: Document| IndexModel::builder().keys(keys).build();
    // A code lives a minute; it is remembered for a day, so a second use is noticed.
    coll(db, CODES)
        .create_index(gone_after("createdAt", 86_400))
        .await?;
    coll(db, REFRESH)
        .create_indexes([gone_after("expiresAt", 0), by(doc! { "grant": 1 })])
        .await?;
    coll(db, SHARED)
        .create_indexes([by(doc! { "code": 1 }), by(doc! { "token": 1 })])
        .await?;
    coll(db, CALLS)
        .create_indexes([
            gone_after("at", KEEP_CALLS_DAYS * 86_400),
            by(doc! { "org": 1, "at": -1 }),
            by(doc! { "org": 1, "email": 1, "at": -1 }),
        ])
        .await?;
    Ok(())
}

fn signer_of(seed: &str) -> Option<Signer> {
    let bytes: [u8; 32] = URL_SAFE_NO_PAD.decode(seed).ok()?.try_into().ok()?;
    Signer::from_seed(&bytes).ok()
}

/// The portal's signing key, made on the first start. `secret` (this server's `MCP_TOKEN`) seals it, so a copy of the
/// database signs nothing; without one (development) it is kept as it is. A key that cannot be opened any more is
/// replaced: apps then ask for a new access token, which takes them one request.
pub async fn signer(db: &Database, secret: &str) -> Result<Signer, String> {
    let sealer = if secret.is_empty() {
        tracing::warn!("MCP_TOKEN is not set: the key that signs access tokens is stored unsealed");
        None
    } else {
        let key = Sha256::digest(format!("mcp-signing|{secret}"));
        Some(Sealer::from_base64(
            &STANDARD.encode(key),
            "the MCP signing key",
        )?)
    };
    let rows = coll(db, SIGNING);
    let fail = |e: Error| e.to_string();
    for _ in 0..3 {
        if let Some(row) = rows
            .find_one(doc! { "_id": "current" })
            .await
            .map_err(fail)?
        {
            let kept = row.get_str("seed").unwrap_or_default();
            let opened = match (&sealer, row.get_bool("sealed").unwrap_or(false)) {
                (Some(s), true) => s.open_text(kept, SIGNING).ok(),
                (None, false) => Some(kept.to_owned()),
                _ => None,
            };
            if let Some(signer) = opened.as_deref().and_then(signer_of) {
                return Ok(signer);
            }
            tracing::warn!("the key that signs access tokens cannot be opened; making a new one");
            rows.delete_one(doc! { "_id": "current", "seed": kept })
                .await
                .map_err(fail)?;
        }
        let seed = token(32);
        let kept = match &sealer {
            Some(s) => s.seal_text(&seed, SIGNING)?,
            None => seed,
        };
        // Another replica may have made one first: then that one counts.
        if let Err(e) = rows
            .insert_one(doc! { "_id": "current", "seed": kept, "sealed": sealer.is_some(), "at": DateTime::now() })
            .await
            && !e.to_string().contains("E11000")
        {
            return Err(e.to_string());
        }
    }
    Err("the key that signs access tokens could not be stored".into())
}

/// Queues an event of this portal (nothing when events are off).
pub async fn queue(
    records: &Records,
    kind: &str,
    org: &str,
    actor: &str,
    data: Value,
) -> Result<(), String> {
    if !records.events {
        return Ok(());
    }
    let ev = Envelope::new(kind, "mcp", org, actor, 0, data);
    coll(&records.db, OUTBOX)
        .insert_one(ev.outbox_doc())
        .await
        .map_err(|e| e.to_string())?;
    records.outbox_ready.notify_one();
    Ok(())
}

/// Tells every portal all settings and connections, and last the key: until a portal has the key it lets nobody in, so
/// it knows what was switched off before it does.
pub async fn announce(records: &Records, key: &Value) -> Result<(), String> {
    use futures::TryStreamExt;
    let fail = |e: Error| e.to_string();
    let orgs: Vec<Document> = coll(&records.db, SETTINGS)
        .find(doc! {})
        .projection(doc! { "_id": 1 })
        .await
        .map_err(fail)?
        .try_collect()
        .await
        .map_err(fail)?;
    let mut settings = Vec::new();
    for org in orgs.iter().filter_map(|o| o.get_str("_id").ok()) {
        settings.push(settings_row(
            org,
            &mcp_access::settings(&records.db, org).await.map_err(fail)?,
        ));
    }
    for part in settings.chunks(BATCH) {
        mcp_access::publish(records, json!({ "settings": part })).await?;
    }
    for part in mcp_access::grants(&records.db)
        .await
        .map_err(fail)?
        .chunks(BATCH)
    {
        mcp_access::publish(records, json!({ "grants": part })).await?;
    }
    mcp_access::publish(records, json!({ "keys": [key] })).await
}

/// An organization's settings as `mcp_access::publish` takes them.
pub fn settings_row(org: &str, settings: &mcp_access::OrgSettings) -> Value {
    let mut row = json!(settings);
    row["org"] = json!(org);
    row
}
