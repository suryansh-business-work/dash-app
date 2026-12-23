//! Download and upload connections: one, several or all, as a JSON file. Secrets leave only when the person gives a
//! passphrase: each connection's secrets are then sealed with AES-256-GCM under a key derived from it with
//! PBKDF2-HMAC-SHA256. Without a passphrase the file holds settings only, and imported connections ask for their
//! secrets again.

use crate::inbound;
use crate::providers::{self, AuthKind};
use crate::routes::{Ext, check_name, find, manager, settle_default, views};
use crate::store::{self, Conn, Status};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures::TryStreamExt;
use hmac::{Hmac, KeyInit, Mac};
use mongodb::bson::{self, Bson, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::seal::Sealer;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::Sha256;

pub const FORMAT: &str = "dashapp.integrations";
const VERSION: i64 = 1;
/// OWASP's recommendation for PBKDF2-HMAC-SHA256.
const ITERATIONS: u32 = 600_000;
const MIN_PASSPHRASE: usize = 10;

/// PBKDF2-HMAC-SHA256 (RFC 8018) of one 32-byte block: all an AES-256 key needs.
pub fn pbkdf2_sha256(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
    let prf = Hmac::<Sha256>::new_from_slice(password).expect("HMAC takes any key length");
    let mut first = prf.clone();
    first.update(salt);
    first.update(&1_u32.to_be_bytes());
    let mut u = first.finalize().into_bytes();
    let mut out = [0_u8; 32];
    out.copy_from_slice(&u);
    for _ in 1..rounds {
        let mut next = prf.clone();
        next.update(&u);
        u = next.finalize().into_bytes();
        for (o, b) in out.iter_mut().zip(u.iter()) {
            *o ^= b;
        }
    }
    out
}

async fn sealer(passphrase: &str, salt: Vec<u8>, rounds: u32) -> ApiResult<Sealer> {
    let pass = passphrase.as_bytes().to_vec();
    let key = tokio::task::spawn_blocking(move || pbkdf2_sha256(&pass, &salt, rounds))
        .await
        .map_err(|e| ApiError::internal(&e))?;
    Sealer::from_base64(&STANDARD.encode(key), "passphrase").map_err(|e| ApiError::internal(&e))
}

/// Binds a connection's sealed secrets to its provider, so they cannot be pasted onto another.
fn aad(provider: &str) -> String {
    format!("{FORMAT}|{provider}")
}

fn bad(message: &str) -> ApiError {
    ApiError::bad_request(message)
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct ExportBody {
    /// The connections to download; empty for all of them.
    ids: Vec<String>,
    /// Include the secrets, sealed with this passphrase.
    passphrase: String,
    /// The code sent by email, when the organization asks for one before keys leave (`access.rs`).
    code: String,
}

pub async fn export(
    State(state): State<AppState>,
    axum::Extension(ext): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<ExportBody>,
) -> ApiResult<Json<Value>> {
    let (user, _) = manager(&state, &headers, &org).await?;
    let with_secrets = !b.passphrase.is_empty();
    if with_secrets && b.passphrase.chars().count() < MIN_PASSPHRASE {
        return Err(bad("Use a passphrase of at least 10 characters."));
    }
    if with_secrets {
        crate::access::require_code(&ext, &state, &org, &user, &b.code).await?;
    }
    let mut filter = doc! { "org": &org };
    if !b.ids.is_empty() {
        filter.insert("_id", doc! { "$in": &b.ids });
    }
    let docs: Vec<Document> = store::coll(&state.records.db)
        .find(filter)
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?;
    if docs.is_empty() {
        return Err(ApiError::not_found("No connections to download."));
    }
    let salt = portal_engine::seal::token(16);
    let seal = if with_secrets {
        Some(sealer(&b.passphrase, salt.clone().into_bytes(), ITERATIONS).await?)
    } else {
        None
    };
    let mut out = Vec::new();
    for d in &docs {
        let conn = store::open(&ext.vault, d).map_err(|e| bad(&e))?;
        let mut c = json!({
            "provider": conn.provider.id,
            "slot": conn.provider.slot(),
            "name": conn.name,
            "config": conn.config,
            "portals": d.get_array("portals").map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect::<Vec<_>>()).unwrap_or_default(),
            "notes": d.get_str("notes").unwrap_or_default(),
            "isDefault": d.get_bool("isDefault").unwrap_or(false),
            "active": d.get_bool("active").unwrap_or(true),
            "account": conn.account,
        });
        if let Some(s) = &seal {
            let sealed = s
                .seal(&conn.secrets, &aad(&conn.provider.id))
                .map_err(|e| ApiError::internal(&e))?;
            c["secrets"] = json!(STANDARD.encode(sealed));
        }
        out.push(c);
    }
    let mut file = json!({
        "format": FORMAT,
        "version": VERSION,
        "exportedAt": crate::dispatch::now_iso(),
        "organization": org,
        "secrets": if with_secrets { "sealed" } else { "left-out" },
        "connections": out,
    });
    if with_secrets {
        file["kdf"] = json!({ "name": "pbkdf2-sha256", "iterations": ITERATIONS, "salt": salt });
    }
    Ok(Json(file))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct ImportBody {
    file: Value,
    passphrase: String,
    /// Only say what an upload would add and replace; nothing is saved.
    preview: bool,
    /// The code sent by email, when the organization asks for one before keys come in (`access.rs`).
    code: String,
}

/// What one entry of the file says, checked.
struct Entry {
    provider: &'static providers::Provider,
    name: String,
    config: Map<String, Value>,
    portals: Vec<String>,
    notes: String,
    is_default: bool,
    active: bool,
    account: Map<String, Value>,
    secrets: Option<Map<String, Value>>,
}

fn obj(v: &Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

fn entry(v: &Value, seal: Option<&Sealer>) -> Result<Entry, String> {
    let pid = v["provider"].as_str().unwrap_or_default();
    let provider =
        providers::provider(pid).ok_or_else(|| format!("Unknown provider \"{pid}\"."))?;
    let name = v["name"].as_str().unwrap_or_default().trim().to_owned();
    let portals: Vec<String> = v["portals"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| p.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let notes = v["notes"].as_str().unwrap_or_default().trim().to_owned();
    if let Err(e) = check_name(&name, &portals, &notes) {
        return Err(e
            .values()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" "));
    }
    // Only the provider's settings, as text.
    let config: Map<String, Value> = obj(&v["config"])
        .into_iter()
        .filter(|(k, v)| provider.field(k).is_some_and(|f| !f.secret) && v.is_string())
        .collect();
    let secrets = match (v["secrets"].as_str(), seal) {
        (Some(s), Some(seal)) => {
            let bytes = STANDARD
                .decode(s)
                .map_err(|_| "The secrets are damaged.".to_owned())?;
            Some(
                seal.open(&bytes, &aad(&provider.id))
                    .map_err(|_| "The passphrase does not open these secrets.".to_owned())?,
            )
        }
        _ => None,
    };
    // The same checks as the form, except for secrets the file may leave out.
    let mut input = config.clone();
    if let Some(s) = &secrets {
        input.extend(s.clone());
    }
    if let Err(errors) = store::split(provider, &input, None) {
        let real: Vec<String> = errors
            .iter()
            .filter(|(k, _)| !provider.field(k).is_some_and(|f| f.secret))
            .map(|(_, m)| m.as_str().unwrap_or_default().to_owned())
            .collect();
        if !real.is_empty() {
            return Err(real.join(" "));
        }
    }
    Ok(Entry {
        provider,
        name,
        config,
        portals,
        notes,
        is_default: v["isDefault"].as_bool().unwrap_or(false),
        active: v["active"].as_bool().unwrap_or(true),
        account: obj(&v["account"]),
        secrets,
    })
}

/// A secret field the provider needs that the connection lacks.
fn missing_secret(provider: &providers::Provider, secrets: &Map<String, Value>) -> bool {
    provider.fields.iter().any(|f| {
        f.secret && f.required && secrets.get(&f.key).is_none_or(|v| v.as_str() == Some(""))
    })
}

pub async fn import(
    State(state): State<AppState>,
    axum::Extension(ext): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<ImportBody>,
) -> ApiResult<Json<Value>> {
    let (user, _) = manager(&state, &headers, &org).await?;
    let file = &b.file;
    if !b.preview && !b.passphrase.is_empty() {
        crate::access::require_code(&ext, &state, &org, &user, &b.code).await?;
    }
    if file["format"] != FORMAT {
        return Err(bad(
            "This is not a connections file downloaded from Integrations.",
        ));
    }
    if file["version"].as_i64() != Some(VERSION) {
        return Err(bad("This file comes from a newer version of Integrations."));
    }
    let list = file["connections"]
        .as_array()
        .ok_or_else(|| bad("The file lists no connections."))?;
    if list.len() > 500 {
        return Err(bad("Upload at most 500 connections at once."));
    }
    let sealed = file["secrets"] == "sealed";
    let seal = if sealed && !b.passphrase.is_empty() {
        let kdf = &file["kdf"];
        let rounds = kdf["iterations"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| (1_000..=5_000_000).contains(n))
            .ok_or_else(|| bad("The file's key settings are damaged."))?;
        let salt = kdf["salt"]
            .as_str()
            .ok_or_else(|| bad("The file's key settings are damaged."))?;
        Some(sealer(&b.passphrase, salt.as_bytes().to_vec(), rounds).await?)
    } else {
        None
    };
    let (mut created, mut updated, mut skipped) = (0_u32, 0_u32, Vec::new());
    let mut planned: Vec<Value> = Vec::new();
    let db = &state.records.db;
    for v in list {
        let label = v["name"].as_str().unwrap_or("(no name)").to_owned();
        let e = match entry(v, seal.as_ref()) {
            Ok(e) => e,
            Err(reason) => {
                skipped.push(json!({ "name": label, "provider": v["provider"], "reason": reason }));
                continue;
            }
        };
        let existing = store::coll(db)
            .find_one(doc! { "org": &org, "provider": &e.provider.id, "name": &e.name })
            .await?;
        if b.preview {
            // The same connection twice in one file: the second replaces the first.
            let again = planned
                .iter()
                .any(|p| p["provider"] == e.provider.id.as_str() && p["name"] == e.name.as_str());
            planned.push(json!({
                "name": e.name,
                "provider": e.provider.id,
                "providerName": e.provider.name,
                "action": if existing.is_some() || again { "replace" } else { "add" },
            }));
            continue;
        }
        let id = match existing {
            Some(d) => {
                let id = d.get_str("_id").unwrap_or_default().to_owned();
                let mut set = doc! { "config": bson::to_document(&e.config).unwrap_or_default(), "portals": &e.portals, "notes": &e.notes, "active": e.active, "updatedAt": store::now() };
                if let Some(s) = &e.secrets {
                    let mut secrets = store::open(&ext.vault, &d)
                        .map(|c| c.secrets)
                        .unwrap_or_default();
                    secrets.extend(s.clone());
                    let sealed = ext
                        .vault
                        .seal(&secrets, &Conn::aad(&org, &id, &e.provider.id))
                        .map_err(|e| ApiError::internal(&e))?;
                    set.insert("secret", store::binary(sealed));
                    set.insert("account", bson::to_document(&e.account).unwrap_or_default());
                    set.insert(
                        "status",
                        store::initial_status(e.provider, &secrets).as_str(),
                    );
                    set.insert("statusMessage", Bson::Null);
                }
                store::coll(db)
                    .update_one(
                        doc! { "_id": &id, "org": &org },
                        doc! { "$set": set, "$inc": { "version": 1 } },
                    )
                    .await?;
                updated += 1;
                id
            }
            None => {
                let secrets = e.secrets.clone().unwrap_or_default();
                let draft = store::Draft {
                    org: &org,
                    provider: e.provider,
                    name: &e.name,
                    config: &e.config,
                    portals: &e.portals,
                    notes: &e.notes,
                    active: e.active,
                    by: &user.email,
                };
                let mut d = store::draft_doc(&ext.vault, &draft, &secrets)
                    .map_err(|e| ApiError::internal(&e))?;
                d.insert("account", bson::to_document(&e.account).unwrap_or_default());
                if e.provider.auth != AuthKind::Oauth && missing_secret(e.provider, &secrets) {
                    d.insert("status", Status::Error.as_str());
                    d.insert(
                        "statusMessage",
                        "Uploaded without its secrets: edit it and enter them again.",
                    );
                }
                store::coll(db).insert_one(&d).await?;
                created += 1;
                d.get_str("_id").unwrap_or_default().to_owned()
            }
        };
        settle_default(&state, &org, e.provider.slot(), &id, e.is_default).await?;
        let saved = find(&state, &org, &id).await?;
        inbound::tell_number(&ext, &state.records, &saved, "updated").await;
    }
    let secrets = if seal.is_some() {
        "restored"
    } else if sealed {
        "passphrase-needed"
    } else {
        "left-out"
    };
    if b.preview {
        return Ok(Json(
            json!({ "planned": planned, "skipped": skipped, "secrets": secrets }),
        ));
    }
    Ok(Json(json!({
        "created": created,
        "updated": updated,
        "skipped": skipped,
        "secrets": secrets,
        "connections": views(&state, &ext, &org).await?,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn pbkdf2_matches_the_published_vectors() {
        // RFC 7914 section 11 / the widely published PBKDF2-HMAC-SHA256 vectors.
        assert_eq!(
            hex(&pbkdf2_sha256(b"password", b"salt", 1)),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
        assert_eq!(
            hex(&pbkdf2_sha256(b"password", b"salt", 2)),
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
        );
        assert_eq!(
            hex(&pbkdf2_sha256(b"password", b"salt", 4096)),
            "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a"
        );
    }

    #[tokio::test]
    async fn entries_are_checked_and_secrets_open_only_with_the_passphrase() {
        let seal = sealer("correct horse battery", b"salt".to_vec(), 1_000)
            .await
            .unwrap();
        let wrong = sealer("wrong passphrase!", b"salt".to_vec(), 1_000)
            .await
            .unwrap();
        let secrets = json!({ "api_key": "re_123" }).as_object().unwrap().clone();
        let sealed = STANDARD.encode(seal.seal(&secrets, &aad("resend")).unwrap());
        let v = json!({ "provider": "resend", "name": "Mail", "config": { "from_email": "a@x.com", "api_key": "leak" }, "secrets": sealed, "isDefault": true });
        let e = entry(&v, Some(&seal)).unwrap();
        assert_eq!(e.secrets.unwrap()["api_key"], "re_123");
        assert!(
            !e.config.contains_key("api_key"),
            "secrets never come from config"
        );
        assert!(e.is_default && e.active);
        assert!(
            entry(&v, Some(&wrong))
                .err()
                .unwrap()
                .contains("passphrase")
        );
        // Without a passphrase the settings still import.
        assert!(entry(&v, None).unwrap().secrets.is_none());
        // Pasted onto another provider, the sealed secrets do not open.
        let moved = json!({ "provider": "sendgrid", "name": "Mail", "config": { "from_email": "a@x.com" }, "secrets": v["secrets"] });
        assert!(entry(&moved, Some(&seal)).is_err());
        assert!(entry(&json!({ "provider": "nope", "name": "x" }), None).is_err());
        assert!(entry(&json!({ "provider": "resend", "name": "" }), None).is_err());
        let smtp = json!({ "provider": "smtp", "name": "S", "config": { "host": "h", "port": "abc", "from_email": "a@x.com" } });
        assert!(entry(&smtp, None).err().unwrap().contains("whole number"));
        assert!(missing_secret(
            providers::provider("resend").unwrap(),
            &Map::new()
        ));
        assert!(!missing_secret(
            providers::provider("resend").unwrap(),
            &secrets
        ));
    }
}
