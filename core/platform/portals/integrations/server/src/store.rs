//! Connections: one provider account an organization connected. Secret fields and OAuth tokens are sealed by the
//! [`Vault`]; everything else is readable by the organization's members.

use crate::providers::{self, AuthKind, Provider};
use crate::vault::Vault;
use futures::TryStreamExt;
use mongodb::bson::{self, Binary, Bson, DateTime, Document, doc, spec::BinarySubtype};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};

pub const COLL: &str = "connections";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Connected,
    NeedsAuthorization,
    Error,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::NeedsAuthorization => "needs-authorization",
            Self::Error => "error",
        }
    }
}

/// A connection with its secrets opened, for adapters.
#[derive(Debug, Clone)]
pub struct Conn {
    pub id: String,
    pub org: String,
    pub provider: &'static Provider,
    pub name: String,
    /// The mailbox of one person ([`crate::mailbox_own`]).
    pub owned: bool,
    pub config: Map<String, Value>,
    pub secrets: Map<String, Value>,
    /// The connected account (email, page, channel), set after authorization or a test.
    pub account: Map<String, Value>,
    /// Where the provider reports what becomes of this one message, for providers told with each.
    pub report_to: String,
    /// The same for every try of one message: providers that know it send only once.
    pub key: String,
}

impl Conn {
    pub fn account(&self, key: &str) -> String {
        self.account
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    /// A setting: the stored value, else the field's default, else "".
    pub fn cfg(&self, key: &str) -> String {
        self.config
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| self.provider.field(key).and_then(|f| f.default.clone()))
            .unwrap_or_default()
    }

    pub fn secret(&self, key: &str) -> String {
        self.secrets
            .get(key)
            .map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .unwrap_or_default()
    }

    pub fn aad(org: &str, id: &str, provider: &str) -> String {
        format!("{org}|{id}|{provider}")
    }
}

pub fn coll(db: &Database) -> Collection<Document> {
    db.collection(COLL)
}

/// Every connection of an organization, without the mailboxes of its people.
pub fn all_of(org: &str) -> Document {
    doc! { "org": org, "owner": { "$exists": false } }
}

/// The connections `due` finds, the one that waits longest first. `next` is the field that says when each is due.
pub async fn waiting(db: &Database, due: Document, next: &str) -> Result<Vec<Document>, String> {
    let found = coll(db).find(due).sort(doc! { next: 1 }).limit(200).await;
    let all = found.map_err(|e| e.to_string())?.try_collect().await;
    all.map_err(|e| e.to_string())
}

/// A connection that is switched off or broken cannot be used.
pub fn must_work(d: &Document) -> ApiResult<()> {
    let on = d.get_bool("active").unwrap_or(true);
    if on && d.get_str("status") == Ok(Status::Connected.as_str()) {
        return Ok(());
    }
    Err(ApiError::bad_request(
        "The connection is switched off or not working.",
    ))
}

/// Migrates connections saved before slots, then builds the indexes.
pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    migrate(db).await?;
    ensure_indexes(db).await
}

async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    coll(db)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "org": 1, "provider": 1 })
                .build(),
        )
        .await?;
    coll(db)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "oauth.state": 1 })
                .options(IndexOptions::builder().sparse(true).build())
                .build(),
        )
        .await?;
    // The database itself refuses a second default in a slot.
    coll(db)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "org": 1, "slot": 1 })
                .options(
                    IndexOptions::builder()
                        .name("one_default_per_slot".to_owned())
                        .unique(true)
                        .partial_filter_expression(doc! { "isDefault": true })
                        .build(),
                )
                .build(),
        )
        .await?;
    Ok(())
}

/// Gives every connection its provider's `slot` and an `active` flag, keeps the oldest default of a slot when
/// there are several (one default used to cover a whole category), and makes the oldest connection the default of
/// a slot that only now has connections in it and no default, so whatever sent before keeps sending.
async fn migrate(db: &Database) -> mongodb::error::Result<()> {
    use futures::TryStreamExt;
    let c = coll(db);
    let unslotted: Vec<Document> = c
        .find(doc! { "slot": { "$exists": false } })
        .projection(doc! { "org": 1, "provider": 1 })
        .await?
        .try_collect()
        .await?;
    let touched: HashSet<(String, String)> = unslotted
        .iter()
        .filter_map(|d| {
            let p = providers::provider(d.get_str("provider").ok()?)?;
            Some((d.get_str("org").ok()?.to_owned(), p.slot().to_owned()))
        })
        .collect();
    for p in &providers::registry().providers {
        c.update_many(
            doc! { "provider": &p.id, "slot": { "$ne": p.slot() }, "owner": { "$exists": false } },
            doc! { "$set": { "slot": p.slot() } },
        )
        .await?;
    }
    c.update_many(
        doc! { "active": { "$exists": false } },
        doc! { "$set": { "active": true } },
    )
    .await?;
    let all: Vec<Document> = c
        .find(doc! {})
        .projection(doc! { "org": 1, "slot": 1, "isDefault": 1 })
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?;
    let mut slots: BTreeMap<(String, String), Vec<(String, bool)>> = BTreeMap::new();
    for d in &all {
        slots
            .entry((
                d.get_str("org").unwrap_or_default().to_owned(),
                d.get_str("slot").unwrap_or_default().to_owned(),
            ))
            .or_default()
            .push((
                d.get_str("_id").unwrap_or_default().to_owned(),
                d.get_bool("isDefault").unwrap_or(false),
            ));
    }
    for (key, items) in slots {
        let defaults: Vec<&str> = items
            .iter()
            .filter(|(_, d)| *d)
            .map(|(id, _)| id.as_str())
            .collect();
        if defaults.len() > 1 {
            c.update_many(
                doc! { "_id": { "$in": &defaults[1..] } },
                doc! { "$set": { "isDefault": false } },
            )
            .await?;
        } else if defaults.is_empty() && touched.contains(&key) {
            c.update_one(
                doc! { "_id": &items[0].0 },
                doc! { "$set": { "isDefault": true } },
            )
            .await?;
        }
    }
    Ok(())
}

/// True when a write broke a unique index (a second default in a slot, written at the same moment).
pub fn duplicate(e: &mongodb::error::Error) -> bool {
    use mongodb::error::{ErrorKind, WriteFailure};
    match e.kind.as_ref() {
        ErrorKind::Write(WriteFailure::WriteError(w)) => w.code == 11000,
        ErrorKind::Command(c) => c.code == 11000,
        _ => false,
    }
}

/// Makes a connection the default of its slot, and active: in one transaction, so the slot is never left without
/// its default, and never has two.
pub async fn make_default(
    db: &Database,
    org: &str,
    slot: &str,
    id: &str,
) -> mongodb::error::Result<()> {
    let mut session = db.client().start_session().await?;
    session.start_transaction().await?;
    coll(db)
        .update_many(
            doc! { "org": org, "slot": slot, "isDefault": true, "_id": { "$ne": id } },
            doc! { "$set": { "isDefault": false, "updatedAt": now() } },
        )
        .session(&mut session)
        .await?;
    coll(db)
        .update_one(
            doc! { "_id": id, "org": org },
            doc! { "$set": { "isDefault": true, "active": true, "updatedAt": now() } },
        )
        .session(&mut session)
        .await?;
    session.commit_transaction().await
}

/// When a slot has no default, its oldest active connection becomes it (after the default was deleted, or when a
/// connection is switched on in an empty slot).
pub async fn fill_default(db: &Database, org: &str, slot: &str) -> mongodb::error::Result<()> {
    if coll(db)
        .count_documents(doc! { "org": org, "slot": slot, "isDefault": true })
        .await?
        > 0
    {
        return Ok(());
    }
    let oldest = coll(db)
        .find_one(doc! { "org": org, "slot": slot, "active": { "$ne": false } })
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .await?;
    if let Some(d) = oldest {
        let res = coll(db)
            .update_one(
                doc! { "_id": d.get_str("_id").unwrap_or_default() },
                doc! { "$set": { "isDefault": true } },
            )
            .await;
        match res {
            Err(e) if duplicate(&e) => {} // another request filled it meanwhile
            other => {
                other?;
            }
        }
    }
    Ok(())
}

pub fn binary(bytes: Vec<u8>) -> Bson {
    Bson::Binary(Binary {
        subtype: BinarySubtype::Generic,
        bytes,
    })
}

pub fn sealed_bytes(d: &Document, key: &str) -> Option<Vec<u8>> {
    match d.get(key) {
        Some(Bson::Binary(b)) => Some(b.bytes.clone()),
        _ => None,
    }
}

/// Opens a stored connection.
pub fn open(vault: &Vault, d: &Document) -> Result<Conn, String> {
    let id = d.get_str("_id").map_err(|e| e.to_string())?.to_owned();
    let org = d.get_str("org").map_err(|e| e.to_string())?.to_owned();
    let pid = d.get_str("provider").map_err(|e| e.to_string())?;
    let provider = providers::provider(pid).ok_or_else(|| format!("unknown provider {pid}"))?;
    let secrets = match sealed_bytes(d, "secret") {
        Some(b) => vault.open(&b, &Conn::aad(&org, &id, pid))?,
        None => Map::new(),
    };
    let config = d
        .get_document("config")
        .ok()
        .and_then(|c| bson::from_document::<Map<String, Value>>(c.clone()).ok())
        .unwrap_or_default();
    Ok(Conn {
        id,
        org,
        provider,
        name: d.get_str("name").unwrap_or_default().to_owned(),
        owned: d.contains_key("owner"),
        config,
        secrets,
        account: d
            .get_document("account")
            .ok()
            .and_then(|c| bson::from_document::<Map<String, Value>>(c.clone()).ok())
            .unwrap_or_default(),
        report_to: String::new(),
        key: String::new(),
    })
}

/// What the web app sees: never a secret, only which secret fields are set.
pub fn view(vault: &Vault, d: &Document) -> Value {
    let opened = open(vault, d).ok();
    let secret_keys: Vec<String> = opened
        .as_ref()
        .map(|c| {
            c.provider
                .fields
                .iter()
                .filter(|f| f.secret && !c.secret(&f.key).is_empty())
                .map(|f| f.key.clone())
                .collect()
        })
        .unwrap_or_default();
    let date = |k: &str| d.get_datetime(k).ok().map(|t| t.timestamp_millis());
    let json_of = |k: &str| {
        d.get_document(k)
            .ok()
            .map(|x| bson::from_document::<Value>(x.clone()).unwrap_or(Value::Null))
            .unwrap_or(Value::Null)
    };
    // What was last read of it, with its time as a number.
    let last = |k: &str| {
        let mut v = json_of(k);
        if v.is_object() {
            let at = d
                .get_document(k)
                .ok()
                .and_then(|x| x.get_datetime("at").ok());
            v["at"] = json!(at.map(|t| t.timestamp_millis()));
        }
        v
    };
    let templates = last("templates");
    let mail = last("mail");
    let social = last("social");
    let provider = d.get_str("provider").unwrap_or_default();
    let slot = d.get_str("slot").ok().map_or_else(
        || providers::provider(provider).map_or_else(String::new, |p| p.slot().to_owned()),
        str::to_owned,
    );
    let is_default = d.get_bool("isDefault").unwrap_or(false);
    let active = d.get_bool("active").unwrap_or(true);
    let status = d.get_str("status").unwrap_or("error");
    json!({
        "id": d.get_str("_id").unwrap_or_default(),
        "provider": provider,
        "slot": slot,
        "name": d.get_str("name").unwrap_or_default(),
        "config": json_of("config"),
        "secretKeys": secret_keys,
        "portals": d.get_array("portals").map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect::<Vec<_>>()).unwrap_or_default(),
        "notes": d.get_str("notes").unwrap_or_default(),
        "isDefault": is_default,
        "active": active,
        // What sends: the default of its slot, switched on, working.
        "inUse": is_default && active && status == Status::Connected.as_str(),
        "status": status,
        "statusMessage": d.get_str("statusMessage").ok(),
        "account": json_of("account"),
        "tokenExpiresAt": date("tokenExpiresAt"),
        "lastTest": json_of("lastTest"),
        "balance": last("balance"),
        "templates": if templates.is_null() { Value::Null } else {
            json!({ "count": templates["count"], "at": templates["at"], "error": templates["error"] })
        },
        "mail": if mail.is_null() { Value::Null } else {
            json!({ "at": mail["at"], "told": mail["told"], "error": mail["error"] })
        },
        "social": if social.is_null() { Value::Null } else {
            json!({ "at": social["at"], "told": social["told"], "error": social["error"] })
        },
        "createdBy": d.get_str("createdBy").unwrap_or_default(),
        "createdAt": date("createdAt"),
        "updatedAt": date("updatedAt"),
        "version": d.get_i64("version").unwrap_or(1),
        "warmup": opened.as_ref().map_or(Value::Null, crate::warmup::view),
        "readable": opened.is_some(),
    })
}

/// Splits submitted values into settings and secrets and checks them against the provider's fields.
type Fields = Map<String, Value>;

/// `previous` keeps secrets that were not sent again (the form never shows them).
pub fn split(
    provider: &Provider,
    input: &Map<String, Value>,
    previous: Option<&Conn>,
) -> Result<(Fields, Fields), Fields> {
    let mut config = Map::new();
    let mut secrets = previous.map(|c| c.secrets.clone()).unwrap_or_default();
    let mut errors = Map::new();
    for f in &provider.fields {
        let raw = match input.get(&f.key) {
            Some(Value::String(s)) => s.trim().to_owned(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        if f.secret {
            if !raw.is_empty() {
                if let Some(why) = problem(f, &raw) {
                    errors.insert(f.key.clone(), json!(why));
                    continue;
                }
                secrets.insert(f.key.clone(), Value::String(raw));
            }
            if f.required && secrets.get(&f.key).is_none_or(|v| v.as_str() == Some("")) {
                errors.insert(f.key.clone(), json!(format!("{} is required.", f.label)));
            }
            continue;
        }
        if raw.is_empty() {
            if f.required && f.default.is_none() {
                errors.insert(f.key.clone(), json!(format!("{} is required.", f.label)));
            }
            continue;
        }
        if !f.options.is_empty() && !f.options.contains(&raw) {
            errors.insert(
                f.key.clone(),
                json!(format!("Choose one of: {}.", f.options.join(", "))),
            );
            continue;
        }
        if let Some(why) = problem(f, &raw) {
            errors.insert(f.key.clone(), json!(why));
            continue;
        }
        if let Some(p) = &f.pattern
            && !regex_lite_match(p, &raw)
        {
            errors.insert(
                f.key.clone(),
                json!(format!("{} does not look right.", f.label)),
            );
            continue;
        }
        config.insert(f.key.clone(), Value::String(raw));
    }
    if errors.is_empty() {
        Ok((config, secrets))
    } else {
        Err(errors)
    }
}

/// What is wrong with a value for its kind of field, if anything.
fn problem(f: &providers::Field, raw: &str) -> Option<&'static str> {
    let host = |h: &str| {
        h.len() <= 253
            && h.split('.').count() > 1
            && h.split('.').all(|p| {
                !p.is_empty()
                    && p.len() <= 63
                    && !p.starts_with('-')
                    && !p.ends_with('-')
                    && p.chars().all(|c| c.is_alphanumeric() || c == '-')
            })
    };
    let bad = match f.kind.as_deref() {
        Some("number") => raw.parse::<u32>().is_err(),
        Some("url") => !url::Url::parse(raw)
            .is_ok_and(|u| matches!(u.scheme(), "https" | "http") && u.host_str().is_some()),
        Some("email") => {
            // "Acme <hi@acme.com>" is fine too.
            let address = raw
                .rsplit_once('<')
                .map_or(raw, |(_, r)| r.trim_end_matches('>'))
                .trim();
            !address.rsplit_once('@').is_some_and(|(l, d)| {
                !l.is_empty() && !l.contains(|c: char| c.is_whitespace() || c == '@') && host(d)
            })
        }
        Some("phone") => {
            let digits = raw.chars().filter(char::is_ascii_digit).count();
            !(7..=15).contains(&digits)
                || raw.contains(|c: char| !c.is_ascii_digit() && !"+-() ".contains(c))
        }
        Some("host") => {
            !host(raw) && raw != "localhost" && raw.parse::<std::net::IpAddr>().is_err()
        }
        Some("json") => !serde_json::from_str::<Value>(raw).is_ok_and(|v| v.is_object()),
        _ => false,
    };
    bad.then_some(match f.kind.as_deref() {
        Some("number") => "Enter a whole number.",
        Some("url") => "Enter a URL starting with https://.",
        Some("email") => "Enter an email address.",
        Some("phone") => "Enter a phone number with its country code.",
        Some("host") => "Enter a server name like mail.example.com, without https://.",
        _ => "Paste the whole JSON file.",
    })
}

/// The only patterns in providers.json are prefixes like `^pk\.`.
fn regex_lite_match(pattern: &str, value: &str) -> bool {
    match pattern.strip_prefix('^') {
        Some(prefix) => value.starts_with(&prefix.replace('\\', "")),
        None => value.contains(pattern),
    }
}

/// A connection about to be saved.
pub struct Draft<'a> {
    pub org: &'a str,
    pub provider: &'static Provider,
    pub name: &'a str,
    pub config: &'a Map<String, Value>,
    pub portals: &'a [String],
    pub notes: &'a str,
    pub active: bool,
    pub by: &'a str,
}

/// The stored form of a new connection, with a new id and its secrets sealed. It is not the default yet: the
/// caller settles that once it is saved.
pub fn draft_doc(
    vault: &Vault,
    draft: &Draft,
    secrets: &Map<String, Value>,
) -> Result<Document, String> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let sealed = vault.seal(secrets, &Conn::aad(draft.org, &id, &draft.provider.id))?;
    let status = initial_status(draft.provider, secrets);
    let now = now();
    Ok(doc! {
        "_id": &id, "org": draft.org, "provider": &draft.provider.id, "slot": draft.provider.slot(), "name": draft.name,
        "config": bson::to_document(draft.config).unwrap_or_default(), "secret": binary(sealed), "portals": draft.portals, "notes": draft.notes,
        "isDefault": false, "active": draft.active, "status": status.as_str(),
        "statusMessage": if status == Status::NeedsAuthorization { Bson::String("Press Authorize to sign in to the provider.".into()) } else { Bson::Null },
        "account": {}, "tokenExpiresAt": Bson::Null, "lastTest": Bson::Null, "createdBy": draft.by, "createdAt": now, "updatedAt": now, "version": 1_i64,
    })
}

/// The status a connection starts in.
pub fn initial_status(provider: &Provider, secrets: &Map<String, Value>) -> Status {
    if provider.auth == AuthKind::Oauth && !secrets.contains_key("access_token") {
        Status::NeedsAuthorization
    } else {
        Status::Connected
    }
}

pub fn now() -> DateTime {
    DateTime::now()
}

/// Persists secrets and account details changed by a token refresh or an authorization.
pub async fn save_secrets(db: &Database, vault: &Vault, conn: &Conn) -> mongodb::error::Result<()> {
    let sealed = vault
        .seal(
            &conn.secrets,
            &Conn::aad(&conn.org, &conn.id, &conn.provider.id),
        )
        .map_err(mongodb::error::Error::custom)?;
    let expires = conn
        .secrets
        .get("expires_at")
        .and_then(Value::as_i64)
        .map(|s| Bson::DateTime(DateTime::from_millis(s * 1000)))
        .unwrap_or(Bson::Null);
    let account = bson::to_document(&conn.account).unwrap_or_default();
    coll(db)
        .update_one(
            doc! { "_id": &conn.id, "org": &conn.org },
            doc! { "$set": { "secret": binary(sealed), "account": account, "tokenExpiresAt": expires, "updatedAt": now() }, "$inc": { "version": 1 } },
        )
        .await?;
    Ok(())
}

/// The connections that fit `by`, the oldest first.
pub async fn oldest_first(db: &Database, by: Document) -> Result<Vec<Document>, String> {
    let found = async {
        let all = coll(db);
        let sorted = all.find(by).sort(doc! { "createdAt": 1, "_id": 1 });
        sorted.await?.try_collect().await
    };
    found
        .await
        .map_err(|e: mongodb::error::Error| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn split_checks_fields_and_keeps_secrets() {
        let smtp = providers::provider("smtp").unwrap();
        let err = split(
            smtp,
            &input(json!({ "port": "abc", "security": "ssl" })),
            None,
        )
        .unwrap_err();
        assert!(
            err.contains_key("host")
                && err.contains_key("port")
                && err.contains_key("security")
                && err.contains_key("from_email")
        );
        let (cfg, sec) = split(
            smtp,
            &input(json!({ "host": "smtp.x.com", "from_email": "a@x.com", "password": "pw" })),
            None,
        )
        .unwrap();
        assert_eq!(cfg["host"], "smtp.x.com");
        assert!(!cfg.contains_key("password"));
        assert_eq!(sec["password"], "pw");

        let resend = providers::provider("resend").unwrap();
        assert!(
            split(resend, &input(json!({ "from_email": "a@x.com" })), None)
                .unwrap_err()
                .contains_key("api_key")
        );
        let prev = Conn {
            id: "c".into(),
            org: "o".into(),
            provider: resend,
            name: "n".into(),
            owned: false,
            config: Map::new(),
            secrets: input(json!({ "api_key": "re_1" })),
            account: Map::new(),
            report_to: String::new(),
            key: String::new(),
        };
        let (_, sec) = split(
            resend,
            &input(json!({ "from_email": "a@x.com", "api_key": "" })),
            Some(&prev),
        )
        .unwrap();
        assert_eq!(
            sec["api_key"], "re_1",
            "an empty secret keeps the stored one"
        );

        let mapbox = providers::provider("mapbox").unwrap();
        assert!(split(mapbox, &input(json!({ "public_token": "sk.secret" })), None).is_err());
        assert!(split(mapbox, &input(json!({ "public_token": "pk.abc" })), None).is_ok());
    }

    #[test]
    fn oauth_starts_unauthorized() {
        let gmail = providers::provider("gmail").unwrap();
        assert_eq!(
            initial_status(gmail, &Map::new()),
            Status::NeedsAuthorization
        );
        let smtp = providers::provider("smtp").unwrap();
        assert_eq!(initial_status(smtp, &Map::new()), Status::Connected);
    }
}
