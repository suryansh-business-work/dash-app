//! What goes around a message's text: copies, the address for answers, files and a template's media. The rules are
//! the ones Integrations sends by, checked here so that a person hears about a mistake before anything is queued.
//! An attached file gets a public address of its own for a few days, because Integrations reads files without
//! signing in.

use crate::rules::{self, text};
use crate::{outbox, preferences, routes};
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use mongodb::bson::{Binary, DateTime, Document, doc};
use mongodb::{IndexModel, options::IndexOptions};
use portal_engine::catalog::catalog;
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use portal_engine::{files, links, seal};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::time::Duration;

const COPIES_MAX: usize = 50;
const FILES_MAX: usize = 10;
const FILES_BYTES: u64 = 7 * 1024 * 1024;
const FILE_LINKS: &str = "_attachment_links";
const FILE_LINK_MS: i64 = 3 * rules::DAY_MS;
const DOWNLOADS: Limit = Limit::per_minute(60, 600);

const EMAIL_ONLY: [&str; 8] = [
    "cc",
    "bcc",
    "replyTo",
    "files",
    "attachments",
    "unsubscribeUrl",
    "inReplyTo",
    "references",
];
const WHATSAPP_ONLY: [&str; 2] = ["templateLanguage", "mediaUrl"];

fn filled(values: &Map<String, Value>, key: &str) -> bool {
    match values.get(key) {
        Some(Value::Array(list)) => !list.is_empty(),
        Some(Value::String(s)) => !s.trim().is_empty(),
        _ => false,
    }
}

fn https(address: &str) -> bool {
    address.len() > "https://".len()
        && address.starts_with("https://")
        && !address.contains(char::is_whitespace)
}

/// The one-click address this portal made itself.
fn own_click(address: &str) -> bool {
    address.starts_with(&preferences::one_click_base())
}

/// One list of copies: each address once, joined by commas, or what is wrong with it.
fn copies(raw: &str) -> Result<String, String> {
    let mut seen = HashSet::new();
    let mut kept = Vec::new();
    for one in outbox::people(raw) {
        let address = rules::bare_address(&one);
        if rules::single_email(&address).is_none() {
            return Err(format!("{one} is not an email address"));
        }
        if seen.insert(address) {
            kept.push(one);
        }
    }
    if kept.len() > COPIES_MAX {
        return Err(format!("At most {COPIES_MAX} addresses"));
    }
    Ok(kept.join(", "))
}

/// The addresses typed into `attachments`, one per line.
fn lines(values: &Map<String, Value>) -> Vec<String> {
    text(values, "attachments")
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// Is this a file address of one of this platform's portals?
fn of_this_platform(address: &str) -> bool {
    catalog()
        .apps
        .iter()
        .any(|a| address.starts_with(&format!("{}/api/", portal_url(&a.id))))
}

fn own_links() -> String {
    format!("{}/api/attachment/", portal_url("communications"))
}

/// What is wrong with the parts around the text, by field. Copies come out tidied up.
pub fn check(values: &mut Map<String, Value>) -> FieldErrors {
    let mut errors = FieldErrors::new();
    let channel = text(values, "channel");
    let mut only = |keys: &[&str], on: &str, name: &str| {
        for key in keys.iter().filter(|k| channel != on && filled(values, k)) {
            errors.insert((*key).to_owned(), format!("Only for {name}"));
        }
    };
    only(&EMAIL_ONLY, "email", "email");
    only(&WHATSAPP_ONLY, "whatsapp", "WhatsApp");
    if !errors.is_empty() {
        return errors;
    }
    for key in ["cc", "bcc"] {
        if filled(values, key) {
            match copies(&text(values, key)) {
                Ok(list) => {
                    values.insert(key.to_owned(), json!(list));
                }
                Err(why) => {
                    errors.insert(key.to_owned(), why);
                }
            }
        }
    }
    let mut wrong = |key: &str, bad: bool, why: String| {
        if bad {
            errors.insert(key.to_owned(), why);
        }
    };
    wrong(
        "replyTo",
        filled(values, "replyTo") && rules::single_email(&text(values, "replyTo")).is_none(),
        "Enter one valid email address".into(),
    );
    for key in ["unsubscribeUrl", "mediaUrl"] {
        wrong(
            key,
            filled(values, key) && !(https(&text(values, key)) || own_click(&text(values, key))),
            "The address must start with https://".into(),
        );
    }
    let typed = lines(values);
    if let Some(other) = typed.iter().find(|l| !of_this_platform(l)) {
        let short: String = other.chars().take(80).collect();
        wrong(
            "attachments",
            true,
            format!("{short} is not a file of this platform. Upload it instead."),
        );
    }
    errors
}

fn file_ids(values: &Map<String, Value>) -> Vec<String> {
    let of = |v: &Value| v["id"].as_str().map(str::to_owned);
    match values.get("files") {
        Some(Value::Array(list)) => list.iter().filter_map(of).collect(),
        Some(one) => of(one).into_iter().collect(),
        None => vec![],
    }
}

/// How many files a message carries and how large they are together.
pub async fn check_files(
    records: &Records,
    org: &str,
    values: &Map<String, Value>,
) -> ApiResult<Option<String>> {
    let ids = file_ids(values);
    let own = own_links();
    let typed = lines(values)
        .iter()
        .filter(|l| !l.starts_with(&own))
        .count();
    if ids.len() + typed > FILES_MAX {
        return Ok(Some(format!("An email takes at most {FILES_MAX} files")));
    }
    let known = files::lookup(&records.db, org, &ids).await?;
    if ids.iter().any(|id| !known.contains_key(id)) {
        return Ok(Some(
            "One of the files no longer exists. Upload it again.".into(),
        ));
    }
    if known.values().map(|f| f.size).sum::<u64>() > FILES_BYTES {
        return Ok(Some(format!(
            "The files are larger than {} MB together",
            FILES_BYTES / 1024 / 1024
        )));
    }
    Ok(None)
}

/// Refuses a write whose parts around the text are wrong. What did not change is left alone, so a provider's answer
/// is never refused because of an old message.
pub async fn validate(
    records: &Records,
    org: &str,
    was: Option<&Map<String, Value>>,
    values: &mut Map<String, Value>,
) -> ApiResult<()> {
    let differs = |key: &&str| {
        was.is_none_or(|w| {
            w.get(*key).unwrap_or(&Value::Null) != values.get(*key).unwrap_or(&Value::Null)
        })
    };
    if !EMAIL_ONLY
        .iter()
        .chain(&WHATSAPP_ONLY)
        .chain(&["channel"])
        .any(differs)
    {
        return Ok(());
    }
    let mut errors = check(values);
    if errors.is_empty()
        && let Some(why) = check_files(records, org, values).await?
    {
        errors.insert("files".into(), why);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(ApiError::invalid(errors))
    }
}

/// Gives every attached file a public address that works for a few days and lists them in `attachments`, where
/// Integrations reads them. Addresses of an earlier try are replaced.
pub async fn link_files(
    records: &Records,
    org: &str,
    values: &mut Map<String, Value>,
) -> ApiResult<()> {
    let own = own_links();
    let had = lines(values);
    let mut all: Vec<String> = had
        .iter()
        .filter(|l| !l.starts_with(&own))
        .cloned()
        .collect();
    let expires = DateTime::from_millis(routes::now_ms() + FILE_LINK_MS);
    for id in file_ids(values) {
        let token = seal::token(32);
        let row = doc! { "_id": links::token_hash(&token), "orgId": org, "file": id, "expiresAt": expires };
        records
            .db
            .collection::<Document>(FILE_LINKS)
            .insert_one(row)
            .await?;
        all.push(format!("{own}{token}"));
    }
    if all != had {
        let list = if all.is_empty() {
            Value::Null
        } else {
            json!(all.join("\n"))
        };
        values.insert("attachments".into(), list);
    }
    Ok(())
}

/// Addresses that ran out are removed by MongoDB.
pub async fn ensure_indexes(records: &Records) -> Result<(), String> {
    let index = IndexModel::builder()
        .keys(doc! { "expiresAt": 1 })
        .options(
            IndexOptions::builder()
                .expire_after(Duration::from_secs(0))
                .build(),
        )
        .build();
    records
        .db
        .collection::<Document>(FILE_LINKS)
        .create_index(index)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// What opens without signing in: an attached file, and the one-click unsubscribe of an email.
pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/attachment/{token}", get(attachment))
        .route(
            "/unsubscribe/{token}",
            get(preferences::open_choices).post(preferences::one_click),
        )
}

async fn attachment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
) -> ApiResult<Response> {
    let missing = || ApiError::not_found("This file is no longer available.");
    let ip = client_ip(&headers);
    state
        .limiter
        .check("attachment", ip.as_deref(), "-", DOWNLOADS)?;
    let db = &state.records.db;
    let link = db
        .collection::<Document>(FILE_LINKS)
        .find_one(
            doc! { "_id": links::token_hash(&token), "expiresAt": { "$gt": DateTime::now() } },
        )
        .await?
        .ok_or_else(missing)?;
    let org = link.get_str("orgId").unwrap_or_default();
    let id = link.get_str("file").unwrap_or_default().to_owned();
    let meta = files::lookup(db, org, std::slice::from_ref(&id))
        .await?
        .remove(&id)
        .ok_or_else(missing)?;
    let mut chunks = db
        .collection::<Document>(&format!("{}.chunks", files::BUCKET))
        .find(doc! { "files_id": &id })
        .sort(doc! { "n": 1 })
        .await?;
    let mut bytes = Vec::new();
    while chunks.advance().await? {
        let chunk = chunks.deserialize_current()?;
        if let Some(mongodb::bson::Bson::Binary(Binary { bytes: part, .. })) = chunk.get("data") {
            bytes.extend_from_slice(part);
        }
    }
    let value = |v: &str| {
        HeaderValue::from_str(v).unwrap_or(HeaderValue::from_static("application/octet-stream"))
    };
    let disposition = files::content_disposition("application/octet-stream", &meta.name);
    let mut res = Body::from(bytes).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, value(&meta.mime));
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&disposition).unwrap_or(HeaderValue::from_static("attachment")),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(v: Value) -> (Map<String, Value>, FieldErrors) {
        let mut values = v.as_object().unwrap().clone();
        let errors = check(&mut values);
        (values, errors)
    }

    #[test]
    fn tidies_copies_and_refuses_what_is_no_address() {
        let (v, e) = checked(
            json!({ "channel": "email", "cc": "a@x.com; A@x.com\nAsha <b@x.com>", "bcc": "c@x.com", "replyTo": "desk@x.com" }),
        );
        assert!(e.is_empty(), "{e:?}");
        assert_eq!(v["cc"], "a@x.com, Asha <b@x.com>");
        let (_, e) =
            checked(json!({ "channel": "email", "cc": "a@x.com, nobody", "replyTo": "x" }));
        assert_eq!(e["cc"], "nobody is not an email address");
        assert!(e.contains_key("replyTo"));
        let many: Vec<String> = (0..51).map(|i| format!("p{i}@x.com")).collect();
        let (_, e) = checked(json!({ "channel": "email", "bcc": many.join(",") }));
        assert_eq!(e["bcc"], "At most 50 addresses");
    }

    #[test]
    fn each_channel_has_its_own_parts() {
        let (_, e) = checked(
            json!({ "channel": "sms", "cc": "a@x.com", "files": [{ "id": "1" }], "mediaUrl": "https://x.com/a.png" }),
        );
        assert_eq!(e["cc"], "Only for email");
        assert_eq!(e["files"], "Only for email");
        assert_eq!(e["mediaUrl"], "Only for WhatsApp");
        let (_, e) = checked(json!({ "channel": "whatsapp", "mediaUrl": "http://x.com/a.png" }));
        assert_eq!(e["mediaUrl"], "The address must start with https://");
        let (_, e) = checked(json!({ "channel": "sms", "cc": "", "files": [] }));
        assert!(e.is_empty());
    }

    #[test]
    fn attaches_only_files_of_this_platform() {
        let mine = format!("{}/api/t/abc", portal_url("finance"));
        let (_, e) = checked(json!({ "channel": "email", "attachments": mine }));
        assert!(e.is_empty(), "{e:?}");
        for other in [
            "https://evil.example/api/x".to_owned(),
            format!("{}.evil.example/api/x", portal_url("finance")),
            format!("{}/other", portal_url("finance")),
        ] {
            let (_, e) = checked(json!({ "channel": "email", "attachments": other }));
            assert!(e["attachments"].contains("not a file"), "{e:?}");
        }
    }
}
