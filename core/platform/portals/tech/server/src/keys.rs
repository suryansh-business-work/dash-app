//! API keys of the organization's own apps and deploys, and the public routes they open:
//!
//! - `POST /api/tech/v1/flags`: which feature flags a visitor gets (a key for `flags`; it may sit in a web page, it
//!   only reads whether flags are on);
//! - `POST /api/tech/v1/releases`: a deploy reports its release, and `POST /api/tech/v1/builds` a build of an app (a key
//!   for `releases`; keep it in the CI's secrets; `apps.rs`);
//! - `POST /api/tech/v1/apps/check-in`: an app says which version it is and hears of a newer one (a key for `installs`,
//!   which may sit inside the app; `installs.rs`);
//! - `POST /api/tech/v1/sign-ins...`: an app reports who signed in (a key for `sign-ins`, server side only; `signins.rs`);
//! - `POST /api/tech/v1/limits/check`: a server asks whether a request may pass (a key for `limits`, which only
//!   dashapp's platform team makes; `limits.rs`).
//!
//! A key reads `dtk_<id>_<secret>`: the id finds its row, the secret proves it. It is shown once; only a hash stays.

use crate::clock::{format, now_ms, text, today};
use crate::flags::{self, Flag, Subject};
use crate::monitors::whole;
use crate::routes::{every, field_error, write};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::links::token_hash;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{Actor, Records};
use portal_engine::{auth, seal, tenancy, token_matches};
use serde::Deserialize;
use serde_json::{Map, Value, json};

const KEYS: &str = "tech_api_keys";
const PREFIX: &str = "dtk_";
const USES: [&str; 5] = ["flags", "releases", "installs", "sign-ins", "limits"];
const MAX_WORKING: u64 = 20;
const PER_ADDRESS: Limit = Limit::per_minute(120, u32::MAX);
const PER_ORG: Limit = Limit::per_minute(u32::MAX, 3000);

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(KEYS)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let keys = doc! { "orgId": 1, "createdAt": -1 };
    db.collection::<Document>(KEYS)
        .create_index(IndexModel::builder().keys(keys).build())
        .await?;
    Ok(())
}

/// What people may see of a key: never the secret or its hash.
fn shown(d: &Document) -> Value {
    let word = |k: &str| d.get_str(k).unwrap_or_default();
    let at = |k: &str| {
        Some(whole(d, k))
            .filter(|t| *t > 0)
            .map(crate::clock::format)
    };
    json!({ "id": word("_id"), "name": word("name"), "use": word("use"), "hint": word("hint"), "createdBy": word("createdBy"),
        "createdAt": at("createdAt"), "lastUsedAt": at("lastUsedAt"), "revokedAt": at("revokedAt") })
}

pub async fn list(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let rows: Vec<Document> = table(records)
        .find(doc! { "orgId": org })
        .sort(doc! { "createdAt": -1 })
        .limit(200)
        .await?
        .try_collect()
        .await?;
    Ok(rows.iter().map(shown).collect())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewKey {
    pub name: String,
    #[serde(rename = "use")]
    pub usage: String,
}

/// A new key; the answer's `key` is the only time it is shown.
pub async fn create(
    records: &Records,
    org: &str,
    new: &NewKey,
    by: &str,
    platform: bool,
) -> ApiResult<Value> {
    let name = new.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(field_error(
            "name",
            "Say what it is for, in at most 80 characters.",
        ));
    }
    if !USES.contains(&new.usage.as_str()) {
        return Err(field_error("use", "Choose what it opens."));
    }
    if new.usage == "limits" && !platform {
        return Err(ApiError::forbidden(
            "Only dashapp's platform team makes keys for rate limits.",
        ));
    }
    let working = doc! { "orgId": org, "revokedAt": Bson::Null };
    if table(records).count_documents(working).await? >= MAX_WORKING {
        return Err(field_error(
            "name",
            format!("There are {MAX_WORKING} working keys. Revoke one first."),
        ));
    }
    let id = seal::token(9).replace('_', "-");
    let secret = format!("{PREFIX}{id}_{}", seal::token(32));
    let row = doc! {
        "_id": &id, "orgId": org, "name": name, "use": &new.usage, "hash": token_hash(&secret),
        "hint": &secret[secret.len() - 4..], "createdBy": by, "createdAt": DateTime::now(), "lastUsedAt": Bson::Null,
        "revokedAt": Bson::Null,
    };
    table(records).insert_one(&row).await?;
    let mut out = shown(&row);
    out["key"] = json!(secret);
    Ok(out)
}

pub async fn revoke(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<()> {
    let hit = table(records)
        .update_one(
            doc! { "_id": id, "orgId": org, "revokedAt": Bson::Null },
            doc! { "$set": { "revokedAt": DateTime::now(), "revokedBy": by } },
        )
        .await?;
    if hit.matched_count == 0 {
        return Err(ApiError::not_found("That key is gone or revoked already."));
    }
    Ok(())
}

/// The organization and name behind a request's key, at the pace people and apps ask.
pub async fn opened(
    state: &AppState,
    headers: &HeaderMap,
    usage: &str,
) -> ApiResult<(String, String)> {
    opened_at(state, headers, usage, PER_ADDRESS, PER_ORG).await
}

/// The organization and name behind a request's key. Every bad key hears the same, so nothing is learned by trying.
pub async fn opened_at(
    state: &AppState,
    headers: &HeaderMap,
    usage: &str,
    per_address: Limit,
    per_org: Limit,
) -> ApiResult<(String, String)> {
    let ip = client_ip(headers);
    let scope = format!("tech-keys-{usage}");
    state
        .limiter
        .check(&scope, ip.as_deref(), "-", per_address)?;
    let no = || {
        ApiError::new(
            StatusCode::UNAUTHORIZED,
            format!("Send a working key for {usage} in the Authorization header: Bearer dtk_…"),
        )
    };
    let sent = auth::bearer(headers)
        .or_else(|| headers.get("x-api-key").and_then(|v| v.to_str().ok()))
        .ok_or_else(no)?
        .trim();
    let id = sent
        .strip_prefix(PREFIX)
        .and_then(|k| k.split_once('_'))
        .map_or("", |(id, _)| id);
    let records = &state.records;
    let row = table(records)
        .find_one(doc! { "_id": id })
        .await?
        .unwrap_or_default();
    // Compared for an unknown id too, so both take the same time.
    let proof = format!("Bearer {}", token_hash(sent));
    let right = token_matches(row.get_str("hash").unwrap_or("-"), Some(&proof));
    let org = row.get_str("orgId").unwrap_or_default().to_owned();
    if !right || row.get_str("use") != Ok(usage) || row.get_datetime("revokedAt").is_ok() {
        return Err(no());
    }
    let place = records.db.collection::<Document>(tenancy::ORGS);
    let place = place.find_one(doc! { "_id": &org }).await?.ok_or_else(no)?;
    if place.get_str("status").is_ok_and(|s| s != "active") {
        return Err(no());
    }
    state.limiter.check(&scope, None, &org, per_org)?;
    // Once a minute is enough to see that a key is in use.
    if now_ms() - whole(&row, "lastUsedAt") > crate::clock::MINUTE_MS {
        let used = doc! { "$set": { "lastUsedAt": DateTime::now() } };
        table(records).update_one(doc! { "_id": id }, used).await?;
    }
    Ok((org, row.get_str("name").unwrap_or_default().to_owned()))
}

pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/tech/v1/flags", post(read_flags))
        .route("/tech/v1/releases", post(report_release))
}

async fn read_flags(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(subject): Json<Subject>,
) -> ApiResult<Json<Value>> {
    let (org, _) = opened(&state, &headers, "flags").await?;
    let all: Vec<Flag> = every(&state.records, &org, "feature-flags")
        .await?
        .iter()
        .map(Flag::from_record)
        .collect();
    let on: Map<String, Value> = flags::decide_all(&all, &subject)
        .into_iter()
        .map(|d| (d.key, json!(d.on)))
        .collect();
    Ok(Json(json!({ "flags": on })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Shipped {
    release: String,
    #[serde(default)]
    environment: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    notes: Option<String>,
    /// The commits it holds: they make the notes when there are none.
    #[serde(default)]
    commits: Vec<String>,
    #[serde(default)]
    release_date: Option<String>,
    /// What was deployed, such as `api` or `website`.
    #[serde(default)]
    services: Vec<String>,
    /// `passed`, `failed` or `skipped`.
    #[serde(default)]
    smoke_test: Option<String>,
    #[serde(default)]
    started_at: Option<String>,
    #[serde(default)]
    finished_at: Option<String>,
    /// The page of the build server about this deploy.
    #[serde(default)]
    run_url: Option<String>,
}

/// Build servers say `started` and `healthy` for what is called in progress and released here.
fn stands(said: Option<&str>) -> &str {
    match said {
        None | Some("healthy") => "released",
        Some("started") => "in-progress",
        Some(other) => other,
    }
}

/// A deploy says what it shipped: the release of that version and environment is made, or brought up to date.
async fn report_release(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(s): Json<Shipped>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (org, key) = opened(&state, &headers, "releases").await?;
    let (release, environment) = (
        s.release.trim(),
        s.environment.as_deref().unwrap_or("production"),
    );
    let old = every(&state.records, &org, "releases")
        .await?
        .into_iter()
        .find(|r| {
            text(&r.values, "release").as_deref() == Some(release)
                && text(&r.values, "environment").as_deref() == Some(environment)
        });
    let mut values = old.as_ref().map(|r| r.values.clone()).unwrap_or_default();
    values.insert("release".into(), json!(release));
    values.insert("environment".into(), json!(environment));
    let status = stands(s.status.as_deref());
    values.insert("status".into(), json!(status));
    if status == "in-progress" {
        // A new try: what the last one ended with is no longer true.
        for gone in ["finishedAt", "smokeTest"] {
            values.remove(gone);
        }
        values.insert("startedAt".into(), json!(format(now_ms())));
    } else if values.contains_key("startedAt") {
        values.insert("finishedAt".into(), json!(format(now_ms())));
    }
    if !s.services.is_empty() {
        values.insert("services".into(), json!(s.services));
    }
    values.insert(
        "releaseDate".into(),
        json!(s.release_date.clone().unwrap_or_else(today)),
    );
    let drafted = crate::changelog::by_rules(&s.commits.join("\n"));
    let notes = s.notes.clone().or(Some(drafted).filter(|n| !n.is_empty()));
    for (field, value) in [
        ("name", &s.name),
        ("notes", &notes),
        ("smokeTest", &s.smoke_test),
        ("startedAt", &s.started_at),
        ("finishedAt", &s.finished_at),
        ("runUrl", &s.run_url),
    ] {
        if let Some(v) = value {
            values.insert(field.into(), json!(v.trim()));
        }
    }
    let by = format!("key:{key}");
    let (code, saved) = match &old {
        Some(r) => (
            StatusCode::OK,
            write(&state.records, &org, "releases", r, &values, r.version, &by).await?,
        ),
        None => {
            let made = state
                .records
                .create(&org, "releases", &values, None, &Actor::person(&by))
                .await?;
            (StatusCode::CREATED, made)
        }
    };
    let emailed = crate::changelog::shipped(&state.records, &org, &saved, &by).await?;
    Ok((
        code,
        Json(
            json!({ "id": saved.id, "release": release, "environment": environment, "new": old.is_none(), "emailed": emailed }),
        ),
    ))
}
