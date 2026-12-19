//! The server's keys (Secrets): every password, key and token `deploy.sh` generated on the server, listed for the
//! platform's admins (dashapp staff), with the full value revealed on request. They belong to the whole server, not
//! to one organization, so organization owners and admins never see them.
//!
//! `deploy.sh` writes them into one file (`platform/tech-secrets.list`, readable only by this container) that is
//! mounted read-only at `TECH_SECRETS_FILE`. Each line is `<source file>:<NAME>=<value>`. The values are read from
//! that file when asked for and are never stored in the database; each reveal is written to `_secret_reveals`.

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::FindOptions;
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

/// Where each reveal is logged: `{ name, source, by, org, at }`.
pub const REVEALS: &str = "_secret_reveals";

/// The secrets file, when the deployment mounts one.
#[derive(Clone, Default)]
pub struct SecretsFile(pub Option<PathBuf>);

/// One secret from the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Secret {
    pub id: String,
    pub source: String,
    pub name: String,
    pub value: String,
}

/// The lines of the secrets file; blank lines, comments and lines without `source:NAME=` are skipped.
pub fn parse(text: &str) -> Vec<Secret> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                return None;
            }
            let (source, rest) = line.split_once(':')?;
            let (name, value) = rest.split_once('=')?;
            if source.is_empty() || name.is_empty() {
                return None;
            }
            Some(Secret {
                id: id_of(source, name),
                source: source.to_owned(),
                name: name.to_owned(),
                value: value.to_owned(),
            })
        })
        .collect()
}

fn id_of(source: &str, name: &str) -> String {
    hex::encode(Sha256::digest(format!("{source}:{name}").as_bytes()))[..16].to_owned()
}

/// The first 12 hex characters of the value's SHA-256: enough to match it against a backup without showing it.
pub fn fingerprint(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))[..12].to_owned()
}

/// What a source file belongs to, in words.
pub fn service_of(source: &str) -> String {
    if let Some(id) = source
        .strip_prefix("platform/")
        .and_then(|f| f.strip_suffix(".env"))
    {
        let name = catalog()
            .apps
            .iter()
            .find(|a| a.id == id)
            .map_or(id, |a| a.name.as_str());
        return format!("{name} portal");
    }
    match source {
        "mongo.env" => "Website database (MongoDB)",
        "api.env" => "Website API",
        "mailflare.env" => "Mail (mail.dashapp.cloud)",
        "portal-mongo.env" => "Super-admin database (MongoDB)",
        "portal.env" => "Super-admin (app.dashapp.cloud)",
        "platform-mongo.env" => "Portals database (MongoDB)",
        "rabbitmq.env" => "RabbitMQ",
        "sso/private.pem" => "Single sign-on (signing key)",
        other => other,
    }
    .to_owned()
}

/// What losing or leaking a key means, for the few that need it said.
fn note_of(name: &str) -> Option<&'static str> {
    match name {
        "HR_SEAL_KEY" => {
            Some("Seals bank account numbers in HR. Lost: the sealed numbers cannot be read again.")
        }
        "FINANCE_SEAL_KEY" => Some(
            "Seals the account numbers Finance pays into. Lost: the sealed numbers cannot be read again.",
        ),
        "BANK_TRANSIT_KEY" => Some(
            "Seals a new bank account number on its way from the Employee portal to HR; both hold it.",
        ),
        "PAYOUT_TRANSIT_KEY" => Some(
            "Seals the bank account of a payout on its way from Finance to Integrations; both hold it.",
        ),
        "INTEGRATIONS_KEY" => Some(
            "Seals provider keys in Integrations. Lost: every provider must be connected again.",
        ),
        "SSO_PRIVATE_KEY" => {
            Some("Signs every sign-in. Leaked: anyone can sign in as anyone; replace it at once.")
        }
        _ => None,
    }
}

pub fn router(file: SecretsFile) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/tech/secrets", get(list))
        .route("/o/{org}/tech/secrets/{id}/reveal", post(reveal))
        .layer(Extension(Arc::new(file)))
}

/// The signed-in platform admin; everyone else, organization owners included, gets 403.
async fn platform_admin(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let (user, _) = state.org(headers, org).await?;
    if !user.admin {
        return Err(ApiError::forbidden(
            "Only dashapp platform admins can see the server's keys.",
        ));
    }
    Ok(user.email)
}

/// The secrets and when the file was written, or None when no file is mounted.
fn read(file: &SecretsFile) -> ApiResult<Option<(Vec<Secret>, Option<String>)>> {
    let Some(path) = &file.0 else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(path).map_err(|e| {
        tracing::error!(path = %path.display(), error = %e, "secrets file unreadable");
        ApiError::internal(&"The secrets file cannot be read.")
    })?;
    let written = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| {
            DateTime::from_millis(i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
                .try_to_rfc3339_string()
                .unwrap_or_default()
        });
    Ok(Some((parse(&text), written)))
}

/// The service, the name and whether there is a value, of every key; never the value itself.
pub fn names(file: &SecretsFile) -> ApiResult<Option<Vec<(String, String, bool)>>> {
    let named = |s: Secret| (service_of(&s.source), s.name, !s.value.is_empty());
    Ok(read(file)?.map(|(all, _)| all.into_iter().map(named).collect()))
}

/// `GET /o/{org}/tech/secrets`: every key with its service, fingerprint and length (no values), and the last reveals.
async fn list(
    State(state): State<AppState>,
    Extension(file): Extension<Arc<SecretsFile>>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    platform_admin(&state, &headers, &org).await?;
    let Some((secrets, written)) = read(&file)? else {
        return Ok(Json(
            json!({ "configured": false, "secrets": [], "reveals": [] }),
        ));
    };
    let items: Vec<Value> = secrets
        .iter()
        .map(|s| {
            json!({
                "id": s.id, "name": s.name, "source": s.source, "service": service_of(&s.source),
                "fingerprint": fingerprint(&s.value), "length": s.value.chars().count(), "note": note_of(&s.name),
            })
        })
        .collect();
    let reveals: Vec<Value> = state
        .records
        .db
        .collection::<Document>(REVEALS)
        .find(doc! {})
        .with_options(
            FindOptions::builder()
                .sort(doc! { "at": -1 })
                .limit(50)
                .build(),
        )
        .await?
        .try_collect::<Vec<Document>>()
        .await?
        .into_iter()
        .map(|d| {
            json!({
                "name": d.get_str("name").unwrap_or_default(),
                "source": d.get_str("source").unwrap_or_default(),
                "by": d.get_str("by").unwrap_or_default(),
                "at": d.get_datetime("at").ok().and_then(|t| t.try_to_rfc3339_string().ok()),
            })
        })
        .collect();
    Ok(Json(
        json!({ "configured": true, "writtenAt": written, "secrets": items, "reveals": reveals }),
    ))
}

/// `POST /o/{org}/tech/secrets/{id}/reveal`: the full value, logged.
async fn reveal(
    State(state): State<AppState>,
    Extension(file): Extension<Arc<SecretsFile>>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let by = platform_admin(&state, &headers, &org).await?;
    crate::unlock::check(&state.records, &by).await?;
    let secret = read(&file)?
        .and_then(|(all, _)| all.into_iter().find(|s| s.id == id))
        .ok_or_else(|| ApiError::not_found("No such key on this server."))?;
    state
        .records
        .db
        .collection::<Document>(REVEALS)
        .insert_one(doc! {
            "name": &secret.name, "source": &secret.source, "by": &by, "org": &org, "at": DateTime::now(),
        })
        .await?;
    tracing::warn!(name = %secret.name, source = %secret.source, by = %by, "server key revealed");
    Ok(Json(
        json!({ "id": secret.id, "name": secret.name, "source": secret.source, "value": secret.value }),
    ))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn reads_source_name_and_value_and_skips_the_rest() {
        let s = parse(
            "# comment\n\nplatform/hr.env:HR_SEAL_KEY=abc=def\r\nbad line\n:X=1\nrabbitmq.env:RABBITMQ_DEFAULT_PASS=p:q\n",
        );
        assert_eq!(s.len(), 2);
        assert_eq!(
            (
                s[0].source.as_str(),
                s[0].name.as_str(),
                s[0].value.as_str()
            ),
            ("platform/hr.env", "HR_SEAL_KEY", "abc=def")
        );
        assert_eq!(s[1].value, "p:q");
        assert_eq!(s[0].id.len(), 16);
        assert_ne!(s[0].id, s[1].id);
    }

    #[test]
    fn names_services_and_fingerprints_without_the_value() {
        assert_eq!(service_of("platform/hr.env"), "HR portal");
        assert_eq!(service_of("rabbitmq.env"), "RabbitMQ");
        assert_eq!(service_of("something.env"), "something.env");
        let f = fingerprint("secret-value");
        assert_eq!(f.len(), 12);
        assert!(!f.contains("secret"));
        assert_eq!(f, fingerprint("secret-value"));
    }
}
